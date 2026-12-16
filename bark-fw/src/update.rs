//! The node's side of an update (`bark_parts::update`,
//! `docs/mesh-update-2026-10-25.md`): the running image confirms itself,
//! so that the loader keeps it, once the node has started if a person
//! staged it, and once the node has heard another node if it came over
//! the mesh ([`trial`]; spec "Updates over the mesh", the install). An
//! image is staged on the external flash through the phone link
//! ([`Phone`]; `ble/`) or gathered over the mesh (`mesh`).

use bark_parts::update as base;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::Timer;

pub use base::{
    admit, commit, fed, fed_by_loop, flash, reboot_allowed, stage, swap_allowed, watchdog, Flash,
    Power, Refused, BARK_IMAGE_VERSION,
};
use base::{Standing, HEARD_WITHIN};

/// What the image's trial tells the tasks that wait on it, one signal for
/// each waiter: the update over the mesh waits for the image to be kept,
/// [`trial`] for it to be on trial and then for a node heard.
struct Trial {
    kept_for_mesh: Signal<CriticalSectionRawMutex, ()>,
    on_trial: Signal<CriticalSectionRawMutex, ()>,
    heard: Signal<CriticalSectionRawMutex, ()>,
}

static TRIAL: Trial = Trial {
    kept_for_mesh: Signal::new(),
    on_trial: Signal::new(),
    heard: Signal::new(),
};

/// What [`started`] found.
#[derive(Clone, Copy)]
pub struct Boot {
    /// The length of the image a swap has just put in place, at its first
    /// boot, for the time the swap took (`tables.rs`).
    pub swapped: Option<u32>,
    /// A swap back has just put this image in place again.
    pub back: bool,
    /// A deaf bench image (`base::DEAF`) on the boot that swapped it in:
    /// the node drops every frame it receives.
    pub deaf: bool,
}

/// The node has started, its core set up and its radio up
/// (`base::started`): the image is kept, if a person staged it, or waits
/// for the node to hear another ([`trial`]), if it came over the mesh. It
/// runs before the phone link's controller starts.
pub fn started(flash: &Flash, loader: bool) -> Boot {
    let boot = base::started(flash, loader);
    if boot.refused {
        mesh::refused();
    }
    match boot.standing {
        Standing::Kept => kept(),
        Standing::OnTrial => TRIAL.on_trial.signal(()),
        Standing::Unconfirmed => mesh::never_runs(),
    }
    let deaf = boot.first && base::DEAF;
    if deaf {
        log::warn!("bench image: deaf to every frame until the next reset");
    }
    Boot {
        swapped: boot.swapped,
        back: boot.back,
        deaf,
    }
}

/// The image is kept: the watchdog is fed from now on, and the update over
/// the mesh starts, which must not ask for a swap while one is on trial.
fn kept() {
    base::kept();
    TRIAL.kept_for_mesh.signal(());
}

/// The update over the mesh waits for the image to be kept, so that it
/// asks for no swap while one is on trial.
async fn kept_for_mesh() {
    TRIAL.kept_for_mesh.wait().await
}

/// The core heard another node (`node.rs`).
pub fn heard() {
    TRIAL.heard.signal(());
}

/// An image gathered over the mesh, on trial: keep it once the core has
/// heard a node, through the MPSL's flash timeslots now that the phone
/// link may run; reset, for the loader to swap the previous image back,
/// if it hears none within [`HEARD_WITHIN`] of its start
/// (spec "Updates over the mesh", the install).
pub async fn trial(internal: &'static crate::store::SharedFlash) {
    use bark_image::layout::STATE;
    use embassy_futures::select::{select, Either};
    TRIAL.on_trial.wait().await;
    let deadline = embassy_time::Instant::from_micros(HEARD_WITHIN.as_micros());
    if let Either::Second(()) = select(TRIAL.heard.wait(), Timer::at(deadline)).await {
        log::warn!(
            "update: version {} heard no node within {} s; resetting so that the loader swaps the previous image back",
            BARK_IMAGE_VERSION,
            HEARD_WITHIN.as_secs()
        );
        reboot().await;
    }
    loop {
        let state = internal.part(STATE);
        match bark_image::boot::confirm(state).await {
            Ok(_) => {
                log::info!(
                    "update: version {} confirmed, a node heard {} s after its start",
                    BARK_IMAGE_VERSION,
                    embassy_time::Instant::now().as_secs()
                );
                kept();
                return;
            }
            // Again a second later, until the deadline.
            Err(e) => log::error!("update: confirming failed: {:?}", e),
        }
        if embassy_time::Instant::now() >= deadline {
            log::warn!(
                "update: version {} not confirmed in time; resetting",
                BARK_IMAGE_VERSION
            );
            reboot().await;
        }
        Timer::after_secs(1).await;
    }
}

/// Reset the chip, to let the loader swap, once the log has reached the
/// host.
pub async fn reboot() -> ! {
    base::reboot(&crate::LOGGER).await
}

/// [`reboot`] into a new image, what it keeps taken at `taken`: the mark
/// and the time since, left last before the reset (`bark_fw_logic::kept`).
pub async fn reboot_marked(taken: embassy_time::Instant) -> ! {
    base::reboot_then(&crate::LOGGER, || {
        let us = taken.elapsed().as_micros().min(u64::from(u32::MAX)) as u32;
        bark_parts::kept::write(bark_fw_logic::kept::Word::Mark, us);
    })
    .await
}

pub use phone::{
    begun, note_power, power, reboot_asked, reboot_dropped, reboot_now, Asked, Phone, CHANGED,
};

mod phone;

pub mod mesh;
