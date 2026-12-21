//! The scenario's scripted events (`[[events]]`, `scenario::ScriptedEvent`):
//! what each does to its node when it runs, and the log of the radio
//! checks and transmissions they start, which complete into the log
//! rather than to a core.

use crate::boots::BootKind;
use crate::scenario::{resolve, PlacedNode, Scenario, ScriptAction};
use crate::sim::{secs, Sim};
use bark_proto::radio::MIN_PREAMBLE_SYMBOLS;
use bark_proto::{Action, AppCommand, Channel, Event, Frame, Instant, Platform, MAX_FRAME};
use std::collections::HashMap;

/// A scripted excursion's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptResult {
    /// A listen-before-talk finished.
    Lbt {
        node: u32,
        at: Instant,
        channel: u8,
        /// The CAD detected a preamble.
        busy: bool,
        /// The RSSI read while it sampled.
        dbm: i16,
    },
    /// RSSI read.
    Rssi {
        node: u32,
        at: Instant,
        channel: u8,
        dbm: i16,
    },
    /// Transmission finished.
    TxDone {
        /// Node.
        node: u32,
        /// When.
        at: Instant,
    },
}

impl ScriptResult {
    /// When the excursion completed.
    pub fn at(&self) -> Instant {
        match *self {
            ScriptResult::Lbt { at, .. }
            | ScriptResult::Rssi { at, .. }
            | ScriptResult::TxDone { at, .. } => at,
        }
    }
}

/// One scripted event, its node resolved and its fields checked.
struct Entry {
    /// When it runs.
    at: Instant,
    node: u32,
    action: ScriptAction,
    channel: Option<Channel>,
    len: u8,
    preamble: u16,
    dbm: Option<i16>,
    own_reboot: bool,
    boot_text: bool,
    /// `node` is the sleepy node whose anchor the event acts on.
    anchor_of: bool,
}

/// The scripted events of a run, and what they logged.
#[derive(Default)]
pub(crate) struct Script {
    entries: Vec<Entry>,
    /// The relay each sleepy node held as its anchor when the first
    /// scripted event naming its anchor ran (`ScriptedEvent::node`).
    anchors_named: HashMap<u32, u32>,
    /// Results of scripted excursions, in completion order.
    log: Vec<ScriptResult>,
    /// When the first scripted removal runs: a phase boundary of the
    /// summary.
    first_removal: Option<Instant>,
}

impl Script {
    /// The scenario's events, checked. A node that an event starts, and
    /// that no event removed before, is off until then: it is passed to
    /// `off_until_started`.
    pub(crate) fn new(
        sc: &Scenario,
        placed: &[PlacedNode],
        mut off_until_started: impl FnMut(u32),
    ) -> Result<Script, String> {
        let mut entries = Vec::new();
        for (k, e) in sc.events.iter().enumerate() {
            let (node, anchor_of) = match e.node.strip_prefix("anchor:") {
                Some(r) => (resolve(placed, r)?, true),
                None => (resolve(placed, &e.node)?, false),
            };
            let channel = match e.channel {
                Some(c) => Some(
                    Channel::new(c).ok_or_else(|| format!("event {k}: channel {c} out of plan"))?,
                ),
                None => None,
            };
            if matches!(
                e.action,
                ScriptAction::Listen
                    | ScriptAction::Transmit
                    | ScriptAction::Lbt
                    | ScriptAction::Rssi
            ) && channel.is_none()
            {
                return Err(format!("event {k}: {:?} needs a channel", e.action));
            }
            if e.action == ScriptAction::Loud && e.dbm.is_none() {
                return Err(format!("event {k}: loud needs dbm"));
            }
            // However the two name it: a remove of a sleepy node's anchor
            // is resolved only as it runs, and is no remove of this node.
            let removed_before = sc.events.iter().any(|r| {
                r.action == ScriptAction::Remove
                    && r.at_s < e.at_s
                    && !r.node.starts_with("anchor:")
                    && resolve(placed, &r.node).is_ok_and(|r| r == node)
            });
            if e.action == ScriptAction::Start && !removed_before && !anchor_of {
                // Off until then, whatever its switch-on time; one removed
                // before is on until the remove.
                off_until_started(node);
            }
            entries.push(Entry {
                at: Instant::ZERO + secs(e.at_s),
                node,
                action: e.action,
                channel,
                len: e.len.unwrap_or(16),
                preamble: e.preamble_symbols.unwrap_or(MIN_PREAMBLE_SYMBOLS),
                dbm: e.dbm,
                own_reboot: e.own_reboot,
                boot_text: e.boot_text,
                anchor_of,
            });
        }
        Ok(Script {
            entries,
            anchors_named: HashMap::new(),
            log: Vec::new(),
            first_removal: sc
                .events
                .iter()
                .filter(|e| e.action == ScriptAction::Remove)
                .map(|e| Instant::ZERO + secs(e.at_s))
                .min(),
        })
    }

    /// When each event runs, in the scenario's order.
    pub(crate) fn times(&self) -> impl Iterator<Item = Instant> + '_ {
        self.entries.iter().map(|e| e.at)
    }

    /// When the first scripted removal runs, if one does.
    pub(crate) fn first_removal(&self) -> Option<Instant> {
        self.first_removal
    }

    /// A scripted excursion of `node` completed at `at` as `result`.
    pub(crate) fn completed(&mut self, node: u32, at: Instant, result: Event<'_>) {
        self.log.push(match result {
            Event::LbtDone { channel, busy, dbm } => ScriptResult::Lbt {
                node,
                at,
                channel: channel.index(),
                busy,
                dbm,
            },
            Event::RssiSample { channel, dbm } => ScriptResult::Rssi {
                node,
                at,
                channel: channel.index(),
                dbm,
            },
            _ => ScriptResult::TxDone { node, at },
        });
    }
}

impl Sim {
    /// Results of scripted excursions, in completion order.
    pub fn script_log(&self) -> &[ScriptResult] {
        &self.script.log
    }

    /// Run the scripted event `k`.
    pub(crate) fn run_script(&mut self, k: u32) {
        let e = &self.script.entries[k as usize];
        let (node, action, channel, len, preamble) =
            (e.node, e.action, e.channel, e.len, e.preamble);
        let node = match e.anchor_of {
            false => node,
            true => match self.anchor_named(node) {
                Some(a) => a,
                None => return,
            },
        };
        let e = &self.script.entries[k as usize];
        let (dbm, text) = (e.dbm, e.boot_text);
        let boot = if e.own_reboot {
            BootKind::Own
        } else {
            BootKind::Restart
        };
        let removes = matches!(
            action,
            ScriptAction::Remove | ScriptAction::Restart | ScriptAction::Wipe
        );
        if removes && node < self.relays() {
            self.anchor_taken(node);
        }
        match action {
            ScriptAction::Remove => {
                self.remove(node);
                self.nodes[node as usize].off = true;
            }
            ScriptAction::Restart => self.reboot(node, boot, text),
            ScriptAction::Wipe => {
                self.nodes[node as usize].power.stored = None;

                self.reboot(node, BootKind::Wipe, text);
            }
            ScriptAction::Start if self.nodes[node as usize].off => {
                self.boot_stored(node, boot, text)
            }
            ScriptAction::Start => self.start(node, BootKind::Start, text),
            ScriptAction::Loud => {
                let c = channel.unwrap_or_else(|| self.relays[node as usize].home());
                self.nodes[node as usize].loud = Some((c, dbm.expect("validated")));
            }
            ScriptAction::Plug => self.set_power(node, true),
            ScriptAction::Unplug => self.set_power(node, false),
            ScriptAction::Hold if self.nodes[node as usize].alive => {
                self.deliver(node, Event::Platform(Platform::ForceRole));
            }
            ScriptAction::Hold => {}
            ScriptAction::Scan if self.nodes[node as usize].alive => {
                self.deliver(node, Event::App(AppCommand::Scan));
            }
            ScriptAction::Scan => {}
            ScriptAction::Sniff => self.apply(node, Action::Sniff(self.end()), true),
            ScriptAction::Listen => self.listen(node, channel.expect("validated")),
            ScriptAction::Lbt => self.apply(node, Action::Lbt(channel.expect("validated")), true),
            ScriptAction::Rssi => self.apply(node, Action::Rssi(channel.expect("validated")), true),
            ScriptAction::Transmit => {
                // A test signal no node takes for a packet: a bench
                // frame's first byte, then the event's number.
                let mut bytes = [0u8; MAX_FRAME];
                bytes[0] = bark_proto::wire::BENCH_FIRST;
                bytes[1..5].copy_from_slice(&k.to_le_bytes());
                let f = Frame {
                    channel: channel.expect("validated"),
                    preamble_symbols: preamble,
                    len,
                    bytes,
                };
                self.apply(node, Action::Transmit(f), true);
            }
        }
    }

    /// The relay `sleepy` holds as its anchor now, or held when an event
    /// first named its anchor; `None` if it holds none.
    fn anchor_named(&mut self, sleepy: u32) -> Option<u32> {
        if let Some(&a) = self.script.anchors_named.get(&sleepy) {
            return Some(a);
        }
        let id = self.relays[sleepy as usize].anchor()?.id;
        let a = (0..self.node_count() as u32).find(|&i| self.node_id(i) == id)?;
        self.script.anchors_named.insert(sleepy, a);
        Some(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::RoleSpec;

    fn two() -> Scenario {
        Scenario::new("start", 1, 200.0)
            .point("A", RoleSpec::Relay, 0.0, 0.0)
            .point("B", RoleSpec::Relay, 100.0, 0.0)
            .link("A", "B", -80.0)
    }

    /// A node off from the start and started by the script offers its
    /// text at the boot only when the event says so.
    #[test]
    fn a_start_offers_its_text_as_its_event_says() {
        for text in [true, false] {
            let mut sc = two().script(100.0, "B", ScriptAction::Start, None);
            sc.events[0].boot_text = text;
            let mut sim = Sim::new(&sc).unwrap();
            sim.run();
            let from_b = sim.message_rows().iter().filter(|m| m.src == 1).count();
            assert_eq!(from_b, usize::from(text), "boot text {text}");
        }
    }

    /// A remove and a start that name one node differently are of the one
    /// node: it is on from its switch-on until the remove.
    #[test]
    fn a_remove_and_a_start_named_differently_are_one_node() {
        let sc = two()
            .script(50.0, "relay:1", ScriptAction::Remove, None)
            .script(100.0, "B", ScriptAction::Start, None);
        let mut sim = Sim::new(&sc).unwrap();
        sim.run_until(Instant::ZERO + secs(30.0));
        assert!(sim.switched_on(1).is_some(), "B is on before the remove");
    }
}
