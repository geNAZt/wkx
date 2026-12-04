use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Cursor, Write};

use quick_xml::Writer;
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, Event};
use wkx_knx::{GroupAddress, IndividualAddress};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::CatalogError;

const KNX_XML_NS: &str = "http://knx.org/xml/project/20";

/// Pure domain input required to generate a standard `.knxproj` archive.
#[derive(Debug, Clone)]
pub struct ExportProjectData {
    pub project_knx_id: String,
    pub name: String,
    pub areas: Vec<ExportArea>,
    pub lines: Vec<ExportLine>,
    pub devices: Vec<ExportDevice>,
    pub group_addresses: Vec<ExportGroupAddress>,
    pub manufacturers: Vec<ExportManufacturer>,
    pub datapoint_types: Vec<ExportDpt>,
    pub products: Vec<ExportProduct>,
}

/// Exportable KNX topology area.
#[derive(Debug, Clone)]
pub struct ExportArea {
    pub id: String,
    pub address: u8,
    pub name: String,
}

/// Exportable KNX topology line.
#[derive(Debug, Clone)]
pub struct ExportLine {
    pub id: String,
    pub area_id: String,
    pub address: u8,
    pub name: String,
    pub medium_type_ref_id: Option<String>,
}

/// Exportable KNX device instance with communication objects and GA links.
#[derive(Debug, Clone)]
pub struct ExportDevice {
    pub id: String,
    pub knx_id: String,
    pub line_id: String,
    pub individual_address: IndividualAddress,
    pub name: String,
    pub description: Option<String>,
    pub product_ref_id: Option<String>,
    pub hardware2program_ref_id: Option<String>,
    pub application_program_id: Option<String>,
    pub com_objects: Vec<ExportComObject>,
}

/// Exportable device communication object and its group-address connectors.
#[derive(Debug, Clone)]
pub struct ExportComObject {
    pub ref_id: String,
    pub object_id: String,
    pub number: u32,
    pub name: String,
    pub text: String,
    pub function_text: Option<String>,
    pub object_size: Option<String>,
    pub datapoint_type: Option<String>,
    pub flags: ExportComObjectFlags,
    pub links: Vec<ExportComObjectLink>,
}

/// Standard communication object flags (`Enabled` / `Disabled` in ETS XML).
#[derive(Debug, Clone, Copy, Default)]
pub struct ExportComObjectFlags {
    pub communication: bool,
    pub read: bool,
    pub write: bool,
    pub transmit: bool,
    pub update: bool,
    pub read_on_init: bool,
}

/// Link between a communication object and a group address KNX ID.
#[derive(Debug, Clone)]
pub struct ExportComObjectLink {
    pub group_address_knx_id: String,
    pub is_sending: bool,
}

/// Exportable group address entry.
#[derive(Debug, Clone)]
pub struct ExportGroupAddress {
    pub knx_id: String,
    pub address: GroupAddress,
    pub name: String,
    pub description: Option<String>,
    pub datapoint_type: Option<String>,
}

/// Exportable manufacturer catalog record.
#[derive(Debug, Clone)]
pub struct ExportManufacturer {
    pub id: String,
    pub knx_manufacturer_id: u16,
    pub name: String,
}

/// Exportable datapoint type record from master data.
#[derive(Debug, Clone)]
pub struct ExportDpt {
    pub id: String,
    pub main_number: u16,
    pub sub_number: Option<u16>,
    pub name: String,
    pub text: String,
    pub size_in_bit: Option<u32>,
}

/// Exportable hardware product summary.
#[derive(Debug, Clone)]
pub struct ExportProduct {
    pub id: String,
    pub hardware_id: String,
    pub manufacturer_id: String,
    pub order_number: String,
    pub text: String,
    pub application_program_id: Option<String>,
}

/// Generates an ETS / Home Assistant (`xknxproject`) compatible `.knxproj` ZIP archive.
pub fn export_knxproj(data: &ExportProjectData) -> Result<Vec<u8>, CatalogError> {
    let proj_id = normalize_project_id(&data.project_knx_id);
    let project_name = if data.name.trim().is_empty() {
        "wkx Export".to_string()
    } else {
        data.name.trim().to_string()
    };

    let product_by_id: HashMap<&str, &ExportProduct> =
        data.products.iter().map(|p| (p.id.as_str(), p)).collect();

    let resolved_devices = resolve_export_devices(data, &proj_id, &product_by_id);

    let mut referenced_mfrs: BTreeSet<String> = data
        .manufacturers
        .iter()
        .map(|m| m.id.clone())
        .chain(resolved_devices.iter().map(|d| d.manufacturer_id.clone()))
        .collect();
    if referenced_mfrs.is_empty() {
        referenced_mfrs.insert("M-00FA".to_string());
    }

    let master_xml = build_master_xml(data, &referenced_mfrs)?;
    let project_xml = build_project_xml(&proj_id, &project_name)?;
    let installation_xml = build_installation_xml(data, &proj_id, &resolved_devices)?;
    let manufacturer_files = build_manufacturer_xml_files(data, &resolved_devices, &product_by_id)?;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        write_zip_entry(&mut zip, options, "knx_master.xml", &master_xml)?;
        write_zip_entry(
            &mut zip,
            options,
            &format!("{proj_id}/project.xml"),
            &project_xml,
        )?;
        write_zip_entry(
            &mut zip,
            options,
            &format!("{proj_id}/0.xml"),
            &installation_xml,
        )?;
        for (path, bytes) in manufacturer_files {
            write_zip_entry(&mut zip, options, &path, &bytes)?;
        }

        zip.finish()?;
    }

    Ok(cursor.into_inner())
}

fn write_zip_entry(
    zip: &mut ZipWriter<&mut Cursor<Vec<u8>>>,
    options: SimpleFileOptions,
    name: &str,
    content: &[u8],
) -> Result<(), CatalogError> {
    zip.start_file(name, options)?;
    zip.write_all(content)?;
    Ok(())
}

struct ResolvedDevice<'a> {
    src: &'a ExportDevice,
    knx_id: String,
    manufacturer_id: String,
    product_ref_id: String,
    hardware2program_ref_id: String,
    application_program_id: String,
}

fn resolve_export_devices<'a>(
    data: &'a ExportProjectData,
    proj_id: &str,
    product_by_id: &HashMap<&str, &ExportProduct>,
) -> Vec<ResolvedDevice<'a>> {
    data.devices
        .iter()
        .enumerate()
        .map(|(idx, dev)| {
            let mfr_id = infer_manufacturer_id(dev, product_by_id);
            let knx_id = if dev.knx_id.trim().is_empty() {
                format!("{proj_id}-0_DI-{}", idx + 1)
            } else {
                dev.knx_id.clone()
            };
            let app_id = dev
                .application_program_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("{mfr_id}_A-0001-10-0000"));
            let prod_ref_id = dev
                .product_ref_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("{mfr_id}_H-0001-1_P-1"));
            let h2p_ref_id = dev
                .hardware2program_ref_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("{mfr_id}_H-0001-1_HP-1"));

            ResolvedDevice {
                src: dev,
                knx_id,
                manufacturer_id: mfr_id,
                product_ref_id: prod_ref_id,
                hardware2program_ref_id: h2p_ref_id,
                application_program_id: app_id,
            }
        })
        .collect()
}

fn infer_manufacturer_id(
    dev: &ExportDevice,
    product_by_id: &HashMap<&str, &ExportProduct>,
) -> String {
    if let Some(prod_ref) = dev.product_ref_id.as_deref()
        && let Some(prod) = product_by_id.get(prod_ref)
        && is_mfr_id(&prod.manufacturer_id)
    {
        return prod.manufacturer_id.clone();
    }
    for candidate in [
        dev.application_program_id.as_deref(),
        dev.product_ref_id.as_deref(),
        dev.hardware2program_ref_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some((prefix, _)) = candidate.split_once('_')
            && is_mfr_id(prefix)
        {
            return prefix.to_string();
        }
        if candidate.len() >= 6 && is_mfr_id(&candidate[..6]) {
            return candidate[..6].to_string();
        }
    }
    "M-00FA".to_string()
}

fn is_mfr_id(value: &str) -> bool {
    value.len() == 6 && value.starts_with("M-") && value[2..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_mfr_numeric_id(mfr_id: &str) -> u16 {
    mfr_id
        .strip_prefix("M-")
        .and_then(|hex| u16::from_str_radix(hex, 16).ok())
        .unwrap_or(250)
}

fn normalize_project_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "P-0001".to_string();
    }
    let clean: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if clean.starts_with("P-") {
        clean
    } else {
        format!("P-{clean}")
    }
}

/// Formats stored DPT strings (`"1.001"`, `"DPST-1-1"`, `"DPT-1"`) into canonical ETS attribute form.
fn format_ets_dpt(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("DPST-") || trimmed.starts_with("DPT-") {
        return Some(trimmed.to_string());
    }
    if let Some((main_str, sub_str)) = trimmed.split_once('.')
        && let (Ok(main), Ok(sub)) = (main_str.parse::<u16>(), sub_str.parse::<u16>())
    {
        return Some(format!("DPST-{main}-{sub}"));
    }
    if let Ok(main) = trimmed.parse::<u16>() {
        return Some(format!("DPT-{main}"));
    }
    Some(trimmed.to_string())
}

fn flag_str(enabled: bool) -> &'static str {
    if enabled { "Enabled" } else { "Disabled" }
}

fn write_xml_start(w: &mut Writer<Vec<u8>>, tag: BytesStart<'_>) -> Result<(), CatalogError> {
    w.write_event(Event::Start(tag))?;
    Ok(())
}

fn write_xml_empty(w: &mut Writer<Vec<u8>>, tag: BytesStart<'_>) -> Result<(), CatalogError> {
    w.write_event(Event::Empty(tag))?;
    Ok(())
}

fn write_xml_end(w: &mut Writer<Vec<u8>>, name: &str) -> Result<(), CatalogError> {
    w.write_event(Event::End(BytesEnd::new(name)))?;
    Ok(())
}

fn new_xml_writer() -> Result<Writer<Vec<u8>>, CatalogError> {
    let mut w = Writer::new_with_indent(Vec::new(), b' ', 2);
    w.write_event(Event::Decl(BytesDecl::new("1.0", Some("utf-8"), None)))?;
    Ok(w)
}

fn build_master_xml(
    data: &ExportProjectData,
    referenced_mfrs: &BTreeSet<String>,
) -> Result<Vec<u8>, CatalogError> {
    let mut w = new_xml_writer()?;

    let mut knx = BytesStart::new("KNX");
    knx.push_attribute(("xmlns", KNX_XML_NS));
    write_xml_start(&mut w, knx)?;

    let mut master = BytesStart::new("MasterData");
    master.push_attribute(("Version", "232"));
    write_xml_start(&mut w, master)?;

    // DatapointTypes
    write_xml_start(&mut w, BytesStart::new("DatapointTypes"))?;
    let mut dpt_groups: BTreeMap<u16, (Option<&ExportDpt>, Vec<&ExportDpt>)> = BTreeMap::new();
    for dpt in &data.datapoint_types {
        let entry = dpt_groups
            .entry(dpt.main_number)
            .or_insert_with(|| (None, Vec::new()));
        if dpt.sub_number.is_none() {
            entry.0 = Some(dpt);
        } else {
            entry.1.push(dpt);
        }
    }

    if dpt_groups.is_empty() {
        for (main, sub, name, text, bits) in [
            (1u16, 1u16, "DPT_Switch", "switch", "1"),
            (5u16, 1u16, "DPT_Scaling", "percentage (0..100%)", "8"),
            (9u16, 1u16, "DPT_Value_Temp", "temperature (°C)", "16"),
            (
                14u16,
                19u16,
                "DPT_Value_Electric_Current",
                "electric current (A)",
                "32",
            ),
            (16u16, 0u16, "DPT_String_ASCII", "ASCII string", "112"),
            (20u16, 102u16, "DPT_HVACMode", "HVAC mode", "8"),
        ] {
            let dpt_id = format!("DPT-{main}");
            let main_str = main.to_string();
            let mut dt = BytesStart::new("DatapointType");
            dt.push_attribute(("Id", dpt_id.as_str()));
            dt.push_attribute(("Number", main_str.as_str()));
            dt.push_attribute(("Name", name));
            dt.push_attribute(("Text", text));
            dt.push_attribute(("SizeInBit", bits));
            write_xml_start(&mut w, dt)?;
            write_xml_start(&mut w, BytesStart::new("DatapointSubtypes"))?;
            let sub_id = format!("DPST-{main}-{sub}");
            let sub_str = sub.to_string();
            let mut st = BytesStart::new("DatapointSubtype");
            st.push_attribute(("Id", sub_id.as_str()));
            st.push_attribute(("Number", sub_str.as_str()));
            st.push_attribute(("Name", name));
            st.push_attribute(("Text", text));
            write_xml_empty(&mut w, st)?;
            write_xml_end(&mut w, "DatapointSubtypes")?;
            write_xml_end(&mut w, "DatapointType")?;
        }
    } else {
        for (main, (main_opt, subs)) in dpt_groups {
            let main_id = main_opt
                .map(|m| m.id.clone())
                .unwrap_or_else(|| format!("DPT-{main}"));
            let main_num_str = main.to_string();
            let main_name = main_opt
                .map(|m| m.name.clone())
                .unwrap_or_else(|| format!("{main}.xxx"));
            let main_text = main_opt
                .map(|m| m.text.clone())
                .unwrap_or_else(|| format!("DPT {main}"));
            let size_bits = main_opt
                .and_then(|m| m.size_in_bit)
                .unwrap_or(8)
                .to_string();

            let mut dt = BytesStart::new("DatapointType");
            dt.push_attribute(("Id", main_id.as_str()));
            dt.push_attribute(("Number", main_num_str.as_str()));
            dt.push_attribute(("Name", main_name.as_str()));
            dt.push_attribute(("Text", main_text.as_str()));
            dt.push_attribute(("SizeInBit", size_bits.as_str()));
            write_xml_start(&mut w, dt)?;

            if !subs.is_empty() {
                write_xml_start(&mut w, BytesStart::new("DatapointSubtypes"))?;
                for s in subs {
                    let sub_num = s.sub_number.unwrap_or(1).to_string();
                    let mut st = BytesStart::new("DatapointSubtype");
                    st.push_attribute(("Id", s.id.as_str()));
                    st.push_attribute(("Number", sub_num.as_str()));
                    st.push_attribute(("Name", s.name.as_str()));
                    st.push_attribute(("Text", s.text.as_str()));
                    write_xml_empty(&mut w, st)?;
                }
                write_xml_end(&mut w, "DatapointSubtypes")?;
            }

            write_xml_end(&mut w, "DatapointType")?;
        }
    }
    write_xml_end(&mut w, "DatapointTypes")?;

    // Minimal MaskVersions
    write_xml_start(&mut w, BytesStart::new("MaskVersions"))?;
    let mut mv = BytesStart::new("MaskVersion");
    mv.push_attribute(("Id", "MV-07B0"));
    mv.push_attribute(("MaskVersion", "1968"));
    mv.push_attribute(("Name", "System B"));
    mv.push_attribute(("ManagementModel", "SystemB"));
    mv.push_attribute(("MediumTypeRefId", "MT-0"));
    write_xml_empty(&mut w, mv)?;
    write_xml_end(&mut w, "MaskVersions")?;

    // Manufacturers
    let mfr_by_id: HashMap<&str, &ExportManufacturer> = data
        .manufacturers
        .iter()
        .map(|m| (m.id.as_str(), m))
        .collect();
    write_xml_start(&mut w, BytesStart::new("Manufacturers"))?;
    for mfr_id in referenced_mfrs {
        let (knx_id, name) = if let Some(m) = mfr_by_id.get(mfr_id.as_str()) {
            (m.knx_manufacturer_id, m.name.clone())
        } else {
            (parse_mfr_numeric_id(mfr_id), mfr_id.clone())
        };
        let knx_id_str = knx_id.to_string();
        let mut el = BytesStart::new("Manufacturer");
        el.push_attribute(("Id", mfr_id.as_str()));
        el.push_attribute(("KnxManufacturerId", knx_id_str.as_str()));
        el.push_attribute(("Name", name.as_str()));
        write_xml_empty(&mut w, el)?;
    }
    write_xml_end(&mut w, "Manufacturers")?;

    write_xml_end(&mut w, "MasterData")?;
    write_xml_end(&mut w, "KNX")?;

    Ok(w.into_inner())
}

fn build_project_xml(proj_id: &str, project_name: &str) -> Result<Vec<u8>, CatalogError> {
    let mut w = new_xml_writer()?;

    let mut knx = BytesStart::new("KNX");
    knx.push_attribute(("xmlns", KNX_XML_NS));
    write_xml_start(&mut w, knx)?;

    let mut proj = BytesStart::new("Project");
    proj.push_attribute(("Id", proj_id));
    write_xml_start(&mut w, proj)?;

    let mut info = BytesStart::new("ProjectInformation");
    info.push_attribute(("Name", project_name));
    info.push_attribute(("GroupAddressStyle", "ThreeLevel"));
    write_xml_empty(&mut w, info)?;

    write_xml_end(&mut w, "Project")?;
    write_xml_end(&mut w, "KNX")?;
    Ok(w.into_inner())
}

fn build_installation_xml(
    data: &ExportProjectData,
    proj_id: &str,
    resolved_devices: &[ResolvedDevice<'_>],
) -> Result<Vec<u8>, CatalogError> {
    let mut w = new_xml_writer()?;

    let mut knx = BytesStart::new("KNX");
    knx.push_attribute(("xmlns", KNX_XML_NS));
    write_xml_start(&mut w, knx)?;

    let mut proj = BytesStart::new("Project");
    proj.push_attribute(("Id", proj_id));
    write_xml_start(&mut w, proj)?;

    write_xml_start(&mut w, BytesStart::new("Installations"))?;
    let mut inst = BytesStart::new("Installation");
    inst.push_attribute(("Name", ""));
    inst.push_attribute(("InstallationId", "0"));
    inst.push_attribute(("BCUKey", "4294967295"));
    inst.push_attribute(("DefaultLine", "1"));
    inst.push_attribute(("CompletionStatus", "Editing"));
    write_xml_start(&mut w, inst)?;

    // Topology
    write_xml_start(&mut w, BytesStart::new("Topology"))?;
    let mut areas_sorted: Vec<&ExportArea> = data.areas.iter().collect();
    areas_sorted.sort_by_key(|a| a.address);

    let mut lines_by_area: HashMap<&str, Vec<&ExportLine>> = HashMap::new();
    for line in &data.lines {
        lines_by_area
            .entry(line.area_id.as_str())
            .or_default()
            .push(line);
    }

    let mut devices_by_line: HashMap<&str, Vec<&ResolvedDevice<'_>>> = HashMap::new();
    for dev in resolved_devices {
        devices_by_line
            .entry(dev.src.line_id.as_str())
            .or_default()
            .push(dev);
    }

    for area in areas_sorted {
        let area_addr = area.address.to_string();
        let mut a_el = BytesStart::new("Area");
        a_el.push_attribute(("Id", area.id.as_str()));
        a_el.push_attribute(("Address", area_addr.as_str()));
        a_el.push_attribute(("Name", area.name.as_str()));
        write_xml_start(&mut w, a_el)?;

        if let Some(mut lines) = lines_by_area.remove(area.id.as_str()) {
            lines.sort_by_key(|l| l.address);
            for line in lines {
                let line_addr = line.address.to_string();
                let medium = line
                    .medium_type_ref_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("MT-0");
                let mut l_el = BytesStart::new("Line");
                l_el.push_attribute(("Id", line.id.as_str()));
                l_el.push_attribute(("Address", line_addr.as_str()));
                l_el.push_attribute(("Name", line.name.as_str()));
                l_el.push_attribute(("MediumTypeRefId", medium));
                write_xml_start(&mut w, l_el)?;

                if let Some(mut devs) = devices_by_line.remove(line.id.as_str()) {
                    devs.sort_by_key(|d| d.src.individual_address.raw());
                    for dev in devs {
                        write_device_instance(&mut w, dev)?;
                    }
                }

                write_xml_end(&mut w, "Line")?;
            }
        }

        write_xml_end(&mut w, "Area")?;
    }
    write_xml_end(&mut w, "Topology")?;

    // Locations
    write_xml_empty(&mut w, BytesStart::new("Locations"))?;

    // GroupAddresses (3-level Main / Middle hierarchy)
    write_xml_start(&mut w, BytesStart::new("GroupAddresses"))?;
    write_xml_start(&mut w, BytesStart::new("GroupRanges"))?;

    let mut by_main: BTreeMap<u8, BTreeMap<u8, Vec<&ExportGroupAddress>>> = BTreeMap::new();
    for ga in &data.group_addresses {
        by_main
            .entry(ga.address.main())
            .or_default()
            .entry(ga.address.middle())
            .or_default()
            .push(ga);
    }

    for (main, middle_map) in by_main {
        let main_id = format!("{proj_id}-0_GR-{main}");
        let main_start = (u16::from(main) * 2048).to_string();
        let main_end = (u16::from(main) * 2048 + 2047).to_string();
        let main_name = format!("Main {main}");
        let mut mr = BytesStart::new("GroupRange");
        mr.push_attribute(("Id", main_id.as_str()));
        mr.push_attribute(("RangeStart", main_start.as_str()));
        mr.push_attribute(("RangeEnd", main_end.as_str()));
        mr.push_attribute(("Name", main_name.as_str()));
        write_xml_start(&mut w, mr)?;

        for (middle, mut gas) in middle_map {
            let mid_id = format!("{proj_id}-0_GR-{main}-{middle}");
            let mid_start = (u16::from(main) * 2048 + u16::from(middle) * 256).to_string();
            let mid_end = (u16::from(main) * 2048 + u16::from(middle) * 256 + 255).to_string();
            let mid_name = format!("Middle {main}/{middle}");
            let mut mdr = BytesStart::new("GroupRange");
            mdr.push_attribute(("Id", mid_id.as_str()));
            mdr.push_attribute(("RangeStart", mid_start.as_str()));
            mdr.push_attribute(("RangeEnd", mid_end.as_str()));
            mdr.push_attribute(("Name", mid_name.as_str()));
            write_xml_start(&mut w, mdr)?;

            gas.sort_by_key(|g| g.address.raw());
            for ga in gas {
                let raw_addr = ga.address.raw().to_string();
                let mut g_el = BytesStart::new("GroupAddress");
                g_el.push_attribute(("Id", ga.knx_id.as_str()));
                g_el.push_attribute(("Address", raw_addr.as_str()));
                g_el.push_attribute(("Name", ga.name.as_str()));
                if let Some(desc) = ga.description.as_deref()
                    && !desc.is_empty()
                {
                    g_el.push_attribute(("Description", desc));
                }
                if let Some(dpt_raw) = ga.datapoint_type.as_deref()
                    && let Some(dpt) = format_ets_dpt(dpt_raw)
                {
                    g_el.push_attribute(("DatapointType", dpt.as_str()));
                }
                write_xml_empty(&mut w, g_el)?;
            }

            write_xml_end(&mut w, "GroupRange")?;
        }

        write_xml_end(&mut w, "GroupRange")?;
    }

    write_xml_end(&mut w, "GroupRanges")?;
    write_xml_end(&mut w, "GroupAddresses")?;

    write_xml_end(&mut w, "Installation")?;
    write_xml_end(&mut w, "Installations")?;
    write_xml_end(&mut w, "Project")?;
    write_xml_end(&mut w, "KNX")?;

    Ok(w.into_inner())
}

fn write_device_instance(
    w: &mut Writer<Vec<u8>>,
    dev: &ResolvedDevice<'_>,
) -> Result<(), CatalogError> {
    let dev_num = dev.src.individual_address.device().to_string();
    let mut el = BytesStart::new("DeviceInstance");
    el.push_attribute(("Id", dev.knx_id.as_str()));
    el.push_attribute(("Address", dev_num.as_str()));
    el.push_attribute(("Name", dev.src.name.as_str()));
    if let Some(desc) = dev.src.description.as_deref()
        && !desc.is_empty()
    {
        el.push_attribute(("Description", desc));
    }
    el.push_attribute(("ProductRefId", dev.product_ref_id.as_str()));
    el.push_attribute((
        "Hardware2ProgramRefId",
        dev.hardware2program_ref_id.as_str(),
    ));
    el.push_attribute(("CompletionStatus", "Editing"));

    if dev.src.com_objects.is_empty() {
        write_xml_empty(w, el)?;
        return Ok(());
    }

    write_xml_start(w, el)?;
    write_xml_start(w, BytesStart::new("ComObjectInstanceRefs"))?;

    let mut sorted_cos: Vec<&ExportComObject> = dev.src.com_objects.iter().collect();
    sorted_cos.sort_by_key(|c| c.number);

    for co in sorted_cos {
        let mut co_el = BytesStart::new("ComObjectInstanceRef");
        co_el.push_attribute(("RefId", co.ref_id.as_str()));
        if !co.text.is_empty() {
            co_el.push_attribute(("Text", co.text.as_str()));
        }
        if let Some(fn_text) = co.function_text.as_deref()
            && !fn_text.is_empty()
        {
            co_el.push_attribute(("FunctionText", fn_text));
        }
        if let Some(size) = co.object_size.as_deref()
            && !size.is_empty()
        {
            co_el.push_attribute(("ObjectSize", size));
        }
        if let Some(dpt_raw) = co.datapoint_type.as_deref()
            && let Some(dpt) = format_ets_dpt(dpt_raw)
        {
            co_el.push_attribute(("DatapointType", dpt.as_str()));
        }
        co_el.push_attribute(("CommunicationFlag", flag_str(co.flags.communication)));
        co_el.push_attribute(("ReadFlag", flag_str(co.flags.read)));
        co_el.push_attribute(("WriteFlag", flag_str(co.flags.write)));
        co_el.push_attribute(("TransmitFlag", flag_str(co.flags.transmit)));
        co_el.push_attribute(("UpdateFlag", flag_str(co.flags.update)));
        co_el.push_attribute(("ReadOnInitFlag", flag_str(co.flags.read_on_init)));

        if co.links.is_empty() {
            write_xml_empty(w, co_el)?;
        } else {
            write_xml_start(w, co_el)?;
            write_xml_start(w, BytesStart::new("Connectors"))?;
            for lk in &co.links {
                let tag = if lk.is_sending { "Send" } else { "Receive" };
                let mut conn = BytesStart::new(tag);
                conn.push_attribute(("GroupAddressRefId", lk.group_address_knx_id.as_str()));
                write_xml_empty(w, conn)?;
            }
            write_xml_end(w, "Connectors")?;
            write_xml_end(w, "ComObjectInstanceRef")?;
        }
    }

    write_xml_end(w, "ComObjectInstanceRefs")?;
    write_xml_end(w, "DeviceInstance")?;
    Ok(())
}

fn build_manufacturer_xml_files(
    _data: &ExportProjectData,
    resolved_devices: &[ResolvedDevice<'_>],
    product_by_id: &HashMap<&str, &ExportProduct>,
) -> Result<Vec<(String, Vec<u8>)>, CatalogError> {
    let mut by_mfr: BTreeMap<String, Vec<&ResolvedDevice<'_>>> = BTreeMap::new();
    for dev in resolved_devices {
        by_mfr
            .entry(dev.manufacturer_id.clone())
            .or_default()
            .push(dev);
    }

    let mut out = Vec::new();
    for (mfr_id, devs) in by_mfr {
        // Hardware.xml
        let hw_xml = build_hardware_xml(&mfr_id, &devs, product_by_id)?;
        out.push((format!("{mfr_id}/Hardware.xml"), hw_xml));

        // ApplicationProgram XMLs keyed by application_program_id
        let mut by_app: BTreeMap<String, Vec<&ResolvedDevice<'_>>> = BTreeMap::new();
        for dev in devs {
            by_app
                .entry(dev.application_program_id.clone())
                .or_default()
                .push(dev);
        }

        for (app_id, app_devs) in by_app {
            let safe_name: String = app_id
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let app_xml = build_application_program_xml(&mfr_id, &app_id, &app_devs)?;
            out.push((format!("{mfr_id}/{safe_name}.xml"), app_xml));
        }
    }

    Ok(out)
}

fn build_hardware_xml(
    mfr_id: &str,
    devs: &[&ResolvedDevice<'_>],
    product_by_id: &HashMap<&str, &ExportProduct>,
) -> Result<Vec<u8>, CatalogError> {
    let mut w = new_xml_writer()?;

    let mut knx = BytesStart::new("KNX");
    knx.push_attribute(("xmlns", KNX_XML_NS));
    write_xml_start(&mut w, knx)?;
    write_xml_start(&mut w, BytesStart::new("ManufacturerData"))?;

    let mut mfr = BytesStart::new("Manufacturer");
    mfr.push_attribute(("RefId", mfr_id));
    write_xml_start(&mut w, mfr)?;
    write_xml_start(&mut w, BytesStart::new("Hardware"))?;

    let mut seen_prod: BTreeSet<String> = BTreeSet::new();
    for (idx, dev) in devs.iter().enumerate() {
        let key = format!("{}::{}", dev.product_ref_id, dev.hardware2program_ref_id);
        if !seen_prod.insert(key) {
            continue;
        }

        let prod_info = product_by_id.get(dev.product_ref_id.as_str()).copied();
        let hw_id = prod_info
            .map(|p| p.hardware_id.clone())
            .unwrap_or_else(|| format!("{mfr_id}_H-{}", idx + 1));
        let prod_text = prod_info
            .map(|p| p.text.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(dev.src.name.as_str());
        let order_no = prod_info
            .map(|p| p.order_number.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(dev.src.name.as_str());

        let mut hw = BytesStart::new("Hardware");
        hw.push_attribute(("Id", hw_id.as_str()));
        hw.push_attribute(("Name", prod_text));
        hw.push_attribute(("SerialNumber", "0"));
        hw.push_attribute(("VersionNumber", "1"));
        hw.push_attribute(("BusCurrent", "10"));
        write_xml_start(&mut w, hw)?;

        write_xml_start(&mut w, BytesStart::new("Products"))?;
        let mut prod = BytesStart::new("Product");
        prod.push_attribute(("Id", dev.product_ref_id.as_str()));
        prod.push_attribute(("Text", prod_text));
        prod.push_attribute(("OrderNumber", order_no));
        prod.push_attribute(("IsRailMounted", "false"));
        write_xml_empty(&mut w, prod)?;
        write_xml_end(&mut w, "Products")?;

        write_xml_start(&mut w, BytesStart::new("Hardware2Programs"))?;
        let mut h2p = BytesStart::new("Hardware2Program");
        h2p.push_attribute(("Id", dev.hardware2program_ref_id.as_str()));
        h2p.push_attribute(("MediumTypes", "MT-0"));
        write_xml_start(&mut w, h2p)?;

        let mut app_ref = BytesStart::new("ApplicationProgramRef");
        app_ref.push_attribute(("RefId", dev.application_program_id.as_str()));
        write_xml_empty(&mut w, app_ref)?;

        write_xml_end(&mut w, "Hardware2Program")?;
        write_xml_end(&mut w, "Hardware2Programs")?;
        write_xml_end(&mut w, "Hardware")?;
    }

    write_xml_end(&mut w, "Hardware")?;
    write_xml_end(&mut w, "Manufacturer")?;
    write_xml_end(&mut w, "ManufacturerData")?;
    write_xml_end(&mut w, "KNX")?;
    Ok(w.into_inner())
}

fn build_application_program_xml(
    mfr_id: &str,
    app_id: &str,
    devs: &[&ResolvedDevice<'_>],
) -> Result<Vec<u8>, CatalogError> {
    let mut w = new_xml_writer()?;

    let mut knx = BytesStart::new("KNX");
    knx.push_attribute(("xmlns", KNX_XML_NS));
    write_xml_start(&mut w, knx)?;
    write_xml_start(&mut w, BytesStart::new("ManufacturerData"))?;

    let mut mfr = BytesStart::new("Manufacturer");
    mfr.push_attribute(("RefId", mfr_id));
    write_xml_start(&mut w, mfr)?;
    write_xml_start(&mut w, BytesStart::new("ApplicationPrograms"))?;

    let mut app = BytesStart::new("ApplicationProgram");
    app.push_attribute(("Id", app_id));
    app.push_attribute(("ApplicationNumber", "1"));
    app.push_attribute(("ApplicationVersion", "1"));
    app.push_attribute(("ProgramType", "ApplicationProgram"));
    app.push_attribute(("MaskVersion", "MV-07B0"));
    app.push_attribute(("Name", app_id));
    app.push_attribute(("LoadProcedureStyle", "MergedProcedure"));
    app.push_attribute(("PeiType", "0"));
    app.push_attribute(("DefaultLanguage", "en-US"));
    app.push_attribute(("DynamicTableManagement", "false"));
    app.push_attribute(("Linkable", "false"));
    app.push_attribute(("MinEtsVersion", "4.0"));
    write_xml_start(&mut w, app)?;

    write_xml_start(&mut w, BytesStart::new("Static"))?;

    let mut com_objs_by_id: BTreeMap<String, &ExportComObject> = BTreeMap::new();
    let mut com_refs_by_id: BTreeMap<String, &ExportComObject> = BTreeMap::new();
    for dev in devs {
        for co in &dev.src.com_objects {
            let obj_id = if co.object_id.trim().is_empty() {
                format!("{app_id}_O-{}", co.number)
            } else {
                co.object_id.clone()
            };
            com_objs_by_id.entry(obj_id).or_insert(co);
            com_refs_by_id.entry(co.ref_id.clone()).or_insert(co);
        }
    }

    write_xml_start(&mut w, BytesStart::new("ComObjectTable"))?;
    for (obj_id, co) in com_objs_by_id {
        let num_str = co.number.to_string();
        let obj_size = co
            .object_size
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("1 Bit");
        let name = if co.name.is_empty() {
            format!("CO {}", co.number)
        } else {
            co.name.clone()
        };
        let text = if co.text.is_empty() {
            name.clone()
        } else {
            co.text.clone()
        };

        let mut el = BytesStart::new("ComObject");
        el.push_attribute(("Id", obj_id.as_str()));
        el.push_attribute(("Name", name.as_str()));
        el.push_attribute(("Text", text.as_str()));
        el.push_attribute(("Number", num_str.as_str()));
        if let Some(fn_text) = co.function_text.as_deref()
            && !fn_text.is_empty()
        {
            el.push_attribute(("FunctionText", fn_text));
        }
        el.push_attribute(("ObjectSize", obj_size));
        el.push_attribute(("CommunicationFlag", flag_str(co.flags.communication)));
        el.push_attribute(("ReadFlag", flag_str(co.flags.read)));
        el.push_attribute(("WriteFlag", flag_str(co.flags.write)));
        el.push_attribute(("TransmitFlag", flag_str(co.flags.transmit)));
        el.push_attribute(("UpdateFlag", flag_str(co.flags.update)));
        el.push_attribute(("ReadOnInitFlag", flag_str(co.flags.read_on_init)));
        if let Some(dpt_raw) = co.datapoint_type.as_deref()
            && let Some(dpt) = format_ets_dpt(dpt_raw)
        {
            el.push_attribute(("DatapointType", dpt.as_str()));
        }
        write_xml_empty(&mut w, el)?;
    }
    write_xml_end(&mut w, "ComObjectTable")?;

    write_xml_start(&mut w, BytesStart::new("ComObjectRefs"))?;
    for (ref_id, co) in com_refs_by_id {
        let obj_id = if co.object_id.trim().is_empty() {
            format!("{app_id}_O-{}", co.number)
        } else {
            co.object_id.clone()
        };
        let mut el = BytesStart::new("ComObjectRef");
        el.push_attribute(("Id", ref_id.as_str()));
        el.push_attribute(("RefId", obj_id.as_str()));
        if !co.text.is_empty() {
            el.push_attribute(("Text", co.text.as_str()));
        }
        if let Some(fn_text) = co.function_text.as_deref()
            && !fn_text.is_empty()
        {
            el.push_attribute(("FunctionText", fn_text));
        }
        if let Some(size) = co.object_size.as_deref()
            && !size.is_empty()
        {
            el.push_attribute(("ObjectSize", size));
        }
        if let Some(dpt_raw) = co.datapoint_type.as_deref()
            && let Some(dpt) = format_ets_dpt(dpt_raw)
        {
            el.push_attribute(("DatapointType", dpt.as_str()));
        }
        write_xml_empty(&mut w, el)?;
    }
    write_xml_end(&mut w, "ComObjectRefs")?;

    write_xml_end(&mut w, "Static")?;
    write_xml_end(&mut w, "ApplicationProgram")?;
    write_xml_end(&mut w, "ApplicationPrograms")?;
    write_xml_end(&mut w, "Manufacturer")?;
    write_xml_end(&mut w, "ManufacturerData")?;
    write_xml_end(&mut w, "KNX")?;

    Ok(w.into_inner())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use crate::knxproj::parse_knxproj;

    use super::*;

    #[test]
    fn exports_and_round_trips_merged_knxproj() {
        let export_data = ExportProjectData {
            project_knx_id: "P-9001".to_string(),
            name: "Merged Home Assistant".to_string(),
            areas: vec![ExportArea {
                id: "P-9001-0_A-1".to_string(),
                address: 1,
                name: "Backbone".to_string(),
            }],
            lines: vec![ExportLine {
                id: "P-9001-0_L-1".to_string(),
                area_id: "P-9001-0_A-1".to_string(),
                address: 1,
                name: "Main Line".to_string(),
                medium_type_ref_id: Some("MT-0".to_string()),
            }],
            devices: vec![ExportDevice {
                id: "dev-1".to_string(),
                knx_id: "P-9001-0_DI-1".to_string(),
                line_id: "P-9001-0_L-1".to_string(),
                individual_address: "1.1.10".parse().expect("valid IA"),
                name: "Hallway Actuator".to_string(),
                description: Some("8-fold switch".to_string()),
                product_ref_id: Some("M-0083_H-1_P-1".to_string()),
                hardware2program_ref_id: Some("M-0083_H-1_HP-1".to_string()),
                application_program_id: Some("M-0083_A-0155-40-4D9F".to_string()),
                com_objects: vec![ExportComObject {
                    ref_id: "M-0083_A-0155-40-4D9F_O-1_R-1".to_string(),
                    object_id: "M-0083_A-0155-40-4D9F_O-1".to_string(),
                    number: 1,
                    name: "Ch A Switch".to_string(),
                    text: "Channel A".to_string(),
                    function_text: Some("Switch On/Off".to_string()),
                    object_size: Some("1 Bit".to_string()),
                    datapoint_type: Some("1.001".to_string()),
                    flags: ExportComObjectFlags {
                        communication: true,
                        read: false,
                        write: true,
                        transmit: false,
                        update: false,
                        read_on_init: false,
                    },
                    links: vec![ExportComObjectLink {
                        group_address_knx_id: "P-9001-0_GA-1".to_string(),
                        is_sending: false,
                    }],
                }],
            }],
            group_addresses: vec![ExportGroupAddress {
                knx_id: "P-9001-0_GA-1".to_string(),
                address: "1/0/5".parse().expect("valid GA"),
                name: "Hallway Ceiling Light".to_string(),
                description: Some("Main light".to_string()),
                datapoint_type: Some("1.001".to_string()),
            }],
            manufacturers: vec![ExportManufacturer {
                id: "M-0083".to_string(),
                knx_manufacturer_id: 131,
                name: "MDT technologies".to_string(),
            }],
            datapoint_types: vec![ExportDpt {
                id: "DPST-1-1".to_string(),
                main_number: 1,
                sub_number: Some(1),
                name: "DPT_Switch".to_string(),
                text: "switch".to_string(),
                size_in_bit: Some(1),
            }],
            products: vec![],
        };

        let bytes = export_knxproj(&export_data).expect("export knxproj bytes");
        let parsed = parse_knxproj(Cursor::new(bytes), None).expect("round-trip parse knxproj");

        assert_eq!(parsed.project_id, "P-9001");
        assert_eq!(parsed.name, "Merged Home Assistant");
        assert_eq!(parsed.areas.len(), 1);
        assert_eq!(parsed.lines.len(), 1);
        assert_eq!(parsed.devices.len(), 1);
        assert_eq!(parsed.devices[0].individual_address.to_string(), "1.1.10");
        assert_eq!(parsed.devices[0].com_object_links.len(), 1);
        assert_eq!(
            parsed.devices[0].com_object_links[0].group_address_ref_id,
            "P-9001-0_GA-1"
        );
        assert!(!parsed.devices[0].com_object_links[0].is_sending);
        assert_eq!(parsed.group_addresses.len(), 1);
        assert_eq!(parsed.group_addresses[0].address.to_string(), "1/0/5");
        assert_eq!(
            parsed.group_addresses[0].datapoint_type.as_deref(),
            Some("DPST-1-1")
        );
        assert_eq!(parsed.catalog_applications.len(), 1);
        assert_eq!(parsed.catalog_products.len(), 1);
    }
}
