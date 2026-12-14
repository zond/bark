//! The phone link's update (spec "Phone link", Updates from the phone):
//! the image staged as the app writes it, through the same [`Stager`] as
//! the console's, committed through [`super::commit`].
//!
//! Its internal flash, the record and the loader's state page, is written
//! through the MPSL's flash timeslots, between the BLE controller's radio
//! events, as the store writes (`store.rs`); its external flash, the
//! staged slot, with the executor free while the chip erases or programs,
//! as the mailbox writes (`ext_flash.rs`, `mailbox.rs`). The BLE task
//! awaits each piece's writes before it takes the phone's next request,
//! so the phone's pieces wait in the host's queue meanwhile.

use bark_image::boot::{swap_requested, StageError, Stager};
use bark_image::layout::{RECORD, STATE};
use bark_image::{Header, HEADER_LEN};
use bark_link::update::{Progress, Refusal, State};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;

use super::{Power, Refused};
use crate::ext_flash::Dfu;
use crate::store::SharedFlash;

const _: () = assert!(bark_link::update::HEADER_LEN == HEADER_LEN);
const _: () = assert!(bark_link::update::HASH_LEN == bark_image::HASH_LEN);

type Internal = crate::store::Part;

/// The stager of the node build.
type NodeStager = Stager<Internal, Internal, Dfu>;

/// The power the node last saw, from its loop (`node.rs`).
static POWER: Mutex<CriticalSectionRawMutex, core::cell::Cell<Power>> =
    Mutex::new(core::cell::Cell::new(Power {
        external: false,
        battery_mv: 0,
    }));

/// The node's side: the power after a step, the battery reading
/// calibrated as the core reads it.
pub fn note_power(power: Power) {
    POWER.lock(|p| p.set(power));
}

/// The power the node last saw.
pub fn power() -> Power {
    POWER.lock(|p| p.get())
}

/// Whether the phone's update holds the staged slot: an image staged or
/// committed, which the mesh's update leaves alone (`mesh.rs`).
static TAKEN: Mutex<CriticalSectionRawMutex, core::cell::Cell<bool>> =
    Mutex::new(core::cell::Cell::new(false));

/// See [`TAKEN`].
pub fn holds_slot() -> bool {
    TAKEN.lock(|t| t.get())
}

/// A reboot a phone asked for ([`Phone::reboot`]).
#[derive(Clone, Copy, Debug)]
pub struct Asked {
    /// The version it reboots into: its committed image, or the one running.
    pub version: u32,
    /// The loader swaps an image in at it, which needs the power for it.
    pub swaps: bool,
}

/// The reboot a phone asked for, from its answer: the node's loop
/// closes and reboots as for an image gathered over the mesh (`node.rs`,
/// spec "Phone link", Updates from the phone).
static ASKED: Mutex<CriticalSectionRawMutex, core::cell::Cell<Option<Asked>>> =
    Mutex::new(core::cell::Cell::new(None));

/// A reboot a phone asked for was dropped, as the power for its swap was
/// gone ([`reboot_dropped`]): Update reads it refused for the battery until
/// the phone asks again, though the power come back, as refused tells the
/// last ask's answer and the phone, back later, needs it.
static DROPPED: Mutex<CriticalSectionRawMutex, core::cell::Cell<bool>> =
    Mutex::new(core::cell::Cell::new(false));

/// See [`ASKED`].
pub fn reboot_asked() -> Option<Asked> {
    ASKED.lock(|a| a.get())
}

/// A phone's reboot was answered ([`Phone::reboot`]), before its link is
/// ended: the node takes no link from now on, and its loop takes it from
/// here. The close is asked of the core at once, which wakes the loop's
/// step; the loop asks again if it did not go in (`node.rs`, `publish`).
pub fn reboot_now(asked: Asked) {
    ASKED.lock(|a| a.set(Some(asked)));
    crate::ble::advertise_anew();
    super::mesh::ask_reboot(bark_proto::Reboot::Closing);
}

/// The power for the swap of the reboot a phone asked for went after the
/// answer: the ask is dropped, and the phone told when it links again.
pub fn reboot_dropped() {
    log::warn!("update: the reboot a phone asked for dropped: no swap on battery at or below the low level");
    ASKED.lock(|a| a.set(None));
    DROPPED.lock(|d| d.set(true));
    crate::ble::advertise_anew();
}

/// Whether an image is begun and not committed: what is dropped once no
/// paired phone has been linked for a while (`bark_fw_logic::abandoned`).
static BEGUN: Mutex<CriticalSectionRawMutex, core::cell::Cell<bool>> =
    Mutex::new(core::cell::Cell::new(false));

/// See [`BEGUN`].
pub fn begun() -> bool {
    BEGUN.lock(|b| b.get())
}

/// [`BEGUN`] or the paired phones' links changed: the wait for an image
/// left is looked at again (`ble.rs`, `abandoned`).
pub static CHANGED: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The update the phone link runs, kept across its connections, so that
/// a phone that loses the link goes on from the bytes held; an image
/// begun and left with no paired phone linked for the delivery TTL is
/// dropped ([`Phone::abandon`]).
pub struct Phone {
    internal: &'static SharedFlash,
    /// The NVMC's handle for reading the state page (`update::started`).
    flash: &'static super::Flash,
    staging: Option<NodeStager>,
    /// The image committed: the swap is asked for.
    committed: Option<Header>,
    refused: Option<Refusal>,
}

impl Phone {
    /// The update at boot: committed if a swap to a later image is still
    /// asked for, as when the node was committed and not rebooted, else
    /// idle. An image on trial reads as a swap asked for too, with its own
    /// header in the record: that one is running, and nothing is held.
    pub fn new(internal: &'static SharedFlash, flash: &'static super::Flash) -> Phone {
        let committed = match swap_requested(flash) {
            Ok(true) => bark_parts::update::recorded(flash)
                .filter(|h| h.version > super::BARK_IMAGE_VERSION),
            _ => None,
        };
        let phone = Phone {
            internal,
            flash,
            staging: None,
            committed,
            refused: None,
        };
        phone.publish();
        phone
    }

    /// Where the update stands, as the phone reads it.
    pub fn progress(&self) -> Progress {
        let (state, held, header) = match (&self.committed, &self.staging) {
            (Some(h), _) => (State::Committed, h.length, Some(*h)),
            (None, Some(s)) if s.next() == s.header().length => {
                (State::Staged, s.next(), Some(*s.header()))
            }
            (None, Some(s)) => (State::Receiving, s.next(), Some(*s.header())),
            (None, None) => (State::Idle, 0, None),
        };
        let dropped = DROPPED.lock(|d| d.get()).then_some(Refusal::Battery);
        Progress {
            state,
            refused: dropped.or(self.refused),
            held,
            version: header.map_or(0, |h| h.version),
            hash: header.map_or([0; bark_image::HASH_LEN], |h| h.hash),
        }
    }

    /// Begin staging the image `header` describes, forgetting any staged
    /// before only once the begin is taken: a begin refused changes
    /// nothing but the refusal, so that one phone's refused begin leaves
    /// another's upload as it was.
    pub async fn begin(&mut self, header: &[u8; HEADER_LEN]) -> Result<(), Refusal> {
        DROPPED.lock(|d| d.set(false));
        // The staged slot is on the external flash.
        if !crate::ext_flash::present() {
            log::warn!("update: begin refused=Flash: the external flash is absent");
            return Err(self.refuse(Refusal::Flash));
        }
        // A header refused costs the mesh's gather nothing.
        crate::at("verify");
        let admitted = match super::admit(header) {
            Ok(a) => a,
            Err(e) => {
                log::warn!("update: begin refused={:?}", e);
                return Err(self.refuse(refusal(Refused::Stage(e))));
            }
        };
        // A swap asked for, or an image on trial, which reads as one, holds
        // the slot: refused here, as the staging would refuse it, before
        // the mesh's task is asked, which takes no ask while an image is on
        // trial.
        if swap_requested(self.flash) == Ok(true) {
            log::warn!("update: begin refused=Busy: a swap is asked for");
            return Err(self.refuse(Refusal::Busy));
        }
        // The slot is the phone's from the mesh's forget until the staging
        // has begun or failed, so that no gather begins in it meanwhile.
        // While an image from a phone is staged the mesh gathers nothing,
        // so its forget leaves that image alone.
        TAKEN.lock(|t| t.set(true));
        if !super::mesh::yield_to_phone().await {
            self.publish();
            log::warn!("update: begin refused=Busy: an image from the mesh is being staged");
            return Err(self.refuse(Refusal::Busy));
        }
        let internal = self.internal;
        let part = |r| internal.part(r);
        crate::at("stage");
        let begun = super::stage(part(RECORD), part(STATE), Dfu, admitted).await;
        match begun {
            Ok(s) => {
                log::info!(
                    "update: receiving version={} length={} from the phone",
                    s.header().version,
                    s.header().length
                );
                // The image staged before is forgotten only now: the
                // start reads the state page, and may fail.
                self.staging = Some(s);
                self.refused = None;
                self.publish();
                Ok(())
            }
            Err(e) => {
                self.publish();
                log::warn!("update: begin refused={:?}", e);
                Err(self.refuse(refusal(Refused::Stage(e))))
            }
        }
    }

    /// Write a piece at `offset`; whether it was taken. A piece taken
    /// only where the bytes held end; any other is left, and the phone
    /// sends again from what it reads.
    pub async fn piece(&mut self, offset: u32, bytes: &[u8]) -> bool {
        let Some(s) = self.staging.as_mut() else {
            return false;
        };
        match s.write(offset, bytes).await {
            Ok(next) => {
                if next == s.header().length {
                    log::info!(
                        "update: staged version={}, all {} bytes held; commit next",
                        s.header().version,
                        next
                    );
                }
                true
            }
            Err(StageError::Offset { .. } | StageError::Chunk) => false,
            Err(e) => {
                log::error!("update: staging stopped={:?}", e);
                self.staging = None;
                self.publish();
                self.refuse(refusal(Refused::Stage(e)));
                false
            }
        }
    }

    /// Commit the image held ([`super::commit`]).
    pub async fn commit(&mut self) -> Result<(), Refusal> {
        DROPPED.lock(|d| d.set(false));
        let power = power();
        crate::at("commit");
        match super::commit(&mut self.staging, power).await {
            Ok(h) => {
                log::info!(
                    "update: committed version={} length={}: the loader swaps it in at the next boot",
                    h.version,
                    h.length
                );
                self.committed = Some(h);
                self.refused = None;
                self.publish();
                Ok(())
            }
            Err(e) => {
                log::warn!(
                    "update: commit refused={:?} usb={} battery_mv={}",
                    e,
                    power.external,
                    power.battery_mv
                );
                // A staging its check refused is gone, and the slot free.
                self.publish();
                Err(self.refuse(refusal(e)))
            }
        }
    }

    /// Whether the phone's reboot may go ahead ([`super::reboot_allowed`]),
    /// and what it is.
    pub fn reboot(&mut self) -> Result<Asked, Refusal> {
        DROPPED.lock(|d| d.set(false));
        let power = power();
        if super::reboot_allowed(self.flash, power) {
            // The image the node comes back on: the phone's committed one,
            // else one gathered over the mesh and staged, which the loader
            // swaps in as well, else the one it runs.
            let version = self
                .committed
                .map(|h| h.version)
                .or(super::mesh::staged())
                .unwrap_or(super::BARK_IMAGE_VERSION);
            log::info!("update: reboot into version {} asked by the phone", version);
            return Ok(Asked {
                version,
                swaps: swap_requested(self.flash) == Ok(true),
            });
        }
        log::warn!(
            "update: reboot refused=BatteryLow battery_mv={}: no swap on battery at or below the low level",
            power.battery_mv
        );
        Err(self.refuse(Refusal::Battery))
    }

    /// No paired phone has been linked for the delivery TTL: an image
    /// begun and not committed is dropped, so that the staged slot is the
    /// mesh's again. The record is left as it is: only a commit writes it.
    pub fn abandon(&mut self) {
        if let Some(s) = self.staging.take() {
            log::info!(
                "update: version {} dropped with {} of {} bytes held: no paired phone linked for {} s",
                s.header().version,
                s.next(),
                s.header().length,
                bark_fw_logic::abandoned::KEPT_US / 1_000_000
            );
        }
        self.publish();
    }

    /// The link closed: one line on where the update stands.
    pub fn link_closed(&self) {
        let p = self.progress();
        if p.state == State::Receiving {
            log::info!(
                "update: link closed with {} bytes of version {} held",
                p.held,
                p.version
            );
        }
    }

    fn publish(&self) {
        let taken = self.staging.is_some() || self.committed.is_some();
        TAKEN.lock(|t| t.set(taken));
        BEGUN.lock(|b| b.set(self.staging.is_some()));
        CHANGED.signal(());
    }

    fn refuse(&mut self, why: Refusal) -> Refusal {
        self.refused = Some(why);
        why
    }
}

/// The phone's word for a refusal.
fn refusal(e: Refused) -> Refusal {
    match e {
        Refused::Nothing => Refusal::Incomplete,
        Refused::BatteryLow => Refusal::Battery,
        Refused::Stage(e) => match e {
            StageError::Header(_) => Refusal::Header,
            StageError::Version { .. } => Refusal::Version,
            StageError::Signature(_) => Refusal::Signature,
            StageError::Busy => Refusal::Busy,
            StageError::Offset { .. } | StageError::Chunk | StageError::Incomplete { .. } => {
                Refusal::Incomplete
            }
            StageError::Hash | StageError::Table => Refusal::Hash,
            StageError::Flash(_) => Refusal::Flash,
        },
    }
}
