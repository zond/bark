//! The radio discipline the jobs share: one excursion at a time
//! (`docs/core-interface.md`, "Radio", rule 1), and frame building.

use crate::event::{Action, Frame, MAX_FRAME};
use crate::node::{Rng, LBT_ATTEMPTS, LBT_BACKOFF_MAX};
use crate::radio::{time_on_air, Channel};

use crate::time::{Duration, Instant};
use crate::wire::{sent_bits, Heartbeat, Packet};

/// Encode `packet` as a frame. Only for packets whose payload the caller
/// has bounded, which is every packet the MAC sends.
/// `packet` framed for the radio; none if it does not encode, which is a
/// bug of the core's: nothing is then sent.
pub(crate) fn frame(packet: &Packet<'_>, channel: Channel, preamble_symbols: u16) -> Option<Frame> {
    // A heartbeat names the channel it goes on (spec "Packet formats").
    let packet = &match *packet {
        Packet::Heartbeat(h) => Packet::Heartbeat(Heartbeat {
            sent: sent_bits(channel),
            ..h
        }),
        p => p,
    };
    let mut f = Frame {
        channel,
        preamble_symbols,
        len: 0,
        bytes: [0; MAX_FRAME],
    };
    match packet.encode(&mut f.bytes) {
        Ok(len) => {
            f.len = len as u8;
            Some(f)
        }
        Err(e) => {
            debug_assert!(false, "a frame that does not encode: {e:?} {packet:?}");
            None
        }
    }
}

pub(crate) fn airtime(f: &Frame) -> Duration {
    time_on_air(f.len, f.preamble_symbols)
}

/// A check found its channel busy for a frame a node sends of its own
/// accord: a heartbeat, a status frame or a piece of an update (spec
/// "Heartbeat"). When it checks again, a random backoff from `now`; `None`
/// once `checks` busy ones give the frame up, or, for one that checks
/// until a deadline, a relay's slot heartbeat, once the next check would
/// begin after `until`.
pub(crate) fn check_again(
    checks: u8,
    until: Option<Instant>,
    rng: &mut Rng,
    now: Instant,
) -> Option<Instant> {
    let at = now + rng.duration(Duration::ZERO, LBT_BACKOFF_MAX);
    match until {
        Some(until) => (at <= until).then_some(at),
        None => (checks < LBT_ATTEMPTS).then_some(at),
    }
}

/// What the outstanding excursion is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// A listen-before-talk check; found clear, the owner transmits.
    Check,
    Tx,
    /// A signal strength reading.
    Read,
}

/// The one excursion a core may have outstanding, and the job that owns it;
/// the completion event goes back to that owner.
pub(crate) struct Excursion<O: Copy + PartialEq> {
    out: Option<(O, Step)>,
}

impl<O: Copy + PartialEq> Excursion<O> {
    pub(crate) const fn new() -> Self {
        Excursion { out: None }
    }

    pub(crate) fn idle(&self) -> bool {
        self.out.is_none()
    }

    /// Where `owner`'s excursion is, if it has one outstanding.
    pub(crate) fn step_of(&self, owner: O) -> Option<Step> {
        self.out.filter(|(o, _)| *o == owner).map(|(_, s)| s)
    }

    /// Start a listen-before-talk check on `channel` for `owner`.
    pub(crate) fn check(&mut self, owner: O, channel: Channel, emit: &mut dyn FnMut(Action)) {
        self.start(owner, Step::Check, Action::Lbt(channel), emit);
    }

    /// Start a reading of `channel` for `owner`.
    pub(crate) fn read(&mut self, owner: O, channel: Channel, emit: &mut dyn FnMut(Action)) {
        self.start(owner, Step::Read, Action::Rssi(channel), emit);
    }

    /// Transmit `frame` for `owner`.
    pub(crate) fn transmit(&mut self, owner: O, frame: Frame, emit: &mut dyn FnMut(Action)) {
        self.start(owner, Step::Tx, Action::Transmit(frame), emit);
    }

    /// Transmit the piece frame `frame` for `owner`, its bytes the
    /// driver's (`Action::Serve`).
    pub(crate) fn serve(&mut self, owner: O, frame: Frame, emit: &mut dyn FnMut(Action)) {
        self.start(owner, Step::Tx, Action::Serve(frame), emit);
    }

    /// A second excursion while the first is outstanding is a core bug.
    fn start(&mut self, owner: O, step: Step, action: Action, emit: &mut dyn FnMut(Action)) {
        debug_assert!(self.out.is_none(), "second excursion outstanding");
        self.out = Some((owner, step));
        emit(action);
    }

    /// The owner of the excursion that just completed, if one was outstanding.
    pub(crate) fn complete(&mut self) -> Option<O> {
        self.out.take().map(|(o, _)| o)
    }
}
