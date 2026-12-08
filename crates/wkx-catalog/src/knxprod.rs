use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use wkx_knx::MaskVersion;
use zip::ZipArchive;

use crate::error::CatalogError;
use crate::master::parse_master_xml;
use crate::model::{
    ApplicationProgramRecord, ComObjectDef, ComObjectRefDef, HardwareRecord, HardwareToProgram,
    KnxProdArchive, MasterData, MemorySegment, MemorySegmentKind, ParameterDef,
    ParameterEnumOption, ParameterRefDef, ParameterTypeDef, ParameterTypeKind, ProductRecord,
};
use crate::xml_util::{
    attr_bool, attr_opt, attr_or_empty, capture_element_xml, parse_mask_version_ref, strip_utf8_bom,
};

const STREAM_BUF_CAPACITY: usize = 256 * 1024;

/// Parses a `.knxprod` ZIP archive into an in-memory [`KnxProdArchive`].
pub fn parse_knxprod<R: Read + Seek>(reader: R) -> Result<KnxProdArchive, CatalogError> {
    let mut archive = KnxProdArchive::default();
    parse_knxprod_streaming(
        reader,
        |master| {
            archive.master_data = Some(master);
            Ok(())
        },
        |hw, prods| {
            archive.hardware.extend(hw);
            archive.products.extend(prods);
            Ok(())
        },
        |app| {
            archive.applications.push(app);
            Ok(())
        },
    )?;
    Ok(archive)
}

/// Streams a `.knxprod` ZIP archive entry-by-entry so large multi-application packages
/// only keep a single parsed `ApplicationProgramRecord` in memory at a time.
pub fn parse_knxprod_streaming<R, FMaster, FProd, FApp>(
    reader: R,
    mut on_master: FMaster,
    mut on_products: FProd,
    mut on_app: FApp,
) -> Result<(), CatalogError>
where
    R: Read + Seek,
    FMaster: FnMut(MasterData) -> Result<(), CatalogError>,
    FProd: FnMut(Vec<HardwareRecord>, Vec<ProductRecord>) -> Result<(), CatalogError>,
    FApp: FnMut(ApplicationProgramRecord) -> Result<(), CatalogError>,
{
    let mut zip = ZipArchive::new(reader)?;

    let mut binary_plugin_hint: Option<String> = None;
    let mut master_idx: Option<usize> = None;
    let mut hardware_indices: Vec<usize> = Vec::new();
    let mut app_indices: Vec<usize> = Vec::new();

    for i in 0..zip.len() {
        let file = zip.by_index_raw(i)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        let lower = name.to_ascii_lowercase();

        if lower.ends_with(".dll") || lower.ends_with(".exe") || lower.ends_with(".addin") {
            if binary_plugin_hint.is_none() {
                binary_plugin_hint = Some(format!("archive contains binary plugin file '{name}'"));
            }
            continue;
        }

        if lower == "knx_master.xml" || lower.ends_with("/knx_master.xml") {
            master_idx = Some(i);
        } else if lower == "hardware.xml" || lower.ends_with("/hardware.xml") {
            hardware_indices.push(i);
        } else if is_application_xml_path(&name) {
            app_indices.push(i);
        }
    }

    if let Some(idx) = master_idx {
        let file = zip.by_index(idx)?;
        let master = parse_master_xml(BufReader::with_capacity(STREAM_BUF_CAPACITY, file))?;
        on_master(master)?;
    }

    let mut saw_any_item = false;

    for idx in hardware_indices {
        let file = zip.by_index(idx)?;
        let (hw, prods) = parse_hardware_xml(BufReader::with_capacity(STREAM_BUF_CAPACITY, file))?;
        if !hw.is_empty() || !prods.is_empty() {
            saw_any_item = true;
        }
        on_products(hw, prods)?;
    }

    for idx in app_indices {
        let file = zip.by_index(idx)?;
        let apps = parse_application_xml(
            BufReader::with_capacity(STREAM_BUF_CAPACITY, file),
            binary_plugin_hint.as_deref(),
        )?;
        for app in apps {
            saw_any_item = true;
            on_app(app)?;
        }
    }

    if !saw_any_item {
        return Err(CatalogError::InvalidArchive(
            "archive does not contain Hardware.xml or ApplicationProgram XML".to_string(),
        ));
    }

    Ok(())
}

pub(crate) fn is_application_xml_path(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".xml") {
        return false;
    }
    let filename = name.rsplit('/').next().unwrap_or(name);
    filename.starts_with("M-") && filename.contains("_A-")
}

/// Streaming parser for `Hardware.xml`.
pub fn parse_hardware_xml<R: BufRead>(
    reader: R,
) -> Result<(Vec<HardwareRecord>, Vec<ProductRecord>), CatalogError> {
    parse_hardware_xml_with_manufacturer(reader, None)
}

/// Streaming parser for `Hardware.xml` (or ETS6 ProjectStore `H` files) with an optional default manufacturer ID.
pub fn parse_hardware_xml_with_manufacturer<R: BufRead>(
    mut reader: R,
    default_manufacturer: Option<&str>,
) -> Result<(Vec<HardwareRecord>, Vec<ProductRecord>), CatalogError> {
    strip_utf8_bom(&mut reader)?;
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);

    let mut hardware_list = Vec::new();
    let mut product_list = Vec::new();
    let mut buf = Vec::new();

    let mut manufacturer_id = default_manufacturer.unwrap_or_default().to_string();
    let mut current_hw: Option<HardwareRecord> = None;
    let mut current_h2p: Option<HardwareToProgram> = None;
    let mut pending_products: Vec<ProductRecord> = Vec::new();

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Start(e) => match e.local_name().as_ref() {
                b"Manufacturer" => {
                    manufacturer_id = attr_or_empty(&e, b"RefId")?;
                }
                b"Hardware" | b"H" => {
                    if let Some(id) = attr_opt(&e, b"Id")? {
                        current_hw = Some(HardwareRecord {
                            id,
                            manufacturer_id: manufacturer_id.clone(),
                            name: attr_or_empty(&e, b"Name")?,
                            serial_number: attr_opt(&e, b"SerialNumber")?,
                            version_number: attr_opt(&e, b"VersionNumber")?
                                .and_then(|s| s.parse::<u32>().ok()),
                            has_individual_address: attr_bool(&e, b"HasIndividualAddress")?
                                .unwrap_or(false),
                            has_application_program: attr_bool(&e, b"HasApplicationProgram")?
                                .unwrap_or(false),
                            is_ip_enabled: attr_bool(&e, b"IsIPEnabled")?.unwrap_or(false),
                            hardware2program_refs: Vec::new(),
                        });
                    }
                }
                b"Product" | b"Prod" => {
                    if let Some(hw) = current_hw.as_ref() {
                        pending_products.push(parse_product_attrs(&e, hw)?);
                    }
                }
                b"Hardware2Program" | b"H2P" => {
                    current_h2p = Some(HardwareToProgram {
                        id: attr_or_empty(&e, b"Id")?,
                        medium_types: attr_opt(&e, b"MediumTypes")?,
                        application_program_refs: Vec::new(),
                    });
                }
                b"ApplicationProgramRef" | b"APR" => {
                    if let Some(h2p) = current_h2p.as_mut()
                        && let Some(ref_id) = attr_opt(&e, b"RefId")?
                    {
                        h2p.application_program_refs.push(ref_id);
                    }
                }
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                b"Product" | b"Prod" => {
                    if let Some(hw) = current_hw.as_ref() {
                        pending_products.push(parse_product_attrs(&e, hw)?);
                    }
                }
                b"ApplicationProgramRef" | b"APR" => {
                    if let Some(h2p) = current_h2p.as_mut()
                        && let Some(ref_id) = attr_opt(&e, b"RefId")?
                    {
                        h2p.application_program_refs.push(ref_id);
                    }
                }
                b"Hardware2Program" | b"H2P" => {
                    if let Some(hw) = current_hw.as_mut() {
                        hw.hardware2program_refs.push(HardwareToProgram {
                            id: attr_or_empty(&e, b"Id")?,
                            medium_types: attr_opt(&e, b"MediumTypes")?,
                            application_program_refs: Vec::new(),
                        });
                    }
                }
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                b"Hardware2Program" | b"H2P" => {
                    if let (Some(hw), Some(h2p)) = (current_hw.as_mut(), current_h2p.take()) {
                        hw.hardware2program_refs.push(h2p);
                    }
                }
                b"Hardware" | b"H" => {
                    if let Some(hw) = current_hw.take() {
                        let first_app = hw
                            .hardware2program_refs
                            .iter()
                            .flat_map(|h| h.application_program_refs.iter())
                            .next()
                            .cloned();
                        for mut prod in pending_products.drain(..) {
                            if prod.application_program_id.is_none() {
                                prod.application_program_id = first_app.clone();
                            }
                            product_list.push(prod);
                        }
                        hardware_list.push(hw);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }

    Ok((hardware_list, product_list))
}

fn parse_product_attrs(
    e: &BytesStart<'_>,
    hw: &HardwareRecord,
) -> Result<ProductRecord, CatalogError> {
    Ok(ProductRecord {
        id: attr_or_empty(e, b"Id")?,
        hardware_id: hw.id.clone(),
        manufacturer_id: hw.manufacturer_id.clone(),
        text: attr_or_empty(e, b"Text")?,
        order_number: attr_or_empty(e, b"OrderNumber")?,
        default_language: attr_opt(e, b"DefaultLanguage")?,
        application_program_id: None,
    })
}

/// Streaming parser for `M-xxxx_A-*.xml` ApplicationProgram files.
pub fn parse_application_xml<R: BufRead>(
    mut reader: R,
    archive_binary_plugin_reason: Option<&str>,
) -> Result<Vec<ApplicationProgramRecord>, CatalogError> {
    strip_utf8_bom(&mut reader)?;
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);

    let mut apps = Vec::new();
    let mut buf = Vec::new();

    let mut manufacturer_id = String::new();
    let mut current_app: Option<ApplicationProgramRecord> = None;
    let mut current_segment: Option<MemorySegment> = None;
    let mut text_target: Option<SegmentTextTarget> = None;
    let mut current_param_type: Option<ParameterTypeDef> = None;
    let mut current_param: Option<ParameterDef> = None;
    let mut union_memory: Option<(Option<String>, Option<u32>, Option<u8>)> = None;
    let mut in_union = false;

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Start(e) => {
                let local = e.local_name();
                match local.as_ref() {
                    b"Manufacturer" => {
                        manufacturer_id = attr_or_empty(&e, b"RefId")?;
                    }
                    b"ApplicationProgram" | b"AP" => {
                        current_app = Some(start_application_program(
                            &e,
                            &manufacturer_id,
                            archive_binary_plugin_reason,
                        )?);
                    }
                    b"AbsoluteSegment" | b"AS" => {
                        current_segment = Some(parse_absolute_segment(&e)?);
                    }
                    b"RelativeSegment" | b"RS" => {
                        if let Some(app) = current_app.as_mut() {
                            app.segments.push(parse_relative_segment(&e)?);
                        }
                    }
                    b"Data" => {
                        if current_segment.is_some() {
                            text_target = Some(SegmentTextTarget::Data);
                        }
                    }
                    b"Mask" => {
                        if current_segment.is_some() {
                            text_target = Some(SegmentTextTarget::Mask);
                        }
                    }
                    b"ParameterType" | b"PT" => {
                        current_param_type = Some(ParameterTypeDef {
                            id: attr_or_empty(&e, b"Id")?,
                            name: attr_or_empty(&e, b"Name")?,
                            kind: ParameterTypeKind::None,
                        });
                    }
                    b"TypeNumber" | b"TNr" | b"TypeFloat" | b"TF" | b"TypeRestriction" | b"TR"
                    | b"TypeText" | b"TTxt" | b"TypeIPAddress" | b"TIP" | b"TypeNone" | b"TN" => {
                        if let Some(pt) = current_param_type.as_mut() {
                            pt.kind = parse_param_type_kind(local.as_ref(), &e)?;
                        }
                    }
                    b"Enumeration" => {
                        if let Some(pt) = current_param_type.as_mut()
                            && let ParameterTypeKind::Restriction { enumerations, .. } =
                                &mut pt.kind
                        {
                            enumerations.push(ParameterEnumOption {
                                id: attr_or_empty(&e, b"Id")?,
                                text: attr_or_empty(&e, b"Text")?,
                                value: attr_or_empty(&e, b"Value")?,
                            });
                        }
                    }
                    b"Union" | b"U" => {
                        in_union = true;
                        union_memory = None;
                    }
                    b"Parameter" | b"P" => {
                        let mut param = parse_parameter_attrs(&e)?;
                        if in_union
                            && param.code_segment.is_none()
                            && let Some(um) = &union_memory
                        {
                            apply_union_memory(&mut param, um);
                        }
                        current_param = Some(param);
                    }
                    b"Memory" | b"M" => {
                        let seg = attr_opt(&e, b"CodeSegment")?;
                        let off = attr_opt(&e, b"Offset")?.and_then(|s| s.parse::<u32>().ok());
                        let bit = attr_opt(&e, b"BitOffset")?.and_then(|s| s.parse::<u8>().ok());
                        if let Some(param) = current_param.as_mut() {
                            param.code_segment = seg;
                            param.offset = off;
                            param.bit_offset = bit;
                        } else if in_union {
                            union_memory = Some((seg, off, bit));
                        }
                    }
                    b"ParameterRef" | b"PR" => {
                        if let Some(app) = current_app.as_mut() {
                            app.parameter_refs.push(parse_parameter_ref_attrs(&e)?);
                        }
                    }
                    b"ComObject" | b"CO" => {
                        if let Some(app) = current_app.as_mut() {
                            app.com_objects.push(parse_com_object_attrs(&e)?);
                        }
                    }
                    b"ComObjectRef" | b"COR" => {
                        if let Some(app) = current_app.as_mut() {
                            app.com_object_refs.push(parse_com_object_ref_attrs(&e)?);
                        }
                    }
                    b"Dynamic" => {
                        if let Some(app) = current_app.as_mut() {
                            let mut cap_buf = Vec::new();
                            app.raw_dynamic_xml =
                                Some(capture_element_xml(&mut xml, &mut cap_buf, &e)?);
                        }
                    }
                    b"LoadProcedures" => {
                        if let Some(app) = current_app.as_mut() {
                            let mut cap_buf = Vec::new();
                            app.raw_load_procedures_xml =
                                Some(capture_element_xml(&mut xml, &mut cap_buf, &e)?);
                        }
                    }
                    b"Extension" => {
                        if let Some(app) = current_app.as_mut()
                            && let Some(reason) = extension_plugin_reason(&e)?
                        {
                            mark_dca_plugin(app, &reason);
                        }
                    }
                    b"AddInData" | b"Plugin" | b"DownloadHandler" | b"ParameterHandler"
                    | b"UiHandler" => {
                        if let Some(app) = current_app.as_mut() {
                            mark_dca_plugin(
                                app,
                                &format!(
                                    "ApplicationProgram contains <{}> element",
                                    String::from_utf8_lossy(local.as_ref())
                                ),
                            );
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(e) => {
                let local = e.local_name();
                match local.as_ref() {
                    b"ApplicationProgram" | b"AP" => {
                        apps.push(start_application_program(
                            &e,
                            &manufacturer_id,
                            archive_binary_plugin_reason,
                        )?);
                    }
                    b"AbsoluteSegment" | b"AS" => {
                        if let Some(app) = current_app.as_mut() {
                            app.segments.push(parse_absolute_segment(&e)?);
                        }
                    }
                    b"RelativeSegment" | b"RS" => {
                        if let Some(app) = current_app.as_mut() {
                            app.segments.push(parse_relative_segment(&e)?);
                        }
                    }
                    b"TypeNumber" | b"TNr" | b"TypeFloat" | b"TF" | b"TypeRestriction" | b"TR"
                    | b"TypeText" | b"TTxt" | b"TypeIPAddress" | b"TIP" | b"TypeNone" | b"TN" => {
                        if let Some(pt) = current_param_type.as_mut() {
                            pt.kind = parse_param_type_kind(local.as_ref(), &e)?;
                        }
                    }
                    b"Enumeration" => {
                        if let Some(pt) = current_param_type.as_mut()
                            && let ParameterTypeKind::Restriction { enumerations, .. } =
                                &mut pt.kind
                        {
                            enumerations.push(ParameterEnumOption {
                                id: attr_or_empty(&e, b"Id")?,
                                text: attr_or_empty(&e, b"Text")?,
                                value: attr_or_empty(&e, b"Value")?,
                            });
                        }
                    }
                    b"Memory" | b"M" => {
                        let seg = attr_opt(&e, b"CodeSegment")?;
                        let off = attr_opt(&e, b"Offset")?.and_then(|s| s.parse::<u32>().ok());
                        let bit = attr_opt(&e, b"BitOffset")?.and_then(|s| s.parse::<u8>().ok());
                        if let Some(param) = current_param.as_mut() {
                            param.code_segment = seg;
                            param.offset = off;
                            param.bit_offset = bit;
                        } else if in_union {
                            union_memory = Some((seg, off, bit));
                        }
                    }
                    b"Parameter" | b"P" => {
                        if let Some(app) = current_app.as_mut() {
                            let mut param = parse_parameter_attrs(&e)?;
                            if in_union
                                && param.code_segment.is_none()
                                && let Some(um) = &union_memory
                            {
                                apply_union_memory(&mut param, um);
                            }
                            app.parameters.push(param);
                        }
                    }
                    b"ParameterRef" | b"PR" => {
                        if let Some(app) = current_app.as_mut() {
                            app.parameter_refs.push(parse_parameter_ref_attrs(&e)?);
                        }
                    }
                    b"ComObject" | b"CO" => {
                        if let Some(app) = current_app.as_mut() {
                            app.com_objects.push(parse_com_object_attrs(&e)?);
                        }
                    }
                    b"ComObjectRef" | b"COR" => {
                        if let Some(app) = current_app.as_mut() {
                            app.com_object_refs.push(parse_com_object_ref_attrs(&e)?);
                        }
                    }
                    b"Extension" => {
                        if let Some(app) = current_app.as_mut()
                            && let Some(reason) = extension_plugin_reason(&e)?
                        {
                            mark_dca_plugin(app, &reason);
                        }
                    }
                    b"AddInData" | b"Plugin" | b"DownloadHandler" | b"ParameterHandler"
                    | b"UiHandler" => {
                        if let Some(app) = current_app.as_mut() {
                            mark_dca_plugin(
                                app,
                                &format!(
                                    "ApplicationProgram contains <{}> element",
                                    String::from_utf8_lossy(local.as_ref())
                                ),
                            );
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(e) => {
                if let (Some(seg), Some(target)) = (current_segment.as_mut(), text_target) {
                    let text = e.unescape()?.trim().to_string();
                    if !text.is_empty() {
                        match target {
                            SegmentTextTarget::Data => seg.data_base64 = Some(text),
                            SegmentTextTarget::Mask => seg.mask_base64 = Some(text),
                        }
                    }
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                b"Data" | b"Mask" => {
                    text_target = None;
                }
                b"AbsoluteSegment" | b"AS" => {
                    if let (Some(app), Some(seg)) = (current_app.as_mut(), current_segment.take()) {
                        app.segments.push(seg);
                    }
                }
                b"ParameterType" | b"PT" => {
                    if let (Some(app), Some(pt)) = (current_app.as_mut(), current_param_type.take())
                    {
                        app.parameter_types.push(pt);
                    }
                }
                b"Parameter" | b"P" => {
                    if let (Some(app), Some(param)) = (current_app.as_mut(), current_param.take()) {
                        app.parameters.push(param);
                    }
                }
                b"Union" | b"U" => {
                    in_union = false;
                    union_memory = None;
                }
                b"ApplicationProgram" | b"AP" => {
                    if let Some(app) = current_app.take() {
                        apps.push(app);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(apps)
}

#[derive(Clone, Copy)]
enum SegmentTextTarget {
    Data,
    Mask,
}

fn start_application_program(
    e: &BytesStart<'_>,
    manufacturer_id: &str,
    archive_binary_plugin_reason: Option<&str>,
) -> Result<ApplicationProgramRecord, CatalogError> {
    let id = attr_or_empty(e, b"Id")?;
    let mask_raw = attr_or_empty(e, b"MaskVersion")?;
    let mask_version = parse_mask_version_ref(&mask_raw).unwrap_or(MaskVersion::new(0));

    let has_plugin_attr = attr_bool(e, b"HasPlugin")?.unwrap_or(false);
    let mut has_dca_or_plugin = archive_binary_plugin_reason.is_some() || has_plugin_attr;
    let mut dca_plugin_reason = archive_binary_plugin_reason.map(ToString::to_string);
    if has_plugin_attr && dca_plugin_reason.is_none() {
        dca_plugin_reason = Some("ApplicationProgram sets HasPlugin=\"true\"".to_string());
    }

    // Check explicit handler attributes sometimes used on legacy ETS plugins
    for handler_attr in [
        b"DownloadHandler".as_slice(),
        b"ParameterHandler".as_slice(),
        b"UiHandler".as_slice(),
    ] {
        if let Some(val) = attr_opt(e, handler_attr)?
            && !val.trim().is_empty()
        {
            has_dca_or_plugin = true;
            if dca_plugin_reason.is_none() {
                dca_plugin_reason = Some(format!(
                    "ApplicationProgram defines {}='{val}'",
                    String::from_utf8_lossy(handler_attr)
                ));
            }
        }
    }

    Ok(ApplicationProgramRecord {
        id,
        manufacturer_id: manufacturer_id.to_string(),
        name: attr_or_empty(e, b"Name")?,
        application_number: attr_opt(e, b"ApplicationNumber")?.and_then(|s| s.parse::<u32>().ok()),
        application_version: attr_opt(e, b"ApplicationVersion")?
            .and_then(|s| s.parse::<u32>().ok()),
        program_type: attr_opt(e, b"ProgramType")?,
        mask_version,
        load_procedure_style: attr_opt(e, b"LoadProcedureStyle")?,
        is_secure_enabled: attr_bool(e, b"IsSecureEnabled")?.unwrap_or(false),
        has_dca_or_plugin,
        dca_plugin_reason,
        segments: Vec::new(),
        parameter_types: Vec::new(),
        parameters: Vec::new(),
        parameter_refs: Vec::new(),
        com_objects: Vec::new(),
        com_object_refs: Vec::new(),
        raw_dynamic_xml: None,
        raw_load_procedures_xml: None,
    })
}

fn mark_dca_plugin(app: &mut ApplicationProgramRecord, reason: &str) {
    app.has_dca_or_plugin = true;
    if app.dca_plugin_reason.is_none() {
        app.dca_plugin_reason = Some(reason.to_string());
    }
}

fn parse_absolute_segment(e: &BytesStart<'_>) -> Result<MemorySegment, CatalogError> {
    Ok(MemorySegment {
        id: attr_or_empty(e, b"Id")?,
        kind: MemorySegmentKind::Absolute,
        name: attr_opt(e, b"Name")?,
        size: attr_opt(e, b"Size")?
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        address: attr_opt(e, b"Address")?.and_then(|s| s.parse::<u32>().ok()),
        offset: None,
        load_state_machine: None,
        data_base64: None,
        mask_base64: None,
    })
}

fn parse_relative_segment(e: &BytesStart<'_>) -> Result<MemorySegment, CatalogError> {
    Ok(MemorySegment {
        id: attr_or_empty(e, b"Id")?,
        kind: MemorySegmentKind::Relative,
        name: attr_opt(e, b"Name")?,
        size: attr_opt(e, b"Size")?
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        address: None,
        offset: attr_opt(e, b"Offset")?.and_then(|s| s.parse::<u32>().ok()),
        load_state_machine: attr_opt(e, b"LoadStateMachine")?.and_then(|s| s.parse::<u8>().ok()),
        data_base64: None,
        mask_base64: None,
    })
}

fn parse_param_type_kind(
    tag: &[u8],
    e: &BytesStart<'_>,
) -> Result<ParameterTypeKind, CatalogError> {
    match tag {
        b"TypeNumber" | b"TNr" => Ok(ParameterTypeKind::Number {
            size_in_bit: attr_opt(e, b"SizeInBit")?
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(8),
            signed: attr_opt(e, b"Type")?.is_some_and(|t| t.eq_ignore_ascii_case("signedInt")),
            min_inclusive: attr_opt(e, b"minInclusive")?.and_then(|s| s.parse::<i64>().ok()),
            max_inclusive: attr_opt(e, b"maxInclusive")?.and_then(|s| s.parse::<i64>().ok()),
        }),
        b"TypeFloat" | b"TF" => Ok(ParameterTypeKind::Float {
            encoding: attr_opt(e, b"Encoding")?,
            min_inclusive: attr_opt(e, b"minInclusive")?,
            max_inclusive: attr_opt(e, b"maxInclusive")?,
        }),
        b"TypeRestriction" | b"TR" => Ok(ParameterTypeKind::Restriction {
            base: attr_opt(e, b"Base")?,
            size_in_bit: attr_opt(e, b"SizeInBit")?.and_then(|s| s.parse::<u32>().ok()),
            enumerations: Vec::new(),
        }),
        b"TypeText" | b"TTxt" => Ok(ParameterTypeKind::Text {
            size_in_bit: attr_opt(e, b"SizeInBit")?.and_then(|s| s.parse::<u32>().ok()),
        }),
        b"TypeIPAddress" | b"TIP" => Ok(ParameterTypeKind::IpAddress {
            address_type: attr_opt(e, b"AddressType")?,
        }),
        b"TypeNone" | b"TN" => Ok(ParameterTypeKind::None),
        other => Ok(ParameterTypeKind::Other(
            String::from_utf8_lossy(other).into_owned(),
        )),
    }
}

fn parse_parameter_attrs(e: &BytesStart<'_>) -> Result<ParameterDef, CatalogError> {
    Ok(ParameterDef {
        id: attr_or_empty(e, b"Id")?,
        name: attr_or_empty(e, b"Name")?,
        parameter_type: attr_or_empty(e, b"ParameterType")?,
        text: attr_opt(e, b"Text")?.filter(|s| !s.trim().is_empty()),
        suffix_text: attr_opt(e, b"SuffixText")?.filter(|s| !s.trim().is_empty()),
        access: attr_opt(e, b"Access")?,
        default_value: attr_opt(e, b"Value")?,
        initial_value: attr_opt(e, b"InitialValue")?,
        code_segment: None,
        offset: attr_opt(e, b"Offset")?.and_then(|s| s.parse::<u32>().ok()),
        bit_offset: attr_opt(e, b"BitOffset")?.and_then(|s| s.parse::<u8>().ok()),
    })
}

fn parse_parameter_ref_attrs(e: &BytesStart<'_>) -> Result<ParameterRefDef, CatalogError> {
    Ok(ParameterRefDef {
        id: attr_or_empty(e, b"Id")?,
        ref_id: attr_or_empty(e, b"RefId")?,
        text: attr_opt(e, b"Text")?.filter(|s| !s.trim().is_empty()),
        suffix_text: attr_opt(e, b"SuffixText")?.filter(|s| !s.trim().is_empty()),
        value: attr_opt(e, b"Value")?,
        access: attr_opt(e, b"Access")?,
    })
}

fn parse_com_object_attrs(e: &BytesStart<'_>) -> Result<ComObjectDef, CatalogError> {
    Ok(ComObjectDef {
        id: attr_or_empty(e, b"Id")?,
        name: attr_or_empty(e, b"Name")?,
        text: attr_opt(e, b"Text")?,
        number: attr_opt(e, b"Number")?
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        function_text: attr_opt(e, b"FunctionText")?,
        object_size: attr_opt(e, b"ObjectSize")?,
        datapoint_type: attr_opt(e, b"DatapointType")?,
        read_flag: attr_bool(e, b"ReadFlag")?.unwrap_or(false),
        write_flag: attr_bool(e, b"WriteFlag")?.unwrap_or(false),
        communication_flag: attr_bool(e, b"CommunicationFlag")?.unwrap_or(true),
        transmit_flag: attr_bool(e, b"TransmitFlag")?.unwrap_or(false),
        update_flag: attr_bool(e, b"UpdateFlag")?.unwrap_or(false),
        read_on_init_flag: attr_bool(e, b"ReadOnInitFlag")?.unwrap_or(false),
    })
}

fn parse_com_object_ref_attrs(e: &BytesStart<'_>) -> Result<ComObjectRefDef, CatalogError> {
    Ok(ComObjectRefDef {
        id: attr_or_empty(e, b"Id")?,
        ref_id: attr_or_empty(e, b"RefId")?,
        text: attr_opt(e, b"Text")?,
        function_text: attr_opt(e, b"FunctionText")?,
        object_size: attr_opt(e, b"ObjectSize")?,
        datapoint_type: attr_opt(e, b"DatapointType")?,
        read_flag: attr_bool(e, b"ReadFlag")?,
        write_flag: attr_bool(e, b"WriteFlag")?,
        communication_flag: attr_bool(e, b"CommunicationFlag")?,
        transmit_flag: attr_bool(e, b"TransmitFlag")?,
        update_flag: attr_bool(e, b"UpdateFlag")?,
        read_on_init_flag: attr_bool(e, b"ReadOnInitFlag")?,
    })
}

/// Builds a map from `Hardware2Program.id` -> first `ApplicationProgramRef`.
pub fn index_hardware_programs(hardware: &[HardwareRecord]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for hw in hardware {
        for h2p in &hw.hardware2program_refs {
            if let Some(first_app) = h2p.application_program_refs.first() {
                map.insert(h2p.id.clone(), first_app.clone());
            }
        }
    }
    map
}

fn extension_plugin_reason(e: &BytesStart<'_>) -> Result<Option<String>, CatalogError> {
    if attr_bool(e, b"RequiresExternalSoftware")?.unwrap_or(false) {
        return Ok(Some(
            "ApplicationProgram <Extension> has RequiresExternalSoftware=true".to_string(),
        ));
    }
    if let Some(refs) = attr_opt(e, b"EtsDownloadRefs")?
        && !refs.trim().is_empty()
    {
        return Ok(Some(format!(
            "ApplicationProgram <Extension> references EtsDownloadRefs='{refs}'"
        )));
    }
    Ok(None)
}

/// Resolves a `<Union>` child parameter's relative offset/bit-offset against the union's base `<Memory>`.
fn apply_union_memory(
    param: &mut ParameterDef,
    union_memory: &(Option<String>, Option<u32>, Option<u8>),
) {
    let (seg, base_off, base_bit) = union_memory;
    let base_bits = u64::from(base_off.unwrap_or(0)) * 8 + u64::from(base_bit.unwrap_or(0));
    let rel_bits =
        u64::from(param.offset.unwrap_or(0)) * 8 + u64::from(param.bit_offset.unwrap_or(0));
    let total_bits = base_bits + rel_bits;
    param.code_segment = seg.clone();
    param.offset = u32::try_from(total_bits / 8).ok();
    param.bit_offset = Some((total_bits % 8) as u8);
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn union_parameters_add_relative_offsets_to_union_base_memory() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-0083">
      <ApplicationPrograms>
        <ApplicationProgram Id="M-0083_A-0001-01-0000" ApplicationNumber="1" ApplicationVersion="1" ProgramType="ApplicationProgram" MaskVersion="MV-0705" Name="TestApp">
          <Static>
            <Parameters>
              <Union SizeInBit="24">
                <Memory CodeSegment="M-0083_A-0001-01-0000_AS-4638" Offset="120" BitOffset="2" />
                <Parameter Id="P-1" Name="ZeroRel" ParameterType="PT-1" Offset="0" BitOffset="0" />
                <Parameter Id="P-2" Name="ByteAndBitRel" ParameterType="PT-1" Offset="1" BitOffset="4" />
                <Parameter Id="P-3" Name="BitCarry" ParameterType="PT-1" Offset="0" BitOffset="7" />
                <Parameter Id="P-4" Name="DefaultRel" ParameterType="PT-1"></Parameter>
              </Union>
            </Parameters>
          </Static>
        </ApplicationProgram>
      </ApplicationPrograms>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;

        let apps = parse_application_xml(Cursor::new(xml.as_bytes()), None)
            .expect("valid test application XML");
        assert_eq!(apps.len(), 1);
        let params = &apps[0].parameters;
        assert_eq!(params.len(), 4);

        let expected_seg = Some("M-0083_A-0001-01-0000_AS-4638".to_string());

        assert_eq!(params[0].id, "P-1");
        assert_eq!(params[0].code_segment, expected_seg);
        assert_eq!(params[0].offset, Some(120));
        assert_eq!(params[0].bit_offset, Some(2));

        assert_eq!(params[1].id, "P-2");
        assert_eq!(params[1].code_segment, expected_seg);
        assert_eq!(params[1].offset, Some(121));
        assert_eq!(params[1].bit_offset, Some(6));

        assert_eq!(params[2].id, "P-3");
        assert_eq!(params[2].code_segment, expected_seg);
        assert_eq!(params[2].offset, Some(121));
        assert_eq!(params[2].bit_offset, Some(1));

        assert_eq!(params[3].id, "P-4");
        assert_eq!(params[3].code_segment, expected_seg);
        assert_eq!(params[3].offset, Some(120));
        assert_eq!(params[3].bit_offset, Some(2));
    }

    #[test]
    fn empty_extension_is_not_flagged_as_dca_plugin() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-0083">
      <ApplicationPrograms>
        <ApplicationProgram Id="M-0083_A-1" ApplicationNumber="1" ApplicationVersion="1" ProgramType="ApplicationProgram" MaskVersion="MV-0705" Name="EmptyExt">
          <Static>
            <Extension />
          </Static>
        </ApplicationProgram>
        <ApplicationProgram Id="M-0083_A-2" ApplicationNumber="2" ApplicationVersion="1" ProgramType="ApplicationProgram" MaskVersion="MV-0705" Name="DownloadRefExt">
          <Static>
            <Extension EtsDownloadRefs="M-0083_A-2_AD-1" />
          </Static>
        </ApplicationProgram>
        <ApplicationProgram Id="M-0083_A-3" ApplicationNumber="3" ApplicationVersion="1" ProgramType="ApplicationProgram" MaskVersion="MV-0705" Name="ExternalSwExt">
          <Static>
            <Extension RequiresExternalSoftware="true" />
          </Static>
        </ApplicationProgram>
      </ApplicationPrograms>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;

        let apps = parse_application_xml(Cursor::new(xml.as_bytes()), None)
            .expect("valid test application XML");
        assert_eq!(apps.len(), 3);

        assert!(!apps[0].has_dca_or_plugin);
        assert_eq!(apps[0].dca_plugin_reason, None);

        assert!(apps[1].has_dca_or_plugin);
        assert!(
            apps[1]
                .dca_plugin_reason
                .as_deref()
                .is_some_and(|r| r.contains("EtsDownloadRefs"))
        );

        assert!(apps[2].has_dca_or_plugin);
        assert!(
            apps[2]
                .dca_plugin_reason
                .as_deref()
                .is_some_and(|r| r.contains("RequiresExternalSoftware"))
        );
    }

    #[test]
    fn streaming_parser_emits_master_products_and_apps_sequentially() {
        use std::io::Write;
        use zip::ZipWriter;
        use zip::write::SimpleFileOptions;

        let master_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <MasterData Version="232">
    <Manufacturers>
      <Manufacturer Id="M-00FA" KnxManufacturerId="250" Name="Demo" />
    </Manufacturers>
  </MasterData>
</KNX>"#;
        let hw_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-00FA">
      <Hardware>
        <Hardware Id="M-00FA_H-1" Name="HW">
          <Products>
            <Product Id="M-00FA_H-1_P-1" Text="Prod 1" OrderNumber="P-1" />
          </Products>
          <Hardware2Programs>
            <Hardware2Program Id="M-00FA_H-1_HP-1">
              <ApplicationProgramRef RefId="M-00FA_A-0100-10-0001" />
            </Hardware2Program>
          </Hardware2Programs>
        </Hardware>
      </Hardware>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;
        let app1_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData><Manufacturer RefId="M-00FA"><ApplicationPrograms>
    <ApplicationProgram Id="M-00FA_A-0100-10-0001" ApplicationNumber="256" ApplicationVersion="16" MaskVersion="MV-07B0" Name="App v1.0" />
  </ApplicationPrograms></Manufacturer></ManufacturerData>
</KNX>"#;
        let app2_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData><Manufacturer RefId="M-00FA"><ApplicationPrograms>
    <ApplicationProgram Id="M-00FA_A-0100-20-0002" ApplicationNumber="256" ApplicationVersion="32" MaskVersion="MV-07B0" Name="App v2.0" />
  </ApplicationPrograms></Manufacturer></ManufacturerData>
</KNX>"#;

        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let opt = SimpleFileOptions::default();
            for (name, bytes) in [
                ("knx_master.xml", &master_xml[..]),
                ("M-00FA/Hardware.xml", &hw_xml[..]),
                ("M-00FA/M-00FA_A-0100-10-0001.xml", &app1_xml[..]),
                ("M-00FA/M-00FA_A-0100-20-0002.xml", &app2_xml[..]),
            ] {
                zip.start_file(name, opt).expect("start");
                zip.write_all(bytes).expect("write");
            }
            zip.finish().expect("finish");
        }
        cursor.set_position(0);

        let mut master_count = 0usize;
        let mut prod_count = 0usize;
        let mut app_ids = Vec::new();
        parse_knxprod_streaming(
            cursor,
            |m| {
                master_count += m.manufacturers.len();
                Ok(())
            },
            |_hw, prods| {
                prod_count += prods.len();
                Ok(())
            },
            |app| {
                app_ids.push(app.id);
                Ok(())
            },
        )
        .expect("stream parse");

        assert_eq!(master_count, 1);
        assert_eq!(prod_count, 1);
        assert_eq!(
            app_ids,
            vec![
                "M-00FA_A-0100-10-0001".to_string(),
                "M-00FA_A-0100-20-0002".to_string()
            ]
        );
    }
}
