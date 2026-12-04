//! The node's ID, from the chip.

use bark_proto::NodeId;

/// The node's ID: the low 48 bits of the 64-bit factory device ID, all 32
/// of DEVICEID[0] and the low 16 of DEVICEID[1] (nRF52840 Product
/// Specification, FICR DEVICEID; spec "Node identity"). The same at every
/// boot.
pub fn node_id() -> NodeId {
    let ficr = embassy_nrf::pac::FICR;
    let low = ficr.deviceid(0).read() as u64;
    let high = ficr.deviceid(1).read() as u64;
    NodeId::from_u64(high << 32 | low)
}

/// The ID as twelve lowercase hex digits, the form every log line and the
/// USB serial number use.
pub fn node_id_hex() -> [u8; 2 * NodeId::LEN] {
    let digit = |n: u8| b"0123456789abcdef"[usize::from(n)];
    let mut hex = [0u8; 2 * NodeId::LEN];
    for (i, byte) in node_id().0.into_iter().enumerate() {
        hex[2 * i] = digit(byte >> 4);
        hex[2 * i + 1] = digit(byte & 0x0F);
    }
    hex
}
