use crate::error::KnxError;
use crate::types::{GroupAddress, IndividualAddress};

pub const CEMI_L_DATA_REQ: u8 = 0x11;
pub const CEMI_L_DATA_IND: u8 = 0x29;
pub const CEMI_L_DATA_CON: u8 = 0x2E;

/// cEMI message code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CemiMessageCode {
    LDataReq,
    LDataInd,
    LDataCon,
    Other(u8),
}

impl From<u8> for CemiMessageCode {
    fn from(code: u8) -> Self {
        match code {
            CEMI_L_DATA_REQ => Self::LDataReq,
            CEMI_L_DATA_IND => Self::LDataInd,
            CEMI_L_DATA_CON => Self::LDataCon,
            other => Self::Other(other),
        }
    }
}

impl From<CemiMessageCode> for u8 {
    fn from(code: CemiMessageCode) -> Self {
        match code {
            CemiMessageCode::LDataReq => CEMI_L_DATA_REQ,
            CemiMessageCode::LDataInd => CEMI_L_DATA_IND,
            CemiMessageCode::LDataCon => CEMI_L_DATA_CON,
            CemiMessageCode::Other(raw) => raw,
        }
    }
}

/// cEMI destination address (Individual or Group).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CemiDestination {
    Individual(IndividualAddress),
    Group(GroupAddress),
}

/// Decoded cEMI `L_Data` frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CemiFrame {
    pub message_code: CemiMessageCode,
    pub ctrl1: u8,
    pub ctrl2: u8,
    pub source: IndividualAddress,
    pub destination: CemiDestination,
    /// Full NPDU starting with the TPCI/APCI byte (`npdu.len() >= 1`).
    pub npdu: Vec<u8>,
}

impl CemiFrame {
    /// Builds a standard-frame `L_Data.req` with hop count 6 and low priority.
    pub fn l_data_req(
        source: IndividualAddress,
        destination: CemiDestination,
        npdu: Vec<u8>,
    ) -> Self {
        Self::l_data_req_with_priority(source, destination, npdu, false)
    }

    /// Builds a `L_Data.req` with hop count 6 and KNX system priority (for management frames).
    pub fn l_data_req_system(
        source: IndividualAddress,
        destination: CemiDestination,
        npdu: Vec<u8>,
    ) -> Self {
        Self::l_data_req_with_priority(source, destination, npdu, true)
    }

    fn l_data_req_with_priority(
        source: IndividualAddress,
        destination: CemiDestination,
        npdu: Vec<u8>,
        system_priority: bool,
    ) -> Self {
        let ctrl2 = match destination {
            CemiDestination::Group(_) => 0xE0,
            CemiDestination::Individual(_) => 0x60,
        };
        let is_extended = npdu.len().saturating_sub(1) > 15;
        let ctrl1 = match (is_extended, system_priority) {
            // Standard bit 7, repeat=1 (bit 5), broadcast=1 (bit 4), ack-req=0 (bit 1), no-err=0 (bit 0);
            // priority bits 3..2: 00 (System = 0xB0 / 0x30), 11 (Low = 0xBC / 0x3C).
            (true, true) => 0x30,
            (false, true) => 0xB0,
            (true, false) => 0x3C,
            (false, false) => 0xBC,
        };
        Self {
            message_code: CemiMessageCode::LDataReq,
            ctrl1,
            ctrl2,
            source,
            destination,
            npdu,
        }
    }

    /// Encodes this cEMI `L_Data` frame into big-endian wire bytes.
    pub fn encode(&self) -> Result<Vec<u8>, KnxError> {
        if self.npdu.is_empty() {
            return Err(KnxError::InvalidFrame("cEMI NPDU cannot be empty"));
        }
        let apdu_payload_len = u8::try_from(self.npdu.len() - 1)
            .map_err(|_| KnxError::InvalidFrame("cEMI NPDU exceeds 256 bytes"))?;

        let (ctrl2, dst_bytes) = match self.destination {
            CemiDestination::Group(ga) => (self.ctrl2 | 0x80, ga.to_be_bytes()),
            CemiDestination::Individual(pa) => (self.ctrl2 & 0x7F, pa.to_be_bytes()),
        };

        let mut buf = Vec::with_capacity(9 + self.npdu.len());
        buf.push(u8::from(self.message_code));
        buf.push(0x00); // additional info length
        buf.push(self.ctrl1);
        buf.push(ctrl2);
        buf.extend_from_slice(&self.source.to_be_bytes());
        buf.extend_from_slice(&dst_bytes);
        buf.push(apdu_payload_len);
        buf.extend_from_slice(&self.npdu);
        Ok(buf)
    }

    /// Decodes a cEMI `L_Data` frame from big-endian wire bytes (supporting variable additional info).
    pub fn decode(bytes: &[u8]) -> Result<Self, KnxError> {
        if bytes.len() < 2 {
            return Err(KnxError::InvalidFrame("cEMI frame shorter than 2 bytes"));
        }
        let message_code = CemiMessageCode::from(bytes[0]);
        let add_info_len = usize::from(bytes[1]);
        let body_start = 2 + add_info_len;
        if bytes.len() < body_start + 8 {
            return Err(KnxError::InvalidFrame("cEMI L_Data frame too short"));
        }

        let ctrl1 = bytes[body_start];
        let ctrl2 = bytes[body_start + 1];
        let source =
            IndividualAddress::from_be_bytes([bytes[body_start + 2], bytes[body_start + 3]]);
        let dst_raw = [bytes[body_start + 4], bytes[body_start + 5]];
        let destination = if (ctrl2 & 0x80) != 0 {
            CemiDestination::Group(GroupAddress::from_be_bytes(dst_raw))
        } else {
            CemiDestination::Individual(IndividualAddress::from_be_bytes(dst_raw))
        };

        let npdu_len_field = usize::from(bytes[body_start + 6]);
        let npdu_start = body_start + 7;
        let expected_npdu_bytes = npdu_len_field + 1;
        if bytes.len() < npdu_start + expected_npdu_bytes {
            return Err(KnxError::InvalidFrame("cEMI NPDU truncated"));
        }
        let npdu = bytes[npdu_start..npdu_start + expected_npdu_bytes].to_vec();

        Ok(Self {
            message_code,
            ctrl1,
            ctrl2,
            source,
            destination,
            npdu,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_and_individual_cemi_round_trip() {
        let src = IndividualAddress::new(15, 15, 242).expect("src PA");
        let ga = GroupAddress::new_3level(1, 0, 1).expect("GA");
        let grp_frame = CemiFrame::l_data_req(src, CemiDestination::Group(ga), vec![0x00, 0x81]);
        let encoded = grp_frame.encode().expect("encode group cEMI");
        assert_eq!(
            encoded,
            [
                0x11, 0x00, 0xBC, 0xE0, 0xFF, 0xF2, 0x08, 0x01, 0x01, 0x00, 0x81
            ]
        );
        let decoded = CemiFrame::decode(&encoded).expect("decode group cEMI");
        assert_eq!(decoded, grp_frame);

        let dst_pa = IndividualAddress::new(1, 1, 5).expect("dst PA");
        let ind_frame = CemiFrame::l_data_req(src, CemiDestination::Individual(dst_pa), vec![0x80]);
        let ind_encoded = ind_frame.encode().expect("encode individual cEMI");
        assert_eq!(
            ind_encoded,
            [0x11, 0x00, 0xBC, 0x60, 0xFF, 0xF2, 0x11, 0x05, 0x00, 0x80]
        );
        assert_eq!(
            CemiFrame::decode(&ind_encoded).expect("decode individual cEMI"),
            ind_frame
        );
    }

    #[test]
    fn decodes_cemi_with_additional_info() {
        // MessageCode 0x29, AddInfoLen=2 ([0x01, 0x00]), then standard L_Data body
        let raw = [
            0x29, 0x02, 0x01, 0x00, 0xBC, 0xE0, 0x11, 0x01, 0x08, 0x01, 0x01, 0x00, 0x80,
        ];
        let decoded = CemiFrame::decode(&raw).expect("decode cEMI with add info");
        assert_eq!(decoded.message_code, CemiMessageCode::LDataInd);
        assert_eq!(decoded.source.to_string(), "1.1.1");
        assert_eq!(
            decoded.destination,
            CemiDestination::Group(GroupAddress::new_3level(1, 0, 1).expect("GA"))
        );
        assert_eq!(decoded.npdu, vec![0x00, 0x80]);
    }

    #[test]
    fn encodes_extended_frame_ctrl1_when_apdu_exceeds_15_bytes() {
        let src = IndividualAddress::new(1, 1, 1).expect("src PA");
        let dst = IndividualAddress::new(1, 1, 5).expect("dst PA");
        // 16 APDU bytes -> NPDU len = 17 -> extended frame (ctrl1 = 0x3C)
        let ext_npdu = vec![0x42; 17];
        let ext_frame = CemiFrame::l_data_req(src, CemiDestination::Individual(dst), ext_npdu);
        assert_eq!(ext_frame.ctrl1, 0x3C);
        let encoded = ext_frame.encode().expect("encode extended cEMI");
        assert_eq!(encoded[2], 0x3C);
        let decoded = CemiFrame::decode(&encoded).expect("decode extended cEMI");
        assert_eq!(decoded, ext_frame);

        // 15 APDU bytes -> NPDU len = 16 -> standard frame (ctrl1 = 0xBC)
        let std_frame =
            CemiFrame::l_data_req(src, CemiDestination::Individual(dst), vec![0x42; 16]);
        assert_eq!(std_frame.ctrl1, 0xBC);
    }

    #[test]
    fn encodes_system_priority_cemi_frames() {
        let src = IndividualAddress::new(1, 1, 1).expect("src PA");
        let dst = IndividualAddress::new(1, 9, 10).expect("dst PA");

        let std_frame =
            CemiFrame::l_data_req_system(src, CemiDestination::Individual(dst), vec![0x80]);
        assert_eq!(std_frame.ctrl1, 0xB0);
        let std_encoded = std_frame.encode().expect("encode standard system cEMI");
        assert_eq!(
            CemiFrame::decode(&std_encoded).expect("decode standard system cEMI"),
            std_frame
        );

        let ext_frame =
            CemiFrame::l_data_req_system(src, CemiDestination::Individual(dst), vec![0x42; 17]);
        assert_eq!(ext_frame.ctrl1, 0x30);
        let ext_encoded = ext_frame.encode().expect("encode extended system cEMI");
        assert_eq!(
            CemiFrame::decode(&ext_encoded).expect("decode extended system cEMI"),
            ext_frame
        );
    }
}
