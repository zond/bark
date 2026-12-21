//! What the boot builds the node from: the place and the person's boot
//! as built, the core's configuration with what it stored, the battery,
//! and the core itself in static memory, with how the driver tells it its
//! events. Each is made once, before the loop (`mod.rs`) begins.

use bark_node::battery::BatteryLevels;
use bark_proto::node::NodeFacts;
use bark_proto::{Config, Core, Event, Instant, Node, Platform, Position, Stored};
use core::mem::MaybeUninit;

use super::Cell;
use bark_parts::radio::MAX_TX_DBM;

/// The position set at build time, or none, converted by `build.rs`.
const BUILT: Option<Position> = include!(concat!(env!("OUT_DIR"), "/place.rs"));

/// Built with `BARK_PERSON_BOOT=1`: a bench-only image that takes every
/// boot for a person's, by power-on or the reset button. The bench starts
/// its boards by soft resets alone, which are the node's own
/// ([`bark_fw_logic::reset::Cause::own`]), and has no hand on the button or
/// the power. Any other value fails the build.
const PERSON_BOOT: bool = match option_env!("BARK_PERSON_BOOT") {
    None => false,
    Some(v) => {
        assert!(
            matches!(v.as_bytes(), b"1"),
            "BARK_PERSON_BOOT is 1 or unset"
        );
        assert!(
            bark_parts::update::BENCH_ONLY,
            "BARK_PERSON_BOOT needs BARK_BENCH_ONLY=1"
        );
        true
    }
};

/// What the core stored before its last reboot, as this build takes it
/// ([`bark_fw_logic::store::as_built`]).
pub fn as_built(stored: Option<Stored>) -> Option<Stored> {
    #[cfg(feature = "bench")]
    log::info!("stored {:?}", stored);
    bark_fw_logic::store::as_built(stored, BUILT, crate::power::ON_BATTERY)
}

/// The protocol configuration for this board, with what it stored before
/// its last reboot, [`as_built`], and the causes of the reset that began
/// this boot.
pub fn config(stored: Option<Stored>, reset: bark_fw_logic::reset::Cause) -> Config {
    let built = BUILT;
    if built.is_none() {
        log::warn!("no built-in place: none until a fix");
    }
    let position = built.unwrap_or_default();
    let own_reboot = reset.own() && !PERSON_BOOT;
    match (own_reboot, PERSON_BOOT) {
        (true, _) => log::info!("booted by a reboot of its own"),
        (false, false) => log::info!("booted by power-on or the reset button"),
        (false, true) => log::warn!("bench build: boot taken for a person's (BARK_PERSON_BOOT)"),
    }
    Config {
        node: NodeFacts {
            position,
            placed: built.is_some(),
            node_id: crate::node_id(),
            tx_power_dbm: MAX_TX_DBM,
            stored,
            own_reboot,
            reads_battery: levels().is_some(),
            version: crate::update::BARK_IMAGE_VERSION,
        },
        ..Config::default()
    }
}

/// The battery's levels (`bark_node::battery`). On the bench's USB, built
/// to report battery (`power.rs`), the readings are the charger's, so no
/// levels apply to them; the node boots sleepy by its record (`as_built`)
/// and stays so. A discharge bench build's levels no reading reaches, so
/// that it relays until the cell is flat (roadmap D190).
fn levels() -> Option<BatteryLevels> {
    match (crate::power::ON_BATTERY, crate::build::DISCHARGE_BENCH) {
        (_, true) => Some(BatteryLevels {
            low_mv: 0,
            high_mv: 0,
        }),
        (true, false) => None,
        (false, false) => Some(BatteryLevels::DESIGN),
    }
}

/// The node's battery at boot, with what the flash kept of it and the
/// role the core's stored state, [`as_built`], boots in.
pub fn cell(kept: Option<bark_node::battery::Kept>, role: Option<bark_proto::store::Role>) -> Cell {
    Cell::at_boot(kept.unwrap_or_default(), levels(), role)
}

/// All zero bytes are a node, though not a set-up one. rustc checks that
/// the value of a constant is valid for its type, so this fails to build
/// once a field of the core cannot be zero (a `NonZero`, a reference, an
/// enum without a zero discriminant), and [`core`] must change with it.
/// It is never used, so it is never copied, the lint's concern.
#[allow(clippy::large_const_arrays)]
const _: Node = unsafe { MaybeUninit::zeroed().assume_init() };

/// The node, in static memory and set up in place: `Node::new` builds the
/// relay on the stack, which cannot hold it (`docs/core-interface.md`,
/// "Memory"). The static is all zeros, so it lives in `.bss`, which the
/// startup code zeroes, instead of being stored in flash and copied to RAM at
/// boot. Once only.
pub fn core(config: Config, seed: u64) -> &'static mut Node {
    static CORE: static_cell::ConstStaticCell<MaybeUninit<Node>> =
        static_cell::ConstStaticCell::new(MaybeUninit::zeroed());
    // SAFETY: the slot holds zero bytes, a valid `Node` (the constant
    // above), and `reset` sets every field the node reads to what
    // `Node::new` would (bark-driver's test
    // `a_relay_reset_in_zeroed_memory_is_a_new_one`).
    let relay = unsafe { CORE.take().assume_init_mut() };
    relay.reset(config, seed);
    relay
}

/// The core in static memory: at 93 KiB a relay is kept out of every
/// task's future and stack. `deaf`: a bench image's deafness
/// (`update::Boot`).
pub struct Static {
    pub core: &'static mut Node,
    /// The node's battery, from its board's readings.
    pub cell: Cell,
    pub deaf: bool,
}

impl bark_driver::WithBattery for Static {
    fn battery(&mut self, millivolts: u16, now: Instant, emit: &mut dyn FnMut(bark_proto::Action)) {
        let running = self.cell.running(self.core);
        if let Some(read) = self.cell.read(millivolts, running, now) {
            if let Some(step) = read.step {
                // Ten-thousandths of a percent of the cell an hour.
                let e4 = |pph: f32| (pph * 10_000.0) as i32;
                log::info!(
                    "Drain {{ sleepy: {}, measured: {}, rate: {} }}",
                    step.running == bark_node::drain::Running::Sleepy,
                    e4(step.measured),
                    e4(step.rate)
                );
            }
            let told = Platform::Battery {
                level: read.level,
                low: read.low,
            };
            handle(self.core, Event::Platform(told), now, emit);
        }
        crate::store::keep_battery(self.cell.kept());
    }
}

/// Tell `core` `event`, and keep the bucket's level in the RAM before the
/// driver sends what it asked for (`bark_fw_logic::kept::handle`).
fn handle(
    core: &mut Node,
    event: Event<'_>,
    now: Instant,
    emit: &mut dyn FnMut(bark_proto::Action),
) {
    bark_fw_logic::kept::handle(core, event, now, emit, |level| {
        bark_parts::kept::write(bark_fw_logic::kept::Word::Bucket, level)
    });
}

impl Core for Static {
    fn handle(&mut self, event: Event<'_>, now: Instant, emit: &mut dyn FnMut(bark_proto::Action)) {
        // A bench image's deafness: the frame never reached the core.
        if self.deaf && matches!(event, Event::Received { .. }) {
            return;
        }
        // The battery is told the power its core is told.
        let power = match event {
            Event::Platform(Platform::Power { external }) => Some(external),
            _ => None,
        };
        if let Some(external) = power {
            self.cell.power(external, now);
        }
        handle(self.core, event, now, emit);
        if power.is_some() {
            crate::store::keep_battery(self.cell.kept());
        }
    }

    fn next_wakeup(&self) -> Option<Instant> {
        self.core.next_wakeup()
    }

    fn accepts_send(&self, now: Instant) -> bool {
        self.core.accepts_send(now)
    }

    fn inbox(&self) -> Option<(bark_proto::MsgId, &[u8])> {
        self.core.inbox()
    }

    fn inbox_len(&self) -> usize {
        self.core.inbox_len()
    }

    fn confirm(&mut self, msg_id: bark_proto::MsgId) -> bool {
        self.core.confirm(msg_id)
    }

    fn gps_tracks(&self) -> bool {
        self.core.gps_tracks()
    }

    fn fix_in_reach(&self, position: Position, now: Instant) -> bool {
        self.core.fix_in_reach(position, now)
    }

    fn offered(&self) -> Option<bark_proto::update::Image> {
        self.core.offered()
    }

    fn policy(&mut self, image: bark_proto::update::Image, takes: bool, now: Instant) {
        self.core.policy(image, takes, now)
    }
}
