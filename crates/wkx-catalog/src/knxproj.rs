use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read, Seek};
use std::path::{Path, PathBuf};

use quick_xml::Reader;
use quick_xml::events::Event;
use wkx_knx::{GroupAddress, IndividualAddress};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::error::CatalogError;
use crate::knxprod::{
    is_application_xml_path, parse_application_xml, parse_hardware_xml,
    parse_hardware_xml_with_manufacturer,
};
use crate::master::parse_master_xml;
use crate::model::{
    ComObjectLinkRecord, KnxProjArchive, ParameterValueOverride, ProjectDevice,
    ProjectGroupAddress, TopologyArea, TopologyLine,
};
use crate::xml_util::{attr_bool, attr_opt, attr_or_empty, strip_utf8_bom};

/// Streaming parser for `.knxproj` archives (supports unencrypted and password-protected nested `P-xxxx.zip`).
pub fn parse_knxproj<R: Read + Seek>(
    reader: R,
    password: Option<&str>,
) -> Result<KnxProjArchive, CatalogError> {
    let mut zip = ZipArchive::new(reader)?;
    let mut project = KnxProjArchive::default();

    let mut master_idx: Option<usize> = None;
    let mut project_xml_idx: Option<usize> = None;
    let mut topology_xml_idx: Option<usize> = None;
    let mut nested_project_zip_idx: Option<usize> = None;
    let mut hardware_indices: Vec<usize> = Vec::new();
    let mut app_indices: Vec<usize> = Vec::new();

    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        let lower = name.to_ascii_lowercase();

        if lower == "knx_master.xml" || lower.ends_with("/knx_master.xml") {
            master_idx = Some(i);
        } else if lower == "hardware.xml" || lower.ends_with("/hardware.xml") {
            hardware_indices.push(i);
        } else if is_application_xml_path(&name) {
            app_indices.push(i);
        } else if lower.ends_with("/project.xml") || lower == "project.xml" {
            project_xml_idx = Some(i);
        } else if lower.ends_with("/0.xml") || lower == "0.xml" {
            topology_xml_idx = Some(i);
        } else if lower.starts_with("p-") && lower.ends_with(".zip") {
            nested_project_zip_idx = Some(i);
        }
    }

    if let Some(idx) = master_idx {
        let file = zip.by_index(idx)?;
        project.master_data = Some(parse_master_xml(BufReader::new(file))?);
    }

    for idx in hardware_indices {
        let file = zip.by_index(idx)?;
        let (_hw, prods) = parse_hardware_xml(BufReader::new(file))?;
        project.catalog_products.extend(prods);
    }

    for idx in app_indices {
        let file = zip.by_index(idx)?;
        let apps = parse_application_xml(BufReader::new(file), None)?;
        project.catalog_applications.extend(apps);
    }

    if let Some(idx) = project_xml_idx {
        let file = zip.by_index(idx)?;
        parse_project_info_xml(BufReader::new(file), &mut project)?;
    }

    if let Some(idx) = topology_xml_idx {
        let file = zip.by_index(idx)?;
        parse_installation_xml(BufReader::new(file), &mut project)?;
    } else if let Some(idx) = nested_project_zip_idx {
        let mut raw_nested = Vec::new();
        {
            let mut nested_entry = zip.by_index(idx)?;
            nested_entry.read_to_end(&mut raw_nested)?;
        }
        parse_nested_project_zip(Cursor::new(raw_nested), password, &mut project)?;
    } else {
        return Err(CatalogError::InvalidArchive(
            "knxproj archive missing project installation XML (0.xml)".to_string(),
        ));
    }

    if project.name.is_empty() {
        project.name = if project.project_id.is_empty() {
            "Imported KNX Project".to_string()
        } else {
            project.project_id.clone()
        };
    }

    Ok(project)
}

fn open_maybe_encrypted_entry<'a, R: Read + Seek>(
    archive: &'a mut ZipArchive<R>,
    index: usize,
    password: Option<&str>,
) -> Result<zip::read::ZipFile<'a, R>, CatalogError> {
    let result = match password {
        Some(pw) => archive.by_index_decrypt(index, pw.as_bytes()),
        None => archive.by_index(index),
    };
    match result {
        Ok(file) => Ok(file),
        Err(ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED)) => {
            Err(CatalogError::PasswordRequired)
        }
        Err(ZipError::InvalidPassword) => Err(CatalogError::InvalidPassword),
        Err(other) => Err(CatalogError::Zip(other)),
    }
}

fn parse_nested_project_zip<R: Read + Seek>(
    reader: R,
    password: Option<&str>,
    project: &mut KnxProjArchive,
) -> Result<(), CatalogError> {
    let mut nested = ZipArchive::new(reader)?;
    let mut project_xml_idx: Option<usize> = None;
    let mut topology_xml_idx: Option<usize> = None;

    for i in 0..nested.len() {
        let name = {
            let entry = nested.by_index_raw(i)?;
            entry.name().to_ascii_lowercase()
        };
        if name == "project.xml" || name.ends_with("/project.xml") {
            project_xml_idx = Some(i);
        } else if name == "0.xml" || name.ends_with("/0.xml") {
            topology_xml_idx = Some(i);
        }
    }

    if let Some(idx) = project_xml_idx {
        let file = open_maybe_encrypted_entry(&mut nested, idx, password)?;
        parse_project_info_xml(BufReader::new(file), project)?;
    }

    let topo_idx = topology_xml_idx.ok_or_else(|| {
        CatalogError::InvalidArchive("nested project ZIP missing 0.xml".to_string())
    })?;
    let file = open_maybe_encrypted_entry(&mut nested, topo_idx, password)?;
    parse_installation_xml(BufReader::new(file), project)?;
    Ok(())
}

fn parse_project_info_xml<R: BufRead>(
    mut reader: R,
    project: &mut KnxProjArchive,
) -> Result<(), CatalogError> {
    strip_utf8_bom(&mut reader)?;
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);
    let mut buf = Vec::new();

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"Project" | b"Proj" => {
                    if let Some(id) = attr_opt(&e, b"Id")? {
                        project.project_id = id;
                    }
                }
                b"ProjectInformation" | b"ProjInfo" => {
                    if let Some(name) = attr_opt(&e, b"Name")?
                        && !name.is_empty()
                    {
                        project.name = name;
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

fn parse_installation_xml<R: BufRead>(
    mut reader: R,
    project: &mut KnxProjArchive,
) -> Result<(), CatalogError> {
    strip_utf8_bom(&mut reader)?;
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut current_area: Option<TopologyArea> = None;
    let mut current_line: Option<TopologyLine> = None;
    let mut current_device: Option<ProjectDevice> = None;
    let mut current_com_obj_ref_id: Option<String> = None;

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Start(e) => match e.local_name().as_ref() {
                b"Project" | b"Proj" => {
                    if project.project_id.is_empty()
                        && let Some(id) = attr_opt(&e, b"Id")?
                    {
                        project.project_id = id;
                    }
                    if project.name.is_empty()
                        && let Some(name) = attr_opt(&e, b"Name")?
                    {
                        project.name = name;
                    }
                }
                b"Area" => {
                    let area = TopologyArea {
                        id: attr_or_empty(&e, b"Id")?,
                        address: attr_opt(&e, b"Address")?
                            .and_then(|s| s.parse::<u8>().ok())
                            .unwrap_or(0),
                        name: attr_or_empty(&e, b"Name")?,
                    };
                    current_area = Some(area);
                }
                b"Line" => {
                    if let Some(area) = current_area.as_ref() {
                        let line = TopologyLine {
                            id: attr_or_empty(&e, b"Id")?,
                            area_id: area.id.clone(),
                            address: attr_opt(&e, b"Address")?
                                .and_then(|s| s.parse::<u8>().ok())
                                .unwrap_or(0),
                            name: attr_or_empty(&e, b"Name")?,
                            medium_type_ref_id: attr_opt(&e, b"MediumTypeRefId")?,
                        };
                        current_line = Some(line);
                    }
                }
                b"Segment" => {
                    if let Some(line) = current_line.as_mut()
                        && line.medium_type_ref_id.is_none()
                        && let Some(medium) = attr_opt(&e, b"MediumTypeRefId")?
                    {
                        line.medium_type_ref_id = Some(medium);
                    }
                }
                b"DeviceInstance" | b"DI" => {
                    if let (Some(area), Some(line)) = (current_area.as_ref(), current_line.as_ref())
                    {
                        current_device = Some(parse_device_instance(
                            &e,
                            area.address,
                            line.address,
                            &line.id,
                        )?);
                    }
                }
                b"ParameterInstanceRef" | b"PI" => {
                    if let Some(dev) = current_device.as_mut()
                        && let (Some(ref_id), Some(val)) =
                            (attr_opt(&e, b"RefId")?, attr_opt(&e, b"Value")?)
                    {
                        dev.parameter_values.push(ParameterValueOverride {
                            param_ref_id: ref_id,
                            value: val,
                        });
                    }
                }
                b"ComObjectInstanceRef" | b"CI" => {
                    let ref_id = attr_or_empty(&e, b"RefId")?;
                    if let (Some(dev), Some(links)) =
                        (current_device.as_mut(), attr_opt(&e, b"Links")?)
                    {
                        push_links_from_attr(dev, &ref_id, &links);
                    }
                    current_com_obj_ref_id = Some(ref_id);
                }
                b"Send" | b"Receive" => {
                    if let (Some(dev), Some(co_ref_id)) =
                        (current_device.as_mut(), current_com_obj_ref_id.as_ref())
                        && let Some(ga_ref) = attr_opt(&e, b"GroupAddressRefId")?
                    {
                        dev.com_object_links.push(ComObjectLinkRecord {
                            com_object_ref_id: co_ref_id.clone(),
                            group_address_ref_id: ga_ref,
                            is_sending: e.local_name().as_ref() == b"Send",
                        });
                    }
                }
                b"GroupAddress" | b"GA" => {
                    if let Some(ga) = parse_group_address_elem(&e)? {
                        project.group_addresses.push(ga);
                    }
                }
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                b"Segment" => {
                    if let Some(line) = current_line.as_mut()
                        && line.medium_type_ref_id.is_none()
                        && let Some(medium) = attr_opt(&e, b"MediumTypeRefId")?
                    {
                        line.medium_type_ref_id = Some(medium);
                    }
                }
                b"DeviceInstance" | b"DI" => {
                    if let (Some(area), Some(line)) = (current_area.as_ref(), current_line.as_ref())
                    {
                        project.devices.push(parse_device_instance(
                            &e,
                            area.address,
                            line.address,
                            &line.id,
                        )?);
                    }
                }
                b"ParameterInstanceRef" | b"PI" => {
                    if let Some(dev) = current_device.as_mut()
                        && let (Some(ref_id), Some(val)) =
                            (attr_opt(&e, b"RefId")?, attr_opt(&e, b"Value")?)
                    {
                        dev.parameter_values.push(ParameterValueOverride {
                            param_ref_id: ref_id,
                            value: val,
                        });
                    }
                }
                b"ComObjectInstanceRef" | b"CI" => {
                    let ref_id = attr_or_empty(&e, b"RefId")?;
                    if let (Some(dev), Some(links)) =
                        (current_device.as_mut(), attr_opt(&e, b"Links")?)
                    {
                        push_links_from_attr(dev, &ref_id, &links);
                    }
                }
                b"Send" | b"Receive" => {
                    if let (Some(dev), Some(co_ref_id)) =
                        (current_device.as_mut(), current_com_obj_ref_id.as_ref())
                        && let Some(ga_ref) = attr_opt(&e, b"GroupAddressRefId")?
                    {
                        dev.com_object_links.push(ComObjectLinkRecord {
                            com_object_ref_id: co_ref_id.clone(),
                            group_address_ref_id: ga_ref,
                            is_sending: e.local_name().as_ref() == b"Send",
                        });
                    }
                }
                b"GroupAddress" | b"GA" => {
                    if let Some(ga) = parse_group_address_elem(&e)? {
                        project.group_addresses.push(ga);
                    }
                }
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                b"ComObjectInstanceRef" | b"CI" => {
                    current_com_obj_ref_id = None;
                }
                b"DeviceInstance" | b"DI" => {
                    if let Some(dev) = current_device.take() {
                        project.devices.push(dev);
                    }
                }
                b"Line" => {
                    if let Some(line) = current_line.take() {
                        project.lines.push(line);
                    }
                }
                b"Area" => {
                    if let Some(area) = current_area.take() {
                        project.areas.push(area);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(())
}

fn parse_device_instance(
    e: &quick_xml::events::BytesStart<'_>,
    area: u8,
    line: u8,
    line_id: &str,
) -> Result<ProjectDevice, CatalogError> {
    let addr_raw = attr_opt(e, b"Address")?.unwrap_or_else(|| "0".to_string());
    let individual_address = if addr_raw.contains('.') {
        addr_raw.parse::<IndividualAddress>().map_err(|err| {
            CatalogError::InvalidArchive(format!("invalid DeviceInstance Address: {err}"))
        })?
    } else {
        let dev_num = addr_raw.parse::<u8>().unwrap_or(0);
        IndividualAddress::new(area, line, dev_num).map_err(|err| {
            CatalogError::InvalidArchive(format!("invalid DeviceInstance topology address: {err}"))
        })?
    };

    Ok(ProjectDevice {
        id: attr_or_empty(e, b"Id")?,
        line_id: line_id.to_string(),
        individual_address,
        name: attr_or_empty(e, b"Name")?,
        description: attr_opt(e, b"Description")?,
        product_ref_id: attr_opt(e, b"ProductRefId")?,
        hardware2program_ref_id: attr_opt(e, b"Hardware2ProgramRefId")?,
        serial_number: attr_opt(e, b"SerialNumber")?,
        application_program_loaded: attr_bool(e, b"ApplicationProgramLoaded")?.unwrap_or(false),
        communication_part_loaded: attr_bool(e, b"CommunicationPartLoaded")?.unwrap_or(false),
        parameters_loaded: attr_bool(e, b"ParametersLoaded")?.unwrap_or(false),
        parameter_values: Vec::new(),
        com_object_links: Vec::new(),
    })
}

fn push_links_from_attr(dev: &mut ProjectDevice, com_object_ref_id: &str, links: &str) {
    for (idx, ga_ref) in links.split_whitespace().enumerate() {
        dev.com_object_links.push(ComObjectLinkRecord {
            com_object_ref_id: com_object_ref_id.to_string(),
            group_address_ref_id: ga_ref.to_string(),
            is_sending: idx == 0,
        });
    }
}

fn parse_group_address_elem(
    e: &quick_xml::events::BytesStart<'_>,
) -> Result<Option<ProjectGroupAddress>, CatalogError> {
    let id = attr_or_empty(e, b"Id")?;
    let Some(addr_raw) = attr_opt(e, b"Address")? else {
        return Ok(None);
    };

    let address = if addr_raw.contains('/') {
        addr_raw.parse::<GroupAddress>().map_err(|err| {
            CatalogError::InvalidArchive(format!("invalid GroupAddress '{addr_raw}': {err}"))
        })?
    } else {
        let numeric = addr_raw.parse::<u16>().map_err(|_| {
            CatalogError::InvalidArchive(format!("invalid numeric GroupAddress '{addr_raw}'"))
        })?;
        GroupAddress::from_be_bytes(numeric.to_be_bytes())
    };

    Ok(Some(ProjectGroupAddress {
        id,
        address,
        name: attr_or_empty(e, b"Name")?,
        datapoint_type: attr_opt(e, b"DatapointType")?,
        description: attr_opt(e, b"Description")?,
    }))
}

fn sorted_dir_entries(dir: &Path) -> Result<Vec<PathBuf>, CatalogError> {
    let mut entries = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    Ok(entries)
}

/// Parses an unexported ETS6 `ProjectStore/P-xxxx` project directory.
pub fn parse_ets_project_dir(dir: &Path) -> Result<KnxProjArchive, CatalogError> {
    let p_file = dir.join("P");
    if !p_file.is_file() {
        return Err(CatalogError::InvalidArchive(format!(
            "ETS6 project directory '{}' missing 'P' file",
            dir.display()
        )));
    }

    let mut project = KnxProjArchive::default();
    parse_project_info_xml(BufReader::new(File::open(&p_file)?), &mut project)?;

    let g_file = dir.join("G");
    if g_file.is_file() {
        parse_installation_xml(BufReader::new(File::open(&g_file)?), &mut project)?;
    }

    for entry_path in sorted_dir_entries(dir)? {
        let Some(file_name) = entry_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.ends_with(".ets5hash") {
            continue;
        }

        if entry_path.is_file() && file_name.starts_with("P-") && file_name.contains("_A-") {
            parse_installation_xml(BufReader::new(File::open(&entry_path)?), &mut project)?;
        } else if entry_path.is_dir() && file_name.starts_with("M-") {
            let h_file = entry_path.join("H");
            if h_file.is_file() {
                let (_hw, prods) = parse_hardware_xml_with_manufacturer(
                    BufReader::new(File::open(&h_file)?),
                    Some(file_name),
                )?;
                project.catalog_products.extend(prods);
            }

            for mfr_entry in sorted_dir_entries(&entry_path)? {
                let Some(app_dir_name) = mfr_entry.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if mfr_entry.is_dir()
                    && app_dir_name.starts_with("M-")
                    && app_dir_name.contains("_A-")
                {
                    let a_file = mfr_entry.join("A");
                    if a_file.is_file() {
                        let apps =
                            parse_application_xml(BufReader::new(File::open(&a_file)?), None)?;
                        project.catalog_applications.extend(apps);
                    }
                }
            }
        }
    }

    if project.project_id.is_empty()
        && let Some(dir_name) = dir.file_name().and_then(|n| n.to_str())
    {
        project.project_id = dir_name.to_string();
    }
    if project.name.is_empty() {
        project.name = if project.project_id.is_empty() {
            "Imported KNX Project".to_string()
        } else {
            project.project_id.clone()
        };
    }

    Ok(project)
}

/// Parses either a single ETS6 `P-xxxx` project directory or an ETS6 `ProjectStore` directory containing multiple `P-*` directories.
pub fn parse_ets_project_store(path: &Path) -> Result<Vec<KnxProjArchive>, CatalogError> {
    if path.join("P").is_file() {
        return Ok(vec![parse_ets_project_dir(path)?]);
    }

    let mut projects = Vec::new();
    for entry_path in sorted_dir_entries(path)? {
        let Some(name) = entry_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !entry_path.is_dir() || !name.starts_with("P-") {
            continue;
        }
        if !entry_path.join("P").is_file() {
            tracing::warn!(
                dir = %entry_path.display(),
                "Skipping incomplete ETS6 project directory missing 'P' file"
            );
            continue;
        }
        projects.push(parse_ets_project_dir(&entry_path)?);
    }

    if projects.is_empty() {
        return Err(CatalogError::InvalidArchive(format!(
            "no valid ETS6 projects found in '{}'",
            path.display()
        )));
    }

    Ok(projects)
}
