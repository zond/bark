//! The mailbox's index of its ring is a second copy of what the flash
//! holds (`mailbox/store.rs`, `Index`): this property test lets it stay. After
//! every random step, with ops still queued or not, the running mailbox's
//! answers are those of a mailbox built afresh from the same flash and the
//! same queue, and that one's are what reading every item gives. The
//! steps are arrivals, confirmations interleaved with arrivals and the
//! writer, fetches and their replies, some given back, changes of the
//! records, and flash ops the chip does not take, wholly or in part: the
//! running mailbox must agree again once the failure is reported and the
//! page it names read again (`Mailbox::op_done`, `Mailbox::relearn`).
//!
//! `DRIFT_SEEDS` sets how many runs of each, 100 by default, some 9 s;
//! `DRIFT_SEEDS=5000 cargo test --release -p bark-app-layer drift` runs
//! many more, some 3.5 minutes (2026-11-30, the bench's computer).

use std::format;
use std::string::String;
use std::vec::Vec;

use core::cell::RefCell;

use bark_link::phones::HomeKey;
use bark_proto::WireId;

use crate::flash_ring::{took, FlashRing, Op, Region, PAGE_LEN};
use crate::mailbox::{Arrival, Mailbox, Person, Ring, Search, Step, SLOT_LEN};
use crate::seal::{self, Came, Fetch, Form};
use crate::vectors::fixture;
use crate::MAX_PAYLOAD;

const PAGES: u32 = 4;
const SLOTS: u32 = PAGES * 16;
const TAGS: [u8; 4] = [0x11, 0x22, 0x33, 0x44];
const PLACES: usize = 3;
const STEPS: usize = 400;

#[derive(Clone)]
struct Ram(Vec<u8>);

impl Ram {
    /// Do `op`, or of it only its first `part` bytes, as a cut or a
    /// failure leaves it; an erase cut short leaves its first bytes
    /// erased.
    fn apply(&mut self, op: &Op, part: Option<usize>) {
        match *op {
            Op::Erase { offset } => {
                let o = offset as usize;
                let n = part.unwrap_or(PAGE_LEN as usize).min(PAGE_LEN as usize);
                self.0[o..o + n].fill(0xff);
            }
            Op::Write { offset, .. } => {
                let d = op.data();
                let n = part.unwrap_or(d.len()).min(d.len());
                for (i, b) in d[..n].iter().enumerate() {
                    self.0[offset as usize + i] &= b;
                }
            }
        }
    }

    fn erased() -> RefCell<Ram> {
        RefCell::new(Ram(std::vec![0xff; (PAGES * PAGE_LEN) as usize]))
    }
}

impl Region for &RefCell<Ram> {
    fn pages(&self) -> u32 {
        self.borrow().0.len() as u32 / PAGE_LEN
    }
    fn read(&self, offset: u32, out: &mut [u8]) {
        let o = offset as usize;
        out.copy_from_slice(&self.borrow().0[o..o + out.len()]);
    }
}

impl Region for &Ram {
    fn pages(&self) -> u32 {
        self.0.len() as u32 / PAGE_LEN
    }
    fn read(&self, offset: u32, out: &mut [u8]) {
        let o = offset as usize;
        out.copy_from_slice(&self.0[o..o + out.len()]);
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

type Live<'a> = Mailbox<FlashRing<&'a RefCell<Ram>>>;

/// One run: the mailbox, its flash, and the random choices.
struct Run<'a> {
    m: Live<'a>,
    flash: &'a RefCell<Ram>,
    r: Rng,
    /// Percent of ops the chip fails at, in part or wholly.
    faults: u64,
    log: Vec<String>,
}

impl Run<'_> {
    /// The writer: one queued op done, and how it went reported. A fault
    /// leaves none, or a part, of what the op asks; the mailbox learns of it
    /// by reading it back (`flash_ring::took`), and reads a failed erase's
    /// page again at once, as the firmware's writer does between its ops.
    fn one(&mut self) -> bool {
        let Some(op) = self.m.ring().op() else {
            return false;
        };
        let part = self.r.chance(self.faults).then(|| match op {
            Op::Erase { .. } => self.r.below(u64::from(PAGE_LEN)) as usize,
            Op::Write { len, .. } => self.r.below(u64::from(len)) as usize,
        });
        self.flash.borrow_mut().apply(&op, part);
        let (offset, len) = match op {
            Op::Erase { offset } => (offset, PAGE_LEN as usize),
            Op::Write { offset, len, .. } => (offset, usize::from(len)),
        };
        let o = offset as usize;
        let read = self.flash.borrow().0[o..o + len].to_vec();
        let ok = took(&op, &read);
        if !ok {
            FAILED.with(|f| f.set(f.get() + 1));
        }
        if part.is_some() {
            self.log
                .push(format!("  op {op:?} at {offset} cut at {part:?}: ok={ok}"));
        }
        self.m.op_done(ok);
        while self.m.relearn() {}
        true
    }

    fn all(&mut self) {
        while self.one() {}
    }

    /// An arrival, offered again until the mailbox holds it: an item whose
    /// write failed is not confirmed to the core, which keeps it, and the
    /// mailbox of the next boot is offered it again.
    fn arrive(&mut self, id: u32, p: &[u8]) {
        for _ in 0..8 {
            let a = self.m.arrive(WireId(id), p);
            self.log.push(format!(
                "arrive id={id} tag={:02x} form={} -> {a:?}",
                p[1],
                p[0] & 0xf
            ));
            match a {
                Arrival::Kept(n) => {
                    self.all();
                    if self.m.holds(n) {
                        return;
                    }
                }
                Arrival::Busy => self.all(),
                _ => return,
            }
        }
    }

    fn ctx(&self) -> String {
        self.log.join("\n")
    }

    /// The running mailbox against one built afresh from the flash with
    /// the same ops queued, and that one against reading every item.
    fn compare(&self) {
        assert_eq!(self.m.ring().lost(), 0, "lost ops\n{}", self.ctx());
        let snap = self.flash.borrow().clone();
        let mut ring = FlashRing::open(&snap);
        for op in self.m.ring().queued() {
            match op {
                Op::Erase { offset } => ring.erase(offset / PAGE_LEN),
                Op::Write { offset, len, bytes } => {
                    let slot = offset / SLOT_LEN as u32;
                    match usize::from(len) == SLOT_LEN {
                        true => ring.write(slot, &bytes),
                        false => ring.clear(slot, offset as usize % SLOT_LEN, !bytes[0]),
                    }
                }
            }
        }
        let mut fresh = Mailbox::new(ring, fixture().home.node);
        for i in 0..PLACES {
            fresh.set_person(i, self.m.person(i));
        }
        let m = &self.m;
        let ctx = || self.ctx();
        assert_eq!(m.newest(), fresh.newest(), "newest\n{}", ctx());
        assert_eq!(m.oldest(), fresh.oldest(), "oldest\n{}", ctx());
        for n in 1..=m.newest() {
            assert_eq!(m.holds(n), fresh.holds(n), "holds {n}\n{}", ctx());
        }
        let truth = Truth::of(&fresh);
        assert_eq!(fresh.oldest(), truth.oldest(), "oldest's truth\n{}", ctx());
        for i in 0..PLACES {
            let Some(p) = m.person(i) else { continue };
            let built = fresh.unread_count(i);
            assert_eq!(built, truth.unread(&p), "fresh vs truth of {i}\n{}", ctx());
            assert_eq!(
                m.unread_count(i),
                built,
                "live vs fresh of {i} {p:?}\n{}",
                ctx()
            );
            assert_eq!(
                head(m, m.search_of(i, None)),
                head(&fresh, fresh.search_of(i, None)),
                "head of {i}\n{}",
                ctx()
            );
        }
        // Marks a fetch confirmed are in the index at once, and on the flash
        // or in its queue once none waits for room.
        if !m.marks_waiting() {
            for i in 0..PLACES {
                assert_eq!(
                    m.marked_count(i),
                    fresh.marked_count(i),
                    "marks of {i}\n{}",
                    ctx()
                );
            }
        }
        let counts = (0..PLACES).map(|i| m.unread_count(i)).collect::<Vec<_>>();
        if let Some(all) = m.counts() {
            assert_eq!(&all[..PLACES], &counts[..], "counts\n{}", ctx());
        }
        for t in TAGS {
            let guest = Some(Search::new(t, 0, None));
            assert_eq!(head(m, guest), head(&fresh, guest), "guest {t}\n{}", ctx());
        }
    }

    /// A fetch at the running mailbox and at a fresh one: their summaries
    /// say the same counts, unless it confirms what came of the round
    /// before, which the fresh one, as after a reboot, has forgotten.
    fn fetch(&mut self, i: usize, key: [u8; 32], sent: u32) {
        self.all();
        let snap = self.flash.borrow().clone();
        let mut fresh = Mailbox::new(FlashRing::open(&snap), fixture().home.node);
        for j in 0..PLACES {
            fresh.set_person(j, self.m.person(j));
        }
        let came = match self.r.chance(50) {
            true => Came {
                round: sent - 1,
                places: self.r.next() as u32,
            },
            false => Came::NONE,
        };
        self.log.push(format!("  saying {came:?}"));
        let f = Fetch {
            sent,
            address: fixture().away,
            recipient: 9,
            came,
            command: None,
        }
        .seal(&key, fixture().home.node, 7);
        let a = self.m.arrive(WireId(0xdead_0000 + sent), &f);
        let b = fresh.arrive(WireId(0xdead_0000 + sent), &f);
        assert_eq!(a, b, "arrival of fetch\n{}", self.ctx());
        let x = summary(&mut self.m, i, &key, sent);
        let y = summary(&mut fresh, i, &key, sent);
        if let (Some(x), Some(y), Came::NONE) = (x, y, came) {
            assert_eq!(
                (x.items, x.remaining),
                (y.items, y.remaining),
                "summary\n{}",
                self.ctx()
            );
        }
    }
}

/// Person `i`'s summary of the round `sent`, from replies handed in turn.
fn summary<R: Ring>(
    m: &mut Mailbox<R>,
    i: usize,
    key: &[u8; 32],
    sent: u32,
) -> Option<crate::command::Summary> {
    let mut o = [0u8; MAX_PAYLOAD];
    for _ in 0..PLACES * 40 {
        if let Some(x) = m.next(&mut o) {
            if x.person == i && x.number == 0 {
                return seal::open_summary(key, sent, &o[..x.len]).ok();
            }
        }
    }
    None
}

/// What reading every item of a mailbox's flash gives.
struct Truth {
    /// Each number the ring holds, with its recipient tag.
    items: Vec<(u32, Option<u8>)>,
}

impl Truth {
    fn of<R: Ring>(m: &Mailbox<R>) -> Truth {
        let lowest = m.newest().saturating_sub(SLOTS - 1).max(1);
        let mut b = [0u8; MAX_PAYLOAD];
        let items = (lowest..=m.newest())
            .filter_map(|n| {
                let l = m.item(n, &mut b)?;
                Some((n, b[..l].get(seal::RECIPIENT_AT).copied()))
            })
            .collect();
        Truth { items }
    }

    fn oldest(&self) -> u32 {
        self.items.first().map_or(0, |i| i.0)
    }

    fn unread(&self, p: &Person) -> u32 {
        let Some(tag) = p.tag else { return 0 };
        self.items
            .iter()
            .filter(|i| i.0 > p.read && i.1 == Some(tag))
            .count() as u32
    }
}

fn head<R: Ring>(m: &Mailbox<R>, s: Option<Search>) -> Option<(u32, u32)> {
    let mut s = s?;
    let mut out = [0u8; MAX_PAYLOAD];
    loop {
        match m.search(&mut s, &mut out) {
            Step::Done(f) => return f.map(|f| (f.number, f.msg_id.0)),
            Step::Going => {}
            Step::Waiting => panic!("a search writes nothing"),
        }
    }
}

fn payload(r: &mut Rng, i: u32) -> Vec<u8> {
    let tag = TAGS[r.below(4) as usize];
    let form = match r.below(10) {
        0 => Form::Summary,
        _ => Form::Boxed,
    };
    let len = 2 + r.below(40) as usize;
    let mut b = std::vec![0u8; len];
    b[0] = form.format();
    b[1] = tag;
    for (k, x) in b[2..].iter_mut().enumerate() {
        *x = (i as u8).wrapping_add(k as u8);
    }
    b
}

fn keys() -> [[u8; 32]; 2] {
    let f = fixture();
    [f.alice.mailbox, f.bob.mailbox]
}

fn run(seed: u64, faults: u64) {
    let flash = Ram::erased();
    let mut t = Run {
        m: Mailbox::new(FlashRing::open(&flash), fixture().home.node),
        flash: &flash,
        r: Rng(seed | 1),
        faults,
        log: Vec::new(),
    };
    let mut number = 0u16;
    let mut sent = [0u32; 2];
    let mut id = 0u32;
    for step in 0..STEPS {
        t.log.push(format!("step {step}"));
        match t.r.below(100) {
            0..=44 => {
                id += 1;
                let p = payload(&mut t.r, id);
                t.arrive(id, &p);
            }
            45..=59 => confirm(&mut t, &mut id),
            60..=69 => {
                let i = t.r.below(2) as usize;
                let Some(key) = t.m.person(i).and_then(|p| p.key.home()) else {
                    continue;
                };
                sent[i] += 1;
                t.log.push(format!("fetch by {i} sent={}", sent[i]));
                t.fetch(i, key, sent[i]);
                // Some replies handed, some given back.
                let mut out = [0u8; MAX_PAYLOAD];
                for _ in 0..t.r.below(40) {
                    let Some(o) = t.m.next(&mut out) else { break };
                    if t.r.chance(20) {
                        t.log.push(format!("given back {}", o.number));
                        t.m.given_back(o.msg_id);
                    }
                    if t.r.chance(50) {
                        t.one();
                    }
                    t.compare();
                }
            }
            70..=84 => {
                let i = t.r.below(PLACES as u64) as usize;
                let tag = (!t.r.chance(15)).then(|| TAGS[t.r.below(4) as usize]);
                let key = match (i, t.r.below(3)) {
                    (0 | 1, 0 | 1) => HomeKey::Home(keys()[i]),
                    _ => HomeKey::None,
                };
                let new = match (t.r.below(4), t.m.person(i)) {
                    (0, _) => None,
                    (1, Some(p)) => Some(Person { tag, ..p }),
                    (2, Some(p)) => Some(Person { key, ..p }),
                    _ => {
                        number += 1;
                        Some(Person {
                            number,
                            tag,
                            key,
                            from: t.m.newest(),
                            read: 0,
                            last_fetch: if i < 2 { sent[i] } else { 0 },
                            owner: false,
                        })
                    }
                };
                t.log.push(format!("set_person {i} {new:?}"));
                t.m.set_person(i, new);
            }
            _ => {
                // The node's loop counts, one record a step.
                while t.m.counts().is_none() {}
                t.log.push("counted".into());
            }
        }
        t.compare();
        if t.r.chance(30) {
            t.all();
            t.compare();
        }
    }
}

/// A confirmation of a random item of a random person's, the search
/// and the marks interleaved with arrivals and the writer.
fn confirm(t: &mut Run<'_>, id: &mut u32) {
    let i = t.r.below(PLACES as u64) as usize;
    let Some(p) = t.m.person(i) else { return };
    let Some(tag) = p.tag else { return };
    let newest = t.m.newest();
    let lowest = newest.saturating_sub(SLOTS - 1).max(1);
    let mut b = [0u8; MAX_PAYLOAD];
    let picks: Vec<WireId> = (lowest.max(p.read + 1)..=newest)
        .filter_map(|n| {
            let (mid, l) = t.m.message(n, &mut b)?;
            (l >= 2 && b[1] == tag).then_some(mid)
        })
        .collect();
    if picks.is_empty() {
        return;
    }
    let mid = picks[t.r.below(picks.len() as u64) as usize];
    let Some(mut s) = t.m.search_of(i, Some(mid)) else {
        return;
    };
    let mut out = [0u8; MAX_PAYLOAD];
    let found = loop {
        match t.m.search(&mut s, &mut out) {
            Step::Done(f) => break f,
            Step::Going => {}
            Step::Waiting => panic!("a search writes nothing"),
        }
        if t.r.chance(10) {
            *id += 1;
            let p = payload(&mut t.r, *id);
            t.arrive(*id, &p);
        }
    };
    let Some(f) = found else {
        t.log.push(format!("confirm {i} id={:x}: not found", mid.0));
        return;
    };
    let Some(mut c) = t.m.confirming(&s, f.number) else {
        t.log.push(format!("confirm {i} n={}: refused", f.number));
        return;
    };
    loop {
        match t.m.clear(&mut c) {
            Step::Done(()) => break,
            Step::Going => {
                if t.r.chance(20) {
                    *id += 1;
                    let p = payload(&mut t.r, *id);
                    t.arrive(*id, &p);
                }
                if t.r.chance(30) {
                    t.one();
                }
                t.compare();
            }
            Step::Waiting => {
                t.one();
            }
        }
    }
    let moved = t.m.confirm_read(c);
    t.log
        .push(format!("confirm {i} n={} moved={moved}", f.number));
}

std::thread_local! {
    /// Ops the flash did not take, over the runs on this thread.
    static FAILED: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

fn seeds() -> u64 {
    std::env::var("DRIFT_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(100)
}

fn each_seed(faults: u64) {
    FAILED.with(|f| f.set(0));
    for seed in 1..=seeds() {
        if let Err(e) = std::panic::catch_unwind(|| run(seed, faults)) {
            std::println!("seed {seed} with {faults} % faults drifted");
            std::panic::resume_unwind(e);
        }
    }
    let failed = FAILED.with(|f| f.get());
    std::println!("{} runs at {faults} % faults: {failed} ops failed", seeds());
    assert_eq!(failed > 0, faults > 0);
}

#[test]
fn the_index_never_drifts() {
    each_seed(0);
}

#[test]
fn the_index_is_true_again_after_each_failed_op() {
    each_seed(5);
}

/// A ring of another size leaves whole slots from another lap in place:
/// none is an item of the current lap (roadmap's review of D257).
#[test]
fn a_ring_of_another_size_leaves_no_item() {
    let big = RefCell::new(Ram(std::vec![0xff; (8 * PAGE_LEN) as usize]));
    let mut m = Mailbox::new(FlashRing::open(&big), fixture().home.node);
    for i in 1..=150u32 {
        let p = std::vec![Form::Boxed.format(), 0x11, i as u8];
        assert_eq!(m.arrive(WireId(i), &p), Arrival::Kept(i));
        while let Some(op) = m.ring().op() {
            big.borrow_mut().apply(&op, None);
            m.op_done(true);
        }
    }
    let small = Ram(big.borrow().0[..(4 * PAGE_LEN) as usize].to_vec());
    let mut s = Mailbox::new(FlashRing::open(&small), fixture().home.node);
    let p = Person {
        number: 1,
        tag: Some(0x11),
        ..Person::default()
    };
    s.set_person(0, Some(p));
    let truth = Truth::of(&s);
    assert_eq!(s.unread_count(0), truth.unread(&p));
    assert_eq!(s.oldest(), truth.oldest());
    let mut b = [0u8; MAX_PAYLOAD];
    assert!(s.oldest() == 0 || s.message(s.oldest(), &mut b).is_some());
}
