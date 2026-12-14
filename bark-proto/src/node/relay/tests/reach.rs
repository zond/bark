//! The check of a fix against the relays a node knows: only a fixed
//! relay's entry that has not expired counts; a sleepy node's position is
//! its anchor's, a carried relay's its own fix (spec "Position").

use super::formats::quiet_relay;
use super::*;

/// About 0.6 m: a count of latitude (`position::UNIT_DEG`).
const M_PER_COUNT: f64 = 0.5965;

/// `m` metres north of `r`.
fn north(r: &Node, m: f64) -> Position {
    let me = r.config.node.position;
    Position {
        lat: me.lat + (m / M_PER_COUNT) as i32,
        ..me
    }
}

/// `r` hears a heartbeat of a node in `role`, `carried` or not, `m`
/// metres north of it.
fn hear_kind(r: &mut Node, now: &mut Instant, m: f64, role: HeartbeatRole, carried: bool) {
    let at = north(r, m);
    let hb = Heartbeat {
        sent: 0,
        role,
        carried,
        home: r.home,
        formats: crate::wire::Formats::OURS,
        map_point: false,
        ping: false,
        timing: (!role.sleepy()).then_some(0),
        id: id_of(at),
        short: at.short(),
        section: None,
    };
    hear(r, now, &Packet::Heartbeat(hb));
    assert!(r.neighbours.get(id_of(at)).is_some(), "{role:?} kept");
}

/// A relay that knows a fixed relay beside it, and then a node of each
/// kind 3 km north: a fix 4.5 km north is in reach of the second only if
/// it is a fixed relay heard within its expiry.
#[test]
fn a_fix_is_checked_against_fixed_relays_alone() {
    let kinds = [
        (HeartbeatRole::Relay, false, true),
        (HeartbeatRole::Relay, true, false),
        (HeartbeatRole::Sleepy, false, false),
        (HeartbeatRole::Anchorless, false, false),
    ];
    for (role, carried, counts) in kinds {
        let (mut r, mut now) = quiet_relay();
        hear_kind(&mut r, &mut now, 50.0, HeartbeatRole::Relay, false);
        let fix = north(&r, 4_500.0);
        assert!(!r.fix_in_reach(fix, now), "beyond the one beside");
        hear_kind(&mut r, &mut now, 3_000.0, role, carried);
        assert_eq!(
            r.fix_in_reach(fix, now),
            counts,
            "{role:?} carried {carried}"
        );
    }
}

/// A fixed relay's entry counts until it expires, three rotations unheard,
/// whether or not the table has removed it yet; a node that then knows
/// none takes any fix (spec "Position", "Neighbour table").
#[test]
fn an_expired_relay_is_not_known() {
    let (mut r, mut now) = quiet_relay();
    hear_kind(&mut r, &mut now, 50.0, HeartbeatRole::Relay, false);
    let far = north(&r, 10_000.0);
    let expiry = r.neighbours.params().expire_after;
    let before = now + expiry - Duration::from_secs(1);
    assert!(!r.fix_in_reach(far, before));
    let after = now + expiry;
    assert_eq!(r.neighbours().count(), 1, "still in the table");
    assert!(r.fix_in_reach(far, after), "knows none");
}
