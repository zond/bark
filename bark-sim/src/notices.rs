//! The notices of the traffic model's texts, which set the notify bit (spec
//! "Notices"): counted as they begin, are passed on and reach the origin,
//! by kind, and as they are lost, by why; their airtime with the ACKs that
//! answer them; and per text, when each kind reached its sender, to tell
//! the share of delivered texts whose sender was told, and the not-there
//! notices of texts that were in fact delivered.

use crate::metrics::{percentile, DropCounts};
use crate::sim::Sim;
use crate::texts::Fate;
use bark_proto::wire::{NoticeKind, Packet};
use bark_proto::{DropReason, Duration, Instant, MsgId, Trace, WireId};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// A text counts in the shares if it was sent after the settle time and
/// this long before the end: its notice has had the time most need, the
/// wait for a sleepy sender's next beat and more.
pub(crate) const TOLD_BY: Duration = Duration::from_secs(20 * 60);

/// The index of `kind` in the counts: arrived, then not there.
fn index(kind: NoticeKind) -> usize {
    match kind {
        NoticeKind::Arrived => 0,
        NoticeKind::NotThere => 1,
    }
}

/// The counts of a run.
#[derive(Clone, Debug, Default)]
pub(crate) struct Notices {
    /// The texts' notices by their own IDs: the text's tag and the kind.
    by_id: HashMap<MsgId, (u32, NoticeKind)>,
    /// Their IDs as an ACK carries them.
    wires: HashSet<WireId>,
    /// Per text, when each kind reached its sender's application.
    told: HashMap<u32, [Option<Instant>; 2]>,
    begun: [u64; 2],
    passed: [u64; 2],
    at_origin: [u64; 2],
    dropped: [DropCounts; 2],
    /// A kind told its sender again, and a not-there notice told after an
    /// arrived one: the protocol allows neither.
    told_again: u64,
    out_of_order: u64,
    /// Notice frames and the ACKs that answer them: how many, and their
    /// time on air, µs.
    frames: u64,
    frame_us: u64,
    acks: u64,
    ack_us: u64,
}

/// What the summary gives of them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NoticesSummary {
    /// By kind, arrived then not there: begun, passed on to a parent, and
    /// told the sender's application.
    pub begun: [u64; 2],
    pub passed: [u64; 2],
    pub at_origin: [u64; 2],
    /// By kind, lost, by why.
    pub dropped: [DropCounts; 2],
    /// Of the texts sent after the settle time and at least [`TOLD_BY`]
    /// before the end: delivered, and of those, ones whose sender was told
    /// they arrived, and that share.
    pub delivered: u64,
    pub arrived_told: u64,
    pub arrived_share: f64,
    /// From a text's arrival to its arrived notice at its sender, s:
    /// median, 9 in 10, 99 in 100.
    pub arrived_delay_s: [Option<f64>; 3],
    /// Of the same texts, not delivered, and of those, ones whose sender
    /// was told not there, a median and 9 in 10 of the time from sending
    /// to that, s.
    pub undelivered: u64,
    pub not_there_told: u64,
    pub not_there_delay_s: [Option<f64>; 2],
    /// Not-there notices told of texts that were delivered.
    pub not_there_delivered: u64,
    /// Arrived notices told of texts not delivered; a kind told again; a
    /// not-there notice told after an arrived one: none should be.
    pub arrived_undelivered: u64,
    pub told_again: u64,
    pub out_of_order: u64,
    /// Notice frames and their ACKs: how many, time on air, s, and its
    /// share of all airtime.
    pub frames: u64,
    pub acks: u64,
    pub airtime_s: f64,
    pub airtime_share: f64,
}

impl Sim {
    /// Text `tag` is message `id`, its notify bit set: its notices are known by
    /// their own IDs.
    pub(crate) fn notices_of(&mut self, id: MsgId, tag: u32) {
        for kind in [NoticeKind::Arrived, NoticeKind::NotThere] {
            let own = id.notice(kind);
            self.notices.by_id.insert(own, (tag, kind));
            self.notices.wires.insert(own.wire());
        }
    }

    /// Whether `wire` is the ID of a text's notice, as its frame's own ID
    /// gives it and its ACK carries it.
    pub(crate) fn is_notice(&self, wire: WireId) -> bool {
        self.notices.wires.contains(&wire)
    }

    /// Count a trace of a notice.
    pub(crate) fn notices_trace(&mut self, t: &Trace) {
        let n = &mut self.notices;
        match *t {
            Trace::NoticeBegun { kind, .. } => n.begun[index(kind)] += 1,
            Trace::NoticePassed { kind, .. } => n.passed[index(kind)] += 1,
            _ => {}
        }
    }

    /// A core dropped `id` for `reason`: whether it is a text's notice,
    /// counted here and not as a message.
    pub(crate) fn notice_dropped(&mut self, id: MsgId, reason: DropReason) -> bool {
        let Some(&(_, kind)) = self.notices.by_id.get(&id) else {
            return false;
        };
        self.notices.dropped[index(kind)].add(reason);
        true
    }

    /// The application of a text's sender was told it `kind`.
    pub(crate) fn notice_told(&mut self, msg_id: MsgId, kind: NoticeKind) {
        let now = self.now;
        let Some(&tag) = self.texts.tags.get(&msg_id) else {
            return;
        };
        let n = &mut self.notices;
        n.at_origin[index(kind)] += 1;
        let told = n.told.entry(tag).or_default();
        let at = &mut told[index(kind)];
        n.told_again += u64::from(at.is_some());
        n.out_of_order += u64::from(kind == NoticeKind::NotThere && told[0].is_some());
        told[index(kind)].get_or_insert(now);
    }

    /// A frame went on the air for `air` µs: counted if it is a notice of a
    /// text, or an ACK of one.
    pub(crate) fn notice_air(&mut self, p: Option<&Packet<'_>>, air: u64) {
        let n = &mut self.notices;
        match p {
            Some(Packet::Notice(x)) if n.by_id.contains_key(&x.of.notice(x.kind)) => {
                n.frames += 1;
                n.frame_us += air;
            }
            Some(Packet::Ack(a)) if n.wires.contains(&a.msg_id) => {
                n.acks += 1;
                n.ack_us += air;
            }
            _ => {}
        }
    }

    /// The summary of the notices, against `airtime_us`, all the run's;
    /// none if no text set the notify bit.
    pub(crate) fn notices_summary(&self, airtime_us: u64) -> Option<NoticesSummary> {
        let n = &self.notices;
        if n.by_id.is_empty() {
            return None;
        }
        let (mut delivered, mut arrived_told, mut undelivered, mut not_there_told) = (0, 0, 0, 0);
        let (mut arrived_delay, mut not_there_delay) = (Vec::new(), Vec::new());
        let (mut not_there_delivered, mut arrived_undelivered) = (0, 0);
        for (tag, o) in self.texts.records.iter().enumerate() {
            let told = n.told.get(&(tag as u32)).copied().unwrap_or_default();
            let arrived = o.fate == Fate::Delivered;
            arrived_undelivered += u64::from(!arrived && told[0].is_some());
            not_there_delivered += u64::from(arrived && told[1].is_some());
            if o.t < self.settle || o.t + TOLD_BY > self.end() {
                continue;
            }
            match (arrived, o.delivered_at) {
                (true, Some(at)) => {
                    delivered += 1;
                    if let Some(t) = told[0] {
                        arrived_told += 1;
                        arrived_delay.push(t.since(at).as_micros());
                    }
                }
                _ => {
                    undelivered += 1;
                    if let Some(t) = told[1] {
                        not_there_told += 1;
                        not_there_delay.push(t.since(o.t).as_micros());
                    }
                }
            }
        }
        arrived_delay.sort_unstable();
        not_there_delay.sort_unstable();
        let s = |v: &[u64], p| percentile(v, p).map(|us| us as f64 / 1e6);
        let air_us = n.frame_us + n.ack_us;
        Some(NoticesSummary {
            begun: n.begun,
            passed: n.passed,
            at_origin: n.at_origin,
            dropped: n.dropped,
            delivered,
            arrived_told,
            arrived_share: arrived_told as f64 / delivered.max(1) as f64,
            arrived_delay_s: [50.0, 90.0, 99.0].map(|p| s(&arrived_delay, p)),
            undelivered,
            not_there_told,
            not_there_delay_s: [50.0, 90.0].map(|p| s(&not_there_delay, p)),
            not_there_delivered,
            arrived_undelivered,
            told_again: n.told_again,
            out_of_order: n.out_of_order,
            frames: n.frames,
            acks: n.acks,
            airtime_s: air_us as f64 / 1e6,
            airtime_share: air_us as f64 / airtime_us.max(1) as f64,
        })
    }
}

impl NoticesSummary {
    /// The summary's lines of them.
    pub(crate) fn write(&self, s: &mut String) {
        let secs = |x: Option<f64>| x.map_or("-".into(), |v| format!("{v:.0}"));
        let [p50, p90, p99] = self.arrived_delay_s.map(secs);
        let [n50, n90] = self.not_there_delay_s.map(secs);
        let _ = writeln!(
            s,
            "notices: arrived {} begun, {} passed on, {} told; not there {} begun, {} passed on, \
             {} told; lost {} and {}; {} frames and {} ACKs, {:.1} s, {:.3}% of all airtime",
            self.begun[0],
            self.passed[0],
            self.at_origin[0],
            self.begun[1],
            self.passed[1],
            self.at_origin[1],
            self.dropped[0].total(),
            self.dropped[1].total(),
            self.frames,
            self.acks,
            self.airtime_s,
            100.0 * self.airtime_share
        );
        let _ = writeln!(
            s,
            "notices of the texts sent after the settle time and {} min before the end: of {} \
             delivered, {} told arrived ({:.3}), {p50} / {p90} / {p99} s after arriving; of {} \
             not delivered, {} told not there, {n50} / {n90} s after sending; not there for a \
             delivered text {}; arrived for one not delivered {}, told again {}, not there \
             after arrived {}",
            TOLD_BY.as_micros() / 60_000_000,
            self.delivered,
            self.arrived_told,
            self.arrived_share,
            self.undelivered,
            self.not_there_told,
            self.not_there_delivered,
            self.arrived_undelivered,
            self.told_again,
            self.out_of_order
        );
    }
}
