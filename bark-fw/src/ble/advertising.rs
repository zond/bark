//! The advertising: how often the node advertises and what it says, until
//! a phone connects, and the guests' bits beside it.

use bark_link::phones::RECORDS;
use bark_link::{le_bytes, uuid, GuestBits};
use bt_hci::cmd::le::LeSetExtAdvEnable;
use embassy_futures::select::{select, Either};
use nrf_sdc::{self as sdc, SoftdeviceController};
use trouble_host::prelude::*;

use super::bonds::information;
use super::controller::ADV_DATA;
use super::fmt::StackError;
use super::gatt::Server;
use super::state::{BITS_RAISED, GUEST_BITS};

/// The advertising interval, 1022.5 ms, 1636 of the 0.625 ms units of the
/// advertising parameters (Vol 4 Part E §7.8.5; roadmap D120). The host
/// takes it as an embassy duration, in ticks of 1/32 768 s, and truncates
/// it to the units: so it is given as the ticks just over 1636 units,
/// since 1 022 500 µs truncated to ticks would make 1635.
///
/// For the bench, `BARK_ADV_INTERVAL_MS` at build time sets another, in
/// whole ms that are whole units (multiples of 5 ms), from the 20 ms the
/// advertising parameters allow (Vol 4 Part E §7.8.5): to see whether how
/// often the node advertises changes how often a central connects.
const ADV_UNITS: u64 = match option_env!("BARK_ADV_INTERVAL_MS") {
    None => 1636,
    Some(ms) => {
        let us = bark_parts::update::decimal(ms) as u64 * 1000;
        assert!(
            us.is_multiple_of(625),
            "BARK_ADV_INTERVAL_MS is a multiple of 5"
        );
        assert!(
            us >= 20_000 && us <= 10_240_000,
            "BARK_ADV_INTERVAL_MS is 20 to 10240"
        );
        us / 625
    }
};
const ADV_INTERVAL: embassy_time::Duration = embassy_time::Duration::from_ticks(
    (ADV_UNITS * 625 * embassy_time::TICK_HZ).div_ceil(1_000_000),
);
const _: () = assert!(ADV_INTERVAL.as_micros() / 625 == ADV_UNITS);

/// The pause after advertising fails to start, so that a controller that
/// refuses keeps the log readable and the executor free.
pub(super) const ADV_RETRY: embassy_time::Duration = embassy_time::Duration::from_secs(1);

/// The guests' bits up now, which a public node advertises (spec "Phone
/// link", The guests' bits); none on a node that is not public.
fn bits_up(public: bool) -> GuestBits {
    let now = embassy_time::Instant::now().as_micros();
    match public {
        true => GUEST_BITS.lock(|b| b.borrow().up(now)),
        false => GuestBits(0),
    }
}

/// The second advertisement's data, `bits` as Service Data under the
/// public node's UUID, into `b`; its length.
fn second_data(bits: GuestBits, b: &mut [u8; ADV_DATA]) -> Result<usize, BleHostError<sdc::Error>> {
    Ok(AdStructure::encode_slice(
        &[AdStructure::Unknown {
            ty: GuestBits::AD_TYPE,
            data: &bits.service_data(),
        }],
        b,
    )?)
}

/// Wait until the guests' bits up differ from `bits`: raised
/// ([`BITS_RAISED`]), or one down at its end.
async fn bits_moved(public: bool, bits: GuestBits) -> GuestBits {
    loop {
        let now = embassy_time::Instant::now().as_micros();
        match GUEST_BITS.lock(|b| b.borrow().next_end(now)) {
            Some(end) => {
                let at = embassy_time::Instant::from_micros(end);
                let _ = select(BITS_RAISED.wait(), embassy_time::Timer::at(at)).await;
            }
            None => BITS_RAISED.wait().await,
        }
        let new = bits_up(public);
        if new != bits {
            return new;
        }
    }
}

/// Advertise until a phone connects (roadmap D120): the service's UUID,
/// or on a public node the public node's (spec "Phone link", Public
/// nodes), and on a public node with a guests' bit up a second
/// advertisement beside it, legacy, neither connectable nor scannable, at
/// the same interval and from the same address, which carries the bits
/// (The guests' bits). `None` when the bits come to need the second
/// advertisement or no longer need it, to be begun anew; while it runs, a
/// change of the bits up changes its data alone, so that the first runs
/// on undisturbed.
pub(super) async fn advertise<'v, 's>(
    peripheral: &mut Peripheral<'v, SoftdeviceController<'static>, DefaultPacketPool>,
    stack: &super::Stack,
    server: &'s Server<'v>,
    name: &str,
    public: bool,
) -> Result<Option<GattConnection<'v, 's, DefaultPacketPool>>, BleHostError<sdc::Error>> {
    let uuid = match public {
        true => uuid::PUBLIC_NODE,
        false => uuid::SERVICE,
    };
    let mut adv = [0; ADV_DATA];
    let adv_len = AdStructure::encode_slice(
        &[
            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
            AdStructure::CompleteServiceUuids128(&[le_bytes(uuid)]),
        ],
        &mut adv,
    )?;
    let mut scan = [0; ADV_DATA];
    let scan_len = AdStructure::encode_slice(
        &[AdStructure::CompleteLocalName(name.as_bytes())],
        &mut scan,
    )?;
    let params = AdvertisementParameters {
        interval_min: ADV_INTERVAL,
        interval_max: ADV_INTERVAL,
        ..Default::default()
    };
    let mut bits = bits_up(public);
    let mut second = [0; ADV_DATA];
    let second_len = second_data(bits, &mut second)?;
    fn second_set(params: AdvertisementParameters, data: &[u8]) -> AdvertisementSet<'_> {
        AdvertisementSet {
            params,
            data: Advertisement::NonconnectableNonscannableUndirected { adv_data: data },
            address: None,
        }
    }
    let sets = [
        AdvertisementSet {
            params,
            data: Advertisement::ConnectableScannableUndirected {
                adv_data: &adv[..adv_len],
                scan_data: &scan[..scan_len],
            },
            address: None,
        },
        second_set(params, &second[..second_len]),
    ];
    let mut handles = AdvertisementSet::handles(&sets);
    let n = if bits == GuestBits(0) { 1 } else { 2 };
    // The host sets each set's parameters without turning it off first,
    // which the controller refuses for a set still on (Vol 4 Part E
    // §7.8.53), as the second is when stopping it after the last connect
    // failed: every set goes off first, which leaves one already off as
    // it is (§7.8.56).
    if let Err(e) = stack.command(LeSetExtAdvEnable::new(false, &[])).await {
        log::warn!("ble: stopping the advertisements {}", StackError(&e));
    }
    let advertiser = peripheral
        .advertise_ext(&sets[..n], &mut handles[..n])
        .await?;
    log::info!("ble: advertising, public {} bits {:016x}", public, bits.0);
    let follow = async {
        loop {
            let new = bits_moved(public, bits).await;
            if (new == GuestBits(0)) != (n == 1) {
                return Ok::<(), BleHostError<sdc::Error>>(());
            }
            let len = second_data(new, &mut second)?;
            peripheral
                .update_adv_data_ext(&[second_set(params, &second[..len])], &mut handles[1..])
                .await?;
            bits = new;
            log::info!("ble: advertising bits {:016x}", bits.0);
        }
    };
    let conn = match select(advertiser.accept(), follow).await {
        Either::First(conn) => conn?,
        Either::Second(Ok(())) => return Ok(None),
        Either::Second(Err(e)) => return Err(e),
    };
    // The connection ends the first set alone: the second stops with it,
    // as the node sends it only while it advertises. Should that fail, the
    // next start turns it off.
    if n == 2 {
        if let Err(e) = stack
            .command(LeSetExtAdvEnable::new(false, &handles[1..]))
            .await
        {
            log::error!("ble: stopping the second advertisement {}", StackError(&e));
        }
    }
    let p = conn.params();
    // The record whose bond's identity, by its address or its IRK, is
    // this peer's: a bonded phone that has none is refused its key by the
    // host, and its link ends at once (spec "Phone link", The removed
    // phone).
    let peer = conn.peer_address();
    let bonded = crate::phones::read(|p| {
        (0..RECORDS).find(|&i| {
            p.get(i)
                .and_then(|r| r.bond)
                .is_some_and(|b| information(&b).identity.match_address(&peer))
        })
    });
    log::info!(
        "ble: connected peer={} {:02x?} record={:?} interval_us={} latency={} timeout_ms={}",
        peer.kind.into_inner(),
        peer.addr.raw(),
        bonded,
        p.conn_interval.as_micros(),
        p.peripheral_latency,
        p.supervision_timeout.as_millis()
    );
    Ok(Some(conn.with_attribute_server(server)?))
}
