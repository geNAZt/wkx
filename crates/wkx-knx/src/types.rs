use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::KnxError;

/// KNX Individual Address (Area.Line.Device, 16-bit big-endian).
///
/// Layout: `AAAA LLLL DDDDDDDD` (4 bits area, 4 bits line, 8 bits device).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IndividualAddress(u16);

impl IndividualAddress {
    /// Creates an individual address from area (0..=15), line (0..=15), and device (0..=255).
    pub fn new(area: u8, line: u8, device: u8) -> Result<Self, KnxError> {
        if area > 15 || line > 15 {
            return Err(KnxError::InvalidAddress(format!(
                "area ({area}) and line ({line}) must be <= 15"
            )));
        }
        let raw = (u16::from(area) << 12) | (u16::from(line) << 8) | u16::from(device);
        Ok(Self(raw))
    }

    /// Decodes from big-endian wire bytes.
    pub fn from_be_bytes(bytes: [u8; 2]) -> Self {
        Self(u16::from_be_bytes(bytes))
    }

    /// Encodes to big-endian wire bytes.
    pub fn to_be_bytes(self) -> [u8; 2] {
        self.0.to_be_bytes()
    }

    /// Returns the raw 16-bit representation.
    pub fn raw(self) -> u16 {
        self.0
    }

    /// Returns the 4-bit area (0..=15).
    pub fn area(self) -> u8 {
        ((self.0 >> 12) & 0x0F) as u8
    }

    /// Returns the 4-bit line (0..=15).
    pub fn line(self) -> u8 {
        ((self.0 >> 8) & 0x0F) as u8
    }

    /// Returns the 8-bit device address (0..=255).
    pub fn device(self) -> u8 {
        (self.0 & 0xFF) as u8
    }
}

impl fmt::Display for IndividualAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.area(), self.line(), self.device())
    }
}

impl FromStr for IndividualAddress {
    type Err = KnxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = s.trim().split('.').collect();
        if parts.len() != 3 {
            return Err(KnxError::InvalidAddress(format!(
                "expected 'area.line.device', got '{s}'"
            )));
        }
        let area = parts[0]
            .parse::<u8>()
            .map_err(|_| KnxError::InvalidAddress(format!("invalid area in '{s}'")))?;
        let line = parts[1]
            .parse::<u8>()
            .map_err(|_| KnxError::InvalidAddress(format!("invalid line in '{s}'")))?;
        let device = parts[2]
            .parse::<u8>()
            .map_err(|_| KnxError::InvalidAddress(format!("invalid device in '{s}'")))?;
        Self::new(area, line, device)
    }
}

impl Serialize for IndividualAddress {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for IndividualAddress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// KNX Group Address (3-level Main/Middle/Sub, 16-bit big-endian).
///
/// Layout: `MMMMM III SSSSSSSS` (5 bits main, 3 bits middle, 8 bits sub).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GroupAddress(u16);

impl GroupAddress {
    /// Creates a 3-level group address (main 0..=31, middle 0..=7, sub 0..=255).
    pub fn new_3level(main: u8, middle: u8, sub: u8) -> Result<Self, KnxError> {
        if main > 31 || middle > 7 {
            return Err(KnxError::InvalidAddress(format!(
                "main ({main}) must be <= 31 and middle ({middle}) must be <= 7"
            )));
        }
        let raw = (u16::from(main) << 11) | (u16::from(middle) << 8) | u16::from(sub);
        Ok(Self(raw))
    }

    /// Decodes from big-endian wire bytes.
    pub fn from_be_bytes(bytes: [u8; 2]) -> Self {
        Self(u16::from_be_bytes(bytes))
    }

    /// Encodes to big-endian wire bytes.
    pub fn to_be_bytes(self) -> [u8; 2] {
        self.0.to_be_bytes()
    }

    /// Returns the raw 16-bit representation.
    pub fn raw(self) -> u16 {
        self.0
    }

    /// Returns the 5-bit main group (0..=31).
    pub fn main(self) -> u8 {
        ((self.0 >> 11) & 0x1F) as u8
    }

    /// Returns the 3-bit middle group (0..=7).
    pub fn middle(self) -> u8 {
        ((self.0 >> 8) & 0x07) as u8
    }

    /// Returns the 8-bit sub group (0..=255).
    pub fn sub(self) -> u8 {
        (self.0 & 0xFF) as u8
    }
}

impl fmt::Display for GroupAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}/{}", self.main(), self.middle(), self.sub())
    }
}

impl FromStr for GroupAddress {
    type Err = KnxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = s.trim().split('/').collect();
        if parts.len() != 3 {
            return Err(KnxError::InvalidAddress(format!(
                "expected 'main/middle/sub', got '{s}'"
            )));
        }
        let main = parts[0]
            .parse::<u8>()
            .map_err(|_| KnxError::InvalidAddress(format!("invalid main group in '{s}'")))?;
        let middle = parts[1]
            .parse::<u8>()
            .map_err(|_| KnxError::InvalidAddress(format!("invalid middle group in '{s}'")))?;
        let sub = parts[2]
            .parse::<u8>()
            .map_err(|_| KnxError::InvalidAddress(format!("invalid sub group in '{s}'")))?;
        Self::new_3level(main, middle, sub)
    }
}

impl Serialize for GroupAddress {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for GroupAddress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// KNX Mask Version / Device Descriptor Type 0 (16-bit big-endian, e.g. `07B0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaskVersion(u16);

impl MaskVersion {
    /// Creates a MaskVersion from its 16-bit numeric value.
    pub const fn new(raw: u16) -> Self {
        Self(raw)
    }

    /// Decodes from big-endian wire bytes.
    pub fn from_be_bytes(bytes: [u8; 2]) -> Self {
        Self(u16::from_be_bytes(bytes))
    }

    /// Encodes to big-endian wire bytes.
    pub fn to_be_bytes(self) -> [u8; 2] {
        self.0.to_be_bytes()
    }

    /// Returns the raw 16-bit value.
    pub const fn raw(self) -> u16 {
        self.0
    }
}

impl fmt::Display for MaskVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04X}", self.0)
    }
}

impl FromStr for MaskVersion {
    type Err = KnxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let cleaned = s.trim().trim_start_matches("0x").trim_start_matches("0X");
        let val = u16::from_str_radix(cleaned, 16)
            .map_err(|_| KnxError::InvalidAddress(format!("invalid mask version '{s}'")))?;
        Ok(Self(val))
    }
}

impl Serialize for MaskVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for MaskVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// KNX Datapoint Type identifier (e.g. `1.001`, `1`, `DPT-1`, `DPST-1-1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DptId {
    main: u16,
    sub: Option<u16>,
}

impl DptId {
    /// Creates a `DptId` from main number and optional subtype number.
    pub const fn new(main: u16, sub: Option<u16>) -> Self {
        Self { main, sub }
    }

    /// Returns the main datapoint type number.
    pub const fn main(self) -> u16 {
        self.main
    }

    /// Returns the optional datapoint subtype number.
    pub const fn sub(self) -> Option<u16> {
        self.sub
    }
}

impl fmt::Display for DptId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.sub {
            Some(sub) => write!(f, "{}.{:03}", self.main, sub),
            None => write!(f, "{}", self.main),
        }
    }
}

impl FromStr for DptId {
    type Err = KnxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if let Some(rest) = trimmed.strip_prefix("DPST-") {
            let parts: Vec<&str> = rest.split('-').collect();
            if parts.len() != 2 {
                return Err(KnxError::InvalidAddress(format!("invalid DPST '{s}'")));
            }
            let main = parts[0]
                .parse::<u16>()
                .map_err(|_| KnxError::InvalidAddress(format!("invalid DPST main in '{s}'")))?;
            let sub = parts[1]
                .parse::<u16>()
                .map_err(|_| KnxError::InvalidAddress(format!("invalid DPST sub in '{s}'")))?;
            return Ok(Self::new(main, Some(sub)));
        }
        if let Some(rest) = trimmed.strip_prefix("DPT-") {
            let main = rest
                .parse::<u16>()
                .map_err(|_| KnxError::InvalidAddress(format!("invalid DPT main in '{s}'")))?;
            return Ok(Self::new(main, None));
        }
        if let Some((main_s, sub_s)) = trimmed.split_once('.') {
            let main = main_s
                .parse::<u16>()
                .map_err(|_| KnxError::InvalidAddress(format!("invalid DPT main in '{s}'")))?;
            let sub = sub_s
                .parse::<u16>()
                .map_err(|_| KnxError::InvalidAddress(format!("invalid DPT sub in '{s}'")))?;
            return Ok(Self::new(main, Some(sub)));
        }
        let main = trimmed
            .parse::<u16>()
            .map_err(|_| KnxError::InvalidAddress(format!("invalid DPT '{s}'")))?;
        Ok(Self::new(main, None))
    }
}

impl Serialize for DptId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for DptId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn individual_address_round_trip() {
        let addr = IndividualAddress::new(1, 2, 34).expect("valid PA");
        assert_eq!(addr.area(), 1);
        assert_eq!(addr.line(), 2);
        assert_eq!(addr.device(), 34);
        assert_eq!(addr.to_string(), "1.2.34");
        assert_eq!(addr.to_be_bytes(), [0x12, 0x22]);

        let parsed: IndividualAddress = "1.2.34".parse().expect("parse PA");
        assert_eq!(parsed, addr);
        assert_eq!(IndividualAddress::from_be_bytes([0x12, 0x22]), addr);
        assert!(IndividualAddress::new(16, 0, 0).is_err());
        assert!(IndividualAddress::new(0, 16, 0).is_err());
    }

    #[test]
    fn group_address_round_trip() {
        let ga = GroupAddress::new_3level(5, 3, 120).expect("valid GA");
        assert_eq!(ga.main(), 5);
        assert_eq!(ga.middle(), 3);
        assert_eq!(ga.sub(), 120);
        assert_eq!(ga.to_string(), "5/3/120");
        assert_eq!(ga.to_be_bytes(), [0x2B, 0x78]);

        let parsed: GroupAddress = "5/3/120".parse().expect("parse GA");
        assert_eq!(parsed, ga);
        assert_eq!(GroupAddress::from_be_bytes([0x2B, 0x78]), ga);
        assert!(GroupAddress::new_3level(32, 0, 0).is_err());
        assert!(GroupAddress::new_3level(0, 8, 0).is_err());
    }

    #[test]
    fn mask_version_round_trip() {
        let mv = MaskVersion::new(0x07B0);
        assert_eq!(mv.to_string(), "07B0");
        assert_eq!(mv.to_be_bytes(), [0x07, 0xB0]);
        assert_eq!(MaskVersion::from_be_bytes([0x07, 0xB0]), mv);
        assert_eq!("07B0".parse::<MaskVersion>().expect("parse mask"), mv);
        assert_eq!("0x07b0".parse::<MaskVersion>().expect("parse hex mask"), mv);
    }

    #[test]
    fn dpt_id_parsing_and_formatting() {
        let switch: DptId = "1.001".parse().expect("parse 1.001");
        assert_eq!(switch, DptId::new(1, Some(1)));
        assert_eq!(switch.main(), 1);
        assert_eq!(switch.sub(), Some(1));
        assert_eq!(switch.to_string(), "1.001");

        let dpst: DptId = "DPST-1-1".parse().expect("parse DPST-1-1");
        assert_eq!(dpst, switch);

        let main_only: DptId = "DPT-9".parse().expect("parse DPT-9");
        assert_eq!(main_only, DptId::new(9, None));
        assert_eq!(main_only.to_string(), "9");

        let bare_main: DptId = "14".parse().expect("parse 14");
        assert_eq!(bare_main, DptId::new(14, None));
        assert_eq!(bare_main.to_string(), "14");

        assert!("DPST-1".parse::<DptId>().is_err());
        assert!("DPT-abc".parse::<DptId>().is_err());
    }
}
