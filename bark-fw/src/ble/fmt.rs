//! Log lines for the host's errors and the phone's ATT requests, written
//! field by field, as the derived `Debug` costs flash.

use nrf_sdc as sdc;
use trouble_host::att::{AttClient, AttCmd, AttReq};
use trouble_host::prelude::*;

/// Log an ATT request from the phone, the written bytes only by count, so
/// that the bench sees each step of a connection.
pub(super) fn log_request(att: &AttClient<'_>) {
    log::info!("ble: att {}", AttLine(att));
}

/// An ATT request, each field by itself: the PDUs' derived `Debug` cost
/// 1.2 KB of flash.
struct AttLine<'a, 'd>(&'a AttClient<'d>);

impl core::fmt::Display for AttLine<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            AttClient::Request(AttReq::Write { handle, data })
            | AttClient::Command(AttCmd::Write { handle, data }) => {
                write!(f, "write handle={} len={}", handle, data.len())
            }
            AttClient::Request(AttReq::PrepareWrite {
                handle,
                offset,
                value,
            }) => write!(
                f,
                "prepare write handle={} offset={} len={}",
                handle,
                offset,
                value.len()
            ),
            AttClient::Request(AttReq::Read { handle }) => write!(f, "read handle={}", handle),
            AttClient::Request(AttReq::ReadBlob { handle, offset }) => {
                write!(f, "read blob handle={} offset={}", handle, offset)
            }
            AttClient::Request(AttReq::ReadMultiple { handles }) => {
                write!(f, "read multiple handles={}", handles.len() / 2)
            }
            AttClient::Request(AttReq::ReadByGroupType {
                start,
                end,
                group_type: uuid,
            }) => write!(
                f,
                "read by group type start={} end={} type={}",
                start,
                end,
                UuidHex(uuid)
            ),
            AttClient::Request(AttReq::ReadByType {
                start,
                end,
                attribute_type: uuid,
            }) => write!(
                f,
                "read by type start={} end={} type={}",
                start,
                end,
                UuidHex(uuid)
            ),
            AttClient::Request(AttReq::FindInformation {
                start_handle,
                end_handle,
            }) => write!(
                f,
                "find information start={} end={}",
                start_handle, end_handle
            ),
            AttClient::Request(AttReq::FindByTypeValue {
                start_handle,
                end_handle,
                att_type,
                att_value,
            }) => write!(
                f,
                "find by type value start={} end={} type={:04x} len={}",
                start_handle,
                end_handle,
                att_type,
                att_value.len()
            ),
            AttClient::Request(AttReq::ExchangeMtu { mtu }) => write!(f, "exchange mtu={}", mtu),
            AttClient::Request(AttReq::ExecuteWrite { flags }) => {
                write!(f, "execute write flags={}", flags)
            }
            AttClient::Confirmation(_) => f.write_str("confirmation"),
        }
    }
}

/// A UUID as hex digits, most significant first, as the specification
/// writes them.
struct UuidHex<'a>(&'a Uuid);

impl core::fmt::Display for UuidHex<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0
            .as_raw()
            .iter()
            .rev()
            .try_for_each(|b| write!(f, "{:02x}", b))
    }
}

/// A host error as its variant's name and, where it carries one, the
/// code a specification gives it. The derived `Debug` would bring in the
/// controller's status names and every nested error's `Debug`, kilobytes
/// of flash for lines that rarely print.
pub(super) struct HostError<'a>(pub(super) &'a trouble_host::Error);

/// [`HostError`], or the controller's error: an nRF errno, negated
/// (`nrf_mpsl::Error`).
pub(super) struct StackError<'a>(pub(super) &'a BleHostError<sdc::Error>);

impl core::fmt::Display for StackError<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            BleHostError::Controller(c) => write!(f, "controller {}", i32::from(*c)),
            BleHostError::BleHost(e) => HostError(e).fmt(f),
        }
    }
}

impl core::fmt::Display for HostError<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use trouble_host::Error as H;
        let name = match self.0 {
            // Bluetooth Core, Vol 1, Part F: controller error codes.
            H::Hci(s) => return write!(f, "hci 0x{:02x}", u8::from(*s)),
            // Bluetooth Core, Vol 3, Part F, 3.4.1.1: ATT error codes.
            H::Att(c) => return write!(f, "att 0x{:02x}", c.to_u8()),
            H::Security(r) => return write!(f, "security {r:?}"),
            H::HciDecode(_) => "HciDecode",
            H::InsufficientSpace => "InsufficientSpace",
            H::InvalidValue => "InvalidValue",
            H::UnexpectedDataLength { .. } => "UnexpectedDataLength",
            H::CannotConstructGattValue(_) => "CannotConstructGattValue",
            H::ConfigFilterAcceptListIsEmpty => "ConfigFilterAcceptListIsEmpty",
            H::UnexpectedGattResponse => "UnexpectedGattResponse",
            H::MalformedCharacteristicDeclaration { .. } => "MalformedCharacteristicDeclaration",
            H::InvalidCharacteristicDeclarationData => "InvalidCharacteristicDeclarationData",
            H::FailedToFinalize { .. } => "FailedToFinalize",
            H::CodecError(_) => "CodecError",
            H::ExtendedAdvertisingNotSupported => "ExtendedAdvertisingNotSupported",
            H::InvalidUuidLength(_) => "InvalidUuidLength",
            H::Advertisement(_) => "Advertisement",
            H::L2capConnectError(_) => "L2capConnectError",
            H::InvalidChannelId => "InvalidChannelId",
            H::NoChannelAvailable => "NoChannelAvailable",
            H::NotFound => "NotFound",
            H::InvalidState => "InvalidState",
            H::OutOfMemory => "OutOfMemory",
            H::NotSupported => "NotSupported",
            H::ChannelClosed => "ChannelClosed",
            H::Timeout => "Timeout",
            H::Busy => "Busy",
            H::NoPermits => "NoPermits",
            H::Disconnected => "Disconnected",
            H::ConnectionLimitReached => "ConnectionLimitReached",
            H::GattSubscriberLimitReached => "GattSubscriberLimitReached",
            H::AlreadyInUse => "AlreadyInUse",
            H::Other => "Other",
        };
        f.write_str(name)
    }
}
