//! A turn at something one task does at a time, which several may wait
//! for at once.
//!
//! An embassy-sync `Mutex` keeps one waker
//! (`WakerRegistration::register`), so two tasks waiting on it wake each
//! other until it is free, and the processor does not sleep meanwhile. A
//! [`Queue`] keeps a waker for each of `N` waiters, and wakes them in the
//! order they came.

use core::ops::{Deref, DerefMut};

use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, RawMutex};
use embassy_sync::mutex::{Mutex, MutexGuard};
use embassy_sync::semaphore::{FairSemaphore, Semaphore as _};

/// A turn that `N` tasks may wait for at once.
pub struct Queue<const N: usize>(FairSemaphore<CriticalSectionRawMutex, N>);

impl<const N: usize> Queue<N> {
    pub const fn new() -> Self {
        Queue(FairSemaphore::new(1))
    }

    /// Wait for the turn; it is given back when the value is dropped.
    pub async fn turn(&'static self) -> impl Drop {
        self.0.acquire(1).await.expect("a place for each waiter")
    }
}

/// A thing one task uses at a time, with the turn at it.
pub struct Shared<M: RawMutex, T, const N: usize> {
    turn: Queue<N>,
    /// Only the task whose turn it is waits here, so for nothing.
    thing: Mutex<M, T>,
}

impl<M: RawMutex, T, const N: usize> Shared<M, T, N> {
    pub const fn new(thing: T) -> Self {
        Shared {
            turn: Queue::new(),
            thing: Mutex::new(thing),
        }
    }

    /// Wait for the turn at the thing; it is given back when the value is
    /// dropped.
    pub async fn take(&'static self) -> Taken<M, T, impl Drop> {
        let turn = self.turn.turn().await;
        Taken {
            thing: self.thing.lock().await,
            _turn: turn,
        }
    }

    /// The thing, if no task has it.
    pub fn try_take(&self) -> Option<MutexGuard<'_, M, T>> {
        self.thing.try_lock().ok()
    }
}

/// The thing, for the turn ([`Shared::take`]). Its fields are dropped in
/// their order: the thing is free before the next task's turn begins.
pub struct Taken<M: RawMutex + 'static, T: 'static, D> {
    thing: MutexGuard<'static, M, T>,
    _turn: D,
}

impl<M: RawMutex, T, D> Deref for Taken<M, T, D> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.thing
    }
}

impl<M: RawMutex, T, D> DerefMut for Taken<M, T, D> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.thing
    }
}
