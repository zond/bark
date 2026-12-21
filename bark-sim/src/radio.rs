//! Reception model (docs/simulator-design.md §3.3), as power over intervals.
//!
//! Every node keeps the signals on the air at it: packets from its stored
//! transmitters and interferer bursts, each with channel, power and end
//! time. A transmission touches only its transmitter's stored link row,
//! when it reaches the air and when it leaves it.
//!
//! Interference changes only when a signal starts or ends, so a locked
//! packet's hazard is constant between those moments and summed over them.
//! The packet is lost when the sum reaches a budget drawn at lock from the
//! exponential distribution, which loses it with the probability that not
//! every symbol survives. The sum is lazy: whenever a node's lock is looked
//! at, it is first brought up to the present (`settle`), and a loss found
//! then is dated to when the budget ran out.

use crate::ids::key;
use crate::metrics::{AddrFate, FullTables, LostHow, Outcome, BOOT_MINUTE};
use crate::phy::{self, Deaf, Loss};
use crate::rng::{stream_seed, uniform_at, Purpose};
use crate::sim::{ExKind, Sim};
use crate::texts::FrameKind;
use crate::walk::MovingLink;
use bark_proto::radio::{header_end, CHANNELS, MIN_PREAMBLE_SYMBOLS, SYMBOL_TIME};
use bark_proto::sniff;
use bark_proto::tables::neighbours::NEIGHBOURS;
use bark_proto::wire::{Outcome as AckOutcome, Packet as WirePacket};
use bark_proto::{Channel, Duration, Event, Instant, MAX_FRAME};

/// Tolerance for threshold comparisons in dB, so that an exact 5.0 dB
/// margin computed through milliwatts counts as 5.0 dB.
const DB_EPS: f64 = 1e-9;

/// Interference at a receiver resting on `rest`, excluding `exclude` and
/// the frames on `rest` at or below `harmless_dbm`, as (co-channel,
/// adjacent) milliwatts after rejection.
fn interference(
    arrivals: &[Arrival],
    rest: u8,
    exclude: u64,
    harmless_dbm: f64,
    rej: &[f64; 3],
) -> (f64, f64) {
    let (mut co, mut adj) = (0.0, 0.0);
    for a in arrivals {
        if a.key == exclude {
            continue;
        }
        debug_assert!(a.channel.abs_diff(rest) > 2 || !a.dbm.is_nan());
        match a.channel.abs_diff(rest) {
            0 if a.frame && a.dbm <= harmless_dbm => {}
            0 => co += a.mw,
            d @ (1 | 2) => adj += a.mw * rej[d as usize],
            _ => {}
        }
    }
    (co, adj)
}

/// How a lock to a frame on a neighbouring channel ends, drawn when it is
/// taken (`RadioParams::neighbour_lock`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Neighbour {
    /// At the header: the receiver is free again then.
    HeaderFail,
    /// At the frame's end, corrupted.
    Corrupt,
    /// At the frame's end, handed to the core as received on the
    /// receiver's own channel.
    Decode,
}

/// What a frame reaching a receiver meets there (`Sim::meets`).
enum Meets {
    /// The receiver cannot take it, and why.
    Deaf(Deaf),
    /// It is searching for a preamble: the frame takes the lock.
    Free,
    /// It holds a frame whose preamble is still on, weaker by the capture
    /// threshold: the new one takes the lock from it.
    Steals(Rx),
    /// It holds a frame it keeps.
    Held(Rx),
}

/// A packet's receiver-independent facts.
#[derive(Clone, Copy)]
pub(crate) struct Packet {
    pub preamble_end: Instant,
    pub header_end: Instant,
    /// A receiver needs only the minimum preamble to detect a packet
    /// (datasheet §6.1.1.1: 12 symbols at SF5), so a longer preamble
    /// gives it more chances, not more ways to fail: its symbols together
    /// weigh as much as the minimum.
    pub preamble_weight: f64,
    /// The frame, as its sender's seed of luck and its count of frames
    /// sent before it: with the receiver, all a reception's draw depends
    /// on (`NodeState::frames`).
    pub luck: u64,
    pub nth: u64,
}

/// A signal on the air at a node: a packet or an interferer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Arrival {
    /// Unique per transmission or interferer burst.
    pub key: u64,
    pub channel: u8,
    pub dbm: f64,
    pub mw: f64,
    pub end: Instant,
    /// CAD can see it.
    pub lora: bool,
    /// One of ours: a packet a receiver can lock to, at our spreading
    /// factor, as opposed to an interferer burst.
    pub frame: bool,
    /// For a frame over a stored link to a receiver that does not hear its
    /// channel, which reads none of its power: `dbm` and `mw` are NaN, and
    /// this is the link's place in the sender's row, from which they are
    /// worked out when the receiver comes to hear the channel
    /// (`Sim::hear`). `u32::MAX` otherwise.
    pub link: u32,
}

/// What a receiver's demodulator is doing.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Lock {
    /// Searching for a preamble.
    Idle,
    /// Locked to a packet.
    Rx(Rx),
    /// Demodulating a corrupted packet; deaf until then.
    Corrupt(Instant),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rx {
    pub key: u64,
    pub channel: u8,
    pub dbm: f64,
    pub mw: f64,
    pub preamble_end: Instant,
    /// Until here a lost packet frees the receiver: the header has not
    /// yet told it the packet's length.
    pub header_end: Instant,
    pub end: Instant,
    /// When a duty-cycled receiver detected its preamble, if it was one.
    pub caught: Option<Instant>,
    /// Weight of a preamble symbol in the hazard (`radio::Packet`).
    pub preamble_weight: f64,
    /// Worst instantaneous interference so far, harmless frames included,
    /// mW: the reported SNR.
    pub max_i_mw: f64,
    /// Worst interference so far that the hazard counted, mW, and what
    /// the strongest frame it counted was then (`Addressed::lost_how`).
    pub max_hurt_mw: f64,
    pub max_i_how: crate::metrics::LostHow,
    /// Error hazard accrued up to `since`, and the hazard at which the
    /// packet is lost, drawn at lock.
    pub spent: f64,
    pub budget: f64,
    /// Since when `rate` (hazard per symbol) and `cause` hold.
    pub since: Instant,
    pub rate: f64,
    pub cause: Loss,
    /// Whether the threshold rule would pass the packet so far.
    pub threshold_ok: bool,
    /// The interference `rate` was computed for, co-channel and adjacent
    /// mW, so that a change elsewhere in the band costs no recomputation.
    pub rated_for: Option<(f64, f64)>,
    /// A lock to a frame on a neighbouring channel, and how it ends
    /// (`RadioParams::neighbour_lock`); its fate is drawn at lock, and it
    /// is no candidate reception.
    pub neighbour: Option<crate::radio::Neighbour>,
}
impl Rx {
    /// A lock taken now to `a`, at its level `a.dbm` there, with the
    /// detection of a duty-cycled receiver and the hazard budget drawn.
    fn new(
        a: &Arrival,
        p: &Packet,
        caught: Option<u64>,
        budget: f64,
        neighbour: Option<Neighbour>,
        now: Instant,
    ) -> Rx {
        Rx {
            key: a.key,
            channel: a.channel,
            dbm: a.dbm,
            mw: a.mw,
            preamble_end: p.preamble_end,
            header_end: p.header_end,
            end: a.end,
            caught: caught.map(Instant::from_micros),
            preamble_weight: p.preamble_weight,
            max_i_mw: 0.0,
            max_hurt_mw: 0.0,
            max_i_how: LostHow::Other,
            spent: 0.0,
            budget,
            since: now,
            rate: 0.0,
            cause: Loss::Noise,
            threshold_ok: true,
            rated_for: None,
            neighbour,
        }
    }

    /// Sum the hazard up to `now`. Returns when the packet was lost, if it
    /// was.
    fn accrue(&mut self, now: Instant) -> Option<Instant> {
        if self.rate == f64::INFINITY {
            return Some(self.since);
        }
        let symbol_us = SYMBOL_TIME.as_micros() as f64;
        let mut t = self.since;
        for (until, weight) in [(self.preamble_end, self.preamble_weight), (now, 1.0)] {
            let e = until.min(now);
            if e <= t {
                continue;
            }
            let per_us = self.rate * weight / symbol_us;
            let h = e.since(t).as_micros() as f64 * per_us;
            if self.spent + h >= self.budget {
                let us = ((self.budget - self.spent) / per_us).ceil() as u64;
                return Some((t + Duration::from_micros(us)).min(e));
            }
            self.spent += h;
            t = e;
        }
        self.since = now;
        None
    }
}

impl Sim {
    pub(crate) fn air_start(&mut self, slot: u32, g: u32) {
        if !self.slot_valid(slot, g) {
            return;
        }
        let tx = self.txs[slot as usize].as_mut().expect("valid slot");
        tx.on_air = true;
        let (src, tx_key, end, start) = (tx.src, tx.key, tx.end, tx.start);
        let ch = tx.frame.channel;
        let preamble = tx.frame.preamble_symbols;
        let packet = Packet {
            preamble_end: start + SYMBOL_TIME.mul(preamble as u64),
            header_end: start + header_end(preamble),
            preamble_weight: (MIN_PREAMBLE_SYMBOLS as f64 / preamble as f64).min(1.0),
            luck: stream_seed(self.seed, Purpose::Reception, u64::from(src)),
            nth: self.nodes[src as usize].frames,
        };
        self.nodes[src as usize].frames += 1;
        let air = end.since(start).as_micros();
        let frame = tx.frame;
        let decoded = WirePacket::decode(frame.payload()).ok();
        // An ACK names its text only by the ID, which another may share.
        let msg = match decoded {
            Some(WirePacket::Data(d)) => Some((self.msg_tag(d.msg_id()), d.hops, FrameKind::Data)),
            Some(WirePacket::Ack(a)) => {
                let kind = match a.outcome {
                    AckOutcome::Refused(_) => FrameKind::Refused,
                    AckOutcome::Seen => FrameKind::Seen,
                    AckOutcome::Taken => FrameKind::Taken,
                };
                Some((self.wire_tag(a.msg_id), 0, kind))
            }
            _ => None,
        };
        match decoded {
            Some(WirePacket::Data(d)) => {
                self.mail_frame(src, Some(d.msg_id()), d.msg_id().wire(), air)
            }
            Some(WirePacket::Ack(a)) => self.mail_frame(src, None, a.msg_id, air),
            Some(WirePacket::Notice(n)) => {
                self.mail_frame(src, None, n.of.notice(n.kind).wire(), air)
            }
            _ => {}
        }
        let beat = match decoded {
            // A beat that opens a window: a sleepy node's with an anchor.
            Some(WirePacket::Heartbeat(h)) => Some(h.sleepy() && !h.anchorless()),
            _ => None,
        };
        if let Some(WirePacket::Heartbeat(h)) = decoded.filter(|_| src >= self.relays()) {
            // Not its copies with the long preamble on anchorless
            // neighbours' channels (spec "Beats").
            let short = preamble < sniff::LONG_PREAMBLE_SYMBOLS;
            if h.sleepy() && (short || h.anchorless()) {
                self.holders_beat_starts(slot, key(h.id), h.anchorless());
            }
        }
        if matches!(decoded, Some(WirePacket::Heartbeat(h)) if !h.sleepy())
            && (self.now >= self.settle
                || self.now < Instant::ZERO + BOOT_MINUTE.min(self.settle.since(Instant::ZERO)))
        {
            self.beat_losses.insert(tx_key, Vec::new());
        }
        if let Some(WirePacket::Data(d)) = &decoded {
            self.sleepy_data_starts(tx_key, src, preamble, air, d);
        }
        if beat == Some(true) && src >= self.relays() {
            self.sleepy_data_beat(src);
        }
        let unheard = {
            let st = &self.nodes[src as usize];
            !st.present && st.with.is_none()
        };
        let m = &mut self.metrics;
        if let Some(WirePacket::Ack(a)) = decoded {
            if let AckOutcome::Refused(wait) = a.outcome {
                let w = wait as usize;
                if m.told_waits.len() <= w {
                    m.told_waits.resize(w + 1, 0);
                }
                m.told_waits[w] += 1;
            }
            m.seen_acks_sent += u64::from(a.outcome == AckOutcome::Seen);
        }
        m.nodes[src as usize].tx_frames += 1;
        m.nodes[src as usize].airtime_us += air;
        if unheard {
            m.unheard_airtime_us += air;
        }
        if self.now >= self.settle {
            m.nodes[src as usize].settled_airtime_us += air;
        }
        m.nodes[src as usize]
            .airtime_by_type
            .add(decoded.as_ref(), preamble, air);
        let chm = &mut m.channels[ch.index() as usize];
        chm.tx_frames += 1;
        chm.airtime_us += air;
        chm.airtime_by_type.add(decoded.as_ref(), preamble, air);
        self.notice_air(decoded.as_ref(), air);
        if let Some((Some(tag), hops, kind)) = msg {
            let to_dst = matches!(decoded, Some(WirePacket::Data(d)) if d.dst_hop == d.dst_id);
            self.message_frame(tag, hops, air, src, kind, to_dst);
        }
        self.addressed_air_start(tx_key, src, start, preamble, ch, decoded);
        if let Some(WirePacket::Data(d)) = decoded {
            self.tables_data(src, d.dst_hop, tx_key);
        }
        if let Some(WirePacket::Data(d)) = &decoded {
            self.margin_start(tx_key, src, d, ch, air);
        }
        self.push(end, crate::sim::Ev::AirEnd(slot, g));
        let st = &self.nodes[src as usize];
        if !st.present && st.with.is_none() {
            return; // A dark leaf transmits into a tunnel.
        }
        if let Some(tx) = self.txs[slot as usize].as_mut() {
            tx.fade_tick = self.links.fading_now();
        }
        let margin = self.margin_on();
        for i in 0..self.links.row(src).len() {
            let l = self.links.row(src)[i];
            if !self.reach(src, l.rx) {
                continue;
            }
            if let Some(sleepy) = beat {
                self.nodes[l.rx as usize]
                    .beats
                    .push(start, end, ch.index(), sleepy);
            }
            if !margin && !self.hears(l.rx, ch.index()) {
                self.arrive_unheard(l.rx, tx_key, ch.index(), end, i as u32);
                continue;
            }
            let dbm = self.links.rx_dbm(&l, ch);
            if margin {
                self.margin_rx(tx_key, l.rx, dbm);
            }
            let a = Arrival {
                key: tx_key,
                channel: ch.index(),
                dbm,
                mw: phy::mw(dbm),
                end,
                lora: true,
                frame: true,
                link: u32::MAX,
            };
            self.arrive(l.rx, a, Some(packet));
        }
        // Links with a walker at either end, worked out now and kept for
        // the frame's end.
        let Some(walks) = &mut self.walks else {
            return;
        };
        let extra = walks.links_from(src, start, ch);

        for l in &extra {
            if !self.reach(src, l.rx) {
                continue;
            }
            if margin {
                self.margin_rx(tx_key, l.rx, l.dbm);
            }
            let a = Arrival {
                key: tx_key,
                channel: ch.index(),
                dbm: l.dbm,
                mw: phy::mw(l.dbm),
                end,
                lora: true,
                frame: true,
                link: u32::MAX,
            };
            if let Some(sleepy) = beat {
                self.nodes[l.rx as usize]
                    .beats
                    .push(start, end, ch.index(), sleepy);
            }
            self.arrive(l.rx, a, Some(packet));
        }
        if let Some(tx) = self.txs[slot as usize].as_mut() {
            tx.extra = extra;
        }
    }

    /// What `node` is doing as a frame on `ch` starts there, as the fate
    /// of the frame if `node` loses it (`metrics::Addressed`).
    pub(crate) fn rx_state(&self, node: u32, ch: Channel) -> AddrFate {
        let st = &self.nodes[node as usize];
        if st.resting != Some(ch) {
            AddrFate::OffChannel
        } else if st.ex.as_ref().is_some_and(|e| e.deaf) || self.now < st.listen_from {
            AddrFate::Deaf
        } else if matches!(st.lock, Lock::Rx(_)) {
            AddrFate::Receiving
        } else {
            AddrFate::Free
        }
    }

    /// The `i`-th receiver of a frame from `src`, `extra` its links with
    /// walkers: its node and its power before fading.
    pub(crate) fn receiver(&self, src: u32, extra: &[MovingLink], i: usize) -> (u32, f32) {
        let row = self.links.row(src);
        match row.get(i) {
            Some(l) => (l.rx, l.base_dbm),
            None => {
                let l = extra[i - row.len()];
                (l.rx, l.base_dbm)
            }
        }
    }

    /// A transmission leaves the air, at its end or because its transmitter
    /// was removed (`truncated`).
    pub(crate) fn air_end(&mut self, slot: u32, g: u32, truncated: bool) {
        if !self.slot_valid(slot, g) {
            return;
        }
        let tx = self.txs[slot as usize].take().expect("valid slot");
        self.free_slot(slot);
        if let Some(ex) = &mut self.nodes[tx.src as usize].ex {
            if ex.slot == Some(slot) {
                ex.slot = None;
            }
        }
        let ch = tx.frame.channel;
        let mut got: Vec<(u32, f64, f64)> = Vec::new();
        // Frames from a neighbouring channel handed to the core.
        let mut wrong: Vec<(u32, f64, f64)> = Vec::new();
        let receivers = self.links.row(tx.src).len() + tx.extra.len();
        for i in 0..receivers {
            let (b, _) = self.receiver(tx.src, &tx.extra, i);
            self.remove_arrival(b, tx.key);
            let st = &mut self.nodes[b as usize];
            if let Lock::Rx(r) = st.lock {
                if r.key == tx.key && r.neighbour.is_some() {
                    st.lock = Lock::Idle;
                    let n = &mut self.metrics.neighbour;
                    match r.neighbour {
                        _ if truncated => n.broken += 1,
                        Some(Neighbour::HeaderFail) => n.header_fails += 1,
                        Some(Neighbour::Corrupt) => n.corrupted += 1,
                        _ => {
                            n.decoded += 1;
                            wrong.push((b, r.mw, r.max_i_mw));
                        }
                    }
                    if !truncated {
                        // As for a frame received.
                        self.sniff_received(b, r.caught);
                    }
                } else if r.key == tx.key {
                    st.lock = Lock::Idle;
                    if truncated {
                        self.metrics.outcome(b, r.channel, Outcome::Truncated);
                    } else {
                        self.metrics.outcome(b, r.channel, Outcome::Delivered);
                        if !r.threshold_ok {
                            self.metrics.disagreement(b, r.channel, true);
                        }
                        self.sniff_received(b, r.caught);
                        // A bench build's driver drops it (`TableLink::deaf`).
                        if !self.links.deaf(tx.src, b) {
                            got.push((b, r.mw, r.max_i_mw));
                        }
                    }
                }
            }
        }
        self.holders_beat_ends(tx.key, tx.src, &got);
        self.sleepy_data_ends(tx.key, &got);
        let heartbeat = matches!(
            WirePacket::decode(tx.frame.payload()),
            Ok(WirePacket::Heartbeat(h)) if !h.sleepy()
        );
        let losses = self.beat_losses.remove(&tx.key).unwrap_or_default();
        let first_minute = tx.start < self.settle && tx.start < Instant::ZERO + BOOT_MINUTE;
        if heartbeat && (tx.start >= self.settle || first_minute) {
            let (start, end, c) = (tx.start, tx.end, ch.index());
            let src_id = self.relay(tx.src).id();
            for i in 0..receivers {
                let (b, base_dbm) = self.receiver(tx.src, &tx.extra, i);
                let st = &self.nodes[b as usize];
                // Only where it arrives above sensitivity on average.
                let audible = base_dbm as f64 >= self.sens_at(b, c);
                let anchored_here =
                    b >= self.relays() && self.relay(b).anchor().is_some_and(|a| a.id == src_id);
                // Receiving duty-cycled, it catches the long preamble only.
                let short = tx.frame.preamble_symbols < sniff::LONG_PREAMBLE_SYMBOLS;
                let sniffing = st.sniffing_at(start).is_some() || st.sniffing_at(end).is_some();
                if audible && anchored_here && st.alive && st.present && st.resting == Some(ch) {
                    self.metrics.sleep.anchor_beats[usize::from(sniffing && short)] += 1;
                }
                let st = &self.nodes[b as usize];
                let off = !st.alive || !st.present || (short && st.sniffing_at(start).is_some());
                if !audible || off || st.resting != Some(ch) {
                    continue;
                }
                let h = if first_minute {
                    &mut self.metrics.boot_heartbeats
                } else {
                    &mut self.metrics.heartbeats
                };
                h.candidates += 1;
                if got.iter().any(|g| g.0 == b) {
                    h.received += 1;
                    continue;
                }
                if st.beats.count(start, end, c) > 1 {
                    h.lost_with_heartbeat += 1;
                }
                match losses.iter().find(|l| l.0 == b).map(|l| l.1) {
                    Some(
                        Outcome::LostCapture | Outcome::LostToLater | Outcome::SinrFail { .. },
                    ) => h.lost_collided += 1,
                    Some(Outcome::BelowSensitivity) => h.lost_weak += 1,
                    Some(Outcome::Deaf(_)) => h.lost_deaf += 1,
                    _ => {}
                }
            }
        }
        self.tables_air_end(tx.key, &got);
        self.addressed_air_end(&tx, &got);
        self.margin_end(tx.key, &got);
        let mut bytes = [0u8; MAX_FRAME];
        let len = tx.frame.len as usize;
        bytes[..len].copy_from_slice(tx.frame.payload());
        let wrong = wrong.into_iter().filter_map(|(b, s, i)| {
            // On the channel the receiver rests on.
            Some((b, s, i, self.nodes[b as usize].resting?))
        });
        let wrong: Vec<_> = wrong.collect();
        let got = got.into_iter().map(|(b, s, i)| (b, s, i, ch));
        for (b, s_mw, i_mw, ch) in got.chain(wrong) {
            // Packet RSSI is the in-band power over the packet, signal plus
            // noise, as the radio's RssiPkt reports it; SNR is against noise
            // plus the worst interference seen.
            let noise_mw = self.noise.at(b, ch.index()).mw;
            let rssi = phy::dbm(s_mw + noise_mw).round() as i16;
            let snr = (phy::dbm(s_mw) - phy::dbm(noise_mw + i_mw))
                .round()
                .clamp(-128.0, 127.0) as i8;
            // One sent on another channel is rejected, not turned away.
            let heartbeat = match WirePacket::decode(&bytes[..len]) {
                Ok(WirePacket::Heartbeat(h)) if h.sent_on(ch) => Some(h),
                _ => None,
            };
            let before = heartbeat.map(|h| self.table_holds(b, h.id));
            let entries = heartbeat
                .filter(|_| b < self.relays() && before.is_some_and(|(held, _)| !held))
                .and_then(|_| self.tables_entries(b));
            self.deliver(
                b,
                Event::Received {
                    channel: ch,
                    rssi_dbm: rssi,
                    snr_db: snr,
                    bytes: &bytes[..len],
                },
            );
            // A newcomer to a full table not added was turned away; a
            // burst's heartbeat adds no entry whatever the room. A place
            // given is counted by its trace (`counts.rs`); both read whether the
            // node is sleepy after it handled the heartbeat.
            if let (Some(h), Some((false, NEIGHBOURS))) = (heartbeat, before) {
                if !(h.sleepy() && h.ping) && !self.table_holds(b, h.id).0 {
                    let sleepy = self.relays[b as usize].sleepy();
                    let kind = FullTables::kind(h.sleepy(), h.anchorless(), h.carried);
                    let at = &mut self.metrics.full_tables.heard[usize::from(sleepy)];
                    at[kind][FullTables::TURNED_AWAY] += 1;
                    self.metrics.nodes[b as usize].core.full_table[1] += 1;
                }
            }
            if let Some(old) = entries {
                self.tables_made_way(b, &old);
            }
        }
    }

    /// A frame whose preamble `b` detected at `caught`, receiving
    /// duty-cycled, has ended: the radio received in full from the
    /// detection, and its cycle starts again now.
    fn sniff_received(&mut self, b: u32, caught: Option<Instant>) {
        let st = &mut self.nodes[b as usize];
        if let (Some(at), Some((_, until))) = (caught, st.sniff) {
            st.sniff = Some((self.now, until));
            let from = at.max(self.settle);
            if self.now > from {
                let m = &mut self.metrics.nodes[b as usize];
                m.sniff_rx_us += self.now.since(from).as_micros();
            }
        }
    }

    /// What a frame `p` reaching `b` now at `dbm`, on the channel it
    /// rests on or as strong as one there, meets at its receiver; and,
    /// receiving duty-cycled, when it detects the preamble, if it does.
    fn meets(&self, b: u32, dbm: f64, p: &Packet) -> (Meets, Option<Option<u64>>) {
        let now = self.now;
        let st = &self.nodes[b as usize];
        // A duty-cycled receiver takes the packet only once a window has
        // detected its preamble.
        let caught = st
            .sniffing_at(now)
            .map(|t0| sniff::detects(t0.as_micros(), now.as_micros(), p.preamble_end.since(now)));
        let meets = if caught == Some(None) {
            Meets::Deaf(Deaf::Sniff)
        } else if let Some(ex) = st.ex.as_ref().filter(|e| e.deaf) {
            Meets::Deaf(ex.reason_at(now))
        } else if now < st.listen_from {
            Meets::Deaf(Deaf::Retune)
        } else {
            match st.lock {
                Lock::Corrupt(_) => Meets::Deaf(Deaf::Corrupt),
                Lock::Idle => Meets::Free,
                // Stronger preamble during the locked one's: steal.
                Lock::Rx(r)
                    if now < r.preamble_end && dbm >= r.dbm + self.radio.capture_db - DB_EPS =>
                {
                    Meets::Steals(r)
                }
                Lock::Rx(r) => Meets::Held(r),
            }
        };
        (meets, caught)
    }

    /// Whether a node's signal passes from `a` to `b` as far as where they
    /// are goes: both in reach of the network, or both out of it in one
    /// group that stays together (`DarkGroup::together`).
    pub(crate) fn reach(&self, a: u32, b: u32) -> bool {
        let (x, y) = (&self.nodes[a as usize], &self.nodes[b as usize]);
        (x.present && y.present) || (x.with.is_some() && x.with == y.with)
    }

    /// A signal reaches node `b`: a node's transmission where it reaches
    /// ([`Self::reach`]), an interferer's where `b` is in reach of the
    /// network. `packet` is set for transmissions.
    pub(crate) fn arrive(&mut self, b: u32, a: Arrival, packet: Option<Packet>) {
        let now = self.now;
        let harmless = self.radio.harmless_below_db;
        let st = &self.nodes[b as usize];
        if !st.alive || (packet.is_none() && !st.present) {
            return;
        }
        self.settle(b);
        let st = &mut self.nodes[b as usize];
        if let Lock::Corrupt(until) = st.lock {
            if now >= until {
                st.lock = Lock::Idle;
            }
        }
        st.arrivals.push(a);
        if let Some(ex) = &mut st.ex {
            if ex.kind == ExKind::Lbt
                && a.lora
                && a.channel == ex.channel.index()
                && a.dbm >= self.sens_dbm + self.noise.at(b, a.channel).rise_db
                && now < ex.bounds[1]
                && a.end > ex.bounds[0]
            {
                ex.cad_seen = true;
            }
        }
        let observed = st.observer.is_some();
        let Some(rest) = st.resting.map(|c| c.index()) else {
            if observed {
                self.observe(b, a.channel);
            }
            return;
        };
        let offset = a.channel.abs_diff(rest);
        if offset > 2 {
            if observed {
                self.observe(b, a.channel);
            }
            return;
        }
        let mut locked = false;
        let mut lost_on = None;
        if let (Some(p), 0) = (packet, offset) {
            self.metrics.candidate(b, a.channel);
            // Past the preamble the receiver keeps the packet it holds
            // (bench: a later one is never decoded), but one this strong
            // still breaks it, whether or not its own preamble was seen.
            let overrun = match st.lock {
                Lock::Rx(r) if now >= r.preamble_end && a.dbm > r.dbm - harmless + DB_EPS => {
                    Some(r)
                }
                _ => None,
            };
            let (meets, caught) = self.meets(b, a.dbm, &p);
            let outcome = match meets {
                Meets::Deaf(why) => Some(Outcome::Deaf(why)),
                Meets::Free => {
                    locked = true;
                    None
                }
                Meets::Steals(r) => {
                    if r.neighbour.is_some() {
                        self.metrics.neighbour.broken += 1;
                    } else {
                        self.metrics.outcome(b, r.channel, Outcome::LostCapture);
                        self.note_lost(r.key, b, Outcome::LostCapture);
                    }
                    locked = true;
                    None
                }
                Meets::Held(r) => {
                    lost_on = Some(r.key);
                    self.metrics.neighbour.wanted_lost += u64::from(r.neighbour.is_some());
                    Some(Outcome::LostCapture)
                }
            };
            if let Some(o) = outcome {
                let how = self.how_of(b, lost_on, a.key, false);
                self.metrics.outcome(b, a.channel, o);
                self.note_lost(a.key, b, o);
                self.note_addressed_loss(a.key, b, o, how);
            }
            if let Some(r) = overrun {
                // As a loss found by `settle`: before the header's end the
                // receiver searches again, after it demodulates garbage.
                self.nodes[b as usize].lock = if now < r.header_end {
                    Lock::Idle
                } else {
                    Lock::Corrupt(r.end)
                };
                if r.neighbour.is_some() {
                    self.metrics.neighbour.broken += 1;
                } else {
                    let o = Outcome::LostToLater;
                    let how = self.how_of(b, Some(a.key), r.key, true);
                    self.metrics.outcome(b, r.channel, o);
                    self.note_lost(r.key, b, o);
                    self.note_addressed_loss(r.key, b, o, how);
                }
            }
            if locked {
                // Exponential of mean 1; 1 - u is in (0, 1], so the log
                // is finite.
                let budget = -(1.0 - uniform_at(p.luck, p.nth, u64::from(b))).ln();
                let rx = Rx::new(&a, &p, caught.flatten(), budget, None, now);
                self.nodes[b as usize].lock = Lock::Rx(rx);
            }
        }
        if let (Some(p), 1 | 2, true) = (packet, offset, self.radio.neighbour_lock) {
            self.neighbour_arrives(b, a, p, offset);
        }
        // A new lock, or a new signal raising interference on the one held.
        self.rate_changed(b);
        if observed {
            self.observe(b, a.channel);
        }
    }

    /// A frame `a` on a channel `offset` away from the one `b` rests on
    /// reaches it (`RadioParams::neighbour_lock`): it is a candidate for
    /// the lock as a frame on `b`'s channel weaker by the rejection at that
    /// offset. An idle receiver takes it if it would detect its preamble at
    /// that level, at its sensitivity, and one locked takes it within the
    /// held frame's preamble if stronger by the capture threshold, as for a
    /// frame on its channel. What it does to a frame held past the
    /// preamble is left to the adjacent interference, which already counts
    /// it. Its end is drawn at lock: at the header, or at the frame's end
    /// corrupted or whole.
    fn neighbour_arrives(&mut self, b: u32, a: Arrival, p: Packet, offset: u8) {
        let now = self.now;
        let st = &self.nodes[b as usize];
        let Some(rest) = st.resting else {
            return;
        };
        let rejection = self.radio.rejection_db(offset).expect("offset 1 or 2");
        let level = a.dbm - rejection;
        if level < self.sens_at(b, rest.index()) {
            return;
        }
        let (meets, caught) = self.meets(b, level, &p);
        match meets {
            Meets::Free => {}
            Meets::Steals(r) => {
                if r.neighbour.is_some() {
                    self.metrics.neighbour.broken += 1;
                } else {
                    self.metrics.outcome(b, r.channel, Outcome::LostCapture);
                    self.note_lost(r.key, b, Outcome::LostCapture);
                    self.metrics.neighbour.wanted_lost += 1;
                }
            }
            Meets::Deaf(_) | Meets::Held(_) => return,
        }
        let draw = |k: u64| uniform_at(p.luck, p.nth, (k << 32) | u64::from(b));
        let fate = if draw(1) < self.radio.neighbour_header_fail {
            Neighbour::HeaderFail
        } else if draw(2) < self.radio.neighbour_decode {
            Neighbour::Decode
        } else {
            Neighbour::Corrupt
        };
        self.metrics.neighbour.locks += 1;
        // As strong as a frame on its own channel weaker by the rejection.
        let seen = Arrival {
            dbm: level,
            mw: phy::mw(level),
            ..a
        };
        let rx = Rx::new(&seen, &p, caught.flatten(), f64::INFINITY, Some(fate), now);
        self.nodes[b as usize].lock = Lock::Rx(rx);
    }

    /// Whether `b` hears what is on channel `c`: it rests within two
    /// channels of it, or reads one within two of it, or an observer
    /// follows every channel there. A frame is worked out in full only at
    /// the receivers that hear it; the others are only told it is there
    /// ([`Sim::arrive_unheard`]), since nothing they do reads its power.
    pub(crate) fn hears(&self, b: u32, c: u8) -> bool {
        let st = &self.nodes[b as usize];
        let near = |ch: Channel| ch.index().abs_diff(c) <= 2;
        st.observer.is_some()
            || st.resting.is_some_and(near)
            || st.ex.as_ref().is_some_and(|e| near(e.channel))
    }

    /// A frame over the `link`-th link of its sender's row reaches `b`,
    /// in its reach ([`Sim::reach`]) but not hearing its channel: placed
    /// as [`Sim::arrive`] places it at a receiver on another channel,
    /// without its power, which is worked out if `b` comes to hear the
    /// channel while the frame is on the air ([`Sim::hear`]). It keeps its
    /// place among `b`'s signals, since the order they are summed in is
    /// part of the result.
    fn arrive_unheard(&mut self, b: u32, key: u64, channel: u8, end: Instant, link: u32) {
        if !self.nodes[b as usize].alive {
            return;
        }
        self.settle(b);
        let now = self.now;
        let st = &mut self.nodes[b as usize];
        if let Lock::Corrupt(until) = st.lock {
            if now >= until {
                st.lock = Lock::Idle;
            }
        }
        st.arrivals.push(Arrival {
            key,
            channel,
            dbm: f64::NAN,
            mw: f64::NAN,
            end,
            lora: true,
            frame: true,
            link,
        });
    }

    /// `b` comes to hear channel `c`, resting on it or reading it: work out
    /// the power of the frames on the air within two channels of it.
    pub(crate) fn hear(&mut self, b: u32, c: u8) {
        for k in 0..self.nodes[b as usize].arrivals.len() {
            let a = self.nodes[b as usize].arrivals[k];
            if !a.dbm.is_nan() || a.channel.abs_diff(c) > 2 {
                continue;
            }
            let tx = self
                .txs
                .iter()
                .flatten()
                .find(|t| t.key == a.key)
                .expect("a frame at a receiver is on the air");
            let l = self.links.row(tx.src)[a.link as usize];
            let ch = Channel::new(a.channel).expect("a channel");
            let dbm = self.links.rx_dbm_at(&l, ch, tx.fade_tick);
            let a = &mut self.nodes[b as usize].arrivals[k];
            a.dbm = dbm;
            a.mw = phy::mw(dbm);
        }
    }

    /// A signal leaves node `b`.
    pub(crate) fn remove_arrival(&mut self, b: u32, key: u64) {
        self.settle(b);
        let st = &mut self.nodes[b as usize];
        if let Some(i) = st.arrivals.iter().position(|a| a.key == key) {
            let ch = st.arrivals.swap_remove(i).channel;
            self.rate_changed(b);
            if self.nodes[b as usize].observer.is_some() {
                self.observe(b, ch);
            }
        }
    }

    /// Bring `b`'s lock up to now, and if its packet has been lost, count
    /// it and free or deafen the receiver (docs/simulator-design.md §3.3,
    /// Loss).
    pub(crate) fn settle(&mut self, b: u32) {
        let now = self.now;
        let st = &mut self.nodes[b as usize];
        let Lock::Rx(mut r) = st.lock else {
            return;
        };
        if let Some(fate) = r.neighbour {
            // Its fate was drawn at lock; only a failed header ends it
            // before the frame's end.
            if fate == Neighbour::HeaderFail && now >= r.header_end {
                st.lock = Lock::Idle;
                self.metrics.neighbour.header_fails += 1;
            }
            return;
        }
        let Some(lost_at) = r.accrue(now) else {
            st.lock = Lock::Rx(r);
            return;
        };
        st.lock = if lost_at < r.header_end {
            Lock::Idle
        } else {
            Lock::Corrupt(r.end)
        };
        let o = match r.cause {
            Loss::Noise => Outcome::BelowSensitivity,
            Loss::CoChannel => Outcome::SinrFail { adjacent: false },
            Loss::Adjacent => Outcome::SinrFail { adjacent: true },
        };
        self.metrics.outcome(b, r.channel, o);
        self.note_lost(r.key, b, o);
        self.note_addressed_loss(r.key, b, o, r.max_i_how);
        if r.threshold_ok {
            self.metrics.disagreement(b, r.channel, false);
        }
    }

    /// `b` lost the frame `key` to `o`: noted for a heartbeat or a beat
    /// followed, and for a DATA to `b` if it is sleepy.
    fn note_lost(&mut self, key: u64, b: u32, o: Outcome) {
        self.note_beat_loss(key, b, o);
        self.sleepy_data_lost(key, b, o);
    }

    /// Note why `b` lost the frame `key`, if it is a heartbeat followed
    /// for [`crate::metrics::HeartbeatFates`].
    pub(crate) fn note_beat_loss(&mut self, key: u64, b: u32, o: Outcome) {
        self.holders_beat_lost(key, b, o);
        if let Some(l) = self.beat_losses.get_mut(&key) {
            l.push((b, o));
        }
    }

    /// The signals at `b` have changed: give its lock, already settled to
    /// now, the hazard of the present interference.
    fn rate_changed(&mut self, b: u32) {
        let st = &mut self.nodes[b as usize];
        let (Lock::Rx(mut r), Some(rest)) = (st.lock, st.resting) else {
            return;
        };
        if st.ex.as_ref().is_some_and(|e| e.deaf) || r.neighbour.is_some() {
            return;
        }
        let harmless_dbm = r.dbm - self.radio.harmless_below_db + DB_EPS;
        let (co, adj) = interference(&st.arrivals, rest.index(), r.key, harmless_dbm, &self.rej);
        // What the radio's SNR reading makes of a harmless frame is
        // unmeasured, so the reported SNR still counts it.
        let (all_co, all_adj) = interference(
            &st.arrivals,
            rest.index(),
            r.key,
            f64::NEG_INFINITY,
            &self.rej,
        );
        r.max_i_mw = r.max_i_mw.max(all_co + all_adj);
        if r.rated_for == Some((co, adj)) {
            st.lock = Lock::Rx(r);
            return;
        }
        let strongest = st
            .arrivals
            .iter()
            .filter(|a| {
                a.key != r.key && a.channel == rest.index() && !(a.frame && a.dbm <= harmless_dbm)
            })
            .max_by(|x, y| x.mw.total_cmp(&y.mw))
            .map(|a| a.key);
        r.rated_for = Some((co, adj));
        let floor = self.noise.at(b, rest.index());
        (r.rate, r.cause) = self.curve.hazard(r.dbm, co, adj, floor);
        if co + adj > r.max_hurt_mw {
            r.max_hurt_mw = co + adj;
            r.max_i_how = self.how_of(b, strongest, r.key, true);
        }
        r.threshold_ok &= self.curve.passes_threshold(r.dbm, co + adj, floor);
        let st = &mut self.nodes[b as usize];
        st.lock = Lock::Rx(r);
        self.settle(b);
    }

    /// Drop every signal at `b` (it left radio reach or was removed).
    pub(crate) fn clear_arrivals(&mut self, b: u32) {
        let st = &mut self.nodes[b as usize];
        let gone: Vec<u8> = st.arrivals.drain(..).map(|a| a.channel).collect();
        if st.observer.is_some() {
            for ch in gone {
                self.observe(b, ch);
            }
        }
    }

    /// In-channel signal power at `b` on channel `c`, adjacent channels
    /// after rejection, mW, excluding `exclude`.
    pub(crate) fn in_channel_mw(&self, b: u32, c: u8, exclude: Option<u64>) -> f64 {
        debug_assert!(self.hears(b, c));
        let (co, adj) = interference(
            &self.nodes[b as usize].arrivals,
            c,
            exclude.unwrap_or(u64::MAX),
            f64::NEG_INFINITY,
            &self.rej,
        );
        co + adj
    }

    /// Update an observer's busy state on the channels a signal on `ch` affects.
    fn observe(&mut self, b: u32, ch: u8) {
        let o = self.nodes[b as usize].observer.expect("observer") as usize;
        let now = self.now.as_micros();
        for c in ch.saturating_sub(2)..=(ch + 2).min(CHANNELS - 1) {
            let busy_mw = self.noise.at(b, c).mw * self.busy_over_noise;
            let busy = self.in_channel_mw(b, c, None) > busy_mw;
            self.metrics.observers[o].set(c as usize, busy, now);
        }
    }
}
