use serde::{Deserialize, Serialize};

use crate::cemi::{CemiDestination, CemiFrame, CemiMessageCode};
use crate::mgmt::{Apdu, decode_npdu};

/// Decoded KNX bus telegram suitable for logging, API streaming, and Bus Monitor UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BusTelegram {
    pub source: String,
    pub destination: String,
    pub is_group: bool,
    pub message_code: String,
    pub apci: String,
    pub payload_hex: String,
    pub raw_cemi_hex: String,
}

impl BusTelegram {
    /// Decodes a [`CemiFrame`] into a human- and API-friendly [`BusTelegram`].
    pub fn from_cemi(frame: &CemiFrame) -> Self {
        let (destination, is_group) = match frame.destination {
            CemiDestination::Group(ga) => (ga.to_string(), true),
            CemiDestination::Individual(pa) => (pa.to_string(), false),
        };

        let message_code = match frame.message_code {
            CemiMessageCode::LDataReq => "L_Data.req".to_string(),
            CemiMessageCode::LDataInd => "L_Data.ind".to_string(),
            CemiMessageCode::LDataCon => "L_Data.con".to_string(),
            CemiMessageCode::Other(raw) => format!("0x{raw:02X}"),
        };

        let (apci, payload_bytes) = match decode_npdu(&frame.npdu) {
            Ok((_tpci, Some(apdu))) => match apdu {
                Apdu::GroupValueRead => ("GroupValueRead".to_string(), Vec::new()),
                Apdu::GroupValueResponse(d) => ("GroupValueResponse".to_string(), d),
                Apdu::GroupValueWrite(d) => ("GroupValueWrite".to_string(), d),
                Apdu::IndividualAddressWrite(pa) => (
                    format!("IndividualAddressWrite({pa})"),
                    pa.to_be_bytes().to_vec(),
                ),
                Apdu::IndividualAddressRead => ("IndividualAddressRead".to_string(), Vec::new()),
                Apdu::IndividualAddressResponse => {
                    ("IndividualAddressResponse".to_string(), Vec::new())
                }
                Apdu::DeviceDescriptorRead { descriptor_type } => (
                    format!("DeviceDescriptorRead({descriptor_type})"),
                    Vec::new(),
                ),
                Apdu::DeviceDescriptorResponse {
                    descriptor_type,
                    data,
                } => (format!("DeviceDescriptorResponse({descriptor_type})"), data),
                Apdu::MemoryRead { count, address } => {
                    (format!("MemoryRead(0x{address:04X}, {count})"), Vec::new())
                }
                Apdu::MemoryResponse { address, data, .. } => {
                    (format!("MemoryResponse(0x{address:04X})"), data)
                }
                Apdu::MemoryWrite { address, data, .. } => {
                    (format!("MemoryWrite(0x{address:04X})"), data)
                }
                Apdu::PropertyValueRead {
                    object_index,
                    property_id,
                    ..
                } => (
                    format!("PropertyValueRead(obj={object_index}, pid={property_id})"),
                    Vec::new(),
                ),
                Apdu::PropertyValueResponse {
                    object_index,
                    property_id,
                    data,
                    ..
                } => (
                    format!("PropertyValueResponse(obj={object_index}, pid={property_id})"),
                    data,
                ),
                Apdu::PropertyValueWrite {
                    object_index,
                    property_id,
                    data,
                    ..
                } => (
                    format!("PropertyValueWrite(obj={object_index}, pid={property_id})"),
                    data,
                ),
                Apdu::FunctionPropertyCommand {
                    object_index,
                    property_id,
                    data,
                } => (
                    format!("FunctionPropertyCommand(obj={object_index}, pid={property_id})"),
                    data,
                ),
                Apdu::FunctionPropertyStateRead {
                    object_index,
                    property_id,
                    data,
                } => (
                    format!("FunctionPropertyStateRead(obj={object_index}, pid={property_id})"),
                    data,
                ),
                Apdu::FunctionPropertyStateResponse {
                    object_index,
                    property_id,
                    return_code,
                    data,
                } => (
                    format!(
                        "FunctionPropertyStateResponse(obj={object_index}, pid={property_id}, rc=0x{return_code:02X})"
                    ),
                    data,
                ),
                Apdu::Restart => ("Restart".to_string(), Vec::new()),
                Apdu::Unknown { apci, data } => (format!("Unknown(0x{apci:03X})"), data),
            },
            Ok((tpci, None)) => (format!("TPCI({tpci:?})"), Vec::new()),
            Err(_) => ("RawNPDU".to_string(), frame.npdu.clone()),
        };

        let raw_cemi_hex = frame
            .encode()
            .map(|b| to_hex(&b))
            .unwrap_or_else(|_| String::new());

        Self {
            source: frame.source.to_string(),
            destination,
            is_group,
            message_code,
            apci,
            payload_hex: to_hex(&payload_bytes),
            raw_cemi_hex,
        }
    }
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}
