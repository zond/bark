//! What a run writes out besides its summary (`summary.rs`): the samples
//! taken at the metrics cadence, the per-minute series, the tables of
//! messages, of links between relays and of airtime per message and
//! minute, and the send queues' peaks with the hop counts DATA arrived
//! with.

use crate::sim::Sim;
use crate::texts::{BeatFate, Fate};
use bark_proto::radio::{time_on_air, MIN_PREAMBLE_SYMBOLS};
use bark_proto::wire::Hops;
use bark_proto::{Duration, MAX_FRAME};
use std::collections::HashMap;

/// What the reports gather as the run goes.
pub(crate) struct Reports {
    /// Per node, the most entries its send queue held at once in its
    /// regular room and in hop places; and every DATA received by the
    /// node it was for, by its hop count.
    queue_peaks: Vec<QueuePeak>,
    arrival_hops: [u64; 256],
    /// The per-minute series, when asked for (`Sim::series_on`).
    series: Option<String>,
    /// Per minute and message tag, airtime by frame kind, when asked for.
    minutes: Option<HashMap<(u32, u32), [u64; 5]>>,
}

impl Reports {
    /// Nothing gathered yet, of `n` nodes.
    pub(crate) fn new(n: usize) -> Reports {
        Reports {
            queue_peaks: vec![QueuePeak::default(); n],
            arrival_hops: [0; 256],
            series: None,
            minutes: None,
        }
    }

    /// A DATA reached the node it was for after `hops` hops.
    pub(crate) fn arrived(&mut self, hops: Hops) {
        self.arrival_hops[hops.min(255) as usize] += 1;
    }

    /// `node`'s send queue holds `regular` entries in its regular room and
    /// `places` in hop places.
    pub(crate) fn queue_use(&mut self, node: u32, regular: usize, places: usize) {
        let peak = &mut self.queue_peaks[node as usize];
        peak.regular = peak.regular.max(regular as u16);
        peak.places = peak.places.max(places as u16);
    }

    /// A frame of `kind`, an index of the columns of
    /// [`Sim::message_minutes_csv`], took `air_us` of the air for message
    /// `tag` at `now_us`.
    pub(crate) fn airtime(&mut self, now_us: u64, tag: u32, kind: usize, air_us: u64) {
        if let Some(mm) = &mut self.minutes {
            let minute = (now_us / 60_000_000) as u32;
            mm.entry((minute, tag)).or_default()[kind] += air_us;
        }
    }
}

impl Sim {
    /// At the metrics cadence: the metrics' sample and every relay's load;
    /// once a minute also the series, the anchors, the dense area and the
    /// neighbour tables.
    pub(crate) fn sample(&mut self) {
        self.metrics.sample(self.now.as_micros());
        self.sample_load();
        if self.now.as_micros().is_multiple_of(SERIES_EVERY_US) {
            self.series_rows();
            self.sample_anchors();
            self.sample_anchorless();
            self.sample_dense();
            self.sample_tables();
        }
    }

    /// Sample every running relay's bucket, queues and tables.
    fn sample_load(&mut self) {
        use bark_proto::tables::budget::REPLY_RESERVE;
        use bark_proto::tables::neighbours::NEIGHBOURS;
        let full_frame = time_on_air(MAX_FRAME as u8, MIN_PREAMBLE_SYMBOLS);
        for (i, r) in self.relays[..self.relays() as usize].iter().enumerate() {
            if !self.nodes[i].alive || r.booting() {
                continue;
            }
            let l = r.load(self.nodes[i].clock.local(self.now));
            self.metrics.nodes[i]
                .load
                .get_or_insert_with(Default::default)
                .add(&l, REPLY_RESERVE + full_frame, REPLY_RESERVE, NEIGHBOURS);
            if r.handing_over() {
                if let Some(load) = &mut self.metrics.nodes[i].load {
                    load.handing_over += 1;
                }
            }
        }
    }

    /// The send queue's peaks over relays and the hop counts DATA arrived
    /// with (spec "Send queue"): the most, and the 99th and 99.9th
    /// percentiles.
    pub fn places_report(&self) -> String {
        let pct = |v: &[u16], p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)];
        let mut places: Vec<u16> = self.reports.queue_peaks.iter().map(|p| p.places).collect();
        let mut regular: Vec<u16> = self.reports.queue_peaks.iter().map(|p| p.regular).collect();
        places.sort_unstable();
        regular.sort_unstable();
        let all: u64 = self.reports.arrival_hops.iter().sum();
        let count_at = |p: f64| {
            let want = (all as f64 * p).ceil() as u64;
            let mut seen = 0;
            for (h, &n) in self.reports.arrival_hops.iter().enumerate() {
                seen += n;
                if seen >= want {
                    return h;
                }
            }
            255
        };
        let most = self
            .reports
            .arrival_hops
            .iter()
            .rposition(|&n| n > 0)
            .unwrap_or(0);
        let busy = places.iter().filter(|&&p| p > 0).count();
        format!(
            "send queue peaks over {} nodes: hop places held at once max {} p99.9 {} p99 {} ({} nodes held any); regular room max {} p99.9 {} p99 {}\nDATA received by the node it was for: {all}, hop count p99 {} p99.9 {} max {most}\n",
            places.len(),
            places[places.len() - 1],
            pct(&places, 0.999),
            pct(&places, 0.99),
            busy,
            regular[regular.len() - 1],
            pct(&regular, 0.999),
            pct(&regular, 0.99),
            count_at(0.99),
            count_at(0.999),
        )
    }

    /// Keep the per-minute series (`bark-sim --series FILE`); needs the
    /// metrics cadence to divide a minute.
    pub fn series_on(&mut self) {
        let mut s = String::new();
        for i in 0..self.relays() {
            let xy = self.xy(i);
            s.push_str(&format!(
                "{{\"relay\":{i},\"x\":{:.0},\"y\":{:.0},\"site\":\"{:?}\"}}\n",
                xy.x,
                xy.y,
                self.site(i)
            ));
        }
        self.reports.series = Some(s);
    }

    /// The series so far, one JSON object a line: each relay once with
    /// its place, then per minute each relay's counters and load, and the
    /// leaves' counters summed.
    pub fn series(&self) -> Option<&str> {
        self.reports.series.as_deref()
    }

    fn series_rows(&mut self) {
        let Some(mut s) = self.reports.series.take() else {
            return;
        };
        let t = self.now.as_micros() / 1_000_000;
        for (i, r) in self.relays[..self.relays() as usize].iter().enumerate() {
            let l = r.load(self.nodes[i].clock.local(self.now));
            let rec = r.records(self.nodes[i].clock.local(self.now));
            let m = serde_json::to_string(&self.metrics.nodes[i]).expect("serialisable");
            s.push_str(&format!(
                "{{\"t\":{t},\"n\":{i},\"alive\":{},\"booting\":{},\"home\":{},\"busy\":{:.5},\"busy_min\":{:.5},\"bucket_us\":{},\"sq\":{},\"dq\":{},\"lv\":{},\"nb\":{},\"hp\":{},\"wt\":{},\"rt\":{},\"rc\":{},\"rb\":{},\"rec\":{},\"rec_idle_s\":{},\"m\":{m}}}\n",
                self.nodes[i].alive,
                r.booting(),
                r.home().index(),
                r.busy().fraction(r.home()) as f64 / bark_proto::tables::busy::ONE as f64,
                bark_proto::Channel::all()
                    .map(|c| r.busy().fraction(c))
                    .min()
                    .unwrap_or(0) as f64
                    / bark_proto::tables::busy::ONE as f64,
                l.bucket.as_micros(),
                l.send_queue,
                l.delivery_queue,
                l.heard,
                l.neighbours,
                l.hop_places,
                l.waiting,
                l.returns,
                l.candidates,
                l.banned,
                rec.0,
                rec.1.map_or(-1, |d| (d.as_micros() / 1_000_000) as i64)
            ));
        }
        self.addressed_unanswered();
        let mut a = crate::metrics::LeafSums::default();
        for (k, leaf) in self.relays[self.relays() as usize..].iter().enumerate() {
            let n = self.relays() as usize + k;
            a.add(
                &self.metrics.nodes[n],
                leaf.anchor().is_some(),
                leaf.holding().next().is_some(),
                self.traffic.offers[n].is_some(),
                self.nodes[n].present,
            );
        }
        let app = &self.metrics.app;
        s.push_str(&format!(
            "{{\"t\":{t},\"leaves\":{},\"addressed\":{},\"sleep\":{},\"originated\":{},\"delivered\":{},\"skipped\":{}}}\n",
            serde_json::to_string(&a).expect("serialisable"),
            serde_json::to_string(&self.metrics.addressed).expect("serialisable"),
            serde_json::to_string(&self.metrics.sleep).expect("serialisable"),
            app.originated,
            app.delivered,
            app.skipped
        ));
        self.reports.series = Some(s);
    }

    /// Keep, per minute and message, the airtime of its frames by
    /// [`FrameKind`] (`bark-sim --message-minutes FILE`).
    pub fn message_minutes_on(&mut self) {
        self.reports.minutes = Some(HashMap::new());
    }

    /// `minute,tag,origin_data_us,data_us,ack_us,refused_us,seen_us`,
    /// sorted: DATA from the message's origin, DATA from any other node,
    /// ACKs that take it, ACKs that refuse it and ACKs that have seen it.
    pub fn message_minutes_csv(&self) -> Option<String> {
        let mm = self.reports.minutes.as_ref()?;
        let mut rows: Vec<_> = mm.iter().collect();
        rows.sort_unstable_by_key(|(k, _)| **k);
        let mut s = String::from("minute,tag,origin_data_us,data_us,ack_us,refused_us,seen_us\n");
        for ((m, t), a) in rows {
            s.push_str(&format!(
                "{m},{t},{},{},{},{},{}\n",
                a[0], a[1], a[2], a[3], a[4]
            ));
        }
        Some(s)
    }

    /// Links between relays as `a,b,dbm`: the base receive power at `b`
    /// when `a` transmits at the configured power, before fading.
    pub fn relay_links_csv(&self) -> String {
        let mut s = String::from("a,b,dbm\n");
        for a in 0..self.relays() {
            for l in self.links.row(a) {
                if l.rx < self.relays() {
                    s.push_str(&format!("{},{},{:.2}\n", a, l.rx, l.base_dbm));
                }
            }
        }
        s
    }

    /// The per-message table as CSV.
    pub fn messages_csv(&self) -> String {
        let mut s = String::from(
            "tag,src,dst,t_s,fate,drop_node,drop_reason,reachable,latency_s,frames,airtime_s,hops,distance_m,taken_s,dropped_s,dst_walking,src_relay,dst_relay,to_twin,src_moving,dst_anchor,src_x,dst_x,entered_s,holder_beats,holder_tries,queued_s,holder_knew,holder_anchor,holder_long,holder_dbm,best_dbm,dst_sleepy,dst_carried",
        );
        for n in BeatFate::NAMES {
            s.push_str(",b_");
            s.push_str(n);
        }
        s.push_str(",b_elsewhere,offers,next_hops,flaps,holder,holder_anchor_end,dst_sleepy_end,dst_switch_s,dst_switches,holder_links_anchor_end,src_sleepy,dst_hops,dst_wrong,address_age_s,stale,to_home,fetched_s\n");
        for r in self.message_rows() {
            let (fate, node, reason) = match r.fate {
                Fate::Delivered => ("delivered", String::new(), String::new()),
                Fate::InFlight => ("in_flight", String::new(), String::new()),
                Fate::Unaccounted => ("unaccounted", String::new(), String::new()),
                Fate::Dropped { node, reason } => {
                    ("dropped", node.to_string(), format!("{reason:?}"))
                }
                Fate::GivenBack { node, why } => {
                    ("given_back", node.to_string(), format!("{why:?}"))
                }
                Fate::Died { node } => ("died", node.to_string(), String::new()),
                Fate::LostAtReboot { node } => ("lost_at_reboot", node.to_string(), String::new()),
            };
            let latency = r.latency_s.map(|l| format!("{l:.6}")).unwrap_or_default();
            let taken = r.taken_s.map(|l| format!("{l:.6}")).unwrap_or_default();
            let dropped = r.dropped_s.map(|l| format!("{l:.6}")).unwrap_or_default();
            let entered = r.entered_s.map(|l| format!("{l:.6}")).unwrap_or_default();
            let relay = |r: Option<u32>| r.map(|r| r.to_string()).unwrap_or_default();
            s.push_str(&format!(
                "{},{},{},{:.6},{fate},{node},{reason},{},{latency},{},{:.6},{},{:.1},{taken},{dropped},{},{},{},{},{},{},{:.0},{:.0},{entered},{},{}\n",
                r.tag,
                r.src,
                r.dst,
                r.t_s,
                r.reachable,
                r.frames,
                r.airtime_s,
                r.hops,
                r.distance_m,
                r.dst_walking,
                relay(r.src_relay),
                relay(r.dst_relay),
                r.to_twin,
                r.src_moving,
                relay(r.dst_anchor),
                self.xy(r.src).x,
                self.xy(r.dst).x,
                r.holder_beats,
                r.holder_tries
            ));
            s.pop();
            let w = &r.watch;
            let queued = w
                .queued_at
                .map(|q| format!("{:.6}", q.as_micros() as f64 / 1e6 - r.t_s))
                .unwrap_or_default();
            s.push_str(&format!(
                ",{queued},{},{},{}",
                w.known, w.anchored, w.long_tries
            ));
            let dbm = |d: Option<f32>| d.map(|d| format!("{d:.1}")).unwrap_or_default();
            s.push_str(&format!(",{},{}", dbm(w.holder_dbm), dbm(w.best_dbm)));
            s.push_str(&format!(",{},{}", r.dst_sleepy, r.dst_carried));
            for b in w.beats {
                s.push_str(&format!(",{b}"));
            }
            let (offers, hops, flaps) = self.offers_of(r.tag);
            let (dst_hops, dst_wrong) =
                r.at_dst.map_or((String::new(), String::new()), |(h, w)| {
                    (h.to_string(), w.to_string())
                });
            s.push_str(&format!(
                ",{},{offers},{hops},{flaps},{},{},{},{},{},{},{},{dst_hops},{dst_wrong}",
                w.elsewhere,
                relay(r.holder),
                r.holder_anchor_end,
                r.dst_sleepy_end,
                r.dst_switch_s
                    .map(|t| format!("{t:.1}"))
                    .unwrap_or_default(),
                r.dst_switches,
                r.holder_links_anchor_end,
                r.src_sleepy
            ));
            let o = &self.texts.records[r.tag as usize];
            let s_of = |d: Duration| format!("{:.1}", d.as_micros() as f64 / 1e6);
            s.push_str(&format!(
                ",{},{},{},{}\n",
                o.address_age.map(s_of).unwrap_or_default(),
                o.stale,
                o.to_home,
                o.fetched_at.map(|f| s_of(f.since(o.t))).unwrap_or_default()
            ));
        }
        s
    }
}

/// The most entries a node's send queue held at once.
#[derive(Clone, Copy, Default)]
struct QueuePeak {
    /// In its regular room.
    regular: u16,
    /// In hop places.
    places: u16,
}

/// The interval of the series, µs.
pub(crate) const SERIES_EVERY_US: u64 = 60_000_000;
