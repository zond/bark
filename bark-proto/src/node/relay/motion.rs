//! A node that moves: whether it is fixed or carried, measured from its
//! fixes, and which fixes it takes as its position (spec "Position",
//! "Nodes"). A relay that is not carried keeps its place as its position,
//! so no later fix, true or spoofed, moves it. A node keeps the place it
//! has until a fix lies beyond the carried radius of it: a still board's
//! fixes wander that far, and each new place changes its address.

use super::Node;
use crate::event::{Action, Trace};
use crate::geo::LocalPlane;
use crate::gps::SEARCH_LIMIT;
use crate::ids::NodeId;
use crate::node::{Rng, CARRY_AFTER, CARRY_RADIUS_M};
use crate::position::{Position, UNIT_M};
use crate::time::{Duration, Instant, Mark};
use crate::Config;

/// How far a phone's location lies from the truth under an open sky,
/// 95 % of the time: the best a map point is worth (spec "Position",
/// "Sources").
const PHONE_FIX_M: f64 = 4.9;

/// The most whole counts a map point is moved on each axis, 8 (4.8 m):
/// within what the point is worth, so the offset costs no accuracy.
const MAP_POINT_SPREAD: i32 = (PHONE_FIX_M / UNIT_M) as i32;

/// Where a node set at map point `point` stands: moved by an offset of up
/// to [`MAP_POINT_SPREAD`] counts on each axis, drawn from its ID. Two
/// nodes at one position each own what is addressed to it (spec
/// "Owner"); two given one point rarely are, and a node given the same
/// point again stands where it stood (spec "Position", the map point).
pub(super) fn off_map_point(point: Position, id: NodeId) -> Position {
    let mut rng = Rng::new(id.to_u64());
    let mut draw = || {
        let span = 2 * MAP_POINT_SPREAD as u64;
        rng.range(0, span) as i32 - MAP_POINT_SPREAD
    };
    let north = draw();
    point.moved(north, draw())
}

/// Whether a node is fixed or carried, and the fixes that decide it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Motion {
    /// It has no place (spec "Position"): a board built without one, or one
    /// stored as carried, until its first accepted fix, which is its place.
    Unplaced,
    /// Fixed at `at`, its place.
    Fixed { at: Position, by: By },
    /// Carried: its fixes stayed near `at` since `since`. `stood` is the
    /// place it stood as a fixed node, kept in RAM only, as a carried
    /// node's stored place is none (spec "Position").
    Carried {
        at: Position,
        since: Instant,
        stood: Option<Position>,
    },
}

/// What holds a fixed node's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    /// A map point; until it is cleared no fix is taken.
    MapPoint,
    /// Its map point was cleared: its next accepted fix is its place.
    Cleared,
    /// Its fixes, which it measures against the place.
    Fixes {
        /// Plugged in: until when its next accepted fix, if far, is its
        /// place, in whole seconds as the GPS keeps its times.
        plugged: Option<Mark>,
        /// Its run of far fixes, if its last was far.
        far: Option<Far>,
    },
}

/// A fixed node's run of far fixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Far {
    /// Since when its fixes have been far, moved on by the time the GPS
    /// gave no fix.
    since: Instant,
    /// The last far fix.
    last: Instant,
    /// The GPS lost its fix since `last`.
    lost: bool,
}

/// What a fix does beyond the node's motion ([`Motion::fix`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fixed {
    /// Not taken: a map point is set, or a sleepy node has an anchor.
    Not,
    /// The node's place, fixed there at once.
    Place,
    /// Measured; `takes`: the position it takes, if any; `turned`: the
    /// carried flag if it changed.
    Measured {
        takes: Option<Position>,
        far_began: bool,
        turned: Option<bool>,
    },
}

impl Motion {
    /// Fixed at `at`, with no far fix.
    pub(super) const fn fixed(at: Position) -> Motion {
        Motion::Fixed {
            at,
            by: By::Fixes {
                plugged: None,
                far: None,
            },
        }
    }

    /// Fixed where `config` puts it after a boot. A carried node's stored
    /// place is where it last stood, so it is no place, whatever it was
    /// built with: a build with a place clears the stored carried flag
    /// (`bark_fw_logic::store::as_built`; spec "Position", node.md
    /// "Implementation notes").
    pub(super) const fn at_boot(config: &Config) -> Motion {
        match config.node.stored {
            Some(s) if s.carried => Motion::Unplaced,
            Some(s) if s.map_point => Motion::Fixed {
                at: config.node.position,
                by: By::MapPoint,
            },
            Some(_) => Motion::fixed(config.node.position),
            None if config.node.placed => Motion::fixed(config.node.position),
            None => Motion::Unplaced,
        }
    }

    pub(super) const fn carried_at(at: Position, now: Instant) -> Motion {
        Motion::Carried {
            at,
            since: now,
            stood: None,
        }
    }

    /// The place a fixed node stands, and a carried one stood when it
    /// was last fixed (`store.rs`); none before its first.
    pub(super) fn place(&self) -> Option<Position> {
        match *self {
            Motion::Unplaced => None,
            Motion::Fixed { at, .. } | Motion::Carried { at, .. } => Some(at),
        }
    }

    /// Carried, or fixed, at once: for a test.
    #[cfg(test)]
    pub(super) fn set_carried(&mut self, carried: bool) {
        let Some(at) = self.place() else { return };
        *self = match carried {
            true => Motion::carried_at(at, Instant::ZERO),
            false => Motion::fixed(at),
        };
    }

    pub(super) fn carried(&self) -> bool {
        matches!(self, Motion::Carried { .. })
    }

    pub(super) fn map_point(&self) -> bool {
        matches!(
            self,
            Motion::Fixed {
                by: By::MapPoint,
                ..
            }
        )
    }

    pub(super) fn placed(&self) -> bool {
        !matches!(self, Motion::Unplaced)
    }

    /// Whether it stands fixed at a place it has taken, not at a map point
    /// nor waiting for the fix that is its place: its still time counts
    /// (`relay/gps.rs`).
    pub(super) fn stands(&self) -> bool {
        matches!(
            self,
            Motion::Fixed {
                by: By::Fixes { .. },
                ..
            }
        )
    }

    /// Whether its last fix was far, or it is carried: its GPS follows it.
    pub(super) fn far(&self) -> bool {
        match self {
            Motion::Carried { .. } => true,
            Motion::Fixed {
                by: By::Fixes { far, .. },
                ..
            } => far.is_some(),
            _ => false,
        }
    }

    /// A map point was set: fixed there. Returns whether it was carried.
    pub(super) fn set_map_point(&mut self, at: Position) -> bool {
        let was = self.carried();
        *self = Motion::Fixed {
            at,
            by: By::MapPoint,
        };
        was
    }

    /// The map point was cleared: the next accepted fix is the place.
    /// Returns whether there was one.
    pub(super) fn clear_map_point(&mut self) -> bool {
        let Motion::Fixed { by, .. } = self else {
            return false;
        };
        if *by != By::MapPoint {
            return false;
        }
        *by = By::Cleared;
        true
    }

    /// A GPS fix (spec "Position").
    pub(super) fn fix(
        &mut self,
        at: Position,
        plane: &LocalPlane,
        sleepy: bool,
        anchored: bool,
        fixed_after: Duration,
        now: Instant,
    ) -> Fixed {
        let near = |p: Position| plane.distance2(at, p) <= CARRY_RADIUS_M * CARRY_RADIUS_M;
        let (place, plugged, far_run) = match self {
            // No fix moves a map point; the driver hands none meanwhile.
            Motion::Fixed {
                by: By::MapPoint, ..
            } => return Fixed::Not,
            Motion::Unplaced
            | Motion::Fixed {
                by: By::Cleared, ..
            } => return Fixed::Place,
            Motion::Carried {
                at: still,
                since,
                stood,
            } => {
                // With an anchor a sleepy node asks for no fix; one that
                // comes all the same, the search it ended still running,
                // is not taken.
                if anchored {
                    return Fixed::Not;
                }
                let mut takes = Some(at);
                let mut turned = None;
                if !near(*still) {
                    *still = at;
                    *since = now;
                } else if now.since(*since) >= fixed_after {
                    // Back within the radius of where it stood, it stands
                    // there again, and its address with it.
                    let place = stood.filter(|&p| near(p)).unwrap_or(at);
                    *self = Motion::fixed(place);
                    takes = Some(place);
                    turned = Some(false);
                }
                return Fixed::Measured {
                    takes,
                    far_began: false,
                    turned,
                };
            }
            Motion::Fixed {
                at: place,
                by: By::Fixes { plugged, far },
            } => (*place, plugged, far),
        };
        let far = !near(place);
        // Only the first fix after a plug-in, far, is the place: a later
        // one is of a node that does not see the sky, as likely a stray as
        // a move.
        if plugged.take().is_some_and(|p| far && Mark::of(now) <= p) {
            return Fixed::Place;
        }
        if anchored {
            return Fixed::Not;
        }
        // A sleepy node's address is its own position: a far fix may be a
        // move, a near one is its place.
        let takes = sleepy.then_some(if far { at } else { place });
        let measured = |far_began, turned| Fixed::Measured {
            takes,
            far_began,
            turned,
        };
        if !far {
            *far_run = None;
            return measured(false, None);
        }
        let began = far_run.is_none();
        let since = match *far_run {
            Some(f) if f.lost => f.since + now.since(f.last),
            Some(f) => f.since,
            None => now,
        };
        *far_run = Some(Far {
            since,
            last: now,
            lost: false,
        });
        if now.since(since) < CARRY_AFTER {
            return measured(began, None);
        }
        *self = Motion::Carried {
            at,
            since: now,
            stood: Some(place),
        };
        Fixed::Measured {
            takes: Some(at),
            far_began: began,
            turned: Some(true),
        }
    }

    /// The running GPS gave no usable fix: the time until the next fix does
    /// not count towards a run of far fixes.
    pub(super) fn no_fix(&mut self) {
        if let Motion::Fixed {
            by: By::Fixes { far: Some(f), .. },
            ..
        } = self
        {
            f.lost = true;
        }
    }

    /// Plugged in at `at` (spec "Position", power): a fixed node takes a
    /// far fix within a search's limit as its place, since a sleepy node's
    /// last fix may be hours and kilometres old.
    pub(super) fn plugged_in(&mut self, at: Position, now: Instant) {
        if let Motion::Fixed { at: place, by } = self {
            *place = at;
            if let By::Fixes { .. } = by {
                *by = By::Fixes {
                    plugged: Some(Mark::of(now + SEARCH_LIMIT)),
                    far: None,
                };
            }
        }
    }

    /// Turned sleepy: the far fix a turn to relay takes as its place is a
    /// relay's; a sleepy node takes fixes as one, none with an anchor
    /// (spec "Position", Fixed and carried).
    pub(super) fn turned_sleepy(&mut self) {
        if let Motion::Fixed {
            by: By::Fixes { plugged, .. },
            ..
        } = self
        {
            *plugged = None;
        }
    }
}

impl Node {
    /// Whether this node has a place (spec "Position"): until it has, its
    /// driver does not check fixes against its neighbours, whose positions
    /// it cannot rebuild.
    pub fn placed(&self) -> bool {
        self.motion.placed()
    }

    /// Whether this node is carried (spec "Position").
    pub fn carried(&self) -> bool {
        self.motion.carried()
    }

    /// Whether its last fix was far, or it is carried: its GPS follows it.
    pub(super) fn far(&self) -> bool {
        self.motion.far()
    }

    /// A map point was set: the node is by it, and fixed. Returns whether
    /// it was carried.
    pub(super) fn map_point(&mut self, point: Position, now: Instant) -> bool {
        let position = off_map_point(point, self.id());
        if !self.motion.placed() {
            self.first_place(position, now);
        }
        self.set_position(position);
        self.motion.set_map_point(position)
    }

    /// The map point was cleared: the node stays where it is until its
    /// next accepted fix, which is its place. Nothing it sends moves, so
    /// its neighbours learn of it from its next heartbeat (spec
    /// "Position").
    pub(super) fn clear_map_point(&mut self) {
        self.motion.clear_map_point();
    }

    /// A GPS fix that passed the driver's checks (spec "Position").
    pub(super) fn fix(&mut self, at: Position, now: Instant, emit: &mut dyn FnMut(Action)) {
        // A sleepy node with no place and an anchor it hears takes no fix:
        // one from a search the anchor's heartbeat ends is dropped (spec
        // "Beats"). One with a place is refused by `Motion::fix`.
        if !self.motion.placed() && self.anchored_sleepy() && self.anchor_unheard().is_none() {
            return;
        }
        let sleepy = self.sleepy();
        let fixed = self.motion.fix(
            at,
            &self.plane,
            sleepy,
            self.anchored_sleepy(),
            self.config.numbers.fixed_after,
            now,
        );
        let Fixed::Measured {
            takes,
            far_began,
            turned,
        } = fixed
        else {
            if fixed == Fixed::Place {
                self.place_at(at, now);
            }
            return;
        };
        if let Some(p) = takes {
            self.set_position(p);
        }
        if far_began {
            emit(Action::Trace(Trace::FarFix));
            // A sleepy node holds nothing to flush.
            self.forwarding.feed_due |= !sleepy;
        }
        if let Some(carried) = turned {
            self.changed();
            emit(Action::Trace(Trace::Carried { carried }));
        }
    }

    /// A fix taken as the node's place: fixed there at once, but a first
    /// place of a node stored as carried, which is carried there and
    /// stores no place until it is fixed again (spec "Position"); a relay
    /// whose place moved, or a node that heartbeats and turned carried,
    /// says so at once.
    fn place_at(&mut self, at: Position, now: Instant) {
        let had = self.motion.placed();
        let sent = self.sends_position();
        let moved = at != self.config.node.position;
        if !had {
            self.first_place(at, now);
        }
        self.set_position(at);
        let carried = !had && self.stored.is_some_and(|s| s.carried);
        self.motion = match carried {
            true => Motion::carried_at(at, now),
            false => Motion::fixed(at),
        };
        self.still_from(now);
        if (had && moved && !self.sleepy()) || (carried && sent) {
            self.changed();
        }
    }

    /// A node with no place has one: it rebuilds near it every short
    /// position it holds, its anchor's among them, and one that had no
    /// position to send heartbeats from now (spec "Positions on the wire",
    /// "Position").
    fn first_place(&mut self, at: Position, now: Instant) {
        let sent = self.sends_position();
        self.neighbours.rebuild(at);
        if let Some(a) = self.followed_mut() {
            a.anchor.position = Position::from_short(a.anchor.position.short(), at);
            a.known = true;
            // An answer still to come is no longer asked for (spec "Beats").
            a.asked = false;
            self.last_anchor = Some(a.anchor.position);
        }
        self.unheard_ends(now);
        if !sent {
            self.heartbeats_from(now);
        }
    }

    /// Plugged in ([`Motion::plugged_in`]).
    pub(super) fn fixed_here(&mut self, now: Instant) {
        self.motion.plugged_in(self.config.node.position, now);
    }
}

#[cfg(test)]
mod tests {
    use super::{off_map_point, MAP_POINT_SPREAD};
    use crate::ids::NodeId;
    use crate::position::Position;

    const _: () = assert!(MAP_POINT_SPREAD == 8);

    const POINT: Position = Position {
        lat: 11_035_000,
        lon: 3_395_000,
    };

    #[test]
    fn a_map_point_moves_within_its_spread_and_alike_each_time() {
        let mut seen = [[false; 17]; 17];
        for n in 1..=5_000u64 {
            let id = NodeId::from_u64(n);
            let p = off_map_point(POINT, id);
            let (north, east) = (p.lat - POINT.lat, p.lon - POINT.lon);
            assert!(north.abs() <= MAP_POINT_SPREAD && east.abs() <= MAP_POINT_SPREAD);
            assert_eq!(
                off_map_point(POINT, id),
                p,
                "the same point, the same place"
            );
            seen[(north + 8) as usize][(east + 8) as usize] = true;
        }
        // Every one of the 17 × 17 offsets is drawn: two nodes share one
        // with probability 1/289.
        assert!(seen.iter().flatten().all(|&s| s));
    }

    #[test]
    fn two_nodes_given_one_point_stand_apart() {
        let a = off_map_point(POINT, NodeId::from_u64(0xFA4E_0000_0001));
        let b = off_map_point(POINT, NodeId::from_u64(0xFA4E_0000_0002));
        assert_ne!(a, b);
    }

    #[test]
    fn a_map_point_at_the_edges_stays_a_position() {
        let edge = Position {
            lat: (1 << 24) - 1,
            lon: (1 << 25) - 1,
        };
        for n in 1..=200u64 {
            let p = off_map_point(edge, NodeId::from_u64(n));
            assert!(p.lat < 1 << 24 && p.lat >= (1 << 24) - 1 - MAP_POINT_SPREAD);
            assert_eq!(Position::decode(&p.encode()), p);
        }
    }
}
