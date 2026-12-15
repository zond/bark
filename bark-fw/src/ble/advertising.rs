//! The advertising: how often the node advertises and what it says, until
//! a phone connects.

use bark_link::phones::RECORDS;
use bark_link::{le_bytes, uuid};
use nrf_sdc::{self as sdc, SoftdeviceController};
use trouble_host::prelude::*;

use super::bonds::information;
use super::controller::ADV_DATA;
use super::gatt::Server;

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

/// Advertise until a phone connects (roadmap D120): the service's UUID,
/// or on a public node the public node's (spec "Phone link", Public nodes).
pub(super) async fn advertise<'v, 's>(
    peripheral: &mut Peripheral<'v, SoftdeviceController<'static>, DefaultPacketPool>,
    server: &'s Server<'v>,
    name: &str,
    public: bool,
) -> Result<GattConnection<'v, 's, DefaultPacketPool>, BleHostError<sdc::Error>> {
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
    let advertiser = peripheral
        .advertise(
            &params,
            Advertisement::ConnectableScannableUndirected {
                adv_data: &adv[..adv_len],
                scan_data: &scan[..scan_len],
            },
        )
        .await?;
    log::info!(
        "ble: advertising every {} us, public {}",
        ADV_UNITS * 625,
        public
    );
    let conn = advertiser.accept().await?;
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
        "ble: connected peer={:?} record={:?} interval_us={} latency={} timeout_ms={}",
        peer,
        bonded,
        p.conn_interval.as_micros(),
        p.peripheral_latency,
        p.supervision_timeout.as_millis()
    );
    Ok(conn.with_attribute_server(server)?)
}
