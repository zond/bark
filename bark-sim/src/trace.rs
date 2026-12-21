//! The per-node event trace (`bark-sim --trace FILE`): one line per thing a
//! core heard, was told or did, for following a message or a leaf by eye.
//!
//! A line is `<seconds> <node>: <what>`. Packets are decoded; nodes are
//! named by node label rather than ID, and a message by its traffic
//! tag (`#n`, the order it was originated in) where the simulator knows it.
//! Channel checks and sweep readings are left out: a relay takes thirteen a
//! second and they would drown everything else.

use crate::texts::MsgTags;
use bark_proto::wire::{HeartbeatRole, Packet};
use bark_proto::{Action, AppCommand, AppEvent, Event, Instant, MsgId, NodeId, Trace, WireId};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write;

/// Names for what a trace line mentions.
pub(crate) struct Names {
    /// Node label by index.
    pub labels: Vec<String>,
    /// Node by ID.
    pub ids: HashMap<[u8; NodeId::LEN], u32>,
}

impl Names {
    /// The node `id` names.
    fn node(&self, id: NodeId) -> String {
        match self.ids.get(&id.0) {
            Some(&n) => self.labels[n as usize].clone(),
            None => format!("id {:02x?}", id.0),
        }
    }
}

/// The trace sink.
pub(crate) struct Tracer {
    out: Box<dyn Write>,
    pub names: Names,
}

/// The traffic tag the simulator puts in the first four payload bytes.
fn payload_tag(p: &[u8]) -> String {
    match p.get(..4) {
        Some(b) => format!("#{}", u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        None => "#?".into(),
    }
}

impl Tracer {
    pub(crate) fn new(out: Box<dyn Write>, names: Names) -> Tracer {
        Tracer { out, names }
    }

    fn line(&mut self, t: Instant, node: u32, what: &str) {
        let s = t.as_micros();
        // A trace is a debugging aid; a full disk must not stop the run.
        let _ = writeln!(
            self.out,
            "{}.{:06} {}: {what}",
            s / 1_000_000,
            s % 1_000_000,
            self.names.labels[node as usize]
        );
    }

    fn msg(&self, id: MsgId, tags: &MsgTags) -> String {
        label(tags.get(&id).copied(), id.wire())
    }

    fn packet(&self, bytes: &[u8], tags: &MsgTags) -> String {
        let n = &self.names;
        match Packet::decode(bytes) {
            Ok(Packet::Heartbeat(h)) => format!(
                "HEARTBEAT {} from {} home {} sent bits {} formats {:#04x}{}{}{}{}",
                match h.role {
                    HeartbeatRole::Relay => "relay",
                    HeartbeatRole::Leaving => "leaving",
                    HeartbeatRole::Sleepy => "sleepy",
                    HeartbeatRole::Anchorless => "anchorless",
                },
                n.node(h.id),
                h.home.index(),
                h.sent,
                h.formats.0,
                if h.map_point { ", map point" } else { "" },
                if h.carried { ", carried" } else { "" },
                if h.ping { ", ping" } else { "" },
                match h.timing {
                    Some(t) => format!(", timing {t}"),
                    None => String::new(),
                }
            ),
            Ok(Packet::Ack(a)) => {
                format!(
                    "ACK {} from {} to {}{}",
                    label(tags.of_wire(a.msg_id), a.msg_id),
                    n.node(a.from),
                    n.node(a.to),
                    if matches!(a.outcome, bark_proto::wire::Outcome::Refused(_)) {
                        ", refused"
                    } else {
                        ""
                    }
                )
            }
            Ok(Packet::Update(u)) => format!("UPDATE {u:?}"),
            Ok(Packet::Status(s)) => format!("STATUS {s:?}"),
            Ok(Packet::Notice(x)) => format!(
                "NOTICE {:?} of {} to {} from {} (channel {})",
                x.kind,
                self.msg(x.of, tags),
                n.node(x.dst_hop),
                n.node(x.src_hop),
                x.channel.index()
            ),
            Ok(Packet::Data(d)) => {
                let src = n.node(d.src_hop);
                format!(
                    "DATA {} to {} from {src} (home {}), hops {}, for {}",
                    payload_tag(d.payload),
                    n.node(d.dst_hop),
                    d.sender_home.index(),
                    d.hops,
                    n.node(d.dst_id),
                )
            }
            Err(e) => format!("undecodable {e:?}"),
        }
    }

    /// An event the driver hands a core. Only receptions and application
    /// commands are traced.
    pub(crate) fn event(&mut self, t: Instant, node: u32, ev: &Event<'_>, tags: &MsgTags) {
        let what = match ev {
            Event::Received {
                channel,
                rssi_dbm,
                bytes,
                ..
            } => format!(
                "rx ch {} {rssi_dbm} dBm {}",
                channel.index(),
                self.packet(bytes, tags)
            ),
            Event::App(AppCommand::Send {
                dst_id, payload, ..
            }) => format!(
                "app send {} to {}",
                payload_tag(payload),
                self.names.node(*dst_id)
            ),
            _ => return,
        };
        self.line(t, node, &what);
    }

    /// An action a core emitted. Channel checks are not traced.
    pub(crate) fn action(&mut self, t: Instant, node: u32, a: &Action, tags: &MsgTags) {
        let mut what = String::new();
        match a {
            Action::Listen(c) => {
                let _ = write!(what, "listen ch {}", c.index());
            }
            Action::Sniff(until) => {
                let _ = write!(what, "sniff to {:.3} s", until.as_micros() as f64 / 1e6);
            }
            Action::Locate(until) => {
                let _ = write!(what, "locate to {:.3} s", until.as_micros() as f64 / 1e6);
            }
            Action::Transmit(f) | Action::Serve(f) => {
                let _ = write!(
                    what,
                    "tx ch {} {}",
                    f.channel.index(),
                    self.packet(f.payload(), tags)
                );
            }
            Action::App(AppEvent::Message { msg_id }) => {
                let _ = write!(what, "app message {}", self.msg(*msg_id, tags));
            }
            Action::App(AppEvent::GivenBack {
                msg_id,
                retry_at,
                why,
                tag,
            }) => {
                let _ = write!(
                    what,
                    "app given back {} {why:?}, tag {tag}, to {:.3} s",
                    self.msg(*msg_id, tags),
                    retry_at.as_micros() as f64 / 1e6
                );
            }
            Action::Trace(tr) => {
                let n = &self.names;
                let _ = match *tr {
                    Trace::Dropped { msg_id, reason } => {
                        write!(what, "dropped {} {reason:?}", self.msg(msg_id, tags))
                    }
                    Trace::Refused { msg_id, reason } => {
                        write!(what, "refused {} {reason:?}", self.msg(msg_id, tags))
                    }
                    Trace::TurnedAway { msg_id, by } => write!(
                        what,
                        "{} turned away by {}",
                        self.msg(msg_id, tags),
                        n.node(by)
                    ),
                    Trace::HandOverDeferred { msg_id, until } => write!(
                        what,
                        "hand-over of {} deferred to {:.3} s",
                        self.msg(msg_id, tags),
                        until.as_micros() as f64 / 1e6
                    ),
                    Trace::ChannelBusy { msg_id, to, until } => write!(
                        what,
                        "hand-over of {} to {} waits for the channel until {:.3} s",
                        self.msg(msg_id, tags),
                        n.node(to),
                        until.as_micros() as f64 / 1e6
                    ),
                    Trace::Forwarded {
                        msg_id,
                        to,
                        hops,
                        attempts,
                    } => write!(
                        what,
                        "forwarded {} to {} at hops {hops}, attempt {attempts}",
                        self.msg(msg_id, tags),
                        n.node(to)
                    ),
                    Trace::ReturnedToParent {
                        msg_id,
                        to,
                        sleepy,
                        attempts,
                    } => write!(
                        what,
                        "returned {} to {}{}, attempt {attempts}",
                        self.msg(msg_id, tags),
                        n.node(to),
                        if sleepy {
                            " from the delivery queue"
                        } else {
                            ""
                        }
                    ),
                    Trace::Seen { msg_id, by } => write!(
                        what,
                        "{} seen by {}, going on",
                        self.msg(msg_id, tags),
                        n.node(by)
                    ),
                    Trace::Copy {
                        msg_id,
                        returned,
                        merged,
                        seen,
                    } => write!(
                        what,
                        "copy of {} {}",
                        self.msg(msg_id, tags),
                        match (returned, merged, seen) {
                            (true, _, _) => "returned",
                            (_, true, _) => "merged",
                            (_, _, true) => "answered seen",
                            _ => "taken on",
                        }
                    ),
                    Trace::Demoted { neighbour } => write!(what, "demoted {}", n.node(neighbour)),
                    Trace::Delivered { msg_id, node, .. } => write!(
                        what,
                        "delivered {} to {}",
                        self.msg(msg_id, tags),
                        n.node(node)
                    ),
                    Trace::NoticeBegun { of, kind } => {
                        write!(what, "{kind:?} notice of {} begun", self.msg(of, tags))
                    }
                    Trace::NoticePassed {
                        of,
                        kind,
                        to,
                        sleepy,
                    } => write!(
                        what,
                        "{kind:?} notice of {} passed to {}{}",
                        self.msg(of, tags),
                        n.node(to),
                        if sleepy {
                            " from the delivery queue"
                        } else {
                            ""
                        }
                    ),
                    Trace::Queued { msg_id, node } => {
                        write!(
                            what,
                            "queued {} for {}",
                            self.msg(msg_id, tags),
                            n.node(node)
                        )
                    }
                    other => write!(what, "{other:?}"),
                };
            }
            Action::App(AppEvent::Boot { relays, ends }) => {
                let _ = write!(what, "app boot, {relays} relays known");
                if let Some(t) = ends {
                    let _ = write!(
                        what,
                        ", first rotation to {:.3} s",
                        t.as_micros() as f64 / 1e6
                    );
                }
            }
            Action::App(AppEvent::Heard) => {
                let _ = write!(what, "app heard a node");
            }
            Action::App(AppEvent::Status { from, status }) => {
                let _ = write!(what, "app status of {}: {status:?}", self.names.node(*from));
            }
            Action::App(AppEvent::ScanRefused(why)) => {
                let _ = write!(what, "app scan refused: {why:?}");
            }
            Action::App(AppEvent::Notice { msg_id, kind, tag }) => {
                let _ = write!(
                    what,
                    "app told {kind:?} of {}, tag {tag}",
                    self.msg(*msg_id, tags)
                );
            }
            Action::Store(s) => {
                let _ = write!(what, "store {s:?}");
            }
            Action::StorePiece(p) => {
                let _ = write!(what, "store piece {} of block {}", p.index, p.block);
            }
            Action::Seek(image) => {
                let _ = write!(what, "seek image version {}", image.version);
            }
            Action::Gather(image) => {
                let _ = write!(what, "gather image version {}", image.version);
            }
            Action::Lbt(_) | Action::Rssi(_) => return,
        }
        self.line(t, node, &what);
    }

    /// Something the scenario did to a node.
    pub(crate) fn note(&mut self, t: Instant, node: u32, what: &str) {
        self.line(t, node, what);
    }

    pub(crate) fn flush(&mut self) {
        let _ = self.out.flush();
    }
}

/// A message's tag if the traffic made it, else its ID.
fn label(tag: Option<u32>, id: WireId) -> String {
    match tag {
        Some(t) => format!("#{t}"),
        None => format!("msg {:08x}", id.0),
    }
}
