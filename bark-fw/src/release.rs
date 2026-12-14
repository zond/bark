//! What a node that is no bench build has at the places the bench build
//! adds to it (`bench.rs`): the node's own radio and application, and
//! nothing at the rest.

use core::future::Future;

use embassy_nrf::interrupt::typelevel::{Handler, Interrupt};

use crate::Task;

/// The nodes' sync word.
pub const SYNC_WORD: u16 = bark_parts::radio::SYNC_WORD;

/// The log's ring, bytes.
pub const LOG_RING: usize = bark_parts::usb_log::RING;

/// No discharge bench build (`bench/discharge.rs`).
pub const DISCHARGE_BENCH: bool = false;

const _: () = assert!(
    option_env!("BARK_DISCHARGE_BENCH").is_none(),
    "BARK_DISCHARGE_BENCH needs the bench build, which writes the log"
);

/// The radio the driver runs on.
pub type Radio<R> = R;

/// The application the driver runs.
pub type App<A> = A;

#[inline(always)]
pub fn wrap<A, R>(app: A, radio: R) -> (A, R) {
    (app, radio)
}

/// A wait that is never begun: a hook that would wait in a bench build
/// gives none, and the task's future keeps no state for it.
pub enum Never {}

impl Future for Never {
    type Output = ();

    fn poll(
        self: core::pin::Pin<&mut Self>,
        _: &mut core::task::Context<'_>,
    ) -> core::task::Poll<()> {
        match *self {}
    }
}

/// After each of the driver's steps.
#[inline(always)]
pub fn after_step<D>(_driver: &mut D) -> Option<Never> {
    None
}

/// What the host types.
#[inline(always)]
pub async fn host_input(_data: &[u8]) {}

/// Once at boot, before any task.
pub fn start() {}

/// A task's future.
#[inline(always)]
pub fn timed<F: Future>(_task: Task, run: F) -> F {
    run
}

/// Where the task being polled is.
#[inline(always)]
pub fn at(_place: &'static str) {}

/// `f`, at `place`.
#[inline(always)]
pub fn during<R>(_place: &'static str, f: impl FnOnce() -> R) -> R {
    f()
}

/// The first handler of an interrupt.
pub struct Enter;

/// The last handler of an interrupt.
pub struct Leave;

impl<I: Interrupt> Handler<I> for Enter {
    #[inline(always)]
    unsafe fn on_interrupt() {}
}

impl<I: Interrupt> Handler<I> for Leave {
    #[inline(always)]
    unsafe fn on_interrupt() {}
}

/// The flashes of the update over the mesh, as its task starts.
pub fn update_flashes(
    _flash: &'static crate::update::Flash,
    _internal: &'static crate::store::SharedFlash,
) {
}

/// The update over the mesh stepped its store; `decoding` gives the block
/// being decoded.
#[inline(always)]
pub fn update_stepped(_decoding: impl FnOnce() -> Option<u8>) -> Option<Never> {
    None
}

/// No table is made for a running image whose header proves nothing:
/// such an image is not served.
#[inline(always)]
pub fn forged_table(_header: &[u8; bark_image::HEADER_LEN]) -> Option<bark_image::pieces::Table> {
    None
}
