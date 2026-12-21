//! The update's task: its pass over the core's asks, the table sought,
//! the pieces to serve and the store, each part ending in an await, and
//! the gathered image staged once it is whole. Apart from what the radio's
//! task calls (`radio.rs`) and from the filling of pieces (`served.rs`),
//! which the pass only calls.

use core::sync::atomic::Ordering;

use bark_fw_logic::ask::Mark;
use bark_fw_logic::mesh::{self as logic, Kept, Unstaged};
use bark_image::boot::StageError;
use bark_image::ext_flash::POLL_US;
use bark_image::layout::{GIVEN_UP, RECORD, STATE};
use bark_image::pieces::{self, Begin, Poll, ProofError};
use bark_image::HEADER_LEN;
use bark_proto::update::Image;
use bark_proto::UpdateStore;
use embassy_futures::select::{select, select3};
use embassy_time::{Duration, Instant, Timer};

use super::served::{answer, running};
use super::{
    busy, forget_gathered, given_up, set_phase, staged, unusable, Phase, AHEAD, FORGET, GATHER,
    REFUSED, REQUESTS, SERVE, SOUGHT, STORE, USABLE, WAKE,
};
use crate::ext_flash::Dfu;
use crate::store::SharedFlash;
use crate::update::{Power, Refused, BARK_IMAGE_VERSION};
use bark_parts::update::BARK_SIGNING_KEYS;

/// Run the mesh's update for ever, once the running image is kept.
pub async fn run(flash: &'static crate::update::Flash, internal: &'static SharedFlash) -> ! {
    crate::build::update_flashes(flash, internal);
    crate::update::kept_for_mesh().await;
    if crate::ext_flash::with(|_| ()).is_none() {
        log::error!("update: no external flash; nothing gathered or served");
        unusable();
        core::future::pending::<()>().await;
    }
    work(flash, internal).await
}

/// Bytes of each of the table's pieces decoded between two awaits. A byte
/// of each of three pieces is nine products of a factor and a byte, each
/// two logarithms and a power, some 60 cycles by the 27 a logarithm took
/// on the chip (`bark_image::code`): 8.4 µs at 64 MHz. 16 bytes are some
/// 0.14 ms, with the factors worked out again for each part, within
/// `radio::STRETCH`.
const DECODED_AT_ONCE: usize = 16;

/// One step of the store: `None` without the chip.
fn step() -> Option<Result<Poll, bark_image::ext_flash::Error>> {
    crate::at(STORE.lock(|s| s.borrow().doing()));
    crate::ext_flash::with(|chip| STORE.lock(|s| s.borrow_mut().poll(chip)))
}

/// Failed blocks of one image after which the node says its blocks keep
/// failing. A failed block is gathered again, the store's one answer to a
/// failure; on one build the frames' and the slots' CRCs leave a block no
/// cause to fail, so one failure is taken for a fault and a second for
/// that answer not helping: pieces of another build under the same
/// version, which the mesh cannot tell apart
/// (spec "Updates over the mesh").
const KEEP_FAILING: u8 = 2;

/// How long a whole image waits before the power is read again for its
/// swap: as often as the battery is read on battery, so that each look
/// sees a new reading (`bark_driver::BATTERY_EVERY`).
const POWER_AGAIN: Duration = Duration::from_micros(bark_driver::BATTERY_EVERY.as_micros());

/// Tell the core, waiting for room.
async fn tell(r: UpdateStore) {
    REQUESTS.send(r).await;
}

/// What the task does with the table sought at one step.
enum Seeking {
    /// Nothing to do.
    Idle,
    /// A part was done; more follows.
    Again,
    /// The core sought it again.
    Sought(Image),
    /// It decoded and was checked.
    Checked(Image, Result<(), ProofError>),
}

/// One step of the table sought: a log of a seek, a part of its decoding,
/// or its check.
fn seeking() -> Seeking {
    SOUGHT.lock(|s| {
        let mut s = s.borrow_mut();
        let Some(image) = s.seek.image() else {
            return Seeking::Idle;
        };
        if let Some(i) = s.seek.unlogged() {
            return Seeking::Sought(i);
        }
        if s.table.complete() {
            crate::at("table");
            s.table.decode_part(DECODED_AT_ONCE);
            return Seeking::Again;
        }
        if s.seek.proven().is_some() || s.table.bytes().is_none() {
            return Seeking::Idle;
        }
        // The signature's check is one call into the library, some 45 ms
        // (`README.md`, "Work beside the radio").
        crate::at("verify");
        let checked = pieces::check_proof(&s.table, BARK_IMAGE_VERSION, &BARK_SIGNING_KEYS);
        s.seek.checked(checked.is_ok());
        if checked.is_err() {
            s.table.again();
        }
        Seeking::Checked(image, checked.map(drop))
    })
}

/// Why a staging of `e` did not end: a verdict on the image, or one cut
/// short.
fn unstaged(e: StageError) -> Unstaged {
    match e {
        e if e.verdict() => Unstaged::Image,
        StageError::Flash(_) => Unstaged::Flash,
        _ => Unstaged::Node,
    }
}

/// What the task gathers.
struct Gathering {
    /// The image the store gathers.
    image: Image,
    /// Blocks of it that failed their check.
    failed: u8,
    /// Its stagings the flash or the node's state cut short.
    unstaged: u8,
    /// Whole, when the power is next read for its swap.
    power_at: Option<Instant>,
}

impl Gathering {
    fn new(image: Image) -> Gathering {
        Gathering {
            image,
            failed: 0,
            unstaged: 0,
            power_at: None,
        }
    }
}

/// The blocks the store holds of the image it gathers, as the core is
/// told them: block 0 among them, held in RAM from the store's beginning
/// and in its head once its regions are cleared.
fn held() -> u64 {
    STORE.lock(|s| s.borrow().held()) | 1
}

async fn work(flash: &'static crate::update::Flash, internal: &'static SharedFlash) -> ! {
    let held_image = running(flash).await;
    embassy_futures::yield_now().await;
    match held_image {
        Some((image, hash)) => {
            // The hash's first bytes tell builds apart, which the mesh
            // names by version alone.
            log::info!(
                "update: holds version={} blocks={} key={} hash={:02x?}",
                image.version,
                image.blocks,
                image.key,
                hash
            );
            set_phase(Phase::Holds(image.version));
            tell(UpdateStore::Holds(image)).await;
        }
        None => set_phase(Phase::Idle),
    }
    // The hash's end, the line above and the store's opening, each a
    // stretch of its own.
    embassy_futures::yield_now().await;
    STORE.lock(|s| s.borrow_mut().reopen());
    while !STORE.lock(|s| s.borrow().opened()) {
        match step() {
            Some(Ok(Poll::Busy)) => Timer::after_micros(POLL_US.into()).await,
            Some(Ok(_)) => embassy_futures::yield_now().await,
            _ => {
                log::error!(
                    "update: the store's head could not be read; nothing gathered this boot"
                );
                unusable();
                break;
            }
        }
    }
    // A gather a reset left is told before any ask is taken, so that the
    // core and the store name one image from the start. A store that
    // could not open gathers none.
    let mut gather = match USABLE.load(Ordering::Relaxed) {
        true => kept_gather(flash).await,
        false => None,
    };
    if let (Some(s), Some(g)) = (
        logic::refused_wait_s(REFUSED.load(Ordering::Relaxed)),
        gather.as_mut(),
    ) {
        g.power_at = Some(Instant::now() + Duration::from_secs(s.into()));
        embassy_futures::yield_now().await;
        log::warn!(
            "update: version {} is not staged again for {} s, as the loader refused it",
            g.image.version,
            s
        );
    }
    if let Some(g) = gather.as_ref() {
        tell(UpdateStore::Gather {
            image: g.image,
            held: held(),
        })
        .await;
    }
    let mut pass = Pass {
        flash,
        internal,
        held: held_image.map(|(i, _)| i),
        gather,
        asked: None,
        forgetting: None,
        failing: Failing::default(),
    };
    // Each part of a pass ends in an await, so that none runs on into the
    // next within one poll (`README.md`, "Work beside the radio").
    loop {
        // The core's asks first, at every pass.
        let sought = seek_step().await;
        pass.gather_asked().await;
        pass.stage_whole().await;
        if let Some(asked) = SERVE.take() {
            answer(flash, asked).await;
        }
        pass.forget().await;
        pass.step_store(sought).await;
    }
}

/// What the task's loop keeps from one pass to the next.
struct Pass {
    flash: &'static crate::update::Flash,
    internal: &'static SharedFlash,
    /// The image the node runs, if it holds it to serve.
    held: Option<Image>,
    /// What the store gathers.
    gather: Option<Gathering>,
    /// The gather the core asked for last, not yet begun.
    asked: Option<Image>,
    /// An ask to forget the image gathered, taken and not yet answered,
    /// and whether an image was held.
    forgetting: Option<(Mark, bool)>,
    failing: Failing,
}

/// The store's flash failing: when it was last logged, and the failures
/// since, so that one that keeps failing logs a line at most every
/// [`bark_driver::FAULT_LOG_EVERY`], as the driver's faults do; and the
/// failed steps since the store last came to an outcome, which space the
/// next (`logic::store_again_s`), and when it is due.
#[derive(Default)]
struct Failing {
    logged: Option<Instant>,
    unlogged: u32,
    in_a_row: u32,
    again_at: Option<Instant>,
}

/// How often a store whose flash keeps failing is logged.
const FAULT_LOG_EVERY: Duration = Duration::from_micros(bark_driver::FAULT_LOG_EVERY.as_micros());

/// The table sought's step, and its log or its proof told the core:
/// whether it did anything.
async fn seek_step() -> bool {
    let sought = seeking();
    let stepped = !matches!(sought, Seeking::Idle);
    match sought {
        Seeking::Idle => {}
        Seeking::Again => embassy_futures::yield_now().await,
        Seeking::Sought(image) => {
            embassy_futures::yield_now().await;
            log::info!(
                "update: seeking version={} blocks={} key={}",
                image.version,
                image.blocks,
                image.key
            );
        }
        Seeking::Checked(image, checked) => {
            embassy_futures::yield_now().await;
            match checked {
                Ok(()) => log::info!("update: table of version {} proven", image.version),
                Err(e) => log::warn!(
                    "update: table of version {} not proven ({:?}); its seek ends",
                    image.version,
                    e
                ),
            }
            tell(UpdateStore::Proof {
                image,
                ok: checked.is_ok(),
            })
            .await;
        }
    }
    stepped
}

impl Pass {
    /// The phase with nothing gathered.
    fn idle(&self) -> Phase {
        match self.held {
            Some(i) => Phase::Holds(i.version),
            None => Phase::Idle,
        }
    }

    /// The core's ask to gather an image, answered or begun.
    async fn gather_asked(&mut self) {
        if let Some(i) = GATHER.try_take() {
            self.asked = Some(i);
        }
        let Some(i) = self.asked.take() else {
            return;
        };
        let store = self.gather.as_ref().map(|g| g.image);
        let proven = SOUGHT.lock(|s| s.borrow().seek.proven());
        match logic::gather(i, busy(self.flash), store, proven) {
            logic::Gather::NotNow(why) => log::info!(
                "update: table of version {} proven; not gathered now: {}",
                i.version,
                why.text()
            ),
            logic::Gather::NotProven => log::info!(
                "update: gather of version {} asked, table unproven; not answered",
                i.version
            ),
            logic::Gather::Older => log::warn!(
                "update: gather of version {} asked, a newer gathered; not answered",
                i.version
            ),
            logic::Gather::Gathers => {
                tell(UpdateStore::Gather {
                    image: i,
                    held: held(),
                })
                .await;
            }
            logic::Gather::Begin => {
                let begun =
                    STORE.lock(|st| SOUGHT.lock(|s| st.borrow_mut().begin(&s.borrow().table)));
                match begun {
                    // Not reached: the store opens before the loop, and
                    // one that could not is not used, nor offered to.
                    Begin::Opening => {}
                    Begin::Unfit => {
                        log::warn!("update: version {} does not fit the slot", i.version);
                        give_up(self.flash, self.internal, i.version, Unstaged::Image).await;
                    }
                    b => {
                        // The store holds the table now.
                        SOUGHT.lock(|s| s.borrow_mut().seek.begun());
                        AHEAD.lock(|a| a.borrow_mut().forget());
                        self.gather = Some(Gathering::new(i));
                        set_phase(gathering(&i));
                        // Told at once, so that the core gathers what
                        // the store does; the pieces handed while the
                        // store clears its regions are refused.
                        tell(UpdateStore::Gather {
                            image: i,
                            held: held(),
                        })
                        .await;
                        embassy_futures::yield_now().await;
                        log::info!(
                            "update: gathering version={} blocks={} ({:?})",
                            i.version,
                            i.blocks,
                            b
                        );
                    }
                }
            }
        }
        embassy_futures::yield_now().await;
    }

    /// The whole image staged, once the power allows its swap.
    async fn stage_whole(&mut self) {
        let whole = self
            .gather
            .as_ref()
            .filter(|_| STORE.lock(|s| s.borrow().whole()))
            .map(|g| (g.image, g.power_at));
        let Some((i, power_at)) = whole else {
            return;
        };
        let now = Instant::now();
        if power_at.is_none_or(|t| now >= t) {
            let power = crate::update::power();
            if crate::update::swap_allowed(power) {
                match install(self.internal, &i, power).await {
                    Ok(()) => {
                        // The store keeps the image until the reboot,
                        // which forgets it as no longer above the
                        // running one: the node holds it, and serves it.
                        self.gather = None;
                        set_phase(Phase::Staged(i.version));
                        tell(UpdateStore::Holds(i)).await;
                    }
                    Err(why) if why.gives_up() => {
                        self.gather = None;
                        forget_gathered();
                        set_phase(self.idle());
                        give_up(self.flash, self.internal, i.version, why).await;
                    }
                    Err(why) => {
                        // No verdict on the image: it stays whole in
                        // the store, and is staged again.
                        set_phase(gathering(&i));
                        let wait = self.gather.as_mut().map_or(0, |g| {
                            g.unstaged = g.unstaged.saturating_add(1);
                            let s = logic::staging_again_s(g.unstaged);
                            g.power_at = Some(Instant::now() + Duration::from_secs(s.into()));
                            s
                        });
                        embassy_futures::yield_now().await;
                        log::warn!(
                            "update: version {} not staged ({:?}); staged again in {} s",
                            i.version,
                            why,
                            wait
                        );
                    }
                }
            } else {
                if power_at.is_none() {
                    log::info!(
                        "update: version {} whole; waiting for the power a swap needs",
                        i.version
                    );
                }
                if let Some(g) = self.gather.as_mut() {
                    g.power_at = Some(now + POWER_AGAIN);
                }
            }
        }
        embassy_futures::yield_now().await;
    }

    /// An ask to forget the image gathered, taken; answered once the
    /// store has let go of the slot.
    async fn forget(&mut self) {
        if let Some((mark, ())) = FORGET.take() {
            if staged().is_some() {
                // The slot is the mesh's.
                FORGET.answer(mark, None);
            } else {
                let held = STORE.lock(|s| s.borrow().image().is_some());
                if held {
                    forget_gathered();
                    set_phase(self.idle());
                }
                // The core was told of the gather as the store began it,
                // and is told it ends: the version is not given up.
                if let Some(g) = self.gather.take() {
                    tell(UpdateStore::Dropped(g.image)).await;
                    embassy_futures::yield_now().await;
                    log::info!(
                        "update: version {} gathered no more: the staged slot is taken",
                        g.image.version
                    );
                }
                self.forgetting = Some((mark, held));
            }
        }
        if !STORE.lock(|s| s.borrow().busy()) {
            if let Some((mark, held)) = self.forgetting.take() {
                FORGET.answer(mark, Some(held));
            }
        }
    }

    /// One step of the store, and what it ended told; with nothing to do
    /// and nothing `sought` this pass, a wait for the next ask.
    async fn step_store(&mut self, sought: bool) {
        // A store that could not open is not stepped: it would fail again
        // each pass. One whose flash failed waits its turn, the rest of
        // the pass going on.
        let now = Instant::now();
        let waits = self.failing.again_at.is_some_and(|t| now < t);
        let stepped = (USABLE.load(Ordering::Relaxed) && !waits)
            .then(step)
            .flatten();
        let polled = match stepped {
            Some(Ok(p)) => {
                // An outcome, past every read back before it; a step
                // under way, `Busy` or `Again`, may be the erase or
                // program the next failure follows.
                if matches!(p, Poll::Decoded(_) | Poll::Failed(_) | Poll::Idle) {
                    self.failing.in_a_row = 0;
                }
                self.failing.again_at = None;
                p
            }
            Some(Err(e)) => {
                let f = &mut self.failing;
                f.in_a_row = f.in_a_row.saturating_add(1);
                let wait = logic::store_again_s(f.in_a_row);
                f.again_at = Some(now + Duration::from_secs(wait.into()));
                if f.logged.is_none_or(|t| now >= t + FAULT_LOG_EVERY) {
                    let unlogged = core::mem::take(&mut f.unlogged);
                    f.logged = Some(now);
                    embassy_futures::yield_now().await;
                    log::error!(
                        "update: the store's flash failed: {:?} ({} more since the last line); stepped again in {} s",
                        e,
                        unlogged,
                        wait
                    );
                } else {
                    f.unlogged = f.unlogged.saturating_add(1);
                }
                embassy_futures::yield_now().await;
                return;
            }
            None => Poll::Idle,
        };
        if let Some(more) = crate::build::update_stepped(|| STORE.lock(|s| s.borrow().decoding())) {
            more.await;
        }
        match (polled, self.gather.as_mut()) {
            (Poll::Again, _) => embassy_futures::yield_now().await,
            // A program of a part may end well before a page's typical
            // time, which is all the datasheet gives.
            (Poll::Busy, _) => Timer::after_micros(POLL_US.into()).await,
            (Poll::Decoded(b), Some(g)) => {
                let image = g.image;
                let p = gathering(&image);
                set_phase(p);
                let held = match p {
                    Phase::Gathering { held, .. } => held,
                    _ => 0,
                };
                // The line apart from the step.
                embassy_futures::yield_now().await;
                log::info!(
                    "update: block {} of version {} decoded and written, {} of {}",
                    b,
                    image.version,
                    held,
                    image.blocks
                );
                tell(UpdateStore::Block {
                    image,
                    index: b,
                    ok: true,
                })
                .await;
                embassy_futures::yield_now().await;
            }
            (Poll::Failed(b), Some(g)) => {
                let image = g.image;
                g.failed = g.failed.saturating_add(1);
                let failing = g.failed == KEEP_FAILING;
                embassy_futures::yield_now().await;
                log::warn!("update: block {} failed its check; gathered again", b);
                if failing {
                    embassy_futures::yield_now().await;
                    log::warn!(
                        "update: blocks of version {} keep failing their check: two builds under one number?",
                        image.version
                    );
                }
                tell(UpdateStore::Block {
                    image,
                    index: b,
                    ok: false,
                })
                .await;
                embassy_futures::yield_now().await;
            }
            // A block of no gather: nothing to tell.
            (Poll::Decoded(_) | Poll::Failed(_), None) => embassy_futures::yield_now().await,
            (Poll::Idle, _) => {
                // More of the table sought, or an ask, waits.
                let more = sought || GATHER.signaled() || self.asked.is_some();
                if more {
                    embassy_futures::yield_now().await;
                    return;
                }
                let power_at = self.gather.as_ref().and_then(|g| g.power_at);
                let due = match (power_at, self.failing.again_at) {
                    (Some(p), Some(a)) => Some(p.min(a)),
                    (p, a) => p.or(a),
                };
                let timer = async {
                    match due {
                        Some(t) => Timer::at(t).await,
                        None => core::future::pending().await,
                    }
                };
                select3(WAKE.wait(), select(SERVE.asked(), FORGET.asked()), timer).await;
            }
        }
    }
}

/// What a reset left in the store: gone on with if it is still wanted and
/// the table the store kept proves it again, the checks that cost nothing
/// first; else forgotten, as after the swap into it.
async fn kept_gather(flash: &crate::update::Flash) -> Option<Gathering> {
    let image = STORE.lock(|s| s.borrow().image())?;
    let gave_up = given_up(flash, image.version);
    let why = match logic::kept(image, BARK_IMAGE_VERSION, gave_up, busy(flash)) {
        Kept::Prove => {
            embassy_futures::yield_now().await;
            crate::at("verify");
            let proof = STORE.lock(|s| {
                let s = s.borrow();
                let table = s.table().ok_or(ProofError::Unread)?;
                pieces::check_proof(table, BARK_IMAGE_VERSION, &BARK_SIGNING_KEYS).map(drop)
            });
            embassy_futures::yield_now().await;
            match proof {
                Ok(()) => {
                    log::info!(
                        "update: going on gathering version={} blocks={}, its table proven again",
                        image.version,
                        image.blocks
                    );
                    set_phase(gathering(&image));
                    return Some(Gathering::new(image));
                }
                Err(e) => {
                    log::info!(
                        "update: version {} gathered before is not wanted (its table does not prove it: {:?}); forgotten",
                        image.version,
                        e
                    );
                    forget_gathered();
                    return None;
                }
            }
        }
        why => why,
    };
    log::info!(
        "update: version {} gathered before is not wanted ({}); forgotten",
        image.version,
        why.text()
    );
    forget_gathered();
    None
}

/// The phase of gathering `i`: the blocks decoded so far.
fn gathering(i: &Image) -> Phase {
    let held = STORE.lock(|s| s.borrow().decoded());
    Phase::Gathering {
        version: i.version,
        blocks: i.blocks,
        held,
    }
}

/// The image of `version` is wrong, `why`: kept in the page of versions
/// given up, which the policy takes no more, and the core told
/// (`UpdateStore::Rejected`).
async fn give_up(
    flash: &crate::update::Flash,
    internal: &'static SharedFlash,
    version: u32,
    why: Unstaged,
) {
    crate::at("give up");
    match bark_image::given_up::add_after(flash, internal.part(GIVEN_UP), version).await {
        Ok(()) => log::warn!(
            "update: version {} given up: never gathered again ({:?})",
            version,
            why
        ),
        Err(e) => log::error!("update: version {} not kept as given up: {:?}", version, e),
    }
    tell(UpdateStore::Rejected(version)).await;
}

/// The gathered image is whole: check its header and its bytes, record
/// it and ask for the swap, as the phone's update does (`update::commit`),
/// on the reading of the power that let it start.
async fn install(internal: &'static SharedFlash, i: &Image, power: Power) -> Result<(), Unstaged> {
    set_phase(Phase::Installing(i.version));
    let mut header = [0u8; HEADER_LEN];
    let at = STORE.lock(|s| s.borrow().header_at());
    let read = match at {
        Some(at) => crate::ext_flash::read(at, &mut header).await.is_ok(),
        None => false,
    };
    if !read {
        log::error!("update: version {} whole, its header unread", i.version);
        return Err(Unstaged::Flash);
    }
    // The commit is judged on the reading of the power that let the
    // staging start.
    let part = |r| internal.part(r);
    crate::at("stage");
    let written = bark_image::boot::Stager::written(
        part(RECORD),
        part(STATE),
        Dfu,
        &header,
        BARK_IMAGE_VERSION,
        &BARK_SIGNING_KEYS,
    )
    .await;
    let mut staging = match written {
        Ok(s) => Some(s),
        Err(e) => {
            log::error!("update: version {} refused={:?}", i.version, e);
            return Err(unstaged(e));
        }
    };
    crate::at("commit");
    match crate::update::commit(&mut staging, power).await {
        Ok(h) => {
            log::info!(
                "update: version={} length={} whole and checked; swapped in at the next boot",
                h.version,
                h.length
            );
            Ok(())
        }
        Err(e) => {
            log::error!("update: version {} refused={:?}", i.version, e);
            Err(match e {
                Refused::Stage(e) => unstaged(e),
                Refused::Nothing | Refused::BatteryLow => Unstaged::Node,
            })
        }
    }
}
