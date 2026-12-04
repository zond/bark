//! What a node is told of its power: whether external power is present,
//! and what its battery last read, as the driver works it out of the
//! board's readings ([`crate::Platform::Battery`]); and the role a person
//! forced, which a change of power ends. The role the power decides is in
//! `relay/power.rs`.

use super::Forced;
use crate::status;

/// What the node was told of its power.
#[derive(Clone, Copy, Debug)]
pub(super) struct Battery {
    /// External power as last reported; `None` before the first report,
    /// read as on battery, when the node's role is not yet known.
    external: Option<bool>,
    /// The battery was last told low, and no external power since.
    low: bool,
    /// The charge left as last told, on battery.
    level: status::Battery,
    /// The role a person forced; the power's next change ends it.
    forced: Option<Forced>,
}

impl Battery {
    /// Nothing reported.
    pub(super) const UNSET: Battery = Battery {
        external: None,
        low: false,
        level: status::Battery::NotRead,
        forced: None,
    };

    /// At boot, `low` if the battery had turned the node sleepy.
    pub(super) fn at_boot(low: bool) -> Battery {
        Battery {
            low,
            ..Battery::UNSET
        }
    }

    pub(super) fn on_usb(&self) -> bool {
        self.external == Some(true)
    }

    /// Whether power was reported since the boot.
    pub(super) fn reported(&self) -> bool {
        self.external.is_some()
    }

    pub(super) fn low(&self) -> bool {
        self.low
    }

    pub(super) fn forced(&self) -> Option<Forced> {
        self.forced
    }

    pub(super) fn force(&mut self, role: Option<Forced>) {
        self.forced = role;
    }

    /// External power was reported, present or not. On it, what the
    /// battery read before is void: the charger holds the cell up.
    pub(super) fn power(&mut self, external: bool) {
        if external != self.on_usb() {
            self.forced = None;
        }
        if external {
            self.low = false;
            self.level = status::Battery::NotRead;
        }
        self.external = Some(external);
    }

    /// A reading on battery: the charge left and whether it is low.
    pub(super) fn read(&mut self, level: status::Battery, low: bool) {
        if self.on_usb() {
            return;
        }
        self.level = level;
        self.low = low;
    }

    /// The battery as the node's status tells it: on USB, else its last
    /// reading's charge left (spec "Neighbour status").
    pub(super) fn status(&self) -> status::Battery {
        match self.on_usb() {
            true => status::Battery::Usb,
            false => self.level,
        }
    }
}
