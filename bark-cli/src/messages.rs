//! The person's messages through a node: a text sent to a contact, and the
//! messages waiting at the node read, opened and kept, as the app does
//! (spec "Sending", "Receiving", "The payload").

use std::time::Duration;

use bark_app_layer::card::{self, Card};
use bark_link::Clock;
use bark_link::{Kind, Why};
use bark_proto::WireId;

use crate::connect::{self, Select};
use crate::link::{id_text, Error, Result, Transport};
use crate::person::{self, hex, Contact, Opened};
use crate::phone;
use crate::show::utc;
use crate::state::State;

fn msg(id: WireId) -> String {
    format!("{:08x}", id.0)
}

/// The line for a message the node gave back, which did not leave, with
/// why (spec "Sending", Given back). The tool keeps no message it sent, so
/// it sends none again: the person does, after the wait for busy, once the
/// node is ready for no neighbour.
fn given_back(g: &bark_link::GivenBack) -> String {
    let why = match g.why {
        Why::Busy => "busy",
        Why::NoNeighbour => "no-neighbour",
    };
    format!("given_back {} wait_s {} why {why}", msg(g.msg_id), g.wait_s)
}

/// The line for what became of a message this phone sent (spec "Sending",
/// Notices): it arrived at its node, its node did not take it, or the
/// network found no way to it, which the person may send again only as a
/// new message.
fn notice(n: &bark_link::Notice) -> String {
    let kind = match n.kind {
        Kind::Arrived => "arrived",
        Kind::NotThere => "not-there",
        Kind::NoWay => "no-way",
    };
    format!("notice {} {kind}", msg(n.msg_id))
}

/// Sends `text` to the contact `to` through the node `sel` names: to where
/// the app would send it with nobody asked ([`Contact::destination`]), in
/// as many messages as it takes, each a part of a person's text and so
/// with its notify bit set. A line to `say` for each message as the
/// node takes it, so that the parts that went are told when a later one
/// fails.
#[allow(clippy::too_many_arguments)]
pub fn send<T: Transport>(
    t: &mut T,
    state: &mut State,
    sel: &Select,
    to: &str,
    text: &str,
    time: Duration,
    clock: Clock,
    say: &mut dyn FnMut(String),
) -> Result<()> {
    let i = state.contact(to)?;
    let owned = state.pick(sel).is_ok();
    let (n, mut l) = connect::connect(t, state, sel, time, clock)?;
    let now_s = u64::from(clock.utc_s);
    let c = &state.contacts[i];
    let dst = c.destination(person::sent_of(now_s)).ok_or_else(|| {
        Error::Other(format!(
            "{} has no address yet: their card names no node",
            c.name
        ))
    })?;
    let here = state.me()?.linked.map(|l| l.0);
    let State { me, contacts, .. } = &mut *state;
    let me = me.as_mut().expect("made as the link came up");
    let sealed = person::seal_text(me, &mut contacts[i], dst, here, now_s, text)?;
    // What the sealing moved on, the `sent` and the address told, is kept
    // before the node takes a message, so that no `sent` is used twice.
    state.save()?;
    for (k, (payload, sent)) in sealed.iter().enumerate() {
        let id = phone::send(&mut l, dst, payload, true, !owned).map_err(|e| match k {
            0 => e,
            _ => Error::Other(format!(
                "part {} of {} not sent ({e}); those above went, and sending the text again sends them again",
                k + 1,
                sealed.len()
            )),
        })?;
        // A guest knows its own among the guests' Notices by their IDs.
        if !owned {
            state.sent_as_guest(n.id, id);
            state.save()?;
        }
        say(format!(
            "sent {} to {:?} at {} sent {}",
            msg(id),
            state.contacts[i].name,
            id_text(dst.node),
            utc(person::unix_of(*sent) as u32)
        ));
    }
    Ok(())
}

/// The line that tells what a message said.
fn told(state: &State, id: WireId, o: &Opened) -> String {
    let name = |i: usize| format!("{:?}", state.contacts[i].name);
    let at = |sent: u32| utc(person::unix_of(sent) as u32);
    match o {
        Opened::Text {
            from,
            sent,
            part,
            text,
            verified,
        } => {
            let part = part.map_or("1/1".into(), |(n, of)| format!("{n}/{of}"));
            format!(
                "message {} from {} sent {} part {part} verified {} text {text:?}",
                msg(id),
                name(*from),
                at(*sent),
                if *verified { "yes" } else { "no" }
            )
        }
        Opened::Reaction {
            from,
            sent,
            to,
            emoji,
        } => format!(
            "reaction {} from {} sent {} to {} emoji {emoji:?}",
            msg(id),
            name(*from),
            at(*sent),
            at(*to)
        ),
        Opened::Card { from } => format!("card {} from {}", msg(id), name(*from)),
        Opened::Home { from, node } => format!(
            "home {} from {} node {}",
            msg(id),
            name(*from),
            crate::link::id_text(*node)
        ),
        Opened::Unchanged { from } => format!(
            "unchanged {} from {}: an introduction with no text, from a contact already verified",
            msg(id),
            name(*from)
        ),
        Opened::Mailbox => format!(
            "mailbox {}: a reply from a home's mailbox, which this tool does not read",
            msg(id)
        ),
        Opened::Nobody => format!("unread {}: it opens for nobody here", msg(id)),
    }
}

/// Reads every message waiting for this person at the node `sel` names,
/// opens it and keeps what it says, then confirms it; as a guest, it
/// keeps the ID of the last it kept from the node and writes it first
/// (spec "Receiving", "Public nodes"). A line for each, one for a message
/// the node gave back, and one for each entry of Notices of a message
/// sent, newest first: as a guest, of those this tool sent there, as
/// another guest's message may be the one given back or told of. Each
/// line goes to `say` as it is made, a message's before the message is
/// confirmed: the node then gives it no more, and the tool keeps no text.
pub fn inbox<T: Transport>(
    t: &mut T,
    state: &mut State,
    sel: &Select,
    time: Duration,
    clock: Clock,
    say: &mut dyn FnMut(String),
) -> Result<()> {
    let owned = state.pick(sel).is_ok();
    let (n, mut l) = connect::connect(t, state, sel, time, clock)?;
    let mine = |id| owned || state.sent_here(n.id, id);
    let said = std::cell::Cell::new(false);
    let mut say = |l: String| {
        said.set(true);
        say(l)
    };
    if let Some(g) = phone::given_back(&mut l)?.filter(|g| mine(g.msg_id)) {
        say(given_back(&g));
    }
    // A guest reads the guests' list, and keeps to its own messages.
    let notices = phone::notices(&mut l)?;
    for e in notices.iter().filter(|e| mine(e.msg_id)) {
        say(notice(&e));
    }
    // A guest's place is kept for its link alone: the next link reads on
    // from the last it kept. A paired phone's the node keeps.
    let last = (!owned).then(|| state.ring(n.id)).flatten();
    phone::inbox(&mut l, last, &mut |id, p| {
        let State { me, contacts, .. } = &mut *state;
        let me = me.as_ref().expect("made as the link came up");
        let o = person::open(me, contacts, p);
        say(told(state, id, &o));
        if !owned {
            state.set_ring(n.id, id);
        }
        state.save()
    })?;
    if !said.get() {
        say("inbox empty".into());
    }
    Ok(())
}

/// The person: their identity, name, home and card, which another person
/// adds to reach them.
pub fn me(state: &mut State, name: Option<String>) -> Result<Vec<String>> {
    if let Some(n) = name {
        if n.len() > card::MAX_NAME {
            return Err(Error::Other(format!(
                "a name is {} bytes at most",
                card::MAX_NAME
            )));
        }
        state.me()?.name = one_line(n)?;
        state.save()?;
    }
    let me = state.me()?;
    Ok(vec![
        format!("identity {}", hex(&me.keys().identity.0)),
        format!("name {:?}", me.name),
        format!(
            "home {}",
            me.home.map_or("none".into(), |h| id_text(h.node))
        ),
        format!("card {}", me.card_text()),
    ])
}

/// A name as a person types it: one line, as the app's field takes, with
/// no control character, which a card shown or a state file kept would
/// break on.
fn one_line(name: String) -> Result<String> {
    match name.chars().any(char::is_control) {
        true => Err(Error::Other(
            "a name is one line, with no tab or other control character".into(),
        )),
        false => Ok(name),
    }
}

/// Adds a contact from the text of their card, or takes a newer card of a
/// contact already kept.
pub fn add_contact(state: &mut State, text: &str, name: Option<String>) -> Result<Vec<String>> {
    let name = name.map(one_line).transpose()?;
    let mut buf = [0u8; card::MAX_LEN];
    let c = Card::parse(text, &mut buf).map_err(|_| Error::Other("not a card: BARK:…".into()))?;
    let mut bytes = [0u8; card::MAX_LEN];
    let len = c.encode(&mut bytes).expect("a card just read");
    let bytes = &bytes[..len];
    let i = match state
        .contacts
        .iter()
        .position(|k| k.identity() == c.identity)
    {
        Some(i) => {
            state.contacts[i].take_card(bytes)?;
            if let Some(n) = name {
                state.contacts[i].name = n;
            }
            i
        }
        None => {
            state
                .contacts
                .push(Contact::of_card(name.as_deref().unwrap_or(""), bytes)?);
            state.contacts.len() - 1
        }
    };
    state.save()?;
    Ok(vec![contact_line(&state.contacts[i])])
}

fn contact_line(c: &Contact) -> String {
    let card = c.card();
    format!(
        "contact {:?} identity {} verified {} home {} place {}",
        c.name,
        hex(&card.identity.0),
        if c.verified { "yes" } else { "no" },
        card.home.map_or("none".into(), |h| id_text(h.node)),
        c.place.map_or("none".into(), |(a, _)| id_text(a.node)),
    )
}

pub fn contacts(state: &State) -> Vec<String> {
    state.contacts.iter().map(contact_line).collect()
}

/// Makes the node the person's home, or no longer, and puts it on their
/// card, as the app's setting does (spec "Settings", Home; "Mailbox").
pub fn home<T: Transport>(
    t: &mut T,
    state: &mut State,
    sel: &Select,
    on: bool,
    clock: Clock,
) -> Result<Vec<String>> {
    let (n, mut l) = connect::paired_link(t, state, sel, clock)?;
    let key = on.then(|| {
        state
            .me
            .as_ref()
            .expect("made as the link came up")
            .keys()
            .mailbox
    });
    // One `sent` for the write and the card: when the home was set.
    let time = state.me()?.next_sent(u64::from(clock.utc_s));
    let (h, at) = phone::home(&mut l, &n, key, time)?;
    let me = state.me()?;
    me.home = match at {
        Some(a) => Some(a),
        None => me.home.filter(|h| h.node != n.id),
    };
    me.home_time = time;
    state.save()?;
    Ok(vec![
        format!("home {}", if h.mine { "yes" } else { "no" }),
        "card changed: send it to your contacts (bark me)".into(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect::SCAN_TIME;
    use crate::fake::{FakeNode, FakeRadio};
    use crate::person::Me;
    use bark_app_layer::seal::{self, Form};
    use bark_app_layer::Address;
    use bark_proto::{NodeId, Position};

    const CLOCK: Clock = Clock {
        utc_s: 1_795_000_000,
        offset_min: 60,
    };

    fn sel(s: &str) -> Select {
        s.parse().unwrap()
    }

    /// A friend at their own node, whose card the person has added.
    fn friend() -> Me {
        let mut f = Me::new([9; 16]);
        f.name = "Friend".into();
        f.linked = Some((
            Address {
                position: Position::from_degrees(50.4, 30.6),
                node: NodeId::from_u64(0xfa4e_0000_0003),
            },
            person::sent_of(u64::from(CLOCK.utc_s)),
        ));
        f
    }

    /// [`send`], its lines gathered.
    fn sent_lines(
        radio: &mut FakeRadio,
        state: &mut State,
        sel: &Select,
        to: &str,
        text: &str,
        time: Duration,
        clock: Clock,
    ) -> Result<Vec<String>> {
        let mut lines = Vec::new();
        send(radio, state, sel, to, text, time, clock, &mut |l| {
            lines.push(l)
        })?;
        Ok(lines)
    }

    /// [`inbox`] at node 01, its lines gathered.
    fn inbox_lines(radio: &mut FakeRadio, state: &mut State) -> Result<Vec<String>> {
        let mut lines = Vec::new();
        inbox(radio, state, &sel("01"), SCAN_TIME, CLOCK, &mut |l| {
            lines.push(l)
        })?;
        Ok(lines)
    }

    fn at_node() -> (FakeRadio, State) {
        let node = FakeNode::new(NodeId::from_u64(0xfa4e_0000_0001));
        let radio = FakeRadio::new(vec![node]);
        let mut state = State::in_memory();
        state.me().unwrap().name = "Me".into();
        add_contact(&mut state, &friend().card_text(), None).unwrap();
        (radio, state)
    }

    #[test]
    fn a_guest_sends_a_first_message_with_its_card() {
        let (mut radio, mut state) = at_node();
        let lines = sent_lines(
            &mut radio,
            &mut state,
            &sel("01"),
            "friend",
            "hej",
            SCAN_TIME,
            CLOCK,
        )
        .unwrap();
        assert!(lines[0].starts_with("sent "), "{lines:?}");
        let sent = radio.nodes[0].borrow().sent.clone();
        assert_eq!(sent.len(), 1);
        let v = bark_link::Send::decode(&sent[0]).unwrap();
        // A person's text sets the notify bit (spec "Sending", Notices).
        assert!(v.notify);
        assert_eq!(v.dst_id, NodeId::from_u64(0xfa4e_0000_0003));
        assert_eq!(Form::of(v.payload), Ok(Form::Introduction));
        let f = friend();
        assert_eq!(
            seal::recipient_of(v.payload),
            Some(person::tag(&f, v.dst_id))
        );
        // The friend opens it and has the person as a contact.
        let mut theirs = Vec::new();
        let o = person::open(&f, &mut theirs, v.payload);
        assert!(
            matches!(&o, Opened::Text { text, .. } if text == "hej"),
            "{o:?}"
        );
        assert_eq!(theirs[0].name, "Me");
        // The person's card names the node the tool is linked to.
        let here = theirs[0].place.unwrap().0;
        assert_eq!(here.node, NodeId::from_u64(0xfa4e_0000_0001));
    }

    #[test]
    fn a_send_waits_for_ready_when_the_turn_is_another_phones() {
        let (mut radio, mut state) = at_node();
        radio.nodes[0].borrow_mut().busy = 1;
        sent_lines(
            &mut radio,
            &mut state,
            &sel("01"),
            "friend",
            "hej",
            SCAN_TIME,
            CLOCK,
        )
        .unwrap();
        assert_eq!(radio.nodes[0].borrow().sent.len(), 1);
        // Ready came as the guest read why: it asked again at once.
        assert_eq!(radio.clock.get(), Duration::ZERO);
    }

    /// A part the node does not take is told, and the parts before it,
    /// which it took, have their lines.
    #[test]
    fn a_part_not_taken_leaves_the_lines_of_those_before() {
        let (mut radio, mut state) = at_node();
        state.contacts[0].has_mine = true;
        radio.nodes[0].borrow_mut().takes = Some(1);
        let mut lines = Vec::new();
        let e = send(
            &mut radio,
            &mut state,
            &sel("01"),
            "friend",
            &"a".repeat(300),
            SCAN_TIME,
            CLOCK,
            &mut |l| lines.push(l),
        )
        .unwrap_err();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("sent "), "{lines:?}");
        assert!(e.to_string().contains("part 2 of 2 not sent"), "{e}");
    }

    /// A node with no place takes no message, and the tool says so rather
    /// than blame other phones.
    #[test]
    fn a_send_to_a_node_with_no_place_says_so() {
        let (mut radio, mut state) = at_node();
        {
            let mut n = radio.nodes[0].borrow_mut();
            n.status.address = None;
            n.takes = Some(0);
        }
        let e = sent_lines(
            &mut radio,
            &mut state,
            &sel("01"),
            "friend",
            "hej",
            SCAN_TIME,
            CLOCK,
        )
        .unwrap_err();
        assert!(e.to_string().contains("no place"), "{e}");
    }

    /// A message from the friend, sealed to the person at `node`.
    fn from_friend(state: &mut State, node: NodeId, text: &str) -> Vec<u8> {
        let mut f = friend();
        let mut c = Contact::of_card("", &state.me().unwrap().card()).unwrap();
        let dst = Address {
            position: Position::from_degrees(50.45, 30.52),
            node,
        };
        let here = f.linked.map(|l| l.0);
        person::seal_text(&mut f, &mut c, dst, here, u64::from(CLOCK.utc_s), text)
            .unwrap()
            .remove(0)
            .0
    }

    #[test]
    fn a_guest_reads_its_items_once() {
        let (mut radio, mut state) = at_node();
        let node = NodeId::from_u64(0xfa4e_0000_0001);
        let p = from_friend(&mut state, node, "hello");
        radio.nodes[0].borrow_mut().ring = vec![
            (1, WireId(0x11), vec![0x20, 0x00, 1, 2]),
            (2, WireId(0x22), p),
        ];
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("from \"Friend\"") && lines[0].contains("\"hello\""),
            "{lines:?}"
        );
        assert_eq!(state.ring(node), Some(WireId(0x22)));
        assert!(state.contacts[0].has_mine);
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(lines, ["inbox empty"]);
    }

    /// A guest writes the ID it kept from the node first: found, it reads
    /// on from there; not, as from a ring that began again, it reads from
    /// the oldest, and keeps the ID of the last it read (spec "Public
    /// nodes").
    #[test]
    fn a_guest_reads_on_from_the_id_it_kept() {
        let (mut radio, mut state) = at_node();
        let node = NodeId::from_u64(0xfa4e_0000_0001);
        let first = from_friend(&mut state, node, "one");
        let second = from_friend(&mut state, node, "two");
        radio.nodes[0].borrow_mut().ring =
            vec![(1, WireId(0x11), first), (2, WireId(0x22), second)];
        state.set_ring(node, WireId(0x11));
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("\"two\""), "{lines:?}");
        assert_eq!(state.ring(node), Some(WireId(0x22)));
        // Nothing of this computer's confirmed in the node's records.
        assert_eq!(radio.nodes[0].borrow().my_read(), None);
        state.set_ring(node, WireId(0x99));
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(state.ring(node), Some(WireId(0x22)));
    }

    /// A message the ring wraps past between its read and its
    /// confirmation is answered 0x13, which changes nothing: the tool reads
    /// on, and keeps every line.
    #[test]
    fn a_confirmation_the_ring_wrapped_past_reads_on() {
        let (mut radio, mut state) = at_node();
        let node = NodeId::from_u64(0xfa4e_0000_0001);
        let first = from_friend(&mut state, node, "one");
        let second = from_friend(&mut state, node, "two");
        {
            let mut n = radio.nodes[0].borrow_mut();
            n.ring = vec![(1, WireId(0x11), first), (2, WireId(0x22), second)];
            n.wraps = 1;
        }
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("\"two\""), "{lines:?}");
        assert_eq!(state.ring(node), Some(WireId(0x22)));
    }

    /// A confirmation the node did not finish in time is confirmed again:
    /// the message is read once, and the next read on.
    #[test]
    fn a_confirmation_answered_late_is_confirmed_again() {
        let (mut radio, mut state) = at_node();
        let node = NodeId::from_u64(0xfa4e_0000_0001);
        let first = from_friend(&mut state, node, "one");
        let second = from_friend(&mut state, node, "two");
        {
            let mut n = radio.nodes[0].borrow_mut();
            n.ring = vec![(1, WireId(0x11), first), (2, WireId(0x22), second)];
            n.late = 2;
        }
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        radio.nodes[0].borrow_mut().late = 3;
        state.set_ring(node, WireId(0x99));
        assert!(inbox_lines(&mut radio, &mut state).is_err());
    }

    /// A message is told before it is confirmed, so that one the node
    /// took as confirmed is shown though a later step fails.
    #[test]
    fn a_message_is_told_though_the_command_then_fails() {
        let (mut radio, mut state) = at_node();
        let node = NodeId::from_u64(0xfa4e_0000_0001);
        let first = from_friend(&mut state, node, "one");
        {
            let mut n = radio.nodes[0].borrow_mut();
            n.ring = vec![(1, WireId(0x11), first)];
            n.late = 3;
        }
        let mut lines = Vec::new();
        let r = inbox(
            &mut radio,
            &mut state,
            &sel("01"),
            SCAN_TIME,
            CLOCK,
            &mut |l| lines.push(l),
        );
        assert!(r.is_err());
        assert!(lines[0].contains("\"one\""), "{lines:?}");
    }

    #[test]
    fn a_message_given_back_shows_with_why() {
        let (mut radio, mut state) = at_node();
        crate::connect::pair(
            &mut radio,
            &mut state,
            &sel("01"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        for (why, wait_s, text) in [
            (Why::Busy, 40, "given_back 00000042 wait_s 40 why busy"),
            (
                Why::NoNeighbour,
                0,
                "given_back 00000042 wait_s 0 why no-neighbour",
            ),
        ] {
            radio.nodes[0]
                .borrow_mut()
                .give_back_mine(bark_link::GivenBack {
                    msg_id: WireId(0x42),
                    wait_s,
                    why,
                });
            let lines = inbox_lines(&mut radio, &mut state).unwrap();
            assert_eq!(lines, [text]);
            // Nothing is sent again by itself.
            assert!(radio.nodes[0].borrow().sent.is_empty());
        }
        // A message the node takes ends it.
        sent_lines(
            &mut radio,
            &mut state,
            &sel("01"),
            "friend",
            "hej",
            SCAN_TIME,
            CLOCK,
        )
        .unwrap();
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(lines, ["inbox empty"]);
    }

    /// Each entry of Notices of a message sent shows, newest first, after
    /// the message given back; a no way among them.
    #[test]
    fn notices_show_newest_first() {
        let (mut radio, mut state) = at_node();
        crate::connect::pair(
            &mut radio,
            &mut state,
            &sel("01"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        {
            let mut n = radio.nodes[0].borrow_mut();
            n.give_back_mine(bark_link::GivenBack {
                msg_id: WireId(0x42),
                wait_s: 0,
                why: Why::NoNeighbour,
            });
            for (id, kind) in [
                (0x40, Kind::NoWay),
                (0x41, Kind::NotThere),
                (0x43, Kind::Arrived),
            ] {
                n.told_mine(bark_link::Notice {
                    msg_id: WireId(id),
                    kind,
                });
            }
        }
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(
            lines,
            [
                "given_back 00000042 wait_s 0 why no-neighbour",
                "notice 00000043 arrived",
                "notice 00000041 not-there",
                "notice 00000040 no-way",
            ]
        );
    }

    /// A guest reads the guests' list and Given back, and shows only what
    /// became of the messages it sent there, which it knows by their IDs.
    #[test]
    fn a_guest_shows_its_own_of_the_guests_notices() {
        let (mut radio, mut state) = at_node();
        let lines = sent_lines(
            &mut radio,
            &mut state,
            &sel("01"),
            "friend",
            "hej",
            SCAN_TIME,
            CLOCK,
        )
        .unwrap();
        let sent = radio.nodes[0].borrow().sent.clone();
        let mine = bark_link::Send::decode(&sent[0]).unwrap().msg_id();
        assert!(lines[0].starts_with(&format!("sent {}", msg(mine))));
        // Another guest's message given back, of the same tag's bit.
        let node = NodeId::from_u64(0xfa4e_0000_0001);
        let tag = person::tag(state.me.as_ref().unwrap(), node);
        radio.nodes[0].borrow_mut().give_back_guest(
            tag ^ 0x40,
            bark_link::GivenBack {
                msg_id: WireId(0x41),
                wait_s: 0,
                why: Why::NoNeighbour,
            },
        );
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(lines, ["inbox empty"]);
        {
            let mut n = radio.nodes[0].borrow_mut();
            n.give_back_guest(
                tag,
                bark_link::GivenBack {
                    msg_id: mine,
                    wait_s: 40,
                    why: Why::Busy,
                },
            );
            for (id, kind) in [
                (mine, Kind::NoWay),
                (WireId(0x41), Kind::Arrived),
                (mine, Kind::Arrived),
            ] {
                n.guests_notices
                    .told(bark_link::Notice { msg_id: id, kind });
            }
        }
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert_eq!(
            lines,
            [
                format!("given_back {} wait_s 40 why busy", msg(mine)),
                format!("notice {} arrived", msg(mine)),
                format!("notice {} no-way", msg(mine)),
            ]
        );
    }

    #[test]
    fn a_paired_phone_confirms_each_message_and_answers_in_a_box() {
        let (mut radio, mut state) = at_node();
        crate::connect::pair(
            &mut radio,
            &mut state,
            &sel("01"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        let node = NodeId::from_u64(0xfa4e_0000_0001);
        let p = from_friend(&mut state, node, "hello");
        radio.nodes[0].borrow_mut().ring = vec![(7, WireId(0x77), p)];
        let lines = inbox_lines(&mut radio, &mut state).unwrap();
        assert!(lines[0].starts_with("message 00000077"), "{lines:?}");
        assert_eq!(radio.nodes[0].borrow().my_read(), Some(7));
        // The friend's message showed they hold the person's card.
        sent_lines(
            &mut radio,
            &mut state,
            &sel("01"),
            "Friend",
            "då",
            SCAN_TIME,
            CLOCK,
        )
        .unwrap();
        let sent = radio.nodes[0].borrow().sent.clone();
        let v = bark_link::Send::decode(&sent[0]).unwrap();
        assert_eq!(Form::of(v.payload), Ok(Form::Boxed));
        // The record keeps the person's name and tag.
        let n = radio.nodes[0].borrow();
        let r = n.phones.get(0).unwrap();
        assert_eq!(r.name.as_bytes(), b"Me");
        assert_eq!(r.tag, Some(person::tag(state.me.as_ref().unwrap(), node)));
    }

    #[test]
    fn a_home_goes_on_the_card() {
        let (mut radio, mut state) = at_node();
        crate::connect::pair(
            &mut radio,
            &mut state,
            &sel("01"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        home(&mut radio, &mut state, &sel("01"), true, CLOCK).unwrap();
        let me = state.me.clone().unwrap();
        assert_eq!(radio.nodes[0].borrow().my_home(), Some(me.keys().mailbox));
        let card = me.card();
        let c = Card::decode(&card).unwrap();
        assert_eq!(c.home.unwrap().node, NodeId::from_u64(0xfa4e_0000_0001));
        assert!(c.now.is_none(), "the home is not named twice");
    }

    /// A home removed at the node, through Phones, is told at the next
    /// link; a node whose flash fails is nobody's home as Home reads, and
    /// that is not told as a home removed (spec "Settings", Home).
    #[test]
    fn a_home_removed_is_told_and_a_failed_flash_is_not() {
        let (mut radio, mut state) = at_node();
        crate::connect::pair(
            &mut radio,
            &mut state,
            &sel("01"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        home(&mut radio, &mut state, &sel("01"), true, CLOCK).unwrap();
        crate::connect::paired_link(&mut radio, &mut state, &sel("01"), CLOCK).unwrap();
        assert!(radio.warnings.is_empty(), "{:?}", radio.warnings);
        {
            let mut n = radio.nodes[0].borrow_mut();
            let number = n.phones.get(n.mine().unwrap()).unwrap().number;
            let home = bark_link::phones::Parts {
                bond: false,
                home: true,
            };
            n.phones.remove(number, home).unwrap();
        }
        crate::connect::paired_link(&mut radio, &mut state, &sel("01"), CLOCK).unwrap();
        assert!(
            radio.warnings.iter().any(|w| w.contains("no longer keeps")),
            "{:?}",
            radio.warnings
        );
        home(&mut radio, &mut state, &sel("01"), true, CLOCK).unwrap();
        radio.nodes[0].borrow_mut().node.faults.flash_fails = true;
        radio.warnings.clear();
        crate::connect::paired_link(&mut radio, &mut state, &sel("01"), CLOCK).unwrap();
        assert!(radio.warnings.is_empty(), "{:?}", radio.warnings);
    }

    /// A paired phone reads its pairing's Given back and Notices, not the
    /// guests', though its person's tag has their bit.
    #[test]
    fn a_paired_phone_reads_its_own_given_back_and_notices() {
        let (mut radio, mut state) = at_node();
        crate::connect::pair(
            &mut radio,
            &mut state,
            &sel("01"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        let node = NodeId::from_u64(0xfa4e_0000_0001);
        let tag = person::tag(state.me.as_ref().unwrap(), node);
        let g = |id| bark_link::GivenBack {
            msg_id: WireId(id),
            wait_s: 0,
            why: Why::NoNeighbour,
        };
        {
            let mut n = radio.nodes[0].borrow_mut();
            n.give_back_guest(tag, g(0x51));
            n.guests_notices.told(bark_link::Notice {
                msg_id: WireId(0x52),
                kind: Kind::Arrived,
            });
        }
        assert_eq!(
            inbox_lines(&mut radio, &mut state).unwrap(),
            ["inbox empty"]
        );
        radio.nodes[0].borrow_mut().give_back_mine(g(0x53));
        assert_eq!(
            inbox_lines(&mut radio, &mut state).unwrap(),
            ["given_back 00000053 wait_s 0 why no-neighbour"]
        );
    }

    /// A name with a control character is refused: it would break the
    /// state file's lines.
    #[test]
    fn a_name_of_two_lines_is_refused() {
        let mut state = State::in_memory();
        state.me().unwrap();
        assert!(me(&mut state, Some("a\nb".into())).is_err());
        assert!(me(&mut state, Some("a\tb".into())).is_err());
        assert_eq!(state.me.as_ref().map(|m| m.name.as_str()), Some(""));
        me(&mut state, Some("Åsa".into())).unwrap();
        let card = state.me().unwrap().card_text();
        assert!(add_contact(&mut state, &card, Some("x\ny".into())).is_err());
        assert!(state.contacts.is_empty());
    }

    /// A node with no place is refused as a home before the key is
    /// written: it would keep mail that no card can name.
    #[test]
    fn a_node_with_no_place_is_refused_as_a_home() {
        let (mut radio, mut state) = at_node();
        crate::connect::pair(
            &mut radio,
            &mut state,
            &sel("01"),
            SCAN_TIME,
            Some(123_456),
            CLOCK,
        )
        .unwrap();
        radio.nodes[0].borrow_mut().status.address = None;
        let e = home(&mut radio, &mut state, &sel("01"), true, CLOCK).unwrap_err();
        assert!(e.to_string().contains("no place"), "{e}");
        assert_eq!(radio.nodes[0].borrow().my_home(), None);
        assert_eq!(state.me.as_ref().unwrap().home, None);
    }
}
