use std::io::BufRead;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use wkx_knx::{DptId, MaskVersion};

use crate::error::CatalogError;
use crate::model::{DatapointSubtype, DatapointType, Manufacturer, MaskVersionInfo, MasterData};
use crate::xml_util::{attr_opt, attr_or_empty, parse_mask_version_ref, strip_utf8_bom};

/// Streaming parser for `knx_master.xml`.
pub fn parse_master_xml<R: BufRead>(mut reader: R) -> Result<MasterData, CatalogError> {
    strip_utf8_bom(&mut reader)?;
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);

    let mut master = MasterData::default();
    let mut buf = Vec::new();
    let mut current_dpt: Option<DatapointType> = None;

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Start(e) => match e.local_name().as_ref() {
                b"MasterData" => {
                    master.version = attr_opt(&e, b"Version")?;
                }
                b"DatapointType" => {
                    current_dpt = Some(parse_dpt(&e)?);
                }
                b"DatapointSubtype" => {
                    if let Some(dpt) = current_dpt.as_mut() {
                        dpt.subtypes.push(parse_dpst(&e, dpt.number)?);
                    }
                }
                b"MaskVersion" => {
                    if let Some(mv) = parse_mask_version_info(&e)? {
                        master.mask_versions.push(mv);
                    }
                }
                b"Manufacturer" => {
                    if let Some(mfr) = parse_manufacturer(&e)? {
                        master.manufacturers.push(mfr);
                    }
                }
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                b"DatapointType" => {
                    master.datapoint_types.push(parse_dpt(&e)?);
                }
                b"DatapointSubtype" => {
                    if let Some(dpt) = current_dpt.as_mut() {
                        dpt.subtypes.push(parse_dpst(&e, dpt.number)?);
                    }
                }
                b"MaskVersion" => {
                    if let Some(mv) = parse_mask_version_info(&e)? {
                        master.mask_versions.push(mv);
                    }
                }
                b"Manufacturer" => {
                    if let Some(mfr) = parse_manufacturer(&e)? {
                        master.manufacturers.push(mfr);
                    }
                }
                _ => {}
            },
            Event::End(e) => {
                if e.local_name().as_ref() == b"DatapointType"
                    && let Some(dpt) = current_dpt.take()
                {
                    master.datapoint_types.push(dpt);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(master)
}

fn parse_dpt(e: &BytesStart<'_>) -> Result<DatapointType, CatalogError> {
    let id = attr_or_empty(e, b"Id")?;
    let number = attr_opt(e, b"Number")?
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let name = attr_or_empty(e, b"Name")?;
    let text = attr_or_empty(e, b"Text")?;
    let size_in_bit = attr_opt(e, b"SizeInBit")?.and_then(|s| s.parse::<u32>().ok());
    Ok(DatapointType {
        id,
        number,
        name,
        text,
        size_in_bit,
        subtypes: Vec::new(),
    })
}

fn parse_dpst(e: &BytesStart<'_>, dpt_number: u16) -> Result<DatapointSubtype, CatalogError> {
    let id = attr_or_empty(e, b"Id")?;
    let number = attr_opt(e, b"Number")?
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let name = attr_or_empty(e, b"Name")?;
    let text = attr_or_empty(e, b"Text")?;
    let dpt_id = id
        .parse::<DptId>()
        .ok()
        .or_else(|| Some(DptId::new(dpt_number, Some(number))));

    Ok(DatapointSubtype {
        id,
        dpt_id,
        number,
        name,
        text,
    })
}

fn parse_mask_version_info(e: &BytesStart<'_>) -> Result<Option<MaskVersionInfo>, CatalogError> {
    let id = attr_or_empty(e, b"Id")?;
    if id.is_empty() {
        return Ok(None);
    }

    let mask_version = match attr_opt(e, b"MaskVersion")?
        .and_then(|s| s.parse::<u16>().ok())
        .map(MaskVersion::new)
        .or_else(|| parse_mask_version_ref(&id))
    {
        Some(mv) => mv,
        None => return Ok(None),
    };

    Ok(Some(MaskVersionInfo {
        id,
        mask_version,
        name: attr_or_empty(e, b"Name")?,
        management_model: attr_or_empty(e, b"ManagementModel")?,
        medium_type_ref_id: attr_opt(e, b"MediumTypeRefId")?,
    }))
}

fn parse_manufacturer(e: &BytesStart<'_>) -> Result<Option<Manufacturer>, CatalogError> {
    let id = attr_or_empty(e, b"Id")?;
    let name = attr_or_empty(e, b"Name")?;
    if id.is_empty() || name.is_empty() {
        return Ok(None);
    }
    let knx_manufacturer_id = attr_opt(e, b"KnxManufacturerId")?
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    Ok(Some(Manufacturer {
        id,
        knx_manufacturer_id,
        name,
    }))
}
