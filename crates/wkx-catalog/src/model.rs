use serde::{Deserialize, Serialize};
use wkx_knx::{DptId, GroupAddress, IndividualAddress, MaskVersion};

/// Parsed contents of `knx_master.xml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MasterData {
    pub version: Option<String>,
    pub datapoint_types: Vec<DatapointType>,
    pub manufacturers: Vec<Manufacturer>,
    pub mask_versions: Vec<MaskVersionInfo>,
}

/// Top-level Datapoint Type from `knx_master.xml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DatapointType {
    pub id: String,
    pub number: u16,
    pub name: String,
    pub text: String,
    pub size_in_bit: Option<u32>,
    pub subtypes: Vec<DatapointSubtype>,
}

/// Datapoint Subtype from `knx_master.xml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DatapointSubtype {
    pub id: String,
    pub dpt_id: Option<DptId>,
    pub number: u16,
    pub name: String,
    pub text: String,
}

/// KNX Manufacturer entry from `knx_master.xml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manufacturer {
    pub id: String,
    pub knx_manufacturer_id: u16,
    pub name: String,
}

/// Mask Version metadata from `knx_master.xml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MaskVersionInfo {
    pub id: String,
    pub mask_version: MaskVersion,
    pub name: String,
    pub management_model: String,
    pub medium_type_ref_id: Option<String>,
}

/// Parsed contents of a `.knxprod` archive.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnxProdArchive {
    pub master_data: Option<MasterData>,
    pub hardware: Vec<HardwareRecord>,
    pub products: Vec<ProductRecord>,
    pub applications: Vec<ApplicationProgramRecord>,
}

/// Hardware definition from `Hardware.xml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HardwareRecord {
    pub id: String,
    pub manufacturer_id: String,
    pub name: String,
    pub serial_number: Option<String>,
    pub version_number: Option<u32>,
    pub has_individual_address: bool,
    pub has_application_program: bool,
    pub is_ip_enabled: bool,
    pub hardware2program_refs: Vec<HardwareToProgram>,
}

/// Mapping from a `<Hardware2Program>` entry to an `<ApplicationProgramRef>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HardwareToProgram {
    pub id: String,
    pub medium_types: Option<String>,
    pub application_program_refs: Vec<String>,
}

/// Product catalog item from `Hardware.xml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProductRecord {
    pub id: String,
    pub hardware_id: String,
    pub manufacturer_id: String,
    pub text: String,
    pub order_number: String,
    pub default_language: Option<String>,
    pub application_program_id: Option<String>,
}

/// Application Program definition from `M-xxxx_A-*.xml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApplicationProgramRecord {
    pub id: String,
    pub manufacturer_id: String,
    pub name: String,
    pub application_number: Option<u32>,
    pub application_version: Option<u32>,
    pub program_type: Option<String>,
    pub mask_version: MaskVersion,
    pub load_procedure_style: Option<String>,
    pub is_secure_enabled: bool,
    pub has_dca_or_plugin: bool,
    pub dca_plugin_reason: Option<String>,
    pub segments: Vec<MemorySegment>,
    pub parameter_types: Vec<ParameterTypeDef>,
    pub parameters: Vec<ParameterDef>,
    pub parameter_refs: Vec<ParameterRefDef>,
    pub com_objects: Vec<ComObjectDef>,
    pub com_object_refs: Vec<ComObjectRefDef>,
    pub raw_dynamic_xml: Option<String>,
    pub raw_load_procedures_xml: Option<String>,
}

/// Memory segment kind in `<Static><Code>`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum MemorySegmentKind {
    Absolute,
    Relative,
}

/// Code segment (`AbsoluteSegment` or `RelativeSegment`) from an ApplicationProgram.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemorySegment {
    pub id: String,
    pub kind: MemorySegmentKind,
    pub name: Option<String>,
    pub size: u32,
    pub address: Option<u32>,
    pub offset: Option<u32>,
    pub load_state_machine: Option<u8>,
    pub data_base64: Option<String>,
    pub mask_base64: Option<String>,
}

/// ParameterType definition.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParameterTypeDef {
    pub id: String,
    pub name: String,
    pub kind: ParameterTypeKind,
}

/// Simplified ParameterType variants.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ParameterTypeKind {
    Number {
        size_in_bit: u32,
        signed: bool,
        min_inclusive: Option<i64>,
        max_inclusive: Option<i64>,
    },
    Float {
        encoding: Option<String>,
        min_inclusive: Option<String>,
        max_inclusive: Option<String>,
    },
    Restriction {
        base: Option<String>,
        size_in_bit: Option<u32>,
        enumerations: Vec<ParameterEnumOption>,
    },
    Text {
        size_in_bit: Option<u32>,
    },
    IpAddress {
        address_type: Option<String>,
    },
    None,
    Other(String),
}

/// Single `<Enumeration>` option inside `<TypeRestriction>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParameterEnumOption {
    pub id: String,
    pub text: String,
    pub value: String,
}

/// Parameter definition inside `<Static><Parameters>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParameterDef {
    pub id: String,
    pub name: String,
    pub parameter_type: String,
    pub text: Option<String>,
    #[serde(default)]
    pub suffix_text: Option<String>,
    pub access: Option<String>,
    pub default_value: Option<String>,
    pub initial_value: Option<String>,
    pub code_segment: Option<String>,
    pub offset: Option<u32>,
    pub bit_offset: Option<u8>,
}

/// ParameterRef definition inside `<Static><ParameterRefs>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParameterRefDef {
    pub id: String,
    pub ref_id: String,
    pub text: Option<String>,
    #[serde(default)]
    pub suffix_text: Option<String>,
    pub value: Option<String>,
    pub access: Option<String>,
}

/// Communication Object definition inside `<Static><ComObjectTable>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ComObjectDef {
    pub id: String,
    pub name: String,
    pub text: Option<String>,
    pub number: u32,
    pub function_text: Option<String>,
    pub object_size: Option<String>,
    pub datapoint_type: Option<String>,
    pub read_flag: bool,
    pub write_flag: bool,
    pub communication_flag: bool,
    pub transmit_flag: bool,
    pub update_flag: bool,
    pub read_on_init_flag: bool,
}

/// ComObjectRef definition inside `<Static><ComObjectRefs>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ComObjectRefDef {
    pub id: String,
    pub ref_id: String,
    pub text: Option<String>,
    pub function_text: Option<String>,
    pub object_size: Option<String>,
    pub datapoint_type: Option<String>,
    pub read_flag: Option<bool>,
    pub write_flag: Option<bool>,
    pub communication_flag: Option<bool>,
    pub transmit_flag: Option<bool>,
    pub update_flag: Option<bool>,
    pub read_on_init_flag: Option<bool>,
}

/// Parsed contents of a `.knxproj` project archive.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnxProjArchive {
    pub project_id: String,
    pub name: String,
    pub master_data: Option<MasterData>,
    pub areas: Vec<TopologyArea>,
    pub lines: Vec<TopologyLine>,
    pub devices: Vec<ProjectDevice>,
    pub group_addresses: Vec<ProjectGroupAddress>,
    pub catalog_products: Vec<ProductRecord>,
    pub catalog_applications: Vec<ApplicationProgramRecord>,
}

/// Area in `.knxproj` topology.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TopologyArea {
    pub id: String,
    pub address: u8,
    pub name: String,
}

/// Line in `.knxproj` topology.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TopologyLine {
    pub id: String,
    pub area_id: String,
    pub address: u8,
    pub name: String,
    pub medium_type_ref_id: Option<String>,
}

/// Device instance in `.knxproj` topology.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectDevice {
    pub id: String,
    pub line_id: String,
    pub individual_address: IndividualAddress,
    pub name: String,
    pub description: Option<String>,
    pub product_ref_id: Option<String>,
    pub hardware2program_ref_id: Option<String>,
    pub serial_number: Option<String>,
    pub application_program_loaded: bool,
    pub communication_part_loaded: bool,
    pub parameters_loaded: bool,
    pub parameter_values: Vec<ParameterValueOverride>,
    pub com_object_links: Vec<ComObjectLinkRecord>,
}

/// Explicit parameter value override on a `<DeviceInstance>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParameterValueOverride {
    pub param_ref_id: String,
    pub value: String,
}

/// Group address link on a `<ComObjectInstanceRef>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ComObjectLinkRecord {
    pub com_object_ref_id: String,
    pub group_address_ref_id: String,
    pub is_sending: bool,
}

/// Group address defined in `.knxproj`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectGroupAddress {
    pub id: String,
    pub address: GroupAddress,
    pub name: String,
    pub datapoint_type: Option<String>,
    pub description: Option<String>,
}
