use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use wkx_catalog::ParameterTypeKind;
use wkx_knx::MaskVersion;

/// Evaluated active UI and parameter/ComObject schema for a device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvaluatedDeviceSchema {
    pub application_id: String,
    pub application_name: String,
    pub mask_version: MaskVersion,
    pub channels: Vec<EvaluatedChannel>,
    pub active_com_objects: Vec<EvaluatedComObject>,
    pub resolved_values: HashMap<String, String>,
}

/// Optional per-device overrides for a Communication Object's KNX flags.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ComObjectFlagOverride {
    pub communication: Option<bool>,
    pub read: Option<bool>,
    pub write: Option<bool>,
    pub transmit: Option<bool>,
    pub update: Option<bool>,
    pub read_on_init: Option<bool>,
}

impl EvaluatedDeviceSchema {
    /// Applies persisted per-device ComObject flag overrides on top of catalog defaults.
    pub fn apply_flag_overrides(&mut self, overrides: &HashMap<String, ComObjectFlagOverride>) {
        for co in &mut self.active_com_objects {
            if let Some(ov) = overrides.get(&co.com_object_ref_id) {
                if let Some(v) = ov.communication {
                    co.flags.communication = v;
                }
                if let Some(v) = ov.read {
                    co.flags.read = v;
                }
                if let Some(v) = ov.write {
                    co.flags.write = v;
                }
                if let Some(v) = ov.transmit {
                    co.flags.transmit = v;
                }
                if let Some(v) = ov.update {
                    co.flags.update = v;
                }
                if let Some(v) = ov.read_on_init {
                    co.flags.read_on_init = v;
                }
            }
        }
    }
}

/// Top-level UI channel (or `ChannelIndependentBlock`) from `<Dynamic>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvaluatedChannel {
    pub id: String,
    pub name: String,
    pub text: String,
    pub blocks: Vec<EvaluatedParameterBlock>,
}

/// Informational heading or separator inside a parameter block (`<ParameterSeparator>`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvaluatedSeparator {
    pub id: String,
    pub text: String,
    pub ui_hint: Option<String>,
    pub after_param_ref_id: Option<String>,
}

/// Parameter group block within a channel.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvaluatedParameterBlock {
    pub id: String,
    pub name: String,
    pub text: String,
    pub parameters: Vec<EvaluatedParameter>,
    #[serde(default)]
    pub separators: Vec<EvaluatedSeparator>,
}

/// Active parameter visible under the current configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvaluatedParameter {
    pub param_ref_id: String,
    pub parameter_id: String,
    pub name: String,
    pub text: String,
    #[serde(default)]
    pub suffix_text: Option<String>,
    pub value: String,
    pub access: Option<String>,
    pub kind: ParameterTypeKind,
    pub code_segment: Option<String>,
    pub offset: Option<u32>,
    pub bit_offset: Option<u8>,
}

/// Active communication object with merged `ComObjectRef` overrides.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvaluatedComObject {
    pub com_object_ref_id: String,
    pub com_object_id: String,
    pub number: u32,
    pub name: String,
    pub text: String,
    pub function_text: Option<String>,
    pub object_size: Option<String>,
    pub datapoint_type: Option<String>,
    pub flags: ComObjectFlags,
}

/// Standard KNX communication object flags.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ComObjectFlags {
    pub communication: bool,
    pub read: bool,
    pub write: bool,
    pub transmit: bool,
    pub update: bool,
    pub read_on_init: bool,
}

impl ComObjectFlags {
    /// Encodes the flags into the System B (`07B0`) Group Object Table config byte.
    ///
    /// Bit layout (bits 0..1 = Low priority `0b00`):
    /// - bit 2 (`0x04`): Communication
    /// - bit 3 (`0x08`): Read
    /// - bit 4 (`0x10`): Write
    /// - bit 5 (`0x20`): Transmit
    /// - bit 6 (`0x40`): Update
    /// - bit 7 (`0x80`): ReadOnInit
    pub const fn to_system_b_config_byte(&self) -> u8 {
        let mut byte = 0u8;
        if self.communication {
            byte |= 1 << 2;
        }
        if self.read {
            byte |= 1 << 3;
        }
        if self.write {
            byte |= 1 << 4;
        }
        if self.transmit {
            byte |= 1 << 5;
        }
        if self.update {
            byte |= 1 << 6;
        }
        if self.read_on_init {
            byte |= 1 << 7;
        }
        byte
    }

    /// Encodes the flags into a System 7 (`0701`/`0705`) Group Object Table config byte,
    /// preserving priority bits (`0..1`) and the EEPROM/RAM selector bit (`5`) from `existing_byte`.
    ///
    /// Bit layout:
    /// - bits 0..1 (`0x03`): Priority (preserved)
    /// - bit 2 (`0x04`): Communication (`C`)
    /// - bit 3 (`0x08`): Read (`R`)
    /// - bit 4 (`0x10`): Write (`W`)
    /// - bit 5 (`0x20`): Segment selector (preserved)
    /// - bit 6 (`0x40`): Transmit (`T`)
    /// - bit 7 (`0x80`): Update (`U`)
    pub const fn to_system_7_config_byte(&self, existing_byte: u8) -> u8 {
        let mut byte = existing_byte & 0b0010_0011;
        if self.communication {
            byte |= 1 << 2;
        }
        if self.read {
            byte |= 1 << 3;
        }
        if self.write {
            byte |= 1 << 4;
        }
        if self.transmit {
            byte |= 1 << 6;
        }
        if self.update {
            byte |= 1 << 7;
        }
        byte
    }
}

/// Maps a KNX XML `ObjectSize` string (e.g. `"1 Bit"`, `"2 Bytes"`) to its System B type code.
pub fn object_size_to_knx_type_code(size: Option<&str>) -> u8 {
    let Some(raw) = size else {
        return 0;
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "1 bit" | "1 bits" => 0,
        "2 bit" | "2 bits" => 1,
        "3 bit" | "3 bits" => 2,
        "4 bit" | "4 bits" => 3,
        "5 bit" | "5 bits" => 4,
        "6 bit" | "6 bits" => 5,
        "7 bit" | "7 bits" => 6,
        "1 byte" | "1 bytes" => 7,
        "2 bytes" | "2 byte" => 8,
        "3 bytes" | "3 byte" => 9,
        "4 bytes" | "4 byte" => 10,
        "6 bytes" | "6 byte" => 11,
        "8 bytes" | "8 byte" => 12,
        "10 bytes" | "10 byte" => 13,
        "14 bytes" | "14 byte" => 14,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn com_object_config_byte_and_type_codes() {
        let flags = ComObjectFlags {
            communication: true,
            read: true,
            write: true,
            transmit: false,
            update: false,
            read_on_init: false,
        };
        assert_eq!(flags.to_system_b_config_byte(), 0b0001_1100);

        let cr_t = ComObjectFlags {
            communication: true,
            read: true,
            write: false,
            transmit: true,
            update: false,
            read_on_init: false,
        };
        assert_eq!(cr_t.to_system_7_config_byte(0x0F), 0x4F);

        let c_wu_with_seg_bit = ComObjectFlags {
            communication: true,
            read: false,
            write: true,
            transmit: false,
            update: true,
            read_on_init: false,
        };
        assert_eq!(c_wu_with_seg_bit.to_system_7_config_byte(0x23), 0b1011_0111);

        let all_flags = ComObjectFlags {
            communication: true,
            read: true,
            write: true,
            transmit: true,
            update: true,
            read_on_init: true,
        };
        assert_eq!(all_flags.to_system_b_config_byte(), 0b1111_1100);

        assert_eq!(object_size_to_knx_type_code(Some("1 Bit")), 0);
        assert_eq!(object_size_to_knx_type_code(Some("1 Byte")), 7);
        assert_eq!(object_size_to_knx_type_code(Some("2 Bytes")), 8);
        assert_eq!(object_size_to_knx_type_code(Some("14 Bytes")), 14);
    }

    #[test]
    fn apply_flag_overrides_merges_partial_overrides() {
        let mut schema = EvaluatedDeviceSchema {
            application_id: "APP".to_string(),
            application_name: "Test".to_string(),
            mask_version: MaskVersion::new(0x0705),
            channels: Vec::new(),
            active_com_objects: vec![EvaluatedComObject {
                com_object_ref_id: "O-1_R-1".to_string(),
                com_object_id: "O-1".to_string(),
                number: 1,
                name: "Out".to_string(),
                text: "Out".to_string(),
                function_text: None,
                object_size: Some("1 Bit".to_string()),
                datapoint_type: Some("DPST-1-1".to_string()),
                flags: ComObjectFlags {
                    communication: true,
                    read: true,
                    write: false,
                    transmit: false,
                    update: false,
                    read_on_init: false,
                },
            }],
            resolved_values: HashMap::new(),
        };

        let overrides = HashMap::from([(
            "O-1_R-1".to_string(),
            ComObjectFlagOverride {
                transmit: Some(true),
                write: Some(true),
                ..Default::default()
            },
        )]);

        schema.apply_flag_overrides(&overrides);
        let f = schema.active_com_objects[0].flags;
        assert!(f.communication);
        assert!(f.read);
        assert!(f.write);
        assert!(f.transmit);
        assert!(!f.update);
        assert!(!f.read_on_init);
    }
}
