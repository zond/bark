//! The radio discipline the jobs share: one excursion at a time
//! (`docs/core-interface.md`, "Radio", rule 1), and frame building.

use crate::event::{Action, Frame, MAX_FRAME};
use crate::node::Rng;
use crate::radio::{time_on_air, Channel};

use crate::time::{Duration, Instant};
use crate::wire::Packet;
use crate::Config;

/// Encode `packet` as a frame. Only for packets whose payload the caller
/// has bounded, which is every packet the MAC sends.
pub(crate) fn frame(packet: &Packet<'_>, channel: Channel, preamble_symbols: u16) -> Frame {
    let mut f = Frame {
        channel,
        preamble_symbols,
        len: 0,
        bytes: [0; MAX_FRAME],
    };
    f.len = packet.encode(&mut f.bytes).unwrap_or(0) as u8;
    f
}

pub(crate) fn airtime(f: &Frame) -> Duration {
    time_on_air(f.len, f.preamble_symbols)
}

/// A check found its channel busy for a frame a node sends of its own
/// accord: a heartbeat, a status frame or a piece of an update (spec
/// "Heartbeat"). When it checks again, a random backoff from `now`; `None`
/// once `checks` busy ones give the frame up.
pub(crate) fn check_again(
    checks: u8,
    config: &Config,
    rng: &mut Rng,
    now: Instant,
) -> Option<Instant> {
    (checks < config.lbt_attempts)
        .then(|| now + rng.duration(Duration::ZERO, config.lbt_backoff_max))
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
