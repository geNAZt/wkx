use crate::error::KnxError;
use crate::types::IndividualAddress;

/// Transport layer control information (TPCI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tpci {
    UnnumberedData,
    NumberedData(u8),
    Connect,
    Disconnect,
    Ack(u8),
    Nak(u8),
}

/// Application layer protocol data unit (APDU).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Apdu {
    GroupValueRead,
    GroupValueResponse(Vec<u8>),
    GroupValueWrite(Vec<u8>),
    IndividualAddressWrite(IndividualAddress),
    IndividualAddressRead,
    IndividualAddressResponse,
    DeviceDescriptorRead {
        descriptor_type: u8,
    },
    DeviceDescriptorResponse {
        descriptor_type: u8,
        data: Vec<u8>,
    },
    MemoryRead {
        count: u8,
        address: u16,
    },
    MemoryResponse {
        count: u8,
        address: u16,
        data: Vec<u8>,
    },
    MemoryWrite {
        count: u8,
        address: u16,
        data: Vec<u8>,
    },
    PropertyValueRead {
        object_index: u8,
        property_id: u8,
        count: u8,
        start_index: u16,
    },
    PropertyValueResponse {
        object_index: u8,
        property_id: u8,
        count: u8,
        start_index: u16,
        data: Vec<u8>,
    },
    PropertyValueWrite {
        object_index: u8,
        property_id: u8,
        count: u8,
        start_index: u16,
        data: Vec<u8>,
    },
    FunctionPropertyCommand {
        object_index: u8,
        property_id: u8,
        data: Vec<u8>,
    },
    FunctionPropertyStateRead {
        object_index: u8,
        property_id: u8,
        data: Vec<u8>,
    },
    FunctionPropertyStateResponse {
        object_index: u8,
        property_id: u8,
        return_code: u8,
        data: Vec<u8>,
    },
    Restart,
    Unknown {
        apci: u16,
        data: Vec<u8>,
    },
}

const APCI_GROUP_VALUE_READ: u16 = 0x000;
const APCI_GROUP_VALUE_RESPONSE_BASE: u16 = 0x040;
const APCI_GROUP_VALUE_WRITE_BASE: u16 = 0x080;
const APCI_INDIVIDUAL_ADDR_WRITE: u16 = 0x0C0;
const APCI_INDIVIDUAL_ADDR_READ: u16 = 0x100;
const APCI_INDIVIDUAL_ADDR_RESPONSE: u16 = 0x140;
const APCI_MEMORY_READ_BASE: u16 = 0x200;
const APCI_MEMORY_RESPONSE_BASE: u16 = 0x240;
const APCI_MEMORY_WRITE_BASE: u16 = 0x280;
const APCI_FUNCTION_PROPERTY_COMMAND: u16 = 0x2C7;
const APCI_FUNCTION_PROPERTY_STATE_READ: u16 = 0x2C8;
const APCI_FUNCTION_PROPERTY_STATE_RESPONSE: u16 = 0x2C9;
const APCI_DEVICE_DESC_READ_BASE: u16 = 0x300;
const APCI_DEVICE_DESC_RESP_BASE: u16 = 0x340;
const APCI_RESTART: u16 = 0x380;
const APCI_PROPERTY_VALUE_READ: u16 = 0x3D5;
const APCI_PROPERTY_VALUE_RESPONSE: u16 = 0x3D6;
const APCI_PROPERTY_VALUE_WRITE: u16 = 0x3D7;

/// Encodes TPCI + optional APDU into NPDU bytes (`npdu[0]` is TPCI + upper 2 bits of APCI).
pub fn encode_npdu(tpci: Tpci, apdu: Option<&Apdu>) -> Result<Vec<u8>, KnxError> {
    match tpci {
        Tpci::Connect => Ok(vec![0x80]),
        Tpci::Disconnect => Ok(vec![0x81]),
        Tpci::Ack(seq) => {
            if seq > 15 {
                return Err(KnxError::InvalidFrame("TPCI ACK sequence > 15"));
            }
            Ok(vec![0xC2 | (seq << 2)])
        }
        Tpci::Nak(seq) => {
            if seq > 15 {
                return Err(KnxError::InvalidFrame("TPCI NAK sequence > 15"));
            }
            Ok(vec![0xC3 | (seq << 2)])
        }
        Tpci::UnnumberedData | Tpci::NumberedData(_) => {
            let tpci_bits = match tpci {
                Tpci::UnnumberedData => 0x00u8,
                Tpci::NumberedData(seq) => {
                    if seq > 15 {
                        return Err(KnxError::InvalidFrame("TPCI sequence > 15"));
                    }
                    0x40 | (seq << 2)
                }
                _ => 0x00,
            };

            let Some(apdu) = apdu else {
                return Err(KnxError::InvalidFrame("data TPCI requires an APDU"));
            };

            let mut out = Vec::new();
            match apdu {
                Apdu::GroupValueRead => push_apci(&mut out, tpci_bits, APCI_GROUP_VALUE_READ),
                Apdu::GroupValueResponse(data) => {
                    encode_group_payload(&mut out, tpci_bits, APCI_GROUP_VALUE_RESPONSE_BASE, data);
                }
                Apdu::GroupValueWrite(data) => {
                    encode_group_payload(&mut out, tpci_bits, APCI_GROUP_VALUE_WRITE_BASE, data);
                }
                Apdu::IndividualAddressWrite(pa) => {
                    push_apci(&mut out, tpci_bits, APCI_INDIVIDUAL_ADDR_WRITE);
                    out.extend_from_slice(&pa.to_be_bytes());
                }
                Apdu::IndividualAddressRead => {
                    push_apci(&mut out, tpci_bits, APCI_INDIVIDUAL_ADDR_READ);
                }
                Apdu::IndividualAddressResponse => {
                    push_apci(&mut out, tpci_bits, APCI_INDIVIDUAL_ADDR_RESPONSE);
                }
                Apdu::DeviceDescriptorRead { descriptor_type } => {
                    push_apci(
                        &mut out,
                        tpci_bits,
                        APCI_DEVICE_DESC_READ_BASE | u16::from(*descriptor_type & 0x3F),
                    );
                }
                Apdu::DeviceDescriptorResponse {
                    descriptor_type,
                    data,
                } => {
                    push_apci(
                        &mut out,
                        tpci_bits,
                        APCI_DEVICE_DESC_RESP_BASE | u16::from(*descriptor_type & 0x3F),
                    );
                    out.extend_from_slice(data);
                }
                Apdu::MemoryRead { count, address } => {
                    if *count > 15 {
                        return Err(KnxError::InvalidFrame("A_Memory_Read count > 15"));
                    }
                    push_apci(
                        &mut out,
                        tpci_bits,
                        APCI_MEMORY_READ_BASE | u16::from(*count & 0x0F),
                    );
                    out.extend_from_slice(&address.to_be_bytes());
                }
                Apdu::MemoryResponse {
                    count,
                    address,
                    data,
                } => {
                    if *count > 15 {
                        return Err(KnxError::InvalidFrame("A_Memory_Response count > 15"));
                    }
                    push_apci(
                        &mut out,
                        tpci_bits,
                        APCI_MEMORY_RESPONSE_BASE | u16::from(*count & 0x0F),
                    );
                    out.extend_from_slice(&address.to_be_bytes());
                    out.extend_from_slice(data);
                }
                Apdu::MemoryWrite {
                    count,
                    address,
                    data,
                } => {
                    if *count > 15 {
                        return Err(KnxError::InvalidFrame("A_Memory_Write count > 15"));
                    }
                    push_apci(
                        &mut out,
                        tpci_bits,
                        APCI_MEMORY_WRITE_BASE | u16::from(*count & 0x0F),
                    );
                    out.extend_from_slice(&address.to_be_bytes());
                    out.extend_from_slice(data);
                }
                Apdu::PropertyValueRead {
                    object_index,
                    property_id,
                    count,
                    start_index,
                } => {
                    push_apci(&mut out, tpci_bits, APCI_PROPERTY_VALUE_READ);
                    push_prop_header(&mut out, *object_index, *property_id, *count, *start_index)?;
                }
                Apdu::PropertyValueResponse {
                    object_index,
                    property_id,
                    count,
                    start_index,
                    data,
                } => {
                    push_apci(&mut out, tpci_bits, APCI_PROPERTY_VALUE_RESPONSE);
                    push_prop_header(&mut out, *object_index, *property_id, *count, *start_index)?;
                    out.extend_from_slice(data);
                }
                Apdu::PropertyValueWrite {
                    object_index,
                    property_id,
                    count,
                    start_index,
                    data,
                } => {
                    push_apci(&mut out, tpci_bits, APCI_PROPERTY_VALUE_WRITE);
                    push_prop_header(&mut out, *object_index, *property_id, *count, *start_index)?;
                    out.extend_from_slice(data);
                }
                Apdu::FunctionPropertyCommand {
                    object_index,
                    property_id,
                    data,
                } => {
                    push_apci(&mut out, tpci_bits, APCI_FUNCTION_PROPERTY_COMMAND);
                    out.push(*object_index);
                    out.push(*property_id);
                    out.extend_from_slice(data);
                }
                Apdu::FunctionPropertyStateRead {
                    object_index,
                    property_id,
                    data,
                } => {
                    push_apci(&mut out, tpci_bits, APCI_FUNCTION_PROPERTY_STATE_READ);
                    out.push(*object_index);
                    out.push(*property_id);
                    out.extend_from_slice(data);
                }
                Apdu::FunctionPropertyStateResponse {
                    object_index,
                    property_id,
                    return_code,
                    data,
                } => {
                    push_apci(&mut out, tpci_bits, APCI_FUNCTION_PROPERTY_STATE_RESPONSE);
                    out.push(*object_index);
                    out.push(*property_id);
                    out.push(*return_code);
                    out.extend_from_slice(data);
                }
                Apdu::Restart => push_apci(&mut out, tpci_bits, APCI_RESTART),
                Apdu::Unknown { apci, data } => {
                    push_apci(&mut out, tpci_bits, *apci & 0x03FF);
                    out.extend_from_slice(data);
                }
            }
            Ok(out)
        }
    }
}

/// Decodes NPDU bytes into `(Tpci, Option<Apdu>)`.
pub fn decode_npdu(npdu: &[u8]) -> Result<(Tpci, Option<Apdu>), KnxError> {
    if npdu.is_empty() {
        return Err(KnxError::InvalidFrame("empty NPDU"));
    }

    let b0 = npdu[0];
    let is_control = (b0 & 0x80) != 0;
    let is_numbered = (b0 & 0x40) != 0;
    let seq = (b0 >> 2) & 0x0F;

    if is_control {
        let tpci = match (is_numbered, b0 & 0x03) {
            (false, 0x00) => Tpci::Connect,
            (false, 0x01) => Tpci::Disconnect,
            (true, 0x02) => Tpci::Ack(seq),
            (true, 0x03) => Tpci::Nak(seq),
            _ => return Err(KnxError::InvalidFrame("unknown TPCI control byte")),
        };
        return Ok((tpci, None));
    }

    let tpci = if is_numbered {
        Tpci::NumberedData(seq)
    } else {
        Tpci::UnnumberedData
    };

    if npdu.len() < 2 {
        return Err(KnxError::InvalidFrame("data NPDU shorter than 2 bytes"));
    }

    let apci = (u16::from(b0 & 0x03) << 8) | u16::from(npdu[1]);
    let rest = &npdu[2..];

    let apdu = match apci {
        APCI_GROUP_VALUE_READ => Apdu::GroupValueRead,
        0x040..=0x07F => {
            if rest.is_empty() {
                Apdu::GroupValueResponse(vec![(apci & 0x3F) as u8])
            } else {
                Apdu::GroupValueResponse(rest.to_vec())
            }
        }
        0x080..=0x0BF => {
            if rest.is_empty() {
                Apdu::GroupValueWrite(vec![(apci & 0x3F) as u8])
            } else {
                Apdu::GroupValueWrite(rest.to_vec())
            }
        }
        APCI_INDIVIDUAL_ADDR_WRITE => {
            if rest.len() < 2 {
                return Err(KnxError::InvalidFrame(
                    "A_IndividualAddress_Write truncated",
                ));
            }
            Apdu::IndividualAddressWrite(IndividualAddress::from_be_bytes([rest[0], rest[1]]))
        }
        APCI_INDIVIDUAL_ADDR_READ => Apdu::IndividualAddressRead,
        APCI_INDIVIDUAL_ADDR_RESPONSE => Apdu::IndividualAddressResponse,
        0x300..=0x33F => Apdu::DeviceDescriptorRead {
            descriptor_type: (apci & 0x3F) as u8,
        },
        0x340..=0x37F => Apdu::DeviceDescriptorResponse {
            descriptor_type: (apci & 0x3F) as u8,
            data: rest.to_vec(),
        },
        0x200..=0x20F => {
            if rest.len() < 2 {
                return Err(KnxError::InvalidFrame("A_Memory_Read truncated"));
            }
            Apdu::MemoryRead {
                count: (apci & 0x0F) as u8,
                address: u16::from_be_bytes([rest[0], rest[1]]),
            }
        }
        0x240..=0x24F => {
            if rest.len() < 2 {
                return Err(KnxError::InvalidFrame("A_Memory_Response truncated"));
            }
            Apdu::MemoryResponse {
                count: (apci & 0x0F) as u8,
                address: u16::from_be_bytes([rest[0], rest[1]]),
                data: rest[2..].to_vec(),
            }
        }
        0x280..=0x28F => {
            if rest.len() < 2 {
                return Err(KnxError::InvalidFrame("A_Memory_Write truncated"));
            }
            Apdu::MemoryWrite {
                count: (apci & 0x0F) as u8,
                address: u16::from_be_bytes([rest[0], rest[1]]),
                data: rest[2..].to_vec(),
            }
        }
        APCI_PROPERTY_VALUE_READ => {
            let (object_index, property_id, count, start_index) = decode_prop_header(rest)?;
            Apdu::PropertyValueRead {
                object_index,
                property_id,
                count,
                start_index,
            }
        }
        APCI_PROPERTY_VALUE_RESPONSE => {
            let (object_index, property_id, count, start_index) = decode_prop_header(rest)?;
            Apdu::PropertyValueResponse {
                object_index,
                property_id,
                count,
                start_index,
                data: rest[4..].to_vec(),
            }
        }
        APCI_PROPERTY_VALUE_WRITE => {
            let (object_index, property_id, count, start_index) = decode_prop_header(rest)?;
            Apdu::PropertyValueWrite {
                object_index,
                property_id,
                count,
                start_index,
                data: rest[4..].to_vec(),
            }
        }
        APCI_FUNCTION_PROPERTY_COMMAND => {
            if rest.len() < 2 {
                return Err(KnxError::InvalidFrame(
                    "A_FunctionPropertyCommand truncated",
                ));
            }
            Apdu::FunctionPropertyCommand {
                object_index: rest[0],
                property_id: rest[1],
                data: rest[2..].to_vec(),
            }
        }
        APCI_FUNCTION_PROPERTY_STATE_READ => {
            if rest.len() < 2 {
                return Err(KnxError::InvalidFrame(
                    "A_FunctionPropertyState_Read truncated",
                ));
            }
            Apdu::FunctionPropertyStateRead {
                object_index: rest[0],
                property_id: rest[1],
                data: rest[2..].to_vec(),
            }
        }
        APCI_FUNCTION_PROPERTY_STATE_RESPONSE => {
            if rest.len() < 3 {
                return Err(KnxError::InvalidFrame(
                    "A_FunctionPropertyState_Response truncated",
                ));
            }
            Apdu::FunctionPropertyStateResponse {
                object_index: rest[0],
                property_id: rest[1],
                return_code: rest[2],
                data: rest[3..].to_vec(),
            }
        }
        APCI_RESTART => Apdu::Restart,
        other => Apdu::Unknown {
            apci: other,
            data: rest.to_vec(),
        },
    };

    Ok((tpci, Some(apdu)))
}

fn push_apci(out: &mut Vec<u8>, tpci_bits: u8, apci: u16) {
    out.push(tpci_bits | ((apci >> 8) as u8 & 0x03));
    out.push((apci & 0xFF) as u8);
}

fn encode_group_payload(out: &mut Vec<u8>, tpci_bits: u8, base_apci: u16, data: &[u8]) {
    if data.len() == 1 && data[0] <= 0x3F {
        push_apci(out, tpci_bits, base_apci | u16::from(data[0]));
    } else {
        push_apci(out, tpci_bits, base_apci);
        out.extend_from_slice(data);
    }
}

/// Encodes an unnumbered `GroupValueWrite` NPDU with explicit short (<=6-bit) vs full-byte framing.
///
/// Short payloads (e.g. DPT 1 1-bit `0`/`1`, or 3-bit dimming control) pack their single byte into
/// the low 6 bits of the 2-byte APCI. Full-byte payloads (e.g. DPT 5 1-byte `0x1A` or DPT 9
/// 2-byte values) always follow the 2-byte APCI as full data bytes even if `payload[0] <= 0x3F`.
pub fn encode_group_write_npdu(payload: &[u8], is_short: bool) -> Result<Vec<u8>, KnxError> {
    if payload.is_empty() {
        return Err(KnxError::InvalidFrame("empty GroupValueWrite payload"));
    }
    let mut out = Vec::with_capacity(2 + payload.len());
    if is_short {
        if payload.len() != 1 || payload[0] > 0x3F {
            return Err(KnxError::InvalidFrame(
                "short GroupValueWrite payload must be 1 byte <= 0x3F",
            ));
        }
        push_apci(
            &mut out,
            0x00,
            APCI_GROUP_VALUE_WRITE_BASE | u16::from(payload[0]),
        );
    } else {
        push_apci(&mut out, 0x00, APCI_GROUP_VALUE_WRITE_BASE);
        out.extend_from_slice(payload);
    }
    Ok(out)
}

fn push_prop_header(
    out: &mut Vec<u8>,
    object_index: u8,
    property_id: u8,
    count: u8,
    start_index: u16,
) -> Result<(), KnxError> {
    if count > 15 || start_index > 0x0FFF {
        return Err(KnxError::InvalidFrame(
            "property count (>15) or start_index (>4095) out of range",
        ));
    }
    out.push(object_index);
    out.push(property_id);
    let packed = (u16::from(count) << 12) | (start_index & 0x0FFF);
    out.extend_from_slice(&packed.to_be_bytes());
    Ok(())
}

fn decode_prop_header(rest: &[u8]) -> Result<(u8, u8, u8, u16), KnxError> {
    if rest.len() < 4 {
        return Err(KnxError::InvalidFrame("property APDU header truncated"));
    }
    let object_index = rest[0];
    let property_id = rest[1];
    let packed = u16::from_be_bytes([rest[2], rest[3]]);
    let count = ((packed >> 12) & 0x0F) as u8;
    let start_index = packed & 0x0FFF;
    Ok((object_index, property_id, count, start_index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tpci_control_round_trip() {
        for tpci in [Tpci::Connect, Tpci::Disconnect, Tpci::Ack(5), Tpci::Nak(12)] {
            let encoded = encode_npdu(tpci, None).expect("encode control tpci");
            let (dec_tpci, dec_apdu) = decode_npdu(&encoded).expect("decode control tpci");
            assert_eq!(dec_tpci, tpci);
            assert!(dec_apdu.is_none());
        }
    }

    #[test]
    fn group_and_management_apdu_round_trip() {
        let cases = vec![
            (Tpci::UnnumberedData, Apdu::GroupValueRead),
            (Tpci::UnnumberedData, Apdu::GroupValueWrite(vec![0x01])),
            (
                Tpci::UnnumberedData,
                Apdu::GroupValueResponse(vec![0x0C, 0x1A]),
            ),
            (
                Tpci::UnnumberedData,
                Apdu::IndividualAddressWrite(IndividualAddress::new(1, 1, 20).expect("PA")),
            ),
            (Tpci::UnnumberedData, Apdu::IndividualAddressRead),
            (Tpci::UnnumberedData, Apdu::IndividualAddressResponse),
            (
                Tpci::NumberedData(0),
                Apdu::DeviceDescriptorRead { descriptor_type: 0 },
            ),
            (
                Tpci::NumberedData(0),
                Apdu::DeviceDescriptorResponse {
                    descriptor_type: 0,
                    data: vec![0x07, 0xB0],
                },
            ),
            (
                Tpci::NumberedData(3),
                Apdu::MemoryRead {
                    count: 12,
                    address: 0x0116,
                },
            ),
            (
                Tpci::NumberedData(4),
                Apdu::MemoryResponse {
                    count: 4,
                    address: 0x0116,
                    data: vec![0xDE, 0xAD, 0xBE, 0xEF],
                },
            ),
            (
                Tpci::NumberedData(5),
                Apdu::MemoryWrite {
                    count: 4,
                    address: 0x0116,
                    data: vec![0xCA, 0xFE, 0xBA, 0xBE],
                },
            ),
            (
                Tpci::NumberedData(6),
                Apdu::PropertyValueRead {
                    object_index: 3,
                    property_id: 5,
                    count: 1,
                    start_index: 1,
                },
            ),
            (
                Tpci::NumberedData(7),
                Apdu::PropertyValueResponse {
                    object_index: 3,
                    property_id: 5,
                    count: 1,
                    start_index: 1,
                    data: vec![0x01],
                },
            ),
            (
                Tpci::NumberedData(8),
                Apdu::PropertyValueWrite {
                    object_index: 3,
                    property_id: 5,
                    count: 1,
                    start_index: 1,
                    data: vec![0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
                },
            ),
            (
                Tpci::NumberedData(9),
                Apdu::FunctionPropertyCommand {
                    object_index: 4,
                    property_id: 60,
                    data: vec![0x01, 0x02],
                },
            ),
            (
                Tpci::NumberedData(10),
                Apdu::FunctionPropertyStateRead {
                    object_index: 4,
                    property_id: 60,
                    data: vec![0x01],
                },
            ),
            (
                Tpci::NumberedData(11),
                Apdu::FunctionPropertyStateResponse {
                    object_index: 4,
                    property_id: 60,
                    return_code: 0x00,
                    data: vec![0xAA, 0xBB],
                },
            ),
            (Tpci::NumberedData(12), Apdu::Restart),
        ];

        for (tpci, apdu) in cases {
            let encoded = encode_npdu(tpci, Some(&apdu)).expect("encode npdu");
            let (dec_tpci, dec_apdu) = decode_npdu(&encoded).expect("decode npdu");
            assert_eq!(dec_tpci, tpci);
            assert_eq!(dec_apdu.expect("expected apdu"), apdu);
        }
    }

    #[test]
    fn group_write_short_vs_full_byte_encoding() {
        let short_on = encode_group_write_npdu(&[0x01], true).expect("short 1-bit");
        assert_eq!(short_on, vec![0x00, 0x81]);

        let full_u8 = encode_group_write_npdu(&[0x1A], false).expect("full 1-byte");
        assert_eq!(full_u8, vec![0x00, 0x80, 0x1A]);

        let full_dpt9 = encode_group_write_npdu(&[0x0C, 0x1A], false).expect("2-byte dpt9");
        assert_eq!(full_dpt9, vec![0x00, 0x80, 0x0C, 0x1A]);

        assert!(encode_group_write_npdu(&[], false).is_err());
        assert!(encode_group_write_npdu(&[0x80], true).is_err());
    }
}
