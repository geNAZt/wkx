use std::io::BufRead;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};
use wkx_knx::MaskVersion;

use crate::error::CatalogError;

/// Consumes a leading UTF-8 BOM (`0xEF 0xBB 0xBF`) if present on a `BufRead`.
pub fn strip_utf8_bom<R: BufRead>(reader: &mut R) -> Result<(), CatalogError> {
    let buf = reader.fill_buf()?;
    if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
        reader.consume(3);
    }
    Ok(())
}

/// Reads an optional XML attribute value by exact name, unescaping XML entities.
pub fn attr_opt(e: &BytesStart<'_>, key: &[u8]) -> Result<Option<String>, CatalogError> {
    match e.try_get_attribute(key)? {
        Some(attr) => Ok(Some(attr.unescape_value()?.into_owned())),
        None => Ok(None),
    }
}

/// Reads an XML attribute value or returns an empty string if absent.
pub fn attr_or_empty(e: &BytesStart<'_>, key: &[u8]) -> Result<String, CatalogError> {
    Ok(attr_opt(e, key)?.unwrap_or_default())
}

/// Parses a boolean attribute (`"true"` / `"1"` / `"Enabled"` => `true`).
pub fn attr_bool(e: &BytesStart<'_>, key: &[u8]) -> Result<Option<bool>, CatalogError> {
    match attr_opt(e, key)? {
        Some(val) => Ok(Some(matches!(
            val.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "enabled"
        ))),
        None => Ok(None),
    }
}

/// Parses a KNX `MaskVersion` string such as `"MV-07B0"`, `"MV-0300-0100..."`, or `"07B0"`.
pub fn parse_mask_version_ref(raw: &str) -> Option<MaskVersion> {
    let trimmed = raw.trim();
    let without_prefix = trimmed.strip_prefix("MV-").unwrap_or(trimmed);
    let hex_part = without_prefix
        .split('-')
        .next()
        .unwrap_or(without_prefix)
        .trim();
    hex_part.parse::<MaskVersion>().ok()
}

/// Captures an entire XML element (from its already-read `BytesStart` through its matching `End`)
/// as a raw UTF-8 XML string using streaming events.
pub fn capture_element_xml<R: BufRead>(
    reader: &mut Reader<R>,
    buf: &mut Vec<u8>,
    start: &BytesStart<'_>,
) -> Result<String, CatalogError> {
    let mut writer = Writer::new(Vec::new());
    writer.write_event(Event::Start(start.to_owned()))?;

    let mut depth: usize = 0;
    loop {
        buf.clear();
        match reader.read_event_into(buf)? {
            Event::Start(e) => {
                depth += 1;
                writer.write_event(Event::Start(e))?;
            }
            Event::End(e) => {
                writer.write_event(Event::End(e))?;
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Event::Empty(e) => {
                writer.write_event(Event::Empty(e))?;
            }
            Event::Text(e) => {
                writer.write_event(Event::Text(e))?;
            }
            Event::CData(e) => {
                writer.write_event(Event::CData(e))?;
            }
            Event::Comment(_) | Event::PI(_) | Event::Decl(_) | Event::DocType(_) => {}
            Event::Eof => {
                return Err(CatalogError::InvalidArchive(
                    "unexpected EOF while capturing XML block".to_string(),
                ));
            }
        }
    }

    String::from_utf8(writer.into_inner()).map_err(|err| {
        CatalogError::InvalidArchive(format!("captured XML contains invalid UTF-8: {err}"))
    })
}
