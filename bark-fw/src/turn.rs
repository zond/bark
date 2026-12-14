//! A turn at something one task does at a time, which several may wait
//! for at once.
//!
//! An embassy-sync `Mutex` keeps one waker
//! (`WakerRegistration::register`), so two tasks waiting on it wake each
//! other until it is free, and the processor does not sleep meanwhile. A
//! [`Queue`] keeps a waker for each of `N` waiters, and wakes them in the
//! order they came. [`Shared`] is a thing with the turn at it, and
//! [`Ask`] a task's request of another with its reply.

use core::cell::RefCell;
use core::ops::{Deref, DerefMut};

use bark_fw_logic::ask::{self, Mark};

use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, RawMutex};
use embassy_sync::mutex::{Mutex, MutexGuard};
use embassy_sync::semaphore::{FairSemaphore, Semaphore as _};
use embassy_sync::signal::Signal;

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

type Held<Q, R> =
    embassy_sync::blocking_mutex::Mutex<CriticalSectionRawMutex, RefCell<ask::Held<Q, R>>>;

/// A request one task makes of another, and that task's reply
/// (`bark_fw_logic::ask`). One task asks at a time: where several may,
/// they take turns first ([`Queue`]).
pub struct Ask<Q, R> {
    held: Held<Q, R>,
    asked: Signal<CriticalSectionRawMutex, ()>,
    answered: Signal<CriticalSectionRawMutex, ()>,
}

/// The request given up as its asker stops waiting: with its reply, or
/// dropped before it.
struct Asking<'a, Q, R>(&'a Held<Q, R>);

impl<Q, R> Drop for Asking<'_, Q, R> {
    fn drop(&mut self) {
        self.0.lock(|h| h.borrow_mut().give_up());
    }
}

impl<Q, R> Ask<Q, R> {
    pub const fn new() -> Self {
        Ask {
            held: Held::new(RefCell::new(ask::Held::new())),
            asked: Signal::new(),
            answered: Signal::new(),
        }
    }

    /// Ask `request` of the task and wait for the reply. Dropped before
    /// it comes, the request is given up.
    pub async fn ask(&self, request: Q) -> R {
        self.answered.reset();
        self.held.lock(|h| h.borrow_mut().ask(request));
        let _asking = Asking(&self.held);
        self.asked.signal(());
        loop {
            self.answered.wait().await;
            if let Some(reply) = self.held.lock(|h| h.borrow_mut().reply()) {
                return reply;
            }
        }
    }

    /// The task's: resolves when a request may wait; [`Ask::take`] says.
    pub async fn asked(&self) {
        self.asked.wait().await
    }

    /// Whether a request waits to be taken.
    pub fn waits(&self) -> bool {
        self.held.lock(|h| h.borrow().waits())
    }

    /// The task's: the request that waits.
    pub fn take(&self) -> Option<(Mark, Q)> {
        self.held.lock(|h| h.borrow_mut().take())
    }

    /// The task's: what `f` makes of the request that waits, which is
    /// taken if `f` gives a value and waits on if not. `f` runs on a copy,
    /// outside the lock, so that it may take its time and other locks;
    /// nothing between runs meanwhile, as it does not wait, so the request
    /// it looked at is the one taken.
    pub fn take_if<T>(&self, f: impl FnOnce(&Q) -> Option<T>) -> Option<(Mark, T)>
    where
        Q: Copy,
    {
        let (mark, request) = self.held.lock(|h| h.borrow().waiting())?;
        let taken = f(&request)?;
        let took = self.held.lock(|h| h.borrow_mut().take_marked(mark));
        debug_assert!(took, "the request changed while it was looked at");
        took.then_some((mark, taken))
    }

    /// The task's: `reply` to the request taken under `mark`, dropped if
    /// its asker gave up.
    pub fn answer(&self, mark: Mark, reply: R) {
        if self.held.lock(|h| h.borrow_mut().answer(mark, reply)) {
            self.answered.signal(());
        }
    }
}
