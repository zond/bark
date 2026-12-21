//! What the phones and the screen are shown of the core: the status, the
//! pages of the neighbour table, the ring's counts and the screen's
//! state. Each reads the core and changes nothing, so they stand apart
//! from the loop that publishes them (`mod.rs`) and from the application
//! that publishes the ring's counts as its writes end (`app.rs`).

use bark_link::Status;
use bark_proto::{Core, Instant, Node, Position};

use super::{Cell, WAKE};

/// What the phone reads of `core` now, `installing` the version it is
/// about to install (spec "Phone link", Status).
pub(super) fn status(
    core: &Node,
    now: Instant,
    battery_mv: u16,
    installing: Option<u32>,
) -> Status {
    let external_power = crate::power::reported();
    let told = core.status(now);
    Status {
        ready: core.accepts_send(now),
        external_power,
        sleepy: core.sleepy(),
        carried: core.carried(),
        map_point: core.on_map_point(),
        booting: core.booting(),
        anchorless: core.in_anchorless_mode(),
        relays: core.relays_known(now),
        // The phone link's, as its phone reads it (`ble/`).
        boot_left_s: 0,
        address: core.address(),
        battery_mv: if external_power { 0 } else { battery_mv },
        inbox: core.inbox_len().min(u8::MAX as usize) as u8,
        heard: core.neighbour_counts(now).heard,
        // Its low 16 bits, which wrap after 65 535 releases.
        installing: installing.map_or(0, |v| v as u16),
        // Each link's own, as its phone reads it (`ble/`).
        phones: 0,
        gps_cn0: told.gps_cn0,
        gps_age: told.gps_age,
    }
}

/// The page of the neighbour table of `core` from slot `from`, as the
/// phone reads it, into `b`: the neighbours not expired from that slot
/// on, live or not, as many as fit, and the slot to ask for next, 0 at
/// the table's end (spec "Phone link", Neighbours); its length.
pub(super) fn neighbours_page(
    core: &Node,
    now: Instant,
    from: u8,
    b: &mut [u8; bark_link::neighbours::MAX_LEN],
) -> usize {
    use bark_link::neighbours::{ddbm, encode, Header, Neighbour, PER_PAGE};
    let table = core.neighbour_table();
    let anchor = core.anchor().map(|a| a.id);
    // Unread while the node knows no position to rebuild them near (spec
    // "Positions on the wire").
    let knows = core.knows_position();
    let mut page = [Neighbour::default(); PER_PAGE];
    let mut len = 0;
    let mut next = 0;
    for (slot, n) in table
        .unexpired(now)
        .filter(|&(s, _)| s >= usize::from(from))
    {
        if len == page.len() {
            next = slot as u8;
            break;
        }
        let age_s = now.since(n.last_heard).as_micros() / 1_000_000;
        let position = match knows {
            true => n.position,
            false => Position::default(),
        };
        page[len] = Neighbour {
            id: n.id,
            position,
            rssi_ddbm: ddbm(n.rssi),
            age_s: age_s.min(u64::from(u16::MAX)) as u16,
            sleepy: n.sleepy(),
            map_point: n.map_point,
            demoted: table.is_demoted(n, now),
            banned: table.is_banned(n, now),
            anchor: Some(n.id) == anchor,
            carried: n.carried,
            anchorless: n.anchorless(),
            proven: n.taken_at > Instant::ZERO,
            formats: n.formats.0,
        };
        len += 1;
    }
    let header = Header {
        floor_dbm: core
            .busy()
            .noise_floor_dbm(core.home())
            .clamp(i8::MIN.into(), i8::MAX.into()) as i8,
        next,
        own: match core.placed() {
            true => core.config().node.position,
            false => Position::default(),
        },
        formats: bark_proto::wire::Formats::OURS.0,
    };
    encode(&header, &page[..len], b)
}

/// Publish `status` with the count of each record's person's unread
/// items in the ring, at most 255 (spec "Phone link", Receiving, Status).
pub(super) fn publish_ring(status: Status) {
    use bark_link::phones::RECORDS;
    // A record counted again takes a step of its own; until all are,
    // the counts last published stand, and the loop comes round again.
    let counts = match crate::mailbox::with(|m| m.counts()) {
        None => Some([0; RECORDS]),
        Some(Some(c)) => Some(core::array::from_fn(|i| c[i].min(u32::from(u8::MAX)) as u8)),
        Some(None) => {
            WAKE.mailbox_changed();
            None
        }
    };
    crate::ble::publish(Status { inbox: 0, ..status }, counts);
}

/// What the e-paper shows of `core` now (`display.rs`, `bark-screen`):
/// the status the node tells a neighbour that asks
/// (spec "Neighbour status"), so that the two agree; but a relay that
/// leaves to turn sleepy shows as sleepy, the role it is turning to; and
/// what a hold of the button gives, as the core takes it
/// (node.md "Screen and buttons").
pub(super) fn screen(core: &Node, cell: &Cell, now: Instant) -> bark_screen::State {
    use bark_proto::status::Battery as Told;
    use bark_proto::Forced;
    use bark_screen::{Battery, Hold};
    let s = core.status(now);
    let battery = match s.battery {
        Told::Usb => Battery::Usb,
        Told::NotRead => Battery::NotRead,
        Told::Low => Battery::Low,
        Told::Percent(p) => Battery::Percent(p),
    };
    bark_screen::State {
        starting: core.booting(),
        placed: core.placed(),
        sleepy: s.sleepy || core.leaving(),
        anchored: s.anchored,
        carried: s.carried,
        battery,
        battery_left: cell
            .left(core, now)
            .map(|d| bark_screen::Left::from_minutes((d.as_micros() / 60_000_000) as u32)),
        heard: s.neighbours.heard,
        strong: s.neighbours.strong,
        both_ways: s.neighbours.both_ways,
        // The phone link's, which the screen fills in (`display::phone`).
        phone: bark_screen::Phone::Unpaired,
        // Not the pieces of the next block, which would redraw the
        // screen each gap for a figure nobody acts on.
        getting: (s.gathering.version != 0).then_some(bark_screen::Getting {
            version: s.gathering.version,
            complete: s.gathering.complete,
            blocks: s.gathering.blocks,
        }),
        hold: core.hold().map(|role| match role {
            Forced::Sleepy => Hold::Sleepy,
            Forced::Relay => Hold::Relay,
        }),
    }
}
