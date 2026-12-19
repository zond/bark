//! Each node's application above its core, as on a board
//! (`bark_node::app`; docs/core-interface.md, "Application"): it reads
//! what reaches the node, a text of the traffic or an item for a home's
//! mailbox, and offers the core what waits to be sent, the traffic's text,
//! a home's reply or a fetch. The simulator's side of it, `Parts`, is a
//! ring in RAM, the traffic model's texts and the run's counters.

use crate::scenario::{resolve, PlacedNode, Scenario};
use crate::sim::Sim;
use bark_app_layer::command;
use bark_app_layer::mailbox::{Arrival as Kept, Mailbox, Person, RamRing};
use bark_link::phones::{Name, Phones};
use bark_node::app::{App, Outgoing, Placed};
use bark_node::carry::SLOT_LEN;
use bark_node::sender::Sender;
use bark_proto::wire::MAX_PAYLOAD;
use bark_proto::{AppCommand, AppEvent, Core, Event, Instant, MsgId, NodeId, Why, MAX_FRAME};

/// A home node's mailbox in the simulator: the board's 16 pages of 16
/// slots, in RAM.
pub(crate) type HomeMailbox = Mailbox<RamRing<256>>;

/// A home node's mailbox and the records its people come from, which a
/// fetch's command changes (spec "Mailbox", The owner's commands).
pub(crate) struct Home {
    pub(crate) mailbox: HomeMailbox,
    pub(crate) records: Phones,
}

/// Every node's application, and the homes' mailboxes.
pub(crate) struct Applications {
    /// Each node's application, as on a board: a kept slot is its bytes.
    pub(crate) nodes: Vec<App<[u8; SLOT_LEN]>>,
    /// Per node, its mailbox if it is a person's home (spec "Mailbox"),
    /// on a ring in RAM of the board's 256 slots, and its records.
    pub(crate) mailboxes: Vec<Option<Box<Home>>>,
    /// The mailbox replies nodes' applications received, with the node,
    /// for the tests to open.
    pub(crate) replies: Vec<(u32, Vec<u8>)>,
    /// Whether any node keeps a mailbox.
    pub(crate) with_mailboxes: bool,
}

impl Applications {
    /// The applications of the nodes `placed`, whose IDs are `ids`, and
    /// the mailboxes the scenario names, each with its owner.
    pub(crate) fn new(
        sc: &Scenario,
        placed: &[PlacedNode],
        ids: &[NodeId],
    ) -> Result<Applications, String> {
        let n = placed.len();
        let mut mailboxes: Vec<Option<Box<Home>>> = (0..n).map(|_| None).collect();
        for m in &sc.mailboxes {
            let i = resolve(placed, m)?;
            // The home's one person, its owner, at place 0, with no phone.
            let mut records = Phones::EMPTY;
            let key = Sim::mailbox_key(sc.seed, i);
            let tag = Sim::mailbox_tag(sc.seed, i);
            let at = records
                .add(key, tag, Name::EMPTY, 0, 0, 0)
                .expect("a free place");
            records.make_owner(records.get(at).expect("added").number);
            let mut mailbox = Mailbox::new(RamRing::new(), ids[i as usize]);
            mailbox.set_person(at, records.get(at).map(Person::of));
            mailboxes[i as usize] = Some(Box::new(Home { mailbox, records }));
        }
        Ok(Applications {
            nodes: vec![App::new(); n],
            with_mailboxes: mailboxes.iter().any(Option::is_some),
            mailboxes,
            replies: Vec::new(),
        })
    }
}

impl Sim {
    /// Whether `node`'s application has something to offer its core: a
    /// text of the traffic, a home's reply, a message it kept, or a fetch.
    pub(crate) fn has_to_offer(&self, node: u32) -> bool {
        let reply_due = self.app.mailboxes[node as usize]
            .as_ref()
            .is_some_and(|h| h.mailbox.reply_due());
        self.traffic.offers[node as usize].is_some()
            || reply_due
            || self.app.nodes[node as usize].kept_waits()
            || self.fetch_waits(node)
    }

    /// Every application event the core can emit is interpreted here and
    /// nowhere else: a message for this node's application, or its own
    /// message given back.
    pub(crate) fn app_event(&mut self, node: u32, e: AppEvent) {
        let (len, payload) = match e {
            // The application reads the message at once and confirms it,
            // so the inbox never fills (docs/core-interface.md, "Application").
            AppEvent::Message { msg_id } => {
                let core = &mut self.relays[node as usize];
                let mut payload = [0u8; MAX_FRAME];
                let Some((id, bytes)) = core.inbox() else {
                    return;
                };
                debug_assert_eq!(id, msg_id, "the oldest is the newest");
                payload[..bytes.len()].copy_from_slice(bytes);
                let len = bytes.len() as u8;
                let mut parts = Parts {
                    sim: self,
                    node,
                    took: false,
                };
                let mut app = parts.sim.app.nodes[node as usize];
                app.place(&mut parts, Some((id, &payload[..len as usize])));
                if let Some(id) = app.placed(&mut parts) {
                    parts.sim.relays[node as usize].confirm(id);
                    app.confirmed();
                }
                let took = parts.took;
                self.app.nodes[node as usize] = app;
                if took {
                    return;
                }
                (len, payload)
            }
            AppEvent::GivenBack {
                msg_id,
                retry_at,
                why,
                tag,
            } => {
                self.metrics.app.given_back.add(why);
                let mut app = self.app.nodes[node as usize];
                let mut parts = Parts {
                    sim: self,
                    node,
                    took: false,
                };
                app.given_back(&mut parts, msg_id, retry_at, why, tag);
                self.app.nodes[node as usize] = app;
                return;
            }
            // Part A: counted against the traffic model's texts.
            AppEvent::Notice { .. } => return,
            AppEvent::Boot { .. }
            | AppEvent::Heard
            | AppEvent::Status { .. }
            | AppEvent::ScanRefused(_) => return,
        };
        self.app_message(node, &payload[..len as usize]);
    }

    /// Hand `src`'s waiting message to its core, if the core takes one now.
    pub(crate) fn offer(&mut self, src: u32) {
        let now = self.now;
        let local = self.clocks[src as usize].local(now);
        let ready = self.nodes[src as usize].alive && self.relays[src as usize].accepts_send(local);
        if !ready {
            return;
        }
        let mut payload = [0u8; MAX_PAYLOAD];
        let mut app = self.app.nodes[src as usize];
        let mut parts = Parts {
            sim: self,
            node: src,
            took: false,
        };
        let out = app.take(&mut parts, &mut payload);
        self.app.nodes[src as usize] = app;
        let Some(o) = out else {
            return;
        };
        let cmd = AppCommand::Send {
            ask: o.ask,
            dst_pos: o.dst_pos,
            dst_id: o.dst_id,
            payload: &payload[..o.len],
            tag: o.tag,
        };
        self.deliver(src, Event::App(cmd));
    }

    /// A payload for `node`'s application that its mailbox takes, or that
    /// is a mailbox's reply: kept, and not counted as a text.
    fn mailbox_takes(&mut self, node: u32, msg_id: MsgId, payload: &[u8]) -> bool {
        use bark_app_layer::seal::Form;
        // Without a mailbox in the run every payload is a traffic tag,
        // which may begin as a reply does.
        if !self.app.with_mailboxes {
            return false;
        }
        if Form::of(payload).is_ok_and(Form::is_reply) {
            match self.homes.is_some() {
                true => self.mail_reply(node, payload),
                false => self.app.replies.push((node, payload.to_vec())),
            }
            return true;
        }
        let Some(h) = self.app.mailboxes[node as usize].as_mut() else {
            return false;
        };
        // Every payload but a fetch is kept; the texts are counted as
        // delivered as at any node. A fetch's command runs on the records
        // as on a board; the simulator has no time of day, and no phones.
        match h.mailbox.arrive(msg_id.wire(), payload) {
            // A text to a person whose home this is has its first leg.
            Kept::Kept(_) => self.kept_at_home(node, payload),
            Kept::Fetch {
                person, command, ..
            } => {
                command::obey(&mut h.mailbox, &mut h.records, person, command, 0, 0);
                true
            }
            Kept::Refused => true,
            // A ring in RAM writes at once, so its queue is never full.
            Kept::Busy => unreachable!("a ring in RAM is never busy"),
        }
    }

    /// Hand `payload` from `src`'s application to `dst`, if its core takes
    /// one now: for the tests, beside the traffic model's texts.
    #[cfg(test)]
    pub(crate) fn send_raw(&mut self, src: u32, dst: u32, payload: &[u8]) -> bool {
        let local = self.clocks[src as usize].local(self.now);
        if !self.relays[src as usize].accepts_send(local) {
            return false;
        }
        let Some(dst_pos) = self.relays[dst as usize].address() else {
            return false;
        };
        let cmd = AppCommand::Send {
            // Part A: the traffic model's texts ask.
            ask: false,
            dst_pos,
            dst_id: self.node_id(dst),
            payload,
            tag: crate::traffic::TRAFFIC.tag(),
        };
        self.deliver(src, Event::App(cmd));
        true
    }

    /// Node `home` keeps a record for a person with mailbox key `key` and
    /// recipient tag `tag` there, as the owner's add makes one
    /// (spec "Mailbox", The owner's commands): a home with no phone.
    pub(crate) fn add_home_record(&mut self, home: u32, key: [u8; 32], tag: u8) {
        let id = self.ids[home as usize];
        let h = self.app.mailboxes[home as usize].get_or_insert_with(|| {
            Box::new(Home {
                mailbox: Mailbox::new(RamRing::new(), id),
                records: Phones::EMPTY,
            })
        });
        let newest = h.mailbox.newest();
        let at = h
            .records
            .add(key, tag, Name::EMPTY, newest, 0, 0)
            .expect("a free record");
        h.mailbox.set_person(at, h.records.get(at).map(Person::of));
        self.app.with_mailboxes = true;
    }

    /// The mailbox key of node `node`'s home in a run of `seed`: drawn
    /// from them, so that a test can seal a fetch.
    pub fn mailbox_key(seed: u64, node: u32) -> [u8; 32] {
        let mut r = bark_proto::node::Rng::new(seed ^ 0x6d61_696c_626f_7800 ^ u64::from(node));
        let mut k = [0u8; 32];
        for c in k.chunks_mut(8) {
            c.copy_from_slice(&r.next_u64().to_le_bytes());
        }
        k
    }

    /// The recipient tag at `node` of the person whose home it is, in a run
    /// of `seed`: drawn from them, so that a test can address an item to
    /// them (spec "The payload").
    pub fn mailbox_tag(seed: u64, node: u32) -> u8 {
        Sim::mailbox_key(seed, node)[31]
    }
}

/// The simulator's parts of a node's application (`bark_node::app`): a
/// ring in RAM, the traffic model's texts, and the run's counters.
struct Parts<'a> {
    sim: &'a mut Sim,
    node: u32,
    /// The mailbox took the payload placed: it is not counted as a text.
    took: bool,
}

impl bark_node::app::Parts for Parts<'_> {
    type Slot = [u8; SLOT_LEN];

    fn kept(&mut self, slot: Self::Slot, out: &mut [u8; SLOT_LEN]) -> bool {
        *out = slot;
        true
    }

    fn person(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        let text = self.sim.text_taken(self.node, payload);
        text.or_else(|| self.sim.fetch_taken(self.node, payload))
    }

    fn reply(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        let h = self.sim.app.mailboxes[self.node as usize].as_mut()?;
        let o = h.mailbox.next(payload)?;
        self.sim.reply_sent(o.msg_id, o.number == 0);
        Some(Outgoing {
            ask: false,
            dst_pos: o.address.position,
            dst_id: o.address.node,
            len: o.len,
            tag: Sender::Mailbox.tag(),
        })
    }

    fn kept_offered(&mut self, _: MsgId) {
        self.sim.kept_offered();
    }

    fn kept_given_back(&mut self, _: MsgId, _: Why, again: bool) {
        self.sim.kept_given_back(again);
    }

    /// Busy or with no neighbour it goes again; for no way it is dropped,
    /// as one lost on its way is (spec "Mailbox").
    fn reply_given_back(&mut self, msg_id: MsgId, _: Why, again: bool) {
        if !again {
            self.sim.metrics.app.replies_no_way += 1;
        } else if let Some(h) = self.sim.app.mailboxes[self.node as usize].as_mut() {
            h.mailbox.given_back(msg_id);
        }
    }

    fn person_given_back(&mut self, _: u8, msg_id: MsgId, retry_at: Instant, why: Why) {
        if !self.sim.fetch_given_back(self.node, msg_id, why) {
            self.sim.text_given_back(self.node, msg_id, retry_at, why);
        }
    }

    fn arrive(&mut self, msg_id: MsgId, payload: &[u8]) -> Placed {
        self.took = self.sim.mailbox_takes(self.node, msg_id, payload);
        Placed::Taken
    }

    // A ring in RAM writes at once.
    fn idle(&mut self) -> bool {
        true
    }

    fn holds(&mut self, _: u32) -> bool {
        true
    }

    fn takes(&mut self) -> bool {
        true
    }

    fn not_written(&mut self, _: MsgId) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::RoleSpec;
    use crate::Scenario;
    use bark_proto::Duration;

    /// A home node keeps what reaches it, and a fetch from another node's
    /// application gets the items back, sealed for the requester, through
    /// the home's application send slot (spec "Mailbox").
    #[test]
    fn a_fetch_from_another_node_gets_the_mailbox_items() {
        use bark_app_layer::seal::{self, Came, Fetch, Form};
        use bark_app_layer::Address;
        let mut sc = Scenario::new("mailbox", 1, 1800.0)
            .point("A", RoleSpec::Relay, 0.0, 0.0)
            .point("B", RoleSpec::Relay, 400.0, 0.0)
            .point("C", RoleSpec::Relay, 800.0, 0.0)
            .link("A", "B", -80.0)
            .link("B", "C", -80.0);
        sc.mailboxes = vec!["A".into()];
        let mut sim = Sim::new(&sc).unwrap();
        let s = |t: u64| Instant::ZERO + Duration::from_secs(t);
        sim.run_until(s(300));
        let send = |sim: &mut Sim, src: u32, payload: &[u8]| {
            while !sim.send_raw(src, 0, payload) {
                let t = sim.now + Duration::from_secs(1);
                sim.run_until(t);
            }
        };
        // Items for the home's person: their tag in the payload's second
        // byte.
        let tag = Sim::mailbox_tag(1, 0);
        let items: Vec<Vec<u8>> = (1..=3)
            .map(|i| {
                let mut b = format!("item {i}").into_bytes();
                b[0] = Form::Boxed.format();
                b[1] = tag;
                b
            })
            .collect();
        for item in &items {
            send(&mut sim, 1, item);
        }
        let t = sim.now + Duration::from_secs(60);
        sim.run_until(t);
        assert_eq!(sim.app.mailboxes[0].as_ref().unwrap().mailbox.newest(), 3);
        let key = Sim::mailbox_key(1, 0);
        let address = Address {
            position: sim.relays[2].address().expect("an address"),
            node: sim.node_id(2),
        };
        let home = sim.node_id(0);
        let fetch = |sent: u32, came: Came| {
            Fetch {
                sent,
                address,
                recipient: 0,
                came,
                command: None,
            }
            .seal(&key, home, 0)
        };
        send(&mut sim, 2, &fetch(7, Came::NONE));
        let t = sim.now + Duration::from_secs(300);
        sim.run_until(t);
        // The summary counts three; each item comes back as it was kept,
        // but for the recipient tag the fetch asked for.
        let mut summaries = Vec::new();
        let mut got = Vec::new();
        for (node, r) in sim.app.replies.drain(..) {
            assert_eq!(node, 2);
            if Form::of(&r) == Ok(Form::Summary) {
                let s = seal::open_summary(&key, 7, &r).unwrap();
                summaries.push((s.items, s.remaining, s.owner));
                continue;
            }
            let mut out = [0u8; bark_proto::wire::MAX_PAYLOAD];
            let n = seal::open_item(&key, 7, &r, &mut out).unwrap();
            got.push(out[..n].to_vec());
        }
        summaries.dedup();
        assert_eq!(summaries, [(3, 0, true)]);
        got.sort();
        got.dedup();
        let want: Vec<Vec<u8>> = items
            .iter()
            .map(|i| {
                let mut b = i.clone();
                b[1] = 0;
                b
            })
            .collect();
        assert_eq!(got, want);
        // Asked again, saying all three came, the home has nothing new and
        // says so.
        send(
            &mut sim,
            2,
            &fetch(
                8,
                Came {
                    round: 7,
                    places: 0b111,
                },
            ),
        );
        let t = sim.now + Duration::from_secs(300);
        sim.run_until(t);
        let answers: Vec<_> = sim
            .app
            .replies
            .iter()
            .map(|(_, r)| seal::open_summary(&key, 8, r).map(|s| (s.items, s.remaining)))
            .collect();
        assert_eq!(answers, [Ok((0, 0))]);
    }

    /// The owner, away, adds a person to their home and lists its records
    /// by commands on fetches, answered in the summaries; the person added
    /// fetches as any homed person does (spec "Mailbox", The owner's
    /// commands).
    #[test]
    fn the_owner_s_commands_are_answered_over_the_mesh() {
        use bark_app_layer::command::{Code, Command, Outcome};
        use bark_app_layer::seal::{self, Came, Fetch};
        use bark_app_layer::Address;
        use bark_link::phones::RECORDS;
        let mut sc = Scenario::new("owner", 1, 1800.0)
            .point("A", RoleSpec::Relay, 0.0, 0.0)
            .point("B", RoleSpec::Relay, 400.0, 0.0)
            .point("C", RoleSpec::Relay, 800.0, 0.0)
            .link("A", "B", -80.0)
            .link("B", "C", -80.0);
        sc.mailboxes = vec!["A".into()];
        let mut sim = Sim::new(&sc).unwrap();
        sim.run_until(Instant::ZERO + Duration::from_secs(300));
        let owner = Sim::mailbox_key(1, 0);
        let eve = [9u8; 32];
        let address = Address {
            position: sim.relays[2].address().expect("an address"),
            node: sim.node_id(2),
        };
        let home = sim.node_id(0);
        // A fetch from C, answered within 300 s: its summary.
        let ask = |sim: &mut Sim, key: &[u8; 32], sent: u32, command: Option<Command>| {
            let f = Fetch {
                sent,
                address,
                recipient: 0,
                came: Came::NONE,
                command,
            }
            .seal(key, home, 0);
            while !sim.send_raw(2, 0, &f) {
                let t = sim.now + Duration::from_secs(1);
                sim.run_until(t);
            }
            let t = sim.now + Duration::from_secs(300);
            sim.run_until(t);
            let summaries: Vec<_> = sim
                .app
                .replies
                .drain(..)
                .filter_map(|(_, r)| seal::open_summary(key, sent, &r).ok())
                .collect();
            assert!(!summaries.is_empty(), "answered");
            summaries[0]
        };
        let add = Command::Add {
            key: eve,
            tag: 0x45,
            name: Name::new(b"Eve").unwrap(),
        };
        let s = ask(&mut sim, &owner, 10, Some(add));
        assert_eq!((s.owner, s.outcome), (true, Some(Outcome::Done(Code::Ok))));
        let s = ask(&mut sim, &eve, 11, Some(Command::List));
        assert_eq!(
            (s.owner, s.outcome),
            (false, Some(Outcome::Done(Code::NotAllowed)))
        );
        let s = ask(&mut sim, &owner, 12, Some(Command::List));
        let Some(Outcome::List(list)) = s.outcome else {
            panic!("a list, not {:?}", s.outcome)
        };
        let mut listed = [None; RECORDS];
        assert_eq!(list.records(&mut listed), Ok(2));
        let eve_listed = listed[1].unwrap();
        assert_eq!(
            (
                eve_listed.name,
                eve_listed.home,
                eve_listed.paired,
                eve_listed.tag
            ),
            (&b"Eve"[..], true, false, Some(0x45))
        );
    }
}
