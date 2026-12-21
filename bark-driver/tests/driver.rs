//! The driver loop on the host, against a fake radio and a virtual clock.
//!
//! When a poll finds nothing ready the test moves the clock to the earliest
//! moment anything waits for, so a step takes no time of its own and any
//! lateness or earliness is the driver's.

use bark_proto::node::{NodeFacts, Numbers, Switches};
use bark_proto::wire::HeartbeatRole;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::future::{poll_fn, Future};
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;

use bark_driver::gnss::Checked;
use bark_driver::utc::FixTime;
use bark_driver::{
    App, Board, Clock, Driver, Failure, Gps, Heard, Host, Kept, Outgoing, Radio, Ready, Report,
    Request, TxTiming, Updates, KEPT_FOR, MAX_AIRTIME, MAX_WAIT, RSSI_DWELL, STUCK_WAKEUP_HOLD,
};
use bark_proto::radio::{time_on_air, Channel, MIN_PREAMBLE_SYMBOLS, SYMBOL_TIME};
use bark_proto::update::{Image, Piece};
use bark_proto::wire::{
    Ack, Data, Heartbeat, Outcome, Packet, Update, MAX_PAYLOAD, PIECE_BYTES, PIECE_HEADER_LEN,
};
use bark_proto::{
    Action, AppEvent, Config, Core, Duration, Event, Frame, Instant, MsgId, Node, NodeId, Position,
    Stored, Trace, UpdateStore, MAX_FRAME,
};
use embassy_futures::poll_once;

/// A listen-before-talk's CAD time at SF5 with the driver's 8 symbols,
/// plus half a symbol of processing (SX1261/2 DS §6.1.5).
const CAD_TIME: Duration = Duration::from_micros(17 * SYMBOL_TIME.as_micros() / 2);

/// What the fake radio was asked to do. A frame by value, as the core's
/// `Action::Transmit` carries it.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
enum Op {
    Listen(Channel),
    Sniff(Channel),
    Lbt(Channel),
    Rssi(Channel),
    Transmit(Frame),
    Recover,
}

thread_local! {
    /// This test's log lines, the application's messages and the radio's
    /// transmissions, in the order they came: each test runs in a thread
    /// of its own.
    static JOURNAL: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn note(entry: String) {
    JOURNAL.with(|j| j.borrow_mut().push(entry));
}

struct Journal;

impl log::Log for Journal {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        note(format!("log {}", record.args()));
    }

    fn flush(&self) {}
}

/// Begin this test's journal, the log written into it.
fn journal_begins() {
    static LOGGER: Journal = Journal;
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(log::LevelFilter::Info);
    JOURNAL.with(|j| j.borrow_mut().clear());
}

fn journal() -> Vec<String> {
    JOURNAL.with(|j| j.borrow().clone())
}

/// A frame on the air, heard if the radio listens on its channel from its
/// start to its end. One with no bytes fails its check.
struct OnAir {
    start: Instant,
    end: Instant,
    channel: Channel,
    bytes: Vec<u8>,
    started: bool,
}

#[derive(Default)]
struct Inner {
    now: Instant,
    /// The earliest moment a future polled since the last move waits for.
    wanted: Option<Instant>,
    air: VecDeque<OnAir>,
    listening: Option<Channel>,
    listening_since: Instant,
    /// The radio receives duty-cycled, and stops at the end of a packet.
    sniffing: bool,
    /// The last frame completed and not yet read.
    ready: Option<(Channel, Vec<u8>)>,
    started: bool,
    /// A frame failed its check, not yet reported.
    failed: bool,
    lost: u32,
    ops: Vec<(Instant, Op)>,
    /// The power of the last transmit.
    dbm: Option<i8>,
    /// From how long after it starts the receiver reads [`STUCK_DBM`]
    /// whatever the channel's level, if it does.
    stuck_after: Option<Duration>,
    /// The readings the driver handed the core, as it told the radio.
    handed: Handed,
    /// How long reading a received frame's bytes takes.
    read_takes: Duration,
}

#[derive(Clone, Default)]
struct World(Rc<RefCell<Inner>>);

impl World {
    fn now(&self) -> Instant {
        self.0.borrow().now
    }

    fn want(&self, t: Instant) {
        let mut w = self.0.borrow_mut();
        w.wanted = Some(w.wanted.map_or(t, |u| u.min(t)));
    }

    fn sleep(&self, t: Instant) -> impl Future<Output = ()> + '_ {
        poll_fn(move |_| {
            if self.now() >= t {
                Poll::Ready(())
            } else {
                self.want(t);
                Poll::Pending
            }
        })
    }

    /// Move the clock to the earliest moment anything waits for.
    fn advance(&self) {
        let mut w = self.0.borrow_mut();
        let t = w.wanted.take().expect("nothing left to happen");
        assert!(t > w.now, "a future waits for the past");
        w.now = t;
    }

    /// Put a frame on the air that ends at `end`.
    fn send(&self, end: Instant, channel: Channel, bytes: &[u8]) {
        let airtime = time_on_air(bytes.len() as u8, MIN_PREAMBLE_SYMBOLS);
        let mut w = self.0.borrow_mut();
        w.air.push_back(OnAir {
            start: Instant::from_micros(end.as_micros() - airtime.as_micros()),
            end,
            channel,
            bytes: bytes.to_vec(),
            started: false,
        });
        w.air.make_contiguous().sort_by_key(|a| a.end);
    }

    fn ops(&self) -> Vec<(Instant, Op)> {
        self.0.borrow().ops.clone()
    }

    fn op(&self, op: Op) {
        let mut w = self.0.borrow_mut();
        let now = w.now;
        w.ops.push((now, op));
    }
}

struct FakeClock {
    world: World,
    /// Fire this much before the instant asked for, once per instant, as a
    /// timer rounding down to its tick would.
    early: Duration,
    fired_early: std::cell::Cell<Option<Instant>>,
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.world.now()
    }

    async fn at(&self, t: Instant) {
        if self.fired_early.get() != Some(t) {
            let early = Instant::from_micros(t.as_micros().saturating_sub(self.early.as_micros()));
            self.world.sleep(early).await;
            self.fired_early.set(Some(t));
            if self.world.now() < t {
                return;
            }
        }
        self.world.sleep(t).await
    }

    fn hold(&self, t: Instant) {
        let mut w = self.world.0.borrow_mut();
        w.now = w.now.max(t);
    }
}

struct FakeRadio {
    world: World,
    cad_busy: bool,
}

impl FakeRadio {
    /// Bring the air up to now: what started, what ended and was heard.
    /// True if there is something to report.
    fn poll_air(&self) -> bool {
        let mut w = self.world.0.borrow_mut();
        let now = w.now;
        let mut report = w.ready.is_some() || w.started;
        let mut next = None;
        let mut i = 0;
        while i < w.air.len() {
            let (start, end, channel, started) = (
                w.air[i].start,
                w.air[i].end,
                w.air[i].channel,
                w.air[i].started,
            );
            let heard = w.listening == Some(channel) && w.listening_since <= start;
            if end <= now {
                let a = w.air.remove(i).expect("in range");
                if heard && a.bytes.is_empty() {
                    w.failed = true;
                    w.started = false;
                    report = true;
                } else if heard {
                    // The radio keeps only the last frame (SX1261/2 DS
                    // §13.5.2, GetRxBufferStatus).
                    w.ready = Some((a.channel, a.bytes));
                    w.started = false;
                    report = true;
                    if w.sniffing {
                        // Duty-cycled receive ends in standby (DS §13.1.7).
                        w.listening = None;
                        w.sniffing = false;
                    }
                } else {
                    w.lost += 1;
                }
                continue;
            }
            if heard && start <= now && !started {
                w.air[i].started = true;
                w.started = true;
                report = true;
            }
            let at = if start > now { start } else { end };
            next = Some(next.map_or(at, |n: Instant| n.min(at)));
            i += 1;
        }
        drop(w);
        if let Some(t) = next {
            self.world.want(t);
        }
        report
    }

    fn deaf(&self) {
        let mut w = self.world.0.borrow_mut();
        w.listening = None;
        w.sniffing = false;
        w.started = false;
    }

    fn rx(&self, channel: Channel, sniffing: bool) {
        let mut w = self.world.0.borrow_mut();
        w.listening = Some(channel);
        w.listening_since = w.now;
        w.sniffing = sniffing;
        w.started = false;
    }
}

impl Radio for FakeRadio {
    type Error = Infallible;

    // Starts again whatever it did: the driver asks only when it takes
    // the radio as not listening there.
    async fn listen(&mut self, channel: Channel) -> Result<bool, Infallible> {
        self.world.op(Op::Listen(channel));
        self.rx(channel, false);
        Ok(true)
    }

    async fn listen_afresh(&mut self, channel: Channel) -> Result<(), Infallible> {
        self.listen(channel).await.map(drop)
    }

    // Hears every frame: which ones a cycle catches is the chip's affair
    // (`bark_proto::sniff::detects`); the driver's is to keep it running.
    async fn sniff(&mut self, channel: Channel) -> Result<(), Infallible> {
        self.world.op(Op::Sniff(channel));
        self.rx(channel, true);
        Ok(())
    }

    async fn wait(&mut self) -> Result<(), Infallible> {
        poll_fn(|_| match self.poll_air() {
            true => Poll::Ready(Ok(())),
            false => Poll::Pending,
        })
        .await
    }

    async fn service(&mut self, buf: &mut [u8; MAX_FRAME]) -> Result<Heard, Infallible> {
        let mut w = self.world.0.borrow_mut();
        if let Some((channel, bytes)) = w.ready.take() {
            let ended = w.now;
            let takes = w.read_takes;
            w.now += takes;
            buf[..bytes.len()].copy_from_slice(&bytes);
            return Ok(Heard::Frame {
                len: bytes.len() as u8,
                rssi_dbm: -90,
                snr_db: 8,
                ended,
                channel,
            });
        }
        if std::mem::take(&mut w.failed) {
            return Ok(Heard::Failed(Failure::Crc));
        }
        if std::mem::take(&mut w.started) {
            return Ok(Heard::Started);
        }
        Ok(Heard::Nothing)
    }

    async fn lbt(&mut self, channel: Channel) -> Result<(bool, i16), Infallible> {
        self.world.op(Op::Lbt(channel));
        self.deaf();
        self.world.sleep(self.world.now() + CAD_TIME).await;
        Ok((self.cad_busy, climb(CAD_TIME)))
    }

    async fn rssi(&mut self) -> Result<i16, Infallible> {
        let (ch, since) = {
            let w = self.world.0.borrow();
            (w.listening.expect("listening"), w.listening_since)
        };
        self.world.op(Op::Rssi(ch));
        let running = self.world.now().since(since);
        let stuck = self.world.0.borrow().stuck_after;
        match stuck {
            Some(after) if running >= after => Ok(STUCK_DBM),
            _ => Ok(climb(running)),
        }
    }

    async fn handed(&mut self, channel: Channel, dbm: i16, kept: Option<Kept>) {
        let mut w = self.world.0.borrow_mut();
        let now = w.now;
        w.handed.push((now, channel, dbm, kept));
    }

    async fn transmit(&mut self, frame: &Frame, dbm: i8) -> Result<TxTiming, Infallible> {
        note("transmit".into());
        self.world.op(Op::Transmit(*frame));
        self.world.0.borrow_mut().dbm = Some(dbm);
        self.deaf();
        let airtime = time_on_air(frame.len, frame.preamble_symbols);
        self.world.sleep(self.world.now() + airtime).await;
        Ok(TxTiming {
            prepare: Duration::ZERO,
            tx: airtime,
        })
    }

    fn recover(&mut self) {
        self.world.op(Op::Recover);
        self.deaf();
    }
}

/// What the SX1262 reads on a quiet channel against the time since its
/// receiver started (docs/bench-2026-10-30.md, "The night alone, and two
/// boards the next morning"): nothing, then a step a symbol period up to
/// the settled level.
fn climb(since: Duration) -> i16 {
    match since.as_micros() {
        0..150 => -128,
        150..400 => -90,
        400..700 => -83,
        _ => -80,
    }
}

/// What a receiver that has run a while can read on any channel until it
/// is started again (roadmap D225).
const STUCK_DBM: i16 = -77;

#[derive(Default)]
struct TestApp {
    outgoing: Option<(Outgoing, Vec<u8>)>,
    messages: Vec<AppEvent>,
    /// The power the application tells, and the one the driver last read.
    power: Option<bool>,
    read: Option<bool>,
    /// What the core last asked to keep.
    stored: Option<Stored>,
    /// The battery reading the application gives, and how many times the
    /// driver asked for one.
    battery: Option<u16>,
    battery_reads: u32,
    /// Requests waiting, and what the driver said of the GPS, in order.
    requests: VecDeque<Request>,
    reports: VecDeque<Report>,
    told: VecDeque<UpdateStore>,
    gps: Vec<Gps>,
    /// The times of the fixes the driver accepted, in order.
    times: Vec<FixTime>,
    /// A signal raised and not yet seen by `ready`.
    signalled: bool,
    /// `ready` resolves at once whether anything waits or not, against its
    /// contract; and how many times it resolved.
    eager: bool,
    readies: u32,
    /// Work of its own the outer loop serves after the step.
    own: bool,
    /// What it queues, without a signal, when the core hands it a message,
    /// as a mailbox does a reply to a fetch.
    reply: Option<(Outgoing, Vec<u8>)>,
    /// The images offered, sought and gathered and the pieces handed to
    /// it, and the byte it fills a piece served with, `None` if it cannot.
    offered: Vec<Image>,
    sought: Vec<Image>,
    gathered: Vec<Image>,
    pieces: Vec<Piece>,
    fill: Option<u8>,
}

impl TestApp {
    fn signal(&mut self) {
        self.signalled = true;
    }

    fn set_power(&mut self, power: bool) {
        self.power = Some(power);
        self.signal();
    }

    fn push_report(&mut self, report: Report) {
        self.reports.push_back(report);
        self.signalled = true;
    }

    fn push_told(&mut self, told: UpdateStore) {
        self.told.push_back(told);
        self.signalled = true;
    }

    fn push_request(&mut self, request: Request) {
        self.requests.push_back(request);
        self.signal();
    }
}

impl Host for TestApp {
    /// At a signal, resolves if the driver gets something, and otherwise
    /// takes the signal and waits on.
    async fn ready(&mut self, offer: bool) -> Ready {
        let ready = poll_fn(|_| {
            let signalled = core::mem::take(&mut self.signalled);
            let new = signalled
                && ((offer && self.outgoing.is_some())
                    || self.power != self.read
                    || !self.requests.is_empty()
                    || !self.reports.is_empty()
                    || !self.told.is_empty());
            match (self.eager || new, signalled && self.own) {
                (true, _) => Poll::Ready(Ready::Driver),
                (false, true) => Poll::Ready(Ready::Own),
                (false, false) => Poll::Pending,
            }
        })
        .await;
        self.readies += 1;
        ready
    }
}

impl Board for TestApp {
    fn power(&mut self) -> Option<bool> {
        self.read = self.power;
        self.power
    }

    async fn battery(&mut self) -> Option<u16> {
        self.battery_reads += 1;
        self.battery
    }

    fn report(&mut self) -> Option<Report> {
        self.reports.pop_front()
    }

    fn store(&mut self, stored: &Stored) {
        self.stored = Some(*stored);
    }

    fn gps(&mut self, gps: Gps) {
        self.gps.push(gps);
    }

    fn fix_time(&mut self, time: FixTime) {
        self.times.push(time);
    }
}

impl App for TestApp {
    fn request(&mut self) -> Option<Request> {
        self.requests.pop_front()
    }

    fn take(&mut self, payload: &mut [u8; MAX_PAYLOAD]) -> Option<Outgoing> {
        let (out, bytes) = self.outgoing.take()?;
        payload[..bytes.len()].copy_from_slice(&bytes);
        Some(out)
    }

    fn message(&mut self, event: &AppEvent) {
        note(format!("message {event:?}"));
        self.messages.push(*event);
        if let AppEvent::Message { .. } = event {
            self.outgoing = self.outgoing.take().or(self.reply.take());
        }
    }
}

impl Updates for TestApp {
    fn told(&mut self) -> Option<UpdateStore> {
        self.told.pop_front()
    }

    fn takes(&mut self, image: &Image) -> bool {
        self.offered.push(*image);
        image.key == 1
    }

    fn store_piece(&mut self, piece: &Piece) {
        self.pieces.push(*piece);
    }

    fn seek(&mut self, image: &Image) {
        self.sought.push(*image);
    }

    fn gather(&mut self, image: &Image) {
        self.gathered.push(*image);
    }

    async fn serve(&mut self, frame: &mut Frame) -> bool {
        let Some(b) = self.fill else {
            return false;
        };
        frame.bytes[PIECE_HEADER_LEN..usize::from(frame.len)].fill(b);
        true
    }
}

type TestDriver<C, R = FakeRadio> = Driver<C, R, FakeClock, TestApp>;

fn driver<C: bark_driver::WithBattery>(core: C, world: &World, early: Duration) -> TestDriver<C> {
    let radio = FakeRadio {
        world: world.clone(),
        cad_busy: false,
    };
    let clock = FakeClock {
        world: world.clone(),
        early,
        fired_early: Default::default(),
    };
    Driver::new(core, radio, clock, TestApp::default(), 10)
}

/// One step, moving the clock whenever the step waits.
fn step<C: bark_driver::WithBattery, R: Radio<Error = Infallible>>(
    d: &mut TestDriver<C, R>,
    world: &World,
) {
    let mut fut = pin!(d.step());
    loop {
        match poll_once(fut.as_mut()) {
            Poll::Ready(r) => return r.expect("the fake radio does not fail"),
            Poll::Pending => world.advance(),
        }
    }
}

fn run_until<C: bark_driver::WithBattery, R: Radio<Error = Infallible>>(
    d: &mut TestDriver<C, R>,
    world: &World,
    until: Instant,
) {
    while world.now() < until {
        step(d, world);
    }
}

/// When the driver reads the receiver that started at `t`.
fn dwell(t: Instant) -> Instant {
    t + RSSI_DWELL
}

/// The radio's operations but the driver's own readings of the resting
/// channel's receiver a dwell after it starts.
fn asked_ops(world: &World, home: Channel) -> Vec<(Instant, Op)> {
    let ops = world.ops();
    let own = |i: usize| match ops[i] {
        (t, Op::Rssi(c)) if c == home => ops[..i]
            .iter()
            .any(|&(s, ref o)| *o == Op::Listen(home) && dwell(s) == t),
        _ => false,
    };
    (0..ops.len())
        .filter(|&i| !own(i))
        .map(|i| ops[i].clone())
        .collect()
}

fn ch(k: u8) -> Channel {
    Channel::new(k).expect("in the plan")
}

fn at_ms(ms: u64) -> Instant {
    Instant::ZERO + Duration::from_millis(ms)
}

/// A core that does what a test tells it: wakes at the instants in
/// `wakeups`, transmits on the wakeups listed in `send`, checks the
/// channel on those listed in `check`, emits the actions listed in `then`
/// on theirs, and records every event.
struct Scripted {
    home: Channel,
    wakeups: VecDeque<Instant>,
    send: Vec<Instant>,
    check: Vec<Instant>,
    then: Vec<(Instant, Action)>,
    seen: Vec<(Instant, String)>,
    /// From when its GPS tracks, and fixes beyond reach of what it knows.
    tracks_from: Option<Instant>,
    beyond: Vec<Position>,
    /// Whether it accepts a message from the application, and from when
    /// it does in any case.
    accepts: bool,
    accepts_from: Option<Instant>,
    /// Its first wakeup stays due once handled, as a faulty core's would.
    stays: bool,
    /// Images it offers from the instant given, and the policy's answers.
    offers: Vec<(Instant, Image)>,
    answers: Vec<(Image, bool)>,
    /// What it sends after a clear check, as a heartbeat goes.
    after_check: Option<Frame>,
    /// What it sends at once after a frame received, as an ACK goes.
    after_rx: Option<Frame>,
}

impl Scripted {
    fn new(home: Channel, wakeups: &[Instant]) -> Scripted {
        Scripted {
            home,
            wakeups: wakeups.iter().copied().collect(),
            send: Vec::new(),
            check: Vec::new(),
            then: Vec::new(),
            seen: Vec::new(),
            tracks_from: None,
            beyond: Vec::new(),
            accepts: false,
            accepts_from: None,
            stays: false,
            offers: Vec::new(),
            answers: Vec::new(),
            after_check: None,
            after_rx: None,
        }
    }
}

fn frame(channel: Channel, bytes: &[u8]) -> Frame {
    let mut f = Frame {
        channel,
        preamble_symbols: MIN_PREAMBLE_SYMBOLS,
        len: bytes.len() as u8,
        bytes: [0; MAX_FRAME],
    };
    f.bytes[..bytes.len()].copy_from_slice(bytes);
    f
}

impl bark_driver::WithBattery for Scripted {
    fn battery(&mut self, millivolts: u16, now: Instant, _: &mut dyn FnMut(Action)) {
        self.seen.push((now, format!("battery {millivolts}")));
    }
}

impl Core for Scripted {
    fn handle(&mut self, event: Event<'_>, now: Instant, emit: &mut dyn FnMut(Action)) {
        let text = match event {
            Event::Received { channel, bytes, .. } => {
                if let Some(f) = self.after_rx {
                    emit(Action::Transmit(f));
                }
                format!("rx {} {bytes:?}", channel.index())
            }
            Event::Wakeup if self.seen.is_empty() => {
                emit(Action::Listen(self.home));
                "boot".into()
            }
            Event::Wakeup => {
                let due = match self.stays {
                    true => *self.wakeups.front().expect("a wakeup was due"),
                    false => self.wakeups.pop_front().expect("a wakeup was due"),
                };
                assert!(now >= due, "woken at {now:?}, before {due:?}");
                if self.send.contains(&due) {
                    emit(Action::Transmit(frame(ch(5), b"out")));
                }
                if self.check.contains(&due) {
                    emit(Action::Lbt(self.home));
                }
                for (_, a) in self.then.iter().filter(|(t, _)| *t == due) {
                    emit(*a);
                }
                "wakeup".into()
            }
            Event::TxDone => "tx done".into(),
            Event::LbtDone { busy, dbm, .. } => {
                if let Some(f) = self.after_check.filter(|_| !busy) {
                    emit(Action::Transmit(f));
                }
                format!("lbt busy={busy} dbm={dbm}")
            }
            other => format!("{other:?}"),
        };
        self.seen.push((now, text));
    }

    fn next_wakeup(&self) -> Option<Instant> {
        self.wakeups.front().copied()
    }

    fn accepts_send(&self, now: Instant) -> bool {
        self.accepts || self.accepts_from.is_some_and(|t| now >= t)
    }

    fn inbox(&self) -> Option<(MsgId, &[u8])> {
        None
    }

    fn inbox_len(&self) -> usize {
        0
    }

    fn confirm(&mut self, _: MsgId) -> bool {
        false
    }

    fn gps_tracks(&self) -> bool {
        let now = self.seen.last().map(|(t, _)| *t);
        self.tracks_from.is_some_and(|t| now >= Some(t))
    }

    fn fix_in_reach(&self, position: Position, _: Instant) -> bool {
        !self.beyond.contains(&position)
    }

    fn offered(&self) -> Option<Image> {
        let now = self.seen.last().map(|(t, _)| *t);
        self.offers
            .iter()
            .find(|(t, i)| now >= Some(*t) && !self.answers.iter().any(|(a, _)| a == i))
            .map(|(_, i)| *i)
    }

    fn policy(&mut self, image: Image, takes: bool, now: Instant) {
        self.answers.push((image, takes));
        self.seen
            .push((now, format!("policy {} {takes}", image.version)));
    }
}

fn seen<R: Radio>(d: &TestDriver<Scripted, R>) -> Vec<(u64, &str)> {
    d.core()
        .seen
        .iter()
        .map(|(t, s)| (t.as_micros(), s.as_str()))
        .collect()
}

/// Wakeups reach the core at the instant it asked for: not before, even on
/// a clock whose timer fires early, and not later on an exact one.
#[test]
fn wakeups_fire_when_due() {
    for early in [Duration::ZERO, Duration::from_micros(30)] {
        let world = World::default();
        let core = Scripted::new(ch(3), &[at_ms(1), at_ms(7), at_ms(250)]);
        let mut d = driver(core, &world, early);
        run_until(&mut d, &world, at_ms(250));
        assert_eq!(
            seen(&d),
            [
                (0, "boot"),
                (1_000, "wakeup"),
                (7_000, "wakeup"),
                (250_000, "wakeup")
            ],
            "timer early by {early:?}"
        );
        assert_eq!(
            world.ops(),
            [
                (Instant::ZERO, Op::Listen(ch(3))),
                (dwell(Instant::ZERO), Op::Rssi(ch(3)))
            ]
        );
    }
}

/// With nothing to do for minutes, a step still ends at least every
/// [`MAX_WAIT`], so that the board's loop feeds its watchdog; the core is
/// woken only when it asked.
#[test]
fn a_step_ends_at_least_every_max_wait() {
    let world = World::default();
    let core = Scripted::new(ch(3), &[at_ms(200_000)]);
    let mut d = driver(core, &world, Duration::ZERO);
    let mut ends = Vec::new();
    while world.now() < at_ms(200_000) {
        step(&mut d, &world);
        ends.push(world.now().as_micros() / 1_000_000);
    }
    assert_eq!(MAX_WAIT, Duration::from_secs(60));
    // The boot's steps end within its first second.
    assert_eq!(
        ends.iter().filter(|&&s| s > 0).collect::<Vec<_>>(),
        [&60, &120, &180, &200]
    );
    assert_eq!(seen(&d), [(0, "boot"), (200_000_000, "wakeup")]);
}

/// A wakeup the core still asks for once it has handled it is delivered
/// again only [`STUCK_WAKEUP_HOLD`] later, each time, and counted: the loop
/// waits between, so that the rest of the board runs
/// (`docs/core-interface.md`, "Time").
#[test]
fn a_wakeup_that_stays_due_is_held_back() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(5)]);
    core.stays = true;
    let mut d = driver(core, &world, Duration::ZERO);
    let hold = STUCK_WAKEUP_HOLD.as_micros();
    run_bounded(&mut d, &world, at_ms(5) + STUCK_WAKEUP_HOLD.mul(3), 6);
    let wakeups: Vec<u64> = seen(&d)
        .into_iter()
        .filter(|(_, s)| *s == "wakeup")
        .map(|(t, _)| t)
        .collect();
    assert_eq!(
        wakeups,
        [5_000, 5_000 + hold, 5_000 + 2 * hold, 5_000 + 3 * hold]
    );
    assert_eq!(d.stats().stuck_wakeups, 4);
}

/// A frame heard on the resting channel reaches the core when it ends, with
/// its channel and bytes; one on another channel does not.
#[test]
fn a_received_frame_reaches_the_core() {
    let world = World::default();
    let core = Scripted::new(ch(3), &[at_ms(100)]);
    let mut d = driver(core, &world, Duration::ZERO);
    world.send(at_ms(40), ch(3), &[1, 2, 3]);
    world.send(at_ms(60), ch(4), &[9]);
    run_until(&mut d, &world, at_ms(100));
    assert_eq!(
        seen(&d),
        [(0, "boot"), (40_000, "rx 3 [1, 2, 3]"), (100_000, "wakeup")]
    );
    assert_eq!(d.stats().frames, 1);
    assert_eq!(world.0.borrow().lost, 1, "the other channel's frame");
}

/// The node the deaf radio below drops the frames of.
const DEAF: NodeId = NodeId([0xba, 0xe6, 0xe6, 0xcb, 0xf4, 0xf5]);

/// A bench build's radio (`bark_driver::BENCH_DEAF_TO`): the fake radio,
/// deaf to [`DEAF`].
struct DeafRadio(FakeRadio);

impl Radio for DeafRadio {
    type Error = Infallible;
    const DEAF_TO: Option<NodeId> = Some(DEAF);

    async fn listen(&mut self, channel: Channel) -> Result<bool, Infallible> {
        self.0.listen(channel).await
    }

    async fn listen_afresh(&mut self, channel: Channel) -> Result<(), Infallible> {
        self.0.listen_afresh(channel).await
    }

    async fn sniff(&mut self, channel: Channel) -> Result<(), Infallible> {
        self.0.sniff(channel).await
    }

    async fn wait(&mut self) -> Result<(), Infallible> {
        self.0.wait().await
    }

    async fn service(&mut self, buf: &mut [u8; MAX_FRAME]) -> Result<Heard, Infallible> {
        self.0.service(buf).await
    }

    async fn lbt(&mut self, channel: Channel) -> Result<(bool, i16), Infallible> {
        self.0.lbt(channel).await
    }

    async fn rssi(&mut self) -> Result<i16, Infallible> {
        self.0.rssi().await
    }

    async fn transmit(&mut self, frame: &Frame, dbm: i8) -> Result<TxTiming, Infallible> {
        self.0.transmit(frame, dbm).await
    }
}

/// A radio deaf to one node passes the core none of its frames, a
/// heartbeat, a DATA or an ACK, and counts none of them, while every other
/// node's frame and a frame that names no sender reach the core.
#[test]
fn a_deaf_radio_drops_every_frame_of_its_node() {
    let world = World::default();
    let core = Scripted::new(ch(3), &[at_ms(600)]);
    let radio = DeafRadio(FakeRadio {
        world: world.clone(),
        cad_busy: false,
    });
    let clock = FakeClock {
        world: world.clone(),
        early: Duration::ZERO,
        fired_early: Default::default(),
    };
    let mut d = Driver::new(core, radio, clock, TestApp::default(), 10);
    let other = NodeId([1, 2, 3, 4, 5, 6]);
    let encode = |p: Packet<'_>| {
        let mut buf = [0; MAX_FRAME];
        let len = p.encode(&mut buf).expect("encodes");
        buf[..len].to_vec()
    };
    let heartbeat = |id| {
        encode(Packet::Heartbeat(Heartbeat {
            sent: 0,
            role: HeartbeatRole::Relay,
            carried: false,
            home: ch(3),
            formats: bark_proto::wire::Formats::OURS,
            map_point: false,
            ping: false,
            timing: None,
            id,
            short: Position::default().short(),
            section: None,
        }))
    };
    let data = encode(Packet::Data(Data {
        notify: false,
        wrong: 0,
        sender_home: ch(3),
        dst_hop: other,
        src_hop: DEAF,
        dst_pos: Position::default(),
        dst_id: other,
        hops: 1,
        payload: b"text",
    }));
    let ack = encode(Packet::Ack(Ack {
        msg_id: bark_proto::WireId(7),
        from: DEAF,
        to: other,
        outcome: Outcome::Taken,
    }));
    let heard = heartbeat(other);
    let bench = [bark_proto::wire::BENCH_FIRST, 1, 0];
    for (end, bytes) in [
        (100, heartbeat(DEAF)),
        (200, data),
        (300, ack),
        (400, heard.clone()),
        (500, bench.to_vec()),
    ] {
        world.send(at_ms(end), ch(3), &bytes);
    }
    run_until(&mut d, &world, at_ms(600));
    let heard = format!("rx 3 {heard:?}");
    let bench = format!("rx 3 {:?}", &bench[..]);
    assert_eq!(
        seen(&d),
        [
            (0, "boot"),
            (400_000, heard.as_str()),
            (500_000, bench.as_str()),
            (600_000, "wakeup")
        ]
    );
    assert_eq!(world.0.borrow().lost, 0, "the radio heard all five");
    assert_eq!(d.stats().frames, 2);
}

/// `BARK_IGNORE` is read as the log prints a node ID.
#[test]
fn a_node_id_is_read_from_its_hex_digits() {
    assert_eq!(bark_driver::node_id_of_hex("bae6e6cbf4f5"), DEAF);
    assert_eq!(bark_driver::node_id_of_hex("BAE6E6CBF4F5"), DEAF);
}

/// A transmit goes out on the frame's channel, the core hears `TxDone`
/// one airtime later, and the radio is back on the resting channel by then.
#[test]
fn a_transmit_goes_out_and_completes() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(500)]);
    core.send.push(at_ms(10));
    let mut d = driver(core, &world, Duration::ZERO);
    run_until(&mut d, &world, at_ms(500));
    let airtime = time_on_air(3, MIN_PREAMBLE_SYMBOLS);
    let done = at_ms(10) + airtime;
    assert_eq!(
        seen(&d),
        [
            (0, "boot"),
            (10_000, "wakeup"),
            (done.as_micros(), "tx done"),
            (500_000, "wakeup")
        ]
    );
    assert_eq!(
        world.ops(),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (dwell(Instant::ZERO), Op::Rssi(ch(3))),
            (at_ms(10), Op::Transmit(frame(ch(5), b"out"))),
            (done, Op::Listen(ch(3))),
            (dwell(done), Op::Rssi(ch(3))),
        ]
    );
}

/// A frame a clear check lets through goes in the step that told the core
/// the check's result, before the driver does anything else
/// (`docs/core-interface.md`, "Radio", rule 11).
#[test]
fn a_transmission_after_a_clear_check_goes_in_the_same_step() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(500)]);
    core.check.push(at_ms(10));
    core.after_check = Some(frame(ch(3), b"beat"));
    let mut d = driver(core, &world, Duration::ZERO);
    while !seen(&d).iter().any(|(_, s)| *s == "wakeup") {
        step(&mut d, &world);
    }
    step(&mut d, &world);
    let checked = at_ms(10) + CAD_TIME;
    let done = checked + time_on_air(4, MIN_PREAMBLE_SYMBOLS);
    assert_eq!(
        seen(&d)[2..],
        [
            (checked.as_micros(), "lbt busy=false dbm=-80"),
            (done.as_micros(), "tx done"),
        ]
    );
    assert!(world
        .ops()
        .contains(&(checked, Op::Transmit(frame(ch(3), b"beat")))));
}

/// A reply the core sends at once to a frame received goes in the step
/// that told the core of the frame, as soon as the core has handled it
/// (`docs/core-interface.md`, "Radio", rule 11).
#[test]
fn a_reply_goes_in_the_step_that_received_its_frame() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(100)]);
    core.after_rx = Some(frame(ch(3), b"ack"));
    let mut d = driver(core, &world, Duration::ZERO);
    world.send(at_ms(40), ch(3), &[1, 2, 3]);
    while !seen(&d).iter().any(|(_, s)| s.starts_with("rx")) {
        step(&mut d, &world);
    }
    assert!(
        seen(&d).iter().any(|(_, s)| *s == "tx done"),
        "{:?}",
        seen(&d)
    );
    assert!(world
        .ops()
        .contains(&(at_ms(40), Op::Transmit(frame(ch(3), b"ack")))));
}

fn deferred(us: u64) -> Action {
    Action::Trace(Trace::HeartbeatDeferred {
        until: Instant::from_micros(us),
    })
}

/// The journal's entries `then` made, the radio's transmissions and the
/// application's messages, as text.
fn told(then: &[Action]) -> Vec<String> {
    journal_begins();
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(20), at_ms(500)]);
    core.then = then.iter().map(|&a| (at_ms(10), a)).collect();
    core.send.push(at_ms(20));
    let mut d = driver(core, &world, Duration::ZERO);
    run_until(&mut d, &world, at_ms(500));
    journal()
        .into_iter()
        .filter(|e| {
            e == "transmit" || e.starts_with("message") || e.starts_with("log HeartbeatDeferred")
        })
        .collect()
}

fn line(a: Action) -> String {
    match a {
        Action::Trace(t) => format!("log {t:?}"),
        Action::App(e) => format!("message {e:?}"),
        Action::Transmit(_) => "transmit".into(),
        _ => unreachable!(),
    }
}

/// The journal's entries for `actions`: a trace is a line of the bench
/// build only (`bench` feature).
fn lines(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .filter(|a| cfg!(feature = "bench") || !matches!(a, Action::Trace(_)))
        .map(|&a| line(a))
        .collect()
}

/// A step that asks for a transmission writes its lines and tells the
/// application only once the transmission is done, in the order the core
/// emitted them, those emitted before it too (`docs/core-interface.md`,
/// "Radio", rule 11).
#[test]
fn a_transmission_goes_before_its_steps_lines() {
    let tx = Action::Transmit(frame(ch(5), b"out"));
    let heard = Action::App(AppEvent::Heard);
    let then = [deferred(1), tx, deferred(2), heard, deferred(3)];
    let expect = [tx, deferred(1), deferred(2), heard, deferred(3), tx];
    assert_eq!(told(&then), lines(&expect));
}

/// A step without a transmission writes its lines and tells the
/// application before the next step's transmission.
#[test]
fn a_step_without_a_transmission_is_told_at_once() {
    let heard = Action::App(AppEvent::Heard);
    let then = [deferred(1), heard, deferred(2)];
    let tx = Action::Transmit(frame(ch(5), b"out"));
    let expect = [deferred(1), heard, deferred(2), tx];
    assert_eq!(told(&then), lines(&expect));
}

/// More lines than the driver holds for a transmission are all written,
/// in order.
#[cfg(feature = "bench")]
#[test]
fn lines_beyond_what_is_held_are_not_lost() {
    let tx = Action::Transmit(frame(ch(5), b"out"));
    let lines: Vec<Action> = (1..=40).map(deferred).collect();
    let then: Vec<Action> = [tx].into_iter().chain(lines.iter().copied()).collect();
    let journal = told(&then);
    let written: Vec<String> = journal
        .iter()
        .filter(|e| *e != "transmit")
        .cloned()
        .collect();
    assert_eq!(written, lines.iter().map(|&a| line(a)).collect::<Vec<_>>());
    // The first transmission goes before the last lines, if not the first.
    let first = journal.iter().position(|e| e == "transmit");
    assert!(first.is_some_and(|i| i < 40), "{journal:?}");
    assert_eq!(journal.iter().filter(|e| *e == "transmit").count(), 2);
}

/// A frame received is the core's at the instant the radio was seen to
/// have it whole, its end, however long its bytes take to read.
#[test]
fn a_frame_received_is_told_at_the_wake() {
    let world = World::default();
    world.0.borrow_mut().read_takes = Duration::from_micros(300);
    let core = Scripted::new(ch(3), &[at_ms(100)]);
    let mut d = driver(core, &world, Duration::ZERO);
    world.send(at_ms(40), ch(3), &[1, 2, 3]);
    run_until(&mut d, &world, at_ms(100));
    assert_eq!(seen(&d)[1], (40_000, "rx 3 [1, 2, 3]"));
}

/// A power set between steps is the next frame's.
#[test]
fn a_power_set_is_the_next_frames() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(500)]);
    core.send.push(at_ms(10));
    let mut d = driver(core, &world, Duration::ZERO);
    step(&mut d, &world);
    assert_eq!(d.tx_dbm(), 10);
    d.set_tx_dbm(-3);
    run_until(&mut d, &world, at_ms(500));
    assert_eq!(world.0.borrow().dbm, Some(-3));
}

/// The radio lent between steps is put back to listening at the next.
#[test]
fn the_radio_lent_listens_again_at_the_next_step() {
    let world = World::default();
    let core = Scripted::new(ch(3), &[at_ms(100)]);
    let mut d = driver(core, &world, Duration::ZERO);
    step(&mut d, &world);
    d.radio_mut().deaf();
    run_until(&mut d, &world, at_ms(100));
    assert_eq!(
        world.ops(),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (Instant::ZERO, Op::Listen(ch(3))),
            (dwell(Instant::ZERO), Op::Rssi(ch(3))),
        ]
    );
}

/// A check asked for while a packet is arriving waits for it to end, the
/// frame reaches the core first, and the check runs after
/// (`docs/core-interface.md`, "Radio": the driver may hold a check while a
/// reception is in progress).
#[test]
fn a_check_waits_for_the_packet_in_progress() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(50), at_ms(400)]);
    core.check.push(at_ms(50));
    let mut d = driver(core, &world, Duration::ZERO);
    let bytes = [7u8; 40];
    let end = at_ms(60);
    world.send(end, ch(3), &bytes);
    assert!(end.since(at_ms(50)) < time_on_air(40, MIN_PREAMBLE_SYMBOLS));
    run_until(&mut d, &world, at_ms(400));
    let cad_done = end + CAD_TIME;
    assert_eq!(
        seen(&d),
        [
            (0, "boot"),
            (50_000, "wakeup"),
            (60_000, format!("rx 3 {:?}", bytes.to_vec()).as_str()),
            (cad_done.as_micros(), "lbt busy=false dbm=-80"),
            (400_000, "wakeup"),
        ]
    );
    assert_eq!(asked_ops(&world, ch(3))[1], (end, Op::Lbt(ch(3))));
    assert_eq!(d.stats().held, 1);
}

/// A reading of another channel waits for the receiver to settle (300 µs
/// reads 10 dB low); one of the resting channel is the one the driver
/// took a dwell after the receiver last started there, with no restart.
#[test]
fn a_reading_waits_for_the_receiver_to_settle() {
    assert_eq!(climb(Duration::from_micros(300)), -90);
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(20), at_ms(100)]);
    core.then.push((at_ms(10), Action::Rssi(ch(5))));
    core.then.push((at_ms(20), Action::Rssi(ch(3))));
    let mut d = driver(core, &world, Duration::ZERO);
    run_until(&mut d, &world, at_ms(100));
    let read = dwell(at_ms(10));
    assert_eq!(
        world.ops(),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (dwell(Instant::ZERO), Op::Rssi(ch(3))),
            (at_ms(10), Op::Listen(ch(5))),
            (read, Op::Rssi(ch(5))),
            (read, Op::Listen(ch(3))),
            (dwell(read), Op::Rssi(ch(3))),
        ]
    );
    let samples: Vec<_> = seen(&d)
        .into_iter()
        .filter(|(_, s)| s.starts_with("RssiSample"))
        .collect();
    assert_eq!(samples.len(), 2);
    assert!(
        samples.iter().all(|(_, s)| s.ends_with("dbm: -80 }")),
        "{samples:?}"
    );
}

/// The reading of the resting channel the core is given is the one taken
/// a dwell after the receiver last started there, not one of the receiver
/// as it runs, which can read a fixed level.
#[test]
fn a_home_reading_is_the_one_a_dwell_after_the_last_start() {
    let world = World::default();
    world.0.borrow_mut().stuck_after = Some(Duration::from_millis(5));
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(20), at_ms(40), at_ms(100)]);
    core.send.push(at_ms(10));
    core.then.push((at_ms(40), Action::Rssi(ch(3))));
    let mut d = driver(core, &world, Duration::ZERO);
    run_until(&mut d, &world, at_ms(100));
    let back = at_ms(10) + time_on_air(3, MIN_PREAMBLE_SYMBOLS);
    let kept = Kept {
        age: at_ms(40).since(dwell(back)),
        running: Some(at_ms(40).since(back)),
    };
    assert_eq!(
        world.0.borrow().handed,
        [(at_ms(40), ch(3), -80, Some(kept))]
    );
    assert!(seen(&d).contains(&(40_000, "RssiSample { channel: Channel(3), dbm: -80 }")));
    assert!(
        !world.ops().contains(&(at_ms(40), Op::Rssi(ch(3)))),
        "the running receiver is not read"
    );
}

/// A start during which a packet arrives keeps no reading of it: the
/// energy would be the packet's. The reading before stands.
#[test]
fn a_start_with_a_packet_keeps_the_reading_before() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(100), at_ms(200)]);
    core.send.push(at_ms(10));
    core.then.push((at_ms(100), Action::Rssi(ch(3))));
    let mut d = driver(core, &world, Duration::ZERO);
    let back = at_ms(10) + time_on_air(3, MIN_PREAMBLE_SYMBOLS);
    // Its preamble starts inside the dwell after the return home.
    let start = back + Duration::from_micros(300);
    let airtime = time_on_air(20, MIN_PREAMBLE_SYMBOLS);
    world.send(start + airtime, ch(3), &[5; 20]);
    run_until(&mut d, &world, at_ms(200));
    let handed = world.0.borrow().handed.clone();
    let (_, _, _, kept) = handed[0];
    assert_eq!(
        kept.map(|k| k.age),
        Some(at_ms(100).since(dwell(Instant::ZERO))),
        "the boot's reading"
    );
    assert!(!world.ops().contains(&(dwell(back), Op::Rssi(ch(3)))));
}

/// The readings the driver handed the core, as it told the radio.
type Handed = Vec<(Instant, Channel, i16, Option<Kept>)>;

/// The readings the driver hands the core when it asks for the resting
/// channel at each of `asks`, with no other radio work, and the radio's
/// operations.
fn home_readings(asks: &[Instant]) -> (Handed, Vec<(Instant, Op)>) {
    let world = World::default();
    let last = *asks.last().expect("one ask at least") + Duration::from_millis(10);
    let mut wakes = asks.to_vec();
    wakes.push(last);
    let mut core = Scripted::new(ch(3), &wakes);
    for &t in asks {
        core.then.push((t, Action::Rssi(ch(3))));
    }
    let mut d = driver(core, &world, Duration::ZERO);
    run_until(&mut d, &world, last);
    let handed = world.0.borrow().handed.clone();
    (handed, world.ops())
}

/// A reading of the resting channel asked for before the start's own is
/// due waits for it, rather than start the receiver again.
#[test]
fn a_home_reading_waits_for_the_starts_own() {
    let (handed, ops) = home_readings(&[Instant::from_micros(500)]);
    let kept = Kept {
        age: Duration::ZERO,
        running: Some(RSSI_DWELL),
    };
    assert_eq!(handed, [(dwell(Instant::ZERO), ch(3), -80, Some(kept))]);
    assert_eq!(
        ops,
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (dwell(Instant::ZERO), Op::Rssi(ch(3))),
        ]
    );
}

/// A kept reading stands for less than a round of the sweep, and for one
/// reading: past either, the receiver is started again and read a dwell
/// later, as on another channel.
#[test]
fn a_kept_reading_is_handed_once_and_not_too_old() {
    let boot = dwell(Instant::ZERO);
    let last_in_time = boot + KEPT_FOR - Duration::from_micros(1);
    let (handed, _) = home_readings(&[last_in_time]);
    assert_eq!(
        handed[0].3.map(|k| k.age),
        Some(KEPT_FOR - Duration::from_micros(1))
    );

    let stale = boot + KEPT_FOR;
    let again = stale + Duration::from_millis(10);
    let (handed, ops) = home_readings(&[stale, again]);
    assert_eq!(
        handed,
        [
            (dwell(stale), ch(3), -80, None),
            (dwell(again), ch(3), -80, None),
        ]
    );
    assert_eq!(
        ops,
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (boot, Op::Rssi(ch(3))),
            (stale, Op::Listen(ch(3))),
            (dwell(stale), Op::Rssi(ch(3))),
            (again, Op::Listen(ch(3))),
            (dwell(again), Op::Rssi(ch(3))),
        ]
    );
}

/// A packet that never ends holds a check for at most one longest frame.
#[test]
fn a_hold_is_bounded() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(50), at_ms(1000)]);
    core.check.push(at_ms(50));
    let mut d = driver(core, &world, Duration::ZERO);
    // A long-preamble packet still arriving well after the hold's bound.
    let bytes = [7u8; 40];
    let end = at_ms(700);
    world.0.borrow_mut().air.push_back(OnAir {
        start: at_ms(20),
        end,
        channel: ch(3),
        bytes: bytes.to_vec(),
        started: false,
    });
    run_until(&mut d, &world, at_ms(1000));
    assert_eq!(
        asked_ops(&world, ch(3))[1],
        (at_ms(50) + MAX_AIRTIME, Op::Lbt(ch(3)))
    );
    assert_eq!(world.0.borrow().lost, 1, "cut short by the check");
}

fn relay_config(position: Position) -> Config {
    Config {
        node: NodeFacts {
            position,
            ..NodeFacts::DEFAULT
        },
        numbers: Numbers {
            boot_listen: Duration::from_secs(1),
            ..Numbers::DEFAULT
        },
        switches: Switches {
            home_override: Some(ch(3)),
            ..Switches::DEFAULT
        },
    }
}

/// A relay through the loop: it boots on its home channel, takes a
/// neighbour's heartbeat into its table, sweeps the channels, sends its own
/// heartbeat, and delivers its application's message to itself.
#[test]
fn a_relay_runs_through_the_loop() {
    let world = World::default();
    let me = Position::from_degrees(50.45, 30.52);
    let relay = Boxed(Box::new(Node::new(relay_config(me), 7)));
    let my_id = relay.id();
    let mut d = driver(relay, &world, Duration::ZERO);
    d.app_mut().outgoing = Some((
        Outgoing {
            notify: false,
            dst_pos: me,
            dst_id: my_id,
            len: 5,
            tag: 0,
        },
        b"hello".to_vec(),
    ));
    // It sweeps at once, and rests on its home after the first reading.
    step(&mut d, &world);
    step(&mut d, &world);
    assert_eq!(
        world.ops().last().map(|o| o.1.clone()),
        Some(Op::Listen(ch(3)))
    );

    let other = Position::from_degrees(50.46, 30.52);
    let hb = Packet::Heartbeat(Heartbeat {
        sent: bark_proto::wire::sent_bits(ch(3)),
        role: HeartbeatRole::Relay,
        carried: false,
        home: ch(6),
        formats: bark_proto::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: None,
        id: bark_proto::NodeId([6; 6]),
        short: other.short(),
        section: None,
    });
    let mut buf = [0u8; MAX_FRAME];
    let len = hb.encode(&mut buf).expect("encodes");
    world.send(at_ms(500), ch(3), &buf[..len]);

    run_until(&mut d, &world, Instant::ZERO + Duration::from_secs(20));
    let relay = d.core();
    assert!(!relay.booting());
    assert!(
        relay.neighbours().any(|n| n.position == other),
        "the heartbeat reached the table"
    );
    let ops = world.ops();
    let sweeps = ops
        .iter()
        .filter(|(_, op)| matches!(op, Op::Rssi(_)))
        .count();
    assert!(sweeps > 13, "{sweeps} RSSI readings");
    let beats: Vec<_> = ops
        .iter()
        .filter_map(|(t, op)| match op {
            Op::Transmit(f) => match Packet::decode(f.payload()) {
                Ok(Packet::Heartbeat(h)) if h.position(me) == me => Some(*t),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert!(!beats.is_empty(), "no heartbeat sent: {ops:?}");
    // Every off-channel reading dwells before it is read.
    for w in ops.windows(2) {
        if let [(t0, Op::Listen(a)), (t1, Op::Rssi(b))] = w {
            if a == b && *a != ch(3) {
                assert_eq!(t1.since(*t0), RSSI_DWELL);
            }
        }
    }
    assert_eq!(d.stats().recoveries, 0);
    let (id, payload) = d.core().inbox().expect("its own message came back");
    assert_eq!(payload, b"hello");
    assert!(
        d.app()
            .messages
            .iter()
            .any(|e| matches!(e, AppEvent::Message { msg_id } if *msg_id == id)),
        "and was announced: {:?}",
        d.app().messages
    );
    assert!(d.app().outgoing.is_none(), "taken");
}

/// A radio whose every check reads busy is brought back as at boot once a
/// heartbeat was skipped on every channel, and not before.
#[test]
fn a_heartbeat_skipped_on_every_channel_brings_the_radio_back() {
    let world = World::default();
    let me = Position::from_degrees(50.45, 30.52);
    let relay = Boxed(Box::new(Node::new(relay_config(me), 7)));
    let mut d = Driver::new(
        relay,
        FakeRadio {
            world: world.clone(),
            cad_busy: true,
        },
        FakeClock {
            world: world.clone(),
            early: Duration::ZERO,
            fired_early: Default::default(),
        },
        TestApp::default(),
        10,
    );
    run_until(&mut d, &world, Instant::ZERO + Duration::from_secs(600));
    let ops = world.ops();
    let first = ops
        .iter()
        .position(|(_, op)| *op == Op::Recover)
        .expect("the radio was brought back");
    // Before it: three busy checks a heartbeat on every channel, no send.
    let checked: std::collections::BTreeSet<u8> = ops[..first]
        .iter()
        .filter_map(|(_, op)| match op {
            Op::Lbt(c) => Some(c.index()),
            _ => None,
        })
        .collect();
    assert_eq!(checked.len(), usize::from(bark_proto::CHANNELS));
    let checks = ops[..first]
        .iter()
        .filter(|(_, op)| matches!(op, Op::Lbt(_)))
        .count();
    assert!(
        checks >= 3 * usize::from(bark_proto::CHANNELS),
        "{checks} checks"
    );
    assert!(!ops[..first]
        .iter()
        .any(|(_, op)| matches!(op, Op::Transmit(_))));
    // Then it listens again, and counts afresh.
    assert!(
        matches!(ops[first + 1].1, Op::Listen(_)),
        "{:?}",
        ops[first + 1]
    );
    let recovered = ops.iter().filter(|(_, op)| *op == Op::Recover).count();
    assert_eq!(d.stats().recoveries as usize, recovered);
}

/// A script that sniffs from 10 ms to `until` on channel 3 and wakes at
/// `wakeups` besides.
fn sniffing(until: Instant, wakeups: &[Instant]) -> Scripted {
    let mut all = vec![at_ms(10)];
    all.extend_from_slice(wakeups);
    let mut core = Scripted::new(ch(3), &all);
    core.then.push((at_ms(10), Action::Sniff(until)));
    core
}

/// `Sniff` starts duty-cycled receive on the resting channel, and at its
/// end the radio listens again, without the core.
#[test]
fn a_sniff_runs_until_its_end() {
    let world = World::default();
    let mut d = driver(sniffing(at_ms(200), &[at_ms(500)]), &world, Duration::ZERO);
    run_until(&mut d, &world, at_ms(500));
    assert_eq!(
        asked_ops(&world, ch(3)),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (at_ms(10), Op::Sniff(ch(3))),
            (at_ms(200), Op::Listen(ch(3))),
        ]
    );
    assert_eq!(
        seen(&d),
        [(0, "boot"), (10_000, "wakeup"), (500_000, "wakeup")]
    );
    assert_eq!(d.stats().sniffs, 1);
}

/// The radio stops duty-cycled receive with each frame it catches; the
/// driver hands the frame to the core and starts the cycle again, so the
/// next frame is caught too.
#[test]
fn a_sniff_starts_again_after_each_frame() {
    let world = World::default();
    let mut d = driver(sniffing(at_ms(300), &[]), &world, Duration::ZERO);
    world.send(at_ms(50), ch(3), &[1]);
    world.send(at_ms(120), ch(3), &[2]);
    run_until(&mut d, &world, at_ms(300));
    assert_eq!(
        seen(&d),
        [
            (0, "boot"),
            (10_000, "wakeup"),
            (50_000, "rx 3 [1]"),
            (120_000, "rx 3 [2]")
        ]
    );
    assert_eq!(
        asked_ops(&world, ch(3)),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (at_ms(10), Op::Sniff(ch(3))),
            (at_ms(50), Op::Sniff(ch(3))),
            (at_ms(120), Op::Sniff(ch(3))),
            (at_ms(300), Op::Listen(ch(3))),
        ]
    );
    assert_eq!(world.0.borrow().lost, 0);
}

/// The core's next `Listen`, `Lbt`, `Rssi` or `Transmit` ends a sniff
/// before its end; the radio is carried out as ever and listens after.
#[test]
fn the_next_radio_action_ends_a_sniff() {
    let t = at_ms(100);
    let cad_done = t + CAD_TIME;
    let tx_done = t + time_on_air(3, MIN_PREAMBLE_SYMBOLS);
    let cases = [
        (
            Action::Lbt(ch(3)),
            vec![
                (t, Op::Lbt(ch(3))),
                (cad_done, Op::Listen(ch(3))),
                (dwell(cad_done), Op::Rssi(ch(3))),
            ],
        ),
        (
            Action::Transmit(frame(ch(5), b"out")),
            vec![
                (t, Op::Transmit(frame(ch(5), b"out"))),
                (tx_done, Op::Listen(ch(3))),
                (dwell(tx_done), Op::Rssi(ch(3))),
            ],
        ),
        (
            Action::Listen(ch(4)),
            vec![(t, Op::Listen(ch(4))), (dwell(t), Op::Rssi(ch(4)))],
        ),
        // On the resting channel, which a duty-cycled receiver kept no
        // reading of: listening, then the reading once it has settled.
        (
            Action::Rssi(ch(3)),
            vec![(t, Op::Listen(ch(3))), (dwell(t), Op::Rssi(ch(3)))],
        ),
    ];
    for (action, after) in cases {
        let world = World::default();
        let mut core = sniffing(at_ms(5000), &[t, at_ms(400)]);
        core.then.push((t, action));
        let mut d = driver(core, &world, Duration::ZERO);
        run_until(&mut d, &world, at_ms(400));
        let mut ops = vec![
            (Instant::ZERO, Op::Listen(ch(3))),
            (dwell(Instant::ZERO), Op::Rssi(ch(3))),
            (at_ms(10), Op::Sniff(ch(3))),
        ];
        ops.extend(after);
        assert_eq!(world.ops(), ops, "{action:?}");
    }
}

/// A sniff that ends while a packet arrives keeps the radio as it is
/// until the packet is over, so the packet is not cut short.
#[test]
fn a_sniff_ends_after_the_packet_under_way() {
    let world = World::default();
    let mut d = driver(sniffing(at_ms(200), &[at_ms(500)]), &world, Duration::ZERO);
    world.0.borrow_mut().air.push_back(OnAir {
        start: at_ms(180),
        end: at_ms(240),
        channel: ch(3),
        bytes: vec![7],
        started: false,
    });
    run_until(&mut d, &world, at_ms(500));
    assert!(seen(&d).contains(&(240_000, "rx 3 [7]")), "{:?}", seen(&d));
    assert_eq!(
        asked_ops(&world, ch(3)),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (at_ms(10), Op::Sniff(ch(3))),
            (at_ms(240), Op::Listen(ch(3))),
        ]
    );
}

/// A packet that begins in a window and never ends may leave the radio
/// stuck receiving: after the longest frame the cycle starts again.
#[test]
fn a_packet_that_never_ends_starts_the_cycle_again() {
    let world = World::default();
    let mut d = driver(sniffing(at_ms(5000), &[]), &world, Duration::ZERO);
    world.0.borrow_mut().air.push_back(OnAir {
        start: at_ms(20),
        end: at_ms(3000),
        channel: ch(3),
        bytes: vec![7],
        started: false,
    });
    run_until(&mut d, &world, at_ms(5000));
    assert_eq!(
        asked_ops(&world, ch(3)),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (at_ms(10), Op::Sniff(ch(3))),
            (at_ms(20) + MAX_AIRTIME, Op::Sniff(ch(3))),
            (at_ms(5000), Op::Listen(ch(3))),
        ]
    );
    assert_eq!(world.0.borrow().lost, 1);
}

/// A reception that fails starts the receiver again where it listens.
#[test]
fn a_failed_packet_starts_the_receiver_again() {
    let world = World::default();
    let mut d = driver(Scripted::new(ch(3), &[at_ms(1000)]), &world, Duration::ZERO);
    world.0.borrow_mut().air.push_back(OnAir {
        start: at_ms(20),
        end: at_ms(60),
        channel: ch(3),
        bytes: vec![],
        started: false,
    });
    run_until(&mut d, &world, at_ms(1000));
    assert_eq!(
        asked_ops(&world, ch(3)),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (at_ms(60), Op::Listen(ch(3))),
        ]
    );
    assert_eq!(d.stats().failed, 1);
}

/// So does a packet that begins while the radio listens and has not ended
/// after the longest frame.
#[test]
fn a_packet_that_never_ends_starts_the_receiver_again() {
    let world = World::default();
    let mut d = driver(Scripted::new(ch(3), &[at_ms(5000)]), &world, Duration::ZERO);
    world.0.borrow_mut().air.push_back(OnAir {
        start: at_ms(20),
        end: at_ms(3000),
        channel: ch(3),
        bytes: vec![7],
        started: false,
    });
    run_until(&mut d, &world, at_ms(5000));
    assert_eq!(
        asked_ops(&world, ch(3)),
        [
            (Instant::ZERO, Op::Listen(ch(3))),
            (at_ms(20) + MAX_AIRTIME, Op::Listen(ch(3))),
        ]
    );
    assert_eq!(world.0.borrow().lost, 1);
}

/// A check that ends a sniff while a packet arrives is held for it as
/// ever, and the loop waits, without spinning, until the hold's bound.
#[test]
fn a_check_that_ends_a_sniff_waits_for_the_packet() {
    let world = World::default();
    let mut core = sniffing(at_ms(5000), &[at_ms(50), at_ms(1000)]);
    core.check.push(at_ms(50));
    let mut d = driver(core, &world, Duration::ZERO);
    world.0.borrow_mut().air.push_back(OnAir {
        start: at_ms(20),
        end: at_ms(700),
        channel: ch(3),
        bytes: vec![7],
        started: false,
    });
    let mut steps = 0;
    while world.now() < at_ms(1000) {
        step(&mut d, &world);
        steps += 1;
        assert!(steps < 100, "the loop spins");
    }
    assert_eq!(
        asked_ops(&world, ch(3))[2],
        (at_ms(50) + MAX_AIRTIME, Op::Lbt(ch(3)))
    );
}

/// The power the application tells reaches the core right after the boot
/// wakeup, and again when it changes, once each time
/// (`docs/core-interface.md`, "Application").
#[test]
fn the_power_reaches_the_core_at_boot_and_at_each_change() {
    let world = World::default();
    let core = Scripted::new(ch(3), &[at_ms(100), at_ms(300)]);
    let mut d = driver(core, &world, Duration::ZERO);
    d.app_mut().power = Some(true);
    run_until(&mut d, &world, at_ms(100));
    d.app_mut().set_power(false);
    step(&mut d, &world);
    run_until(&mut d, &world, at_ms(300));
    assert_eq!(
        seen(&d),
        [
            (0, "boot"),
            (0, "Platform(Power { external: true })"),
            (100_000, "wakeup"),
            (100_000, "Platform(Power { external: false })"),
            (300_000, "wakeup")
        ]
    );
}

/// On battery the driver reads the battery at once and then once every
/// `BATTERY_EVERY`, and hands each reading to the node; on USB it reads
/// none (`docs/core-interface.md`, "Application").
#[test]
fn the_battery_reaches_the_core_once_a_minute_on_battery() {
    let world = World::default();
    let core = Scripted::new(ch(3), &[at_ms(1)]);
    let mut d = driver(core, &world, Duration::ZERO);
    d.app_mut().power = Some(true);
    d.app_mut().battery = Some(3900);
    run_until(&mut d, &world, at_ms(1));
    assert_eq!(d.app().battery_reads, 0, "none on USB");
    d.app_mut().set_power(false);
    run_until(&mut d, &world, at_ms(200_000));
    let readings: Vec<u64> = seen(&d)
        .iter()
        .filter(|(_, s)| *s == "battery 3900")
        .map(|(t, _)| *t)
        .collect();
    let every = bark_driver::BATTERY_EVERY.as_micros();
    assert_eq!(readings.len(), 4, "{:?}", seen(&d));
    for w in readings.windows(2) {
        assert_eq!(w[1] - w[0], every);
    }
}

/// A relay behind a box, as the firmware keeps one behind a static.
struct Boxed(Box<Node>);

impl core::ops::Deref for Boxed {
    type Target = Node;

    fn deref(&self) -> &Node {
        &self.0
    }
}

impl bark_driver::WithBattery for Boxed {
    // No battery is read in these tests.
    fn battery(&mut self, _: u16, _: Instant, _: &mut dyn FnMut(Action)) {}
}

impl Core for Boxed {
    fn handle(&mut self, event: Event<'_>, now: Instant, emit: &mut dyn FnMut(Action)) {
        self.0.handle(event, now, emit)
    }

    fn next_wakeup(&self) -> Option<Instant> {
        self.0.next_wakeup()
    }

    fn accepts_send(&self, now: Instant) -> bool {
        self.0.accepts_send(now)
    }

    fn inbox(&self) -> Option<(MsgId, &[u8])> {
        self.0.inbox()
    }

    fn inbox_len(&self) -> usize {
        self.0.inbox_len()
    }

    fn confirm(&mut self, msg_id: MsgId) -> bool {
        self.0.confirm(msg_id)
    }

    fn gps_tracks(&self) -> bool {
        self.0.gps_tracks()
    }

    fn fix_in_reach(&self, position: Position, now: Instant) -> bool {
        self.0.fix_in_reach(position, now)
    }

    fn offered(&self) -> Option<Image> {
        self.0.offered()
    }

    fn policy(&mut self, image: Image, takes: bool, now: Instant) {
        self.0.policy(image, takes, now)
    }
}

/// A relay set up as the firmware sets one up, in zeroed memory with
/// `Node::reset` (`bark-fw/src/node/boot.rs`), does what a new one does.
#[test]
fn a_relay_reset_in_zeroed_memory_is_a_new_one() {
    let config = relay_config(Position::from_degrees(50.45, 30.52));
    // SAFETY: all zero bytes are a valid `Node`; `bark-fw/src/node/boot.rs`
    // checks it when it is built.
    let mut zeroed = unsafe { Box::<Node>::new_zeroed().assume_init() };
    zeroed.reset(config, 7);
    let until = Instant::ZERO + Duration::from_secs(60);
    let run = |core: Boxed| {
        let world = World::default();
        let mut d = driver(core, &world, Duration::ZERO);
        run_until(&mut d, &world, until);
        world.ops()
    };
    let from_zeros = run(Boxed(zeroed));
    let fresh = run(Boxed(Box::new(Node::new(config, 7))));
    assert!(fresh.iter().any(|(_, op)| matches!(op, Op::Transmit(_))));
    assert_eq!(from_zeros, fresh);
}

/// The GPS follows the core (`docs/core-interface.md`, "Application"): a
/// search from a `Locate` until its end, ended by the first fix in reach and
/// by a `Locate` at or before now, and running all the time while the core
/// says it tracks; a fix beyond reach of every known relay is not handed, and
/// the core is told once that it has no fix.
#[test]
fn the_gps_follows_the_core() {
    let world = World::default();
    let wakeups = [at_ms(1), at_ms(10), at_ms(20), at_ms(30), at_ms(40)];
    let mut core = Scripted::new(ch(3), &wakeups);
    let here = Position::from_degrees(50.45, 30.52);
    let far = Position::from_degrees(51.45, 30.52);
    core.beyond.push(far);
    core.then.push((at_ms(1), Action::Locate(at_ms(500))));
    core.then.push((at_ms(20), Action::Locate(at_ms(500))));
    core.then.push((at_ms(30), Action::Locate(at_ms(30))));
    core.tracks_from = Some(at_ms(40));
    let mut d = driver(core, &world, Duration::ZERO);
    let fixes = |d: &TestDriver<Scripted>| {
        d.core()
            .seen
            .iter()
            .filter(|(_, s)| s.contains("Fix {"))
            .count()
    };
    let none = |d: &TestDriver<Scripted>| {
        d.core()
            .seen
            .iter()
            .filter(|(_, s)| s.contains("NoFix"))
            .count()
    };
    run_until(&mut d, &world, at_ms(1));
    assert_eq!(d.app().gps, [Gps::Rest, Gps::Search(at_ms(500))]);
    d.app_mut().push_report(fix(far, None));
    step(&mut d, &world);
    assert_eq!(fixes(&d), 0, "beyond reach");
    assert_eq!(none(&d), 1, "no fix");
    d.app_mut().push_report(fix(far, None));
    step(&mut d, &world);
    assert_eq!(none(&d), 1, "once, at the change");
    assert_eq!(d.app().gps.last(), Some(&Gps::Search(at_ms(500))));
    d.app_mut().push_report(fix(here, None));
    step(&mut d, &world);
    assert_eq!(fixes(&d), 1);
    assert_eq!(d.app().gps.last(), Some(&Gps::Rest), "the fix ends it");
    run_until(&mut d, &world, at_ms(20));
    assert_eq!(d.app().gps.last(), Some(&Gps::Search(at_ms(500))));
    run_until(&mut d, &world, at_ms(30));
    assert_eq!(d.app().gps.last(), Some(&Gps::Rest), "ended at once");
    run_until(&mut d, &world, at_ms(40));
    assert_eq!(d.app().gps.last(), Some(&Gps::Track));
    d.app_mut().push_report(fix(here, None));
    step(&mut d, &world);
    assert_eq!(fixes(&d), 2);
    assert_eq!(d.app().gps.last(), Some(&Gps::Track), "tracking goes on");
}

/// A fix as the board reports it once its satellites passed the C/N0
/// check.
fn fix(position: Position, time: Option<FixTime>) -> Report {
    Report::Fix(Checked { position, time })
}

/// The time of a fix is kept only once the fix is accepted, and as of the
/// instant its sentences were read, however much later that is (spec
/// "Position", Time).
#[test]
fn only_an_accepted_fix_gives_the_time() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(1), at_ms(10)]);
    let here = Position::from_degrees(50.45, 30.52);
    let far = Position::from_degrees(51.45, 30.52);
    core.beyond.push(far);
    let mut d = driver(core, &world, Duration::ZERO);
    run_until(&mut d, &world, at_ms(5));
    let read = |utc_s| FixTime {
        utc_s,
        at: at_ms(2),
    };
    d.app_mut().push_report(fix(far, Some(read(1_000))));
    step(&mut d, &world);
    assert_eq!(d.app().times, [], "a fix beyond every known relay");
    d.app_mut().push_report(fix(here, Some(read(2_000))));
    step(&mut d, &world);
    assert!(world.now() > at_ms(2));
    assert_eq!(d.app().times, [read(2_000)], "stamped at its read");
    d.app_mut().push_report(fix(here, None));
    step(&mut d, &world);
    assert_eq!(d.app().times.len(), 1, "a fix with no date gives none");
}

/// A node with no place accepts its first fix wherever it is, and its
/// time with it: it has no place to rebuild where its relays are from
/// (spec "Position", A node's place).
#[test]
fn a_node_with_no_place_takes_its_first_fix_s_time() {
    let world = World::default();
    let config = Config {
        node: NodeFacts {
            placed: false,
            ..relay_config(Position::from_degrees(50.45, 30.52)).node
        },
        ..relay_config(Position::from_degrees(50.45, 30.52))
    };
    let mut d = driver(
        Boxed(Box::new(Node::new(config, 7))),
        &world,
        Duration::ZERO,
    );
    run_until(&mut d, &world, Instant::ZERO + Duration::from_secs(2));
    let time = FixTime {
        utc_s: 1_800_000_000,
        at: world.now(),
    };
    d.app_mut()
        .push_report(fix(Position::from_degrees(-33.9, 151.2), Some(time)));
    run_until(&mut d, &world, Instant::ZERO + Duration::from_secs(3));
    assert_eq!(d.app().times, [time]);
}

/// A relay built with a place runs its GPS on external power: the place
/// is not a map point.
#[test]
fn a_placed_relay_on_usb_tracks() {
    let world = World::default();
    let me = Position::from_degrees(50.45, 30.52);
    let mut d = driver(
        Boxed(Box::new(Node::new(relay_config(me), 7))),
        &world,
        Duration::ZERO,
    );
    d.app_mut().power = Some(true);
    run_until(&mut d, &world, Instant::ZERO + Duration::from_secs(5));
    assert!(!d.core().on_map_point());
    assert_eq!(d.app().gps.last(), Some(&Gps::Track), "{:?}", d.app().gps);
}

/// The step that takes the reading of the receiver started at boot, a
/// dwell after it.
const BOOT_READING: u32 = 1;

/// Steps until the clock reaches `until`, at most `max`: a loop that never
/// waits takes steps without moving the clock and runs out of them.
fn run_bounded<C: bark_driver::WithBattery>(
    d: &mut TestDriver<C>,
    world: &World,
    until: Instant,
    max: u32,
) {
    let mut steps = 0;
    while world.now() < until {
        assert!(
            steps < max,
            "{max} steps and the clock still at {:?}",
            world.now()
        );
        step(d, world);
        steps += 1;
    }
}

/// An application always ready and giving nothing: the loop still waits
/// for its clock and radio, and asks the application again only after one
/// of them woke it (`docs/core-interface.md`, "Application").
#[test]
fn a_ready_that_gives_nothing_does_not_spin_the_loop() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(100), at_ms(200), at_ms(300)]);
    core.accepts = true;
    let mut d = driver(core, &world, Duration::ZERO);
    d.app_mut().eager = true;
    world.send(at_ms(150), ch(3), &[1, 2, 3]);
    // The boot, then per clock or radio event (six, the boot's reading
    // and the frame's start and end among them) one step and one for the
    // empty readiness.
    run_bounded(&mut d, &world, at_ms(300), 1 + 2 * 6);
    assert_eq!(
        seen(&d),
        [
            (0, "boot"),
            (100_000, "wakeup"),
            (150_000, "rx 3 [1, 2, 3]"),
            (200_000, "wakeup"),
            (300_000, "wakeup")
        ]
    );
    assert_eq!(
        d.app().readies,
        6,
        "after the boot and each event but the last"
    );
    assert_eq!(d.stats().empty_readies, 6);
}

/// A readiness for the application's own turn ends the step at once and
/// is no empty readiness; the next does the same, rather than waiting for
/// the clock or the radio (`docs/core-interface.md`, "Application").
#[test]
fn a_ready_for_the_application_itself_ends_the_step() {
    let world = World::default();
    let core = Scripted::new(ch(3), &[at_ms(100), at_ms(200)]);
    let mut d = driver(core, &world, Duration::ZERO);
    step(&mut d, &world);
    d.app_mut().own = true;
    for _ in 0..2 {
        d.app_mut().signal();
        step(&mut d, &world);
        assert_eq!(world.now(), Instant::ZERO, "not woken by the clock");
    }
    d.app_mut().own = false;
    run_bounded(&mut d, &world, at_ms(100), 1 + BOOT_READING);
    assert_eq!(seen(&d), [(0, "boot"), (100_000, "wakeup")]);
    assert_eq!(d.stats().own_readies, 2);
    assert_eq!(d.stats().empty_readies, 0);
}

/// A message the application has goes to the core at once, and so does
/// one that comes after an empty readiness, at the next step: the driver
/// offers before it waits (`docs/core-interface.md`, "Application").
#[test]
fn a_message_offered_goes_at_once() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(100), at_ms(200)]);
    core.accepts = true;
    let mut d = driver(core, &world, Duration::ZERO);
    step(&mut d, &world);
    d.app_mut().outgoing = Some((out(), vec![4, 5]));
    d.app_mut().signal();
    step(&mut d, &world);
    assert_eq!(d.app().outgoing, None, "taken");
    // Empty, then a message: it does not wait for the wakeup.
    d.app_mut().eager = true;
    step(&mut d, &world);
    d.app_mut().eager = false;
    d.app_mut().outgoing = Some((out(), vec![6]));
    step(&mut d, &world);
    assert_eq!(d.app().outgoing, None, "taken");
    assert_eq!(sends(&d), [0, 0]);
}

/// The application's message goes to the core with its notify bit as the
/// application set it (spec "Notices").
#[test]
fn a_message_offered_keeps_its_notify_bit() {
    for notify in [false, true] {
        let world = World::default();
        let mut core = Scripted::new(ch(3), &[at_ms(100)]);
        core.accepts = true;
        let mut d = driver(core, &world, Duration::ZERO);
        step(&mut d, &world);
        d.app_mut().outgoing = Some((Outgoing { notify, ..out() }, vec![4, 5]));
        d.app_mut().signal();
        step(&mut d, &world);
        let sent: Vec<&str> = seen(&d)
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| s.contains("Send"))
            .collect();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].contains(&format!("notify: {notify},")), "{sent:?}");
    }
}

/// What the application asks before the core's first step, that it takes
/// no messages, reaches the core with its first wakeup, before a message
/// of its own is offered or the radio is served (spec "Receiving DATA").
#[test]
fn the_application_s_first_word_reaches_the_core_before_any_work() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(100)]);
    core.accepts = true;
    let mut d = driver(core, &world, Duration::ZERO);
    d.app_mut().outgoing = Some((out(), vec![4, 5]));
    d.app_mut().push_request(Request::TakesMessages(false));
    step(&mut d, &world);
    let told: Vec<&str> = seen(&d).into_iter().map(|(_, s)| s).collect();
    assert_eq!(told.last(), Some(&"App(TakesMessages(false))"), "{told:?}");
    assert!(d.app().outgoing.is_some(), "not yet offered");
}

fn out() -> Outgoing {
    Outgoing {
        notify: false,
        dst_pos: Position::default(),
        dst_id: NodeId([7; 6]),
        len: 2,
        tag: 0,
    }
}

/// When the core took each message from the application.
fn sends(d: &TestDriver<Scripted>) -> Vec<u64> {
    seen(d)
        .into_iter()
        .filter(|(_, s)| s.contains("Send"))
        .map(|(t, _)| t)
        .collect()
}

/// A message queued with no signal goes at the next step, and one the
/// application holds while the core takes none goes at the step after the
/// one that lets the core take it; neither is a readiness.
#[test]
fn a_waiting_message_goes_without_a_signal() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(100), at_ms(200)]);
    core.accepts_from = Some(at_ms(100));
    let mut d = driver(core, &world, Duration::ZERO);
    step(&mut d, &world);
    // The core takes none until its wakeup at 100 ms.
    d.app_mut().outgoing = Some((out(), vec![6]));
    d.app_mut().signal();
    run_bounded(&mut d, &world, at_ms(100), 1 + BOOT_READING);
    step(&mut d, &world);
    assert_eq!(d.app().outgoing, None, "taken");
    // With no signal at all.
    d.app_mut().outgoing = Some((out(), vec![7]));
    step(&mut d, &world);
    assert_eq!(d.app().outgoing, None, "taken");
    assert_eq!(sends(&d), [100_000, 100_000]);
    assert_eq!(d.app().readies, 0);
    assert_eq!(d.stats().empty_readies, 0);
}

/// A signal with nothing behind it, and a power event that changed
/// nothing, end no wait: the loop waits for its clock as with an idle
/// application.
#[test]
fn a_signal_with_nothing_behind_it_is_no_readiness() {
    let world = World::default();
    let core = Scripted::new(ch(3), &[at_ms(100), at_ms(200)]);
    let mut d = driver(core, &world, Duration::ZERO);
    d.app_mut().power = Some(true);
    step(&mut d, &world);
    d.app_mut().signal();
    run_bounded(&mut d, &world, at_ms(100), 1 + BOOT_READING);
    d.app_mut().set_power(true);
    run_bounded(&mut d, &world, at_ms(200), 1);
    assert_eq!(
        seen(&d),
        [
            (0, "boot"),
            (0, "Platform(Power { external: true })"),
            (100_000, "wakeup"),
            (200_000, "wakeup")
        ]
    );
    assert_eq!(d.app().readies, 0);
    assert_eq!(d.stats().empty_readies, 0);
}

/// A reply that becomes due when the core hands the application a
/// message, as a home's to a fetch, goes at the next step, with no
/// signal and no write from the phone.
#[test]
fn a_reply_that_becomes_due_goes_without_a_signal() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(100), at_ms(200)]);
    core.accepts = true;
    let fetch = AppEvent::Message {
        msg_id: MsgId::of(Position::default(), NodeId::NONE, b"fetch"),
    };
    core.then.push((at_ms(100), Action::App(fetch)));
    let mut d = driver(core, &world, Duration::ZERO);
    d.app_mut().reply = Some((out(), vec![4, 5]));
    run_bounded(&mut d, &world, at_ms(100), 2 + BOOT_READING);
    step(&mut d, &world);
    assert_eq!(d.app().messages, [fetch]);
    assert_eq!(sends(&d), [100_000]);
    assert_eq!(d.app().readies, 0);
}

fn image() -> Image {
    Image {
        version: 8,
        blocks: 3,
        last: 5,
        key: 1,
    }
}

/// The core's update actions reach the application, and its answers
/// reach the core as commands (`docs/core-interface.md`, "Application").
#[test]
fn an_update_goes_between_the_core_and_the_application() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(500)]);
    let piece = Piece {
        block: 1,
        index: 9,
        bytes: [7; PIECE_BYTES],
    };
    let refused = Image { key: 2, ..image() };
    core.offers = vec![(at_ms(10), image()), (at_ms(10), refused)];
    core.then.push((at_ms(10), Action::Seek(image())));
    core.then.push((at_ms(10), Action::Gather(image())));
    core.then.push((at_ms(10), Action::StorePiece(piece)));
    let mut d = driver(core, &world, Duration::ZERO);
    run_until(&mut d, &world, at_ms(100));
    // The policy asked once of each image offered, and answered at the
    // step that left them offered.
    assert_eq!(d.app().offered, [image(), refused]);
    assert_eq!(d.core().answers, [(image(), true), (refused, false)]);
    let at = |s: &str| seen(&d).into_iter().find(|(_, x)| *x == s).map(|(t, _)| t);
    assert_eq!(at("policy 8 true"), at("wakeup"));
    assert_eq!(d.app().sought, [image()]);
    assert_eq!(d.app().gathered, [image()]);
    assert_eq!(d.app().pieces, [piece]);
    d.app_mut().push_told(UpdateStore::Gather {
        image: image(),
        held: 1,
    });
    d.app_mut().push_told(UpdateStore::Block {
        image: image(),
        index: 1,
        ok: true,
    });
    d.app_mut().push_told(UpdateStore::Holds(image()));
    step(&mut d, &world);
    let told: Vec<&str> = seen(&d)
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| s.starts_with("UpdateStore"))
        .collect();
    assert_eq!(
        told,
        [
            format!("UpdateStore(Gather {{ image: {:?}, held: 1 }})", image()),
            format!(
                "UpdateStore(Block {{ image: {:?}, index: 1, ok: true }})",
                image()
            ),
            format!("UpdateStore(Holds({:?}))", image()),
        ]
    );
}

/// The application's ask, of a neighbour or of who is in reach, and
/// whether it takes messages, reach the core as commands, and a neighbour's status the core hands reaches
/// the application (`docs/core-interface.md`, "Application").
#[test]
fn a_status_goes_between_the_core_and_the_application() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(500)]);
    let neighbour = NodeId([7; 6]);
    let status = bark_proto::status::Status {
        sleepy: true,
        version: 9,
        ..Default::default()
    };
    let told = AppEvent::Status {
        from: neighbour,
        status,
    };
    core.then.push((at_ms(10), Action::App(told)));
    let mut d = driver(core, &world, Duration::ZERO);
    run_until(&mut d, &world, at_ms(100));
    assert_eq!(d.app().messages, [told]);
    d.app_mut().push_request(Request::Ask(neighbour));
    d.app_mut().push_request(Request::Scan);
    d.app_mut().push_request(Request::TakesMessages(false));
    step(&mut d, &world);
    let asked: Vec<&str> = seen(&d)
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| s.starts_with("App"))
        .collect();
    assert_eq!(
        asked,
        [
            format!("App(Ask {{ neighbour: {neighbour:?} }})"),
            "App(Scan)".into(),
            "App(TakesMessages(false))".into()
        ]
    );
}

/// A piece frame goes with the bytes the application wrote into it; one
/// it could not fill is not sent, and still completes.
#[test]
fn a_piece_goes_filled_or_not_at_all() {
    let world = World::default();
    let mut core = Scripted::new(ch(3), &[at_ms(10), at_ms(500), at_ms(1000)]);
    let mut buf = [0u8; MAX_FRAME];
    let piece = Packet::Update(Update {
        version: 2,
        block: 1,
        index: 9,
        bytes: &[0; PIECE_BYTES],
    });
    let len = piece.encode(&mut buf).expect("it fits");
    let out = frame(ch(5), &buf[..len]);
    core.then.push((at_ms(10), Action::Serve(out)));
    core.then.push((at_ms(500), Action::Serve(out)));
    let mut d = driver(core, &world, Duration::ZERO);
    d.app_mut().fill = Some(0x5a);
    // The piece goes in the step that asks for it: up to its completion.
    while !seen(&d).iter().any(|(_, s)| *s == "tx done") {
        step(&mut d, &world);
    }
    let mut filled = out;
    filled.bytes[PIECE_HEADER_LEN..len].fill(0x5a);
    assert!(world
        .ops()
        .iter()
        .any(|(t, op)| *t == at_ms(10) && *op == Op::Transmit(filled)));
    d.app_mut().fill = None;
    run_until(&mut d, &world, at_ms(1000));
    assert!(!world.ops().iter().any(|(t, _)| *t == at_ms(500)));
    assert_eq!(d.stats().unserved, 1);
    assert_eq!(seen(&d).iter().filter(|(_, s)| *s == "tx done").count(), 2);
}
