//! Pairing and the bonds: which record a link's phone is, the bonds the
//! host holds, and what a pairing settles.

use bark_link::phones::{Keys, RECORDS};
use trouble_host::prelude::*;

use super::fmt::HostError;
use super::{Stack, BONDS};

/// The host holds the records' bonds and no other: one a pairing added
/// that no record took goes, and one a record holds that the host does
/// not comes back.
pub(super) fn hold_records(stack: &Stack) {
    let mut want: heapless::Vec<BondInformation, RECORDS> = heapless::Vec::new();
    for b in crate::phones::read(|p| p.records.map(|r| r.and_then(|r| r.bond)))
        .into_iter()
        .flatten()
    {
        let _ = want.push(information(&b));
    }
    let mut other: heapless::Vec<Identity, BONDS> = heapless::Vec::new();
    let mut held: heapless::Vec<BondInformation, BONDS> = heapless::Vec::new();
    stack.with_bond_information(|bonds| {
        for b in bonds {
            match want.contains(b) {
                true => {
                    let _ = held.push(b.clone());
                }
                false => {
                    let _ = other.push(b.identity);
                }
            }
        }
    });
    for i in other {
        if let Err(e) = stack.remove_bond_information(i) {
            log::error!("ble: removing a bond {}", HostError(&e));
        }
    }
    for b in want.into_iter().filter(|b| !held.contains(b)) {
        if let Err(e) = stack.add_bond_information(b) {
            log::error!("ble: a record's bond {}", HostError(&e));
        }
    }
}

/// The phone of record `i` unpairs (spec "Phone link", Public nodes): its bond
/// goes, in the host and in flash, and its home stays; with the last bond
/// gone the node is public, as one nobody has paired with is, and its
/// screen says `PHONE UNPAIRED`.
pub(super) fn unpair(stack: &Stack, i: usize) {
    crate::phones::with(|p| p.unpair(i));
    hold_records(stack);
    log::info!("ble: record {} unpaired by its phone; its home stays", i);
}

/// The record whose phone the link is: encrypted with an authenticated
/// key, which only a record's bond gives, as the host holds no other
/// ([`hold_records`]), and the record whose bond names the peer.
pub(super) fn record_of(conn: &GattConnection<'_, '_, DefaultPacketPool>) -> Option<usize> {
    let raw = conn.raw();
    if raw.security_level().ok() != Some(SecurityLevel::EncryptedAuthenticated) {
        return None;
    }
    let peer = raw.peer_identity();
    crate::phones::read(|p| {
        (0..RECORDS).find(|&i| {
            p.get(i)
                .and_then(|r| r.bond)
                .is_some_and(|b| information(&b).identity.match_identity(&peer))
        })
    })
}

/// The phone's identity address, as the host knows it: a pairing from a
/// phone a record's bond names is taken on a full node
/// (spec "Phone link", Pairing).
pub(super) fn identity(conn: &GattConnection<'_, '_, DefaultPacketPool>) -> (u8, [u8; 6]) {
    let a = conn.raw().peer_identity().addr;
    let mut addr = [0u8; 6];
    addr.copy_from_slice(a.addr.raw());
    (a.kind.into_inner(), addr)
}

/// The paired phone on `conn` is linked today: its record keeps the day,
/// written when it changes (spec "Phone link", Phones).
pub(super) fn linked(conn: &GattConnection<'_, '_, DefaultPacketPool>) {
    let Some(i) = record_of(conn) else {
        return;
    };
    let day = crate::phones::today();
    let known = crate::phones::read(|p| p.get(i).map(|r| r.day));
    if day != 0 && known.is_some_and(|d| d != day) {
        crate::phones::with(|p| p.seen(i, day));
    }
}

/// After a pairing: an authenticated pairing that bonds, by the code on
/// the node's screen, so someone was at the node, takes a record, or
/// replaces the bond of the record whose bond names the same phone; on a
/// node with every record in use and a phone paired it is refused, and
/// its link closed (spec "Phone link", Pairing). A Just Works pairing, or
/// one that does not bond, changes no record, and its link is closed. The
/// host then holds the records' bonds and no other, so that a refused
/// pairing leaves every record's bond as it was, even one the host
/// replaced as the same phone's.
pub(super) fn settle(
    stack: &Stack,
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    level: SecurityLevel,
    bond: Option<BondInformation>,
) {
    let authenticated = level == SecurityLevel::EncryptedAuthenticated;
    let paired = bond
        .as_ref()
        .filter(|b| b.is_bonded && authenticated)
        .map(keys_of);
    match paired {
        Some(keys) => {
            let newest = crate::mailbox::with(|m| m.newest()).unwrap_or(0);
            match crate::phones::with(|p| p.pair(keys, newest)) {
                Ok(how) => {
                    log::info!("ble: paired, {:?}, {}", how, Whose(&keys));
                }
                Err(bark_link::phones::Full) => {
                    log::warn!("ble: paired, but every record is in use; refused and closed");
                    crate::display::full();
                    conn.raw().disconnect();
                }
            }
        }
        None if level != SecurityLevel::NoEncryption => {
            log::warn!("ble: a pairing that is not authenticated or does not bond; closed");
            conn.raw().disconnect();
        }
        None => {}
    }
    hold_records(stack);
}

/// Whose a bond is, for the log: the identity address's kind and bytes,
/// most significant first as phones show them, and a fingerprint of its
/// IRK, the first byte of its sum, so that two logs tell whether the bond
/// is the same phone's.
pub(super) struct Whose<'a>(pub(super) &'a Keys);

impl core::fmt::Display for Whose<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let a = self.0.addr;
        write!(
            f,
            "phone kind={} addr={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} irk=",
            self.0.kind, a[5], a[4], a[3], a[2], a[1], a[0]
        )?;
        match self.0.irk {
            Some(k) => write!(f, "{:02x}", k.iter().fold(0u8, |s, b| s.wrapping_add(*b))),
            None => f.write_str("none"),
        }
    }
}

/// The host's bond of a record's.
pub(super) fn information(b: &Keys) -> BondInformation {
    BondInformation::new(
        Identity {
            addr: Address::new(AddrKind::new(b.kind), BdAddr::new(b.addr)),
            irk: b.irk.and_then(IdentityResolvingKey::from_le_bytes),
        },
        LongTermKey::from_le_bytes(b.ltk),
        SecurityLevel::EncryptedAuthenticated,
        true,
    )
}

/// The keys to keep of a new pairing's bond: the phone discovers the table
/// of this version as it pairs, and has not subscribed yet.
fn keys_of(b: &BondInformation) -> Keys {
    let mut addr = [0u8; 6];
    addr.copy_from_slice(b.identity.addr.addr.raw());
    Keys {
        kind: b.identity.addr.kind.into_inner(),
        addr,
        irk: b.identity.irk.map(|k| k.to_le_bytes()),
        ltk: b.ltk.to_le_bytes(),
        seen: bark_link::VERSION,
        service_changed: false,
    }
}
