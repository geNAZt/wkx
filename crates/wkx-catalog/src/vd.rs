use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use wkx_knx::MaskVersion;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::error::CatalogError;
use crate::knxprod::{is_application_xml_path, parse_knxprod};
use crate::model::{
    ApplicationProgramRecord, ComObjectDef, ComObjectRefDef, HardwareRecord, HardwareToProgram,
    KnxProdArchive, Manufacturer, MaskVersionInfo, MasterData, MemorySegment, MemorySegmentKind,
    ParameterDef, ParameterEnumOption, ParameterRefDef, ParameterTypeDef, ParameterTypeKind,
    ProductRecord,
};

/// Standard ETS2/ETS3 ZipCrypto passwords tried automatically for `.vd2`–`.vd5` archives.
const VD_DEFAULT_PASSWORDS: &[&[u8]] = &[b"Orleander", b"Felidae"];

/// CP1252 lookup table for bytes `0x80..=0x9F`.
const CP1252_80_9F: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

type ExImRow = HashMap<String, String>;
type ExImTables = HashMap<String, Vec<ExImRow>>;

/// Inspects a catalog archive stream to determine whether it is a legacy ETS2/ETS3 `vd(n)` file.
pub fn is_vd_archive<R: Read + Seek>(reader: &mut R) -> Result<bool, CatalogError> {
    reader.seek(SeekFrom::Start(0))?;
    let mut head = [0u8; 64];
    let n = reader.read(&mut head)?;
    reader.seek(SeekFrom::Start(0))?;

    if starts_with_exim(&head[..n]) {
        return Ok(true);
    }

    let is_vd = match ZipArchive::new(&mut *reader) {
        Ok(mut zip) => {
            let mut has_vd_entry = false;
            let mut has_knxprod_xml = false;
            for i in 0..zip.len() {
                let entry = zip.by_index_raw(i)?;
                if entry.is_dir() {
                    continue;
                }
                let name = entry.name();
                let lower = name.to_ascii_lowercase();
                if is_vd_payload_filename(&lower) {
                    has_vd_entry = true;
                    break;
                }
                if lower == "hardware.xml"
                    || lower.ends_with("/hardware.xml")
                    || is_application_xml_path(name)
                {
                    has_knxprod_xml = true;
                }
            }
            has_vd_entry || !has_knxprod_xml
        }
        Err(_) => false,
    };

    reader.seek(SeekFrom::Start(0))?;
    Ok(is_vd)
}

/// Parses either a `.knxprod` XML archive or a legacy `.vd1`–`.vd5` / `.vd_` database.
pub fn parse_catalog_archive<R: Read + Seek>(
    mut reader: R,
    password: Option<&str>,
) -> Result<KnxProdArchive, CatalogError> {
    if is_vd_archive(&mut reader)? {
        parse_vd(reader, password)
    } else {
        parse_knxprod(reader)
    }
}

/// Parses a legacy ETS2/ETS3 `vd(n)` catalog database (plaintext `EX-IM` or ZIP container).
pub fn parse_vd<R: Read + Seek>(
    reader: R,
    password: Option<&str>,
) -> Result<KnxProdArchive, CatalogError> {
    let (raw_bytes, binary_plugin_hint) = extract_vd_payload(reader, password)?;
    let text = decode_vd_bytes(&raw_bytes);
    let tables = parse_exim_tables(&text)?;
    build_knxprod_from_exim(&tables, binary_plugin_hint.as_deref())
}

fn is_vd_payload_filename(lower: &str) -> bool {
    lower.ends_with(".vd_")
        || lower.ends_with(".vd1")
        || lower.ends_with(".vd2")
        || lower.ends_with(".vd3")
        || lower.ends_with(".vd4")
        || lower.ends_with(".vd5")
}

fn starts_with_exim(bytes: &[u8]) -> bool {
    let without_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let trimmed = without_bom
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .map_or(&[][..], |idx| &without_bom[idx..]);
    trimmed.starts_with(b"EX-IM")
}

fn extract_vd_payload<R: Read + Seek>(
    mut reader: R,
    password: Option<&str>,
) -> Result<(Vec<u8>, Option<String>), CatalogError> {
    reader.seek(SeekFrom::Start(0))?;
    let mut head = [0u8; 64];
    let n = reader.read(&mut head)?;
    reader.seek(SeekFrom::Start(0))?;

    if starts_with_exim(&head[..n]) {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf)?;
        return Ok((buf, None));
    }

    let mut zip = ZipArchive::new(reader)?;
    let mut binary_plugin_hint: Option<String> = None;
    let mut vd_underscore_idx: Option<usize> = None;
    let mut vd_n_idx: Option<usize> = None;
    let mut fallback_idx: Option<usize> = None;

    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".dll")
            || lower.ends_with(".exe")
            || lower.ends_with(".ocx")
            || lower.ends_with(".addin")
        {
            if binary_plugin_hint.is_none() {
                binary_plugin_hint = Some(format!("archive contains binary plugin file '{name}'"));
            }
            continue;
        }
        if lower.ends_with(".vd_") {
            if vd_underscore_idx.is_none() {
                vd_underscore_idx = Some(i);
            }
        } else if is_vd_payload_filename(&lower) {
            if vd_n_idx.is_none() {
                vd_n_idx = Some(i);
            }
        } else if fallback_idx.is_none() {
            fallback_idx = Some(i);
        }
    }

    let target_idx = vd_underscore_idx
        .or(vd_n_idx)
        .or(fallback_idx)
        .ok_or_else(|| {
            CatalogError::InvalidArchive("VD archive does not contain an EX-IM payload".to_string())
        })?;

    match zip.by_index(target_idx) {
        Ok(mut file) => {
            let mut buf = Vec::new();
            if file.read_to_end(&mut buf).is_ok() && starts_with_exim(&buf) {
                return Ok((buf, binary_plugin_hint));
            }
        }
        Err(ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED))
        | Err(ZipError::InvalidPassword) => {}
        Err(err) => return Err(CatalogError::Zip(err)),
    }

    let mut candidates: Vec<&[u8]> = Vec::with_capacity(3);
    if let Some(pw) = password
        && !pw.is_empty()
    {
        candidates.push(pw.as_bytes());
    }
    candidates.extend_from_slice(VD_DEFAULT_PASSWORDS);

    for pwd in candidates {
        match zip.by_index_decrypt(target_idx, pwd) {
            Ok(mut file) => {
                let mut buf = Vec::new();
                // ZipCrypto only validates a 1-byte header, so verify inflate + CRC + EX-IM magic.
                if file.read_to_end(&mut buf).is_ok() && starts_with_exim(&buf) {
                    return Ok((buf, binary_plugin_hint));
                }
            }
            Err(ZipError::InvalidPassword)
            | Err(ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED)) => continue,
            Err(err) => return Err(CatalogError::Zip(err)),
        }
    }

    Err(CatalogError::InvalidPassword)
}

fn decode_vd_bytes(bytes: &[u8]) -> String {
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Ok(s) = std::str::from_utf8(stripped) {
        return s.to_string();
    }
    let mut out = String::with_capacity(stripped.len());
    for &b in stripped {
        if (0x80..=0x9F).contains(&b) {
            out.push(CP1252_80_9F[usize::from(b - 0x80)]);
        } else {
            out.push(char::from(b));
        }
    }
    out
}

fn is_hex_binary_column(col: &str) -> bool {
    matches!(
        col,
        "BLOCK_DATA" | "BLOCK_MASK" | "DATA_BINARY" | "EEPROM_DATA" | "ORIGINAL_DATA"
    )
}

fn unescape_exim_value(raw: &str) -> String {
    if !raw.contains('\\') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\'') => out.push('\''),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_exim_tables(text: &str) -> Result<ExImTables, CatalogError> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    if !lines
        .iter()
        .find(|l| !l.trim().is_empty())
        .is_some_and(|l| l.trim_start().starts_with("EX-IM"))
    {
        return Err(CatalogError::InvalidArchive(
            "VD payload is missing EX-IM header".to_string(),
        ));
    }

    let mut tables: ExImTables = HashMap::new();
    let mut current_table: Option<String> = None;
    let mut current_cols: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];
        if let Some(rest) = line.strip_prefix("T ") {
            let mut parts = rest.split_whitespace();
            let _table_id = parts.next();
            if let Some(table_name) = parts.next() {
                let name = table_name.to_string();
                tables.entry(name.clone()).or_default();
                current_table = Some(name);
                current_cols.clear();
                i += 1;
                while i < lines.len() && is_column_def_line(lines[i]) {
                    if let Some(col_name) = lines[i].split_whitespace().nth(5) {
                        current_cols.push(col_name.to_string());
                    }
                    i += 1;
                }
                continue;
            }
        }

        if line.starts_with("R ")
            && let Some(tname) = &current_table
            && !current_cols.is_empty()
        {
            i += 1;
            let mut row = HashMap::new();
            for col_name in &current_cols {
                if i >= lines.len() {
                    break;
                }
                let mut val = lines[i].to_string();
                i += 1;
                while i < lines.len() && lines[i].starts_with("\\\\") {
                    val.push_str(&lines[i][2..]);
                    i += 1;
                }
                if !val.is_empty() {
                    let final_val = if is_hex_binary_column(col_name) {
                        val
                    } else {
                        unescape_exim_value(&val)
                    };
                    row.insert(col_name.clone(), final_val);
                }
            }
            if let Some(rows) = tables.get_mut(tname) {
                rows.push(row);
            }
            continue;
        }

        i += 1;
    }

    Ok(tables)
}

fn is_column_def_line(line: &str) -> bool {
    let mut parts = line.split_whitespace();
    let Some(c_tok) = parts.next() else {
        return false;
    };
    let Some(t_tok) = parts.next() else {
        return false;
    };
    c_tok.starts_with('C')
        && c_tok.len() > 1
        && c_tok[1..].bytes().all(|b| b.is_ascii_digit())
        && t_tok.starts_with('T')
        && t_tok.len() > 1
        && t_tok[1..].bytes().all(|b| b.is_ascii_digit())
}

fn row_opt<'a>(row: &'a ExImRow, key: &str) -> Option<&'a str> {
    row.get(key).map(String::as_str).filter(|s| !s.is_empty())
}

fn row_u32(row: &ExImRow, key: &str) -> Option<u32> {
    row_opt(row, key).and_then(|s| s.trim().parse::<u32>().ok())
}

fn row_i64(row: &ExImRow, key: &str) -> Option<i64> {
    row_opt(row, key).and_then(|s| s.trim().parse::<i64>().ok())
}

fn format_manufacturer_id(mfr_num: u16) -> String {
    format!("M-{mfr_num:04X}")
}

fn format_app_id(mfr_id: &str, device_type: u32, prog_ver: u32, program_id: u32) -> String {
    format!("{mfr_id}_A-{device_type:04X}-{prog_ver:02X}-{program_id:04X}")
}

fn decode_hex_str(raw: &str) -> Result<Vec<u8>, CatalogError> {
    let clean: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if !clean.len().is_multiple_of(2) {
        return Err(CatalogError::InvalidArchive(format!(
            "odd-length hex payload ({} chars) in VD archive",
            clean.len()
        )));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for pair in clean.as_bytes().chunks_exact(2) {
        let hex_str = std::str::from_utf8(pair)
            .map_err(|err| CatalogError::InvalidArchive(format!("invalid hex UTF-8: {err}")))?;
        let byte = u8::from_str_radix(hex_str, 16)
            .map_err(|err| CatalogError::InvalidArchive(format!("invalid hex byte: {err}")))?;
        out.push(byte);
    }
    Ok(out)
}

fn map_access(raw: Option<&str>) -> Option<String> {
    match raw?.trim() {
        "0" => Some("None".to_string()),
        "1" => Some("Read".to_string()),
        "2" | "3" => Some("ReadWrite".to_string()),
        _ => None,
    }
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

struct TranslationIndex<'a> {
    by_col_entity_lang: HashMap<(&'a str, &'a str, &'a str), &'a str>,
    by_col_entity_any: HashMap<(&'a str, &'a str), &'a str>,
    db_language_id: Option<&'a str>,
}

impl<'a> TranslationIndex<'a> {
    fn from_tables(tables: &'a ExImTables) -> Self {
        let db_language_id = tables
            .get("ete_language")
            .and_then(|rows| {
                rows.iter()
                    .find(|r| row_opt(r, "DATABASE_LANGUAGE") == Some("1"))
                    .and_then(|r| row_opt(r, "LANGUAGE_ID"))
            })
            .or(Some("1033"));

        let mut by_col_entity_lang = HashMap::new();
        let mut by_col_entity_any = HashMap::new();
        if let Some(rows) = tables.get("text_attribute") {
            for r in rows {
                if let (Some(col), Some(ent), Some(lang), Some(text)) = (
                    row_opt(r, "COLUMN_ID"),
                    row_opt(r, "ENTITY_ID"),
                    row_opt(r, "LANGUAGE_ID"),
                    row_opt(r, "TEXT_ATTRIBUTE_TEXT"),
                ) {
                    by_col_entity_lang.insert((col, ent, lang), text);
                    by_col_entity_any.entry((col, ent)).or_insert(text);
                }
            }
        }
        Self {
            by_col_entity_lang,
            by_col_entity_any,
            db_language_id,
        }
    }

    fn get(&self, col_id: &str, entity_id: &str, fallback: Option<&'a str>) -> Option<String> {
        if let Some(t) = self.by_col_entity_lang.get(&(col_id, entity_id, "1033")) {
            return Some((*t).to_string());
        }
        if let Some(fb) = fallback
            && !fb.trim().is_empty()
        {
            return Some(fb.to_string());
        }
        if let Some(db_lang) = self.db_language_id
            && let Some(t) = self.by_col_entity_lang.get(&(col_id, entity_id, db_lang))
        {
            return Some((*t).to_string());
        }
        self.by_col_entity_any
            .get(&(col_id, entity_id))
            .map(|t| (*t).to_string())
    }
}

fn build_knxprod_from_exim(
    tables: &ExImTables,
    binary_plugin_hint: Option<&str>,
) -> Result<KnxProdArchive, CatalogError> {
    let translations = TranslationIndex::from_tables(tables);
    let mut archive = KnxProdArchive::default();

    let mut master = MasterData::default();
    let mut mfr_map: HashMap<String, String> = HashMap::new();
    if let Some(rows) = tables.get("manufacturer") {
        for r in rows {
            let Some(mfr_num) = row_u32(r, "MANUFACTURER_ID").and_then(|v| u16::try_from(v).ok())
            else {
                continue;
            };
            let id = format_manufacturer_id(mfr_num);
            let name = row_opt(r, "MANUFACTURER_NAME").unwrap_or(&id).to_string();
            mfr_map.insert(mfr_num.to_string(), id.clone());
            master.manufacturers.push(Manufacturer {
                id,
                knx_manufacturer_id: mfr_num,
                name,
            });
        }
    }

    let mut mask_by_id: HashMap<&str, &ExImRow> = HashMap::new();
    if let Some(rows) = tables.get("mask") {
        for r in rows {
            if let Some(mask_id) = row_opt(r, "MASK_ID") {
                mask_by_id.insert(mask_id, r);
            }
            if let Some(mv_num) = row_u32(r, "MASK_VERSION").and_then(|v| u16::try_from(v).ok()) {
                let mv = MaskVersion::new(mv_num);
                let name = row_opt(r, "MASK_VERSION_NAME")
                    .map(ToString::to_string)
                    .unwrap_or_else(|| mv.to_string());
                let management_model = match mv_num {
                    0x07B0 => "SystemB",
                    0x0701 | 0x0705 => "System7",
                    0x0012 | 0x0013 => "Bcu1",
                    0x0020 | 0x0021 | 0x0025 => "Bcu2",
                    _ => "Unknown",
                }
                .to_string();
                master.mask_versions.push(MaskVersionInfo {
                    id: format!("MV-{mv}"),
                    mask_version: mv,
                    name,
                    management_model,
                    medium_type_ref_id: Some("MT-0".to_string()),
                });
            }
        }
    }
    if !master.manufacturers.is_empty() || !master.mask_versions.is_empty() {
        archive.master_data = Some(master);
    }

    let mut app_id_by_program_id: HashMap<String, String> = HashMap::new();
    if let Some(app_rows) = tables.get("application_program") {
        for app_row in app_rows {
            let program_id_str = row_opt(app_row, "PROGRAM_ID").unwrap_or("0");
            let program_id_num = row_u32(app_row, "PROGRAM_ID").unwrap_or(0);
            let mfr_raw = row_opt(app_row, "MANUFACTURER_ID").unwrap_or("0");
            let mfr_id = mfr_map.get(mfr_raw).cloned().unwrap_or_else(|| {
                let num = mfr_raw.parse::<u16>().unwrap_or(0);
                format_manufacturer_id(num)
            });
            let device_type = row_u32(app_row, "DEVICE_TYPE").unwrap_or(0);
            let prog_ver = row_u32(app_row, "PROGRAM_VERSION").unwrap_or(0);
            let app_id = format_app_id(&mfr_id, device_type, prog_ver, program_id_num);
            app_id_by_program_id.insert(program_id_str.to_string(), app_id.clone());

            let mask_row = row_opt(app_row, "MASK_ID").and_then(|mid| mask_by_id.get(mid).copied());
            let mv_num = mask_row
                .and_then(|m| row_u32(m, "MASK_VERSION"))
                .and_then(|v| u16::try_from(v).ok())
                .unwrap_or(0x0012);
            let mask_version = MaskVersion::new(mv_num);

            let app_record = build_application_program(
                app_row,
                &app_id,
                &mfr_id,
                program_id_str,
                mask_version,
                mask_row,
                tables,
                &translations,
                binary_plugin_hint,
            )?;
            archive.applications.push(app_record);
        }
    }

    let mut h2ps_by_product: HashMap<String, Vec<HardwareToProgram>> = HashMap::new();
    if let Some(p2p_rows) = tables.get("product_to_program") {
        for r in p2p_rows {
            let Some(prod_id) = row_opt(r, "PRODUCT_ID") else {
                continue;
            };
            let Some(prog_id) = row_opt(r, "PROGRAM_ID") else {
                continue;
            };
            let Some(app_id) = app_id_by_program_id.get(prog_id) else {
                continue;
            };
            let p2p_id = row_opt(r, "PROD2PROG_ID").unwrap_or(prog_id);
            h2ps_by_product
                .entry(prod_id.to_string())
                .or_default()
                .push(HardwareToProgram {
                    id: format!("HP-{p2p_id}"),
                    medium_types: Some("MT-0".to_string()),
                    application_program_refs: vec![app_id.clone()],
                });
        }
    }

    let mut vd_app_by_catalog_entry: HashMap<&str, &str> = HashMap::new();
    if let Some(vd_rows) = tables.get("virtual_device") {
        for r in vd_rows {
            if let (Some(ce_id), Some(prog_id)) =
                (row_opt(r, "CATALOG_ENTRY_ID"), row_opt(r, "PROGRAM_ID"))
            {
                vd_app_by_catalog_entry.insert(ce_id, prog_id);
            }
        }
    }

    let mut hw_name_by_id: HashMap<String, String> = HashMap::new();
    if let Some(hw_rows) = tables.get("hw_product") {
        for r in hw_rows {
            let Some(product_id) = row_opt(r, "PRODUCT_ID") else {
                continue;
            };
            let mfr_raw = row_opt(r, "MANUFACTURER_ID").unwrap_or("0");
            let mfr_id = mfr_map.get(mfr_raw).cloned().unwrap_or_else(|| {
                let num = mfr_raw.parse::<u16>().unwrap_or(0);
                format_manufacturer_id(num)
            });
            let hw_id = format!("{mfr_id}_H-{product_id}");
            let name = translations
                .get("40", product_id, row_opt(r, "PRODUCT_NAME"))
                .unwrap_or_else(|| hw_id.clone());
            hw_name_by_id.insert(hw_id.clone(), name.clone());

            let h2ps = h2ps_by_product
                .remove(product_id)
                .unwrap_or_default()
                .into_iter()
                .map(|mut h| {
                    h.id = format!("{hw_id}_{}", h.id);
                    h
                })
                .collect::<Vec<_>>();

            archive.hardware.push(HardwareRecord {
                id: hw_id,
                manufacturer_id: mfr_id,
                name,
                serial_number: row_opt(r, "PRODUCT_SERIAL_NUMBER").map(ToString::to_string),
                version_number: row_u32(r, "PRODUCT_VERSION_NUMBER"),
                has_individual_address: true,
                has_application_program: !h2ps.is_empty(),
                is_ip_enabled: false,
                hardware2program_refs: h2ps,
            });
        }
    }

    if let Some(ce_rows) = tables.get("catalog_entry") {
        for r in ce_rows {
            let Some(ce_id) = row_opt(r, "CATALOG_ENTRY_ID") else {
                continue;
            };
            let product_id_ref = row_opt(r, "PRODUCT_ID").unwrap_or(ce_id);
            let mfr_raw = row_opt(r, "MANUFACTURER_ID").unwrap_or("0");
            let mfr_id = mfr_map.get(mfr_raw).cloned().unwrap_or_else(|| {
                let num = mfr_raw.parse::<u16>().unwrap_or(0);
                format_manufacturer_id(num)
            });
            let hw_id = format!("{mfr_id}_H-{product_id_ref}");
            let prod_id = format!("{hw_id}_P-{ce_id}");
            let text = translations
                .get("30", ce_id, row_opt(r, "ENTRY_NAME"))
                .or_else(|| hw_name_by_id.get(&hw_id).cloned())
                .unwrap_or_else(|| prod_id.clone());
            let order_number = row_opt(r, "ORDER_NUMBER").unwrap_or(ce_id).to_string();

            let app_program_id = vd_app_by_catalog_entry
                .get(ce_id)
                .and_then(|pid| app_id_by_program_id.get(*pid).cloned())
                .or_else(|| {
                    archive
                        .hardware
                        .iter()
                        .find(|h| h.id == hw_id)
                        .and_then(|h| h.hardware2program_refs.first())
                        .and_then(|hp| hp.application_program_refs.first().cloned())
                })
                .or_else(|| archive.applications.first().map(|a| a.id.clone()));

            archive.products.push(ProductRecord {
                id: prod_id,
                hardware_id: hw_id,
                manufacturer_id: mfr_id,
                text,
                order_number,
                default_language: Some("en-US".to_string()),
                application_program_id: app_program_id,
            });
        }
    }

    if archive.hardware.is_empty() && archive.applications.is_empty() {
        return Err(CatalogError::InvalidArchive(
            "VD archive does not contain hw_product or application_program rows".to_string(),
        ));
    }

    Ok(archive)
}

#[allow(clippy::too_many_arguments)]
fn build_application_program(
    app_row: &ExImRow,
    app_id: &str,
    mfr_id: &str,
    program_id: &str,
    mask_version: MaskVersion,
    mask_row: Option<&ExImRow>,
    tables: &ExImTables,
    translations: &TranslationIndex<'_>,
    binary_plugin_hint: Option<&str>,
) -> Result<ApplicationProgramRecord, CatalogError> {
    let app_name = translations
        .get("80", program_id, row_opt(app_row, "PROGRAM_NAME"))
        .unwrap_or_else(|| app_id.to_string());
    let application_number = row_u32(app_row, "DEVICE_TYPE");
    let application_version = row_u32(app_row, "PROGRAM_VERSION");
    let has_dynamic_mgmt = row_opt(app_row, "DYNAMIC_MANAGEMENT") == Some("1");

    let mut dca_reasons: Vec<String> = Vec::new();
    if let Some(hint) = binary_plugin_hint {
        dca_reasons.push(hint.to_string());
    }
    if has_dynamic_mgmt {
        dca_reasons.push("application_program has DYNAMIC_MANAGEMENT=1".to_string());
    }
    let has_dca_or_plugin = !dca_reasons.is_empty();
    let dca_plugin_reason = (!dca_reasons.is_empty()).then(|| dca_reasons.join("; "));

    let (segments, raw_load_procedures_xml) =
        build_segments_and_load_procedures(app_row, app_id, program_id, mask_row, tables)?;

    let (parameter_types, parameters, parameter_refs, param_nodes) =
        build_parameters(app_id, program_id, &segments, tables, translations);

    let (com_objects, com_object_refs, com_object_nodes) =
        build_com_objects(app_id, program_id, tables, translations);

    let raw_dynamic_xml = Some(build_dynamic_xml(&param_nodes, &com_object_nodes));

    Ok(ApplicationProgramRecord {
        id: app_id.to_string(),
        manufacturer_id: mfr_id.to_string(),
        name: app_name,
        application_number,
        application_version,
        program_type: row_opt(app_row, "PROGRAM_TYPE").map(ToString::to_string),
        mask_version,
        load_procedure_style: raw_load_procedures_xml
            .as_ref()
            .map(|_| "DefaultProcedure".to_string()),
        is_secure_enabled: false,
        has_dca_or_plugin,
        dca_plugin_reason,
        segments,
        parameter_types,
        parameters,
        parameter_refs,
        com_objects,
        com_object_refs,
        raw_dynamic_xml,
        raw_load_procedures_xml,
    })
}

type BlockParagraphMap<'a> = HashMap<&'a str, HashMap<u32, (Option<i64>, Option<&'a str>)>>;

fn build_segments_and_load_procedures(
    app_row: &ExImRow,
    app_id: &str,
    program_id: &str,
    mask_row: Option<&ExImRow>,
    tables: &ExImTables,
) -> Result<(Vec<MemorySegment>, Option<String>), CatalogError> {
    let mut paragraphs_by_block: BlockParagraphMap<'_> = HashMap::new();
    if let Some(rows) = tables.get("s19_block_paragraph") {
        for r in rows {
            if let (Some(block_id), Some(col_id)) =
                (row_opt(r, "BLOCK_ID"), row_u32(r, "PT_COLUMN_ID"))
            {
                paragraphs_by_block
                    .entry(block_id)
                    .or_default()
                    .insert(col_id, (row_i64(r, "DATA_LONG"), row_opt(r, "DATA_BINARY")));
            }
        }
    }

    let mut blocks: Vec<&ExImRow> = tables
        .get("s19_block")
        .map(|rows| {
            rows.iter()
                .filter(|r| row_opt(r, "PROGRAM_ID") == Some(program_id))
                .collect()
        })
        .unwrap_or_default();
    blocks.sort_by_key(|r| {
        (
            row_u32(r, "BLOCK_NUMBER").unwrap_or(0),
            row_u32(r, "BLOCK_ID").unwrap_or(0),
        )
    });

    let mut segments = Vec::new();
    let mut ld_steps = Vec::new();

    for b in &blocks {
        let block_id = row_opt(b, "BLOCK_ID").unwrap_or("0");
        let cc = row_u32(b, "CONTROL_CODE").unwrap_or(0);
        let seg_type = row_u32(b, "SEGMENT_TYPE");
        let seg_addr = row_u32(b, "SEGMENT_ADDRESS");
        let seg_len = row_u32(b, "SEGMENT_LENGTH");

        if seg_type == Some(0)
            && let Some(hex_data) = row_opt(b, "BLOCK_DATA")
        {
            let raw_data = decode_hex_str(hex_data)?;
            let data_b64 = BASE64_STANDARD.encode(&raw_data);
            let mask_b64 = row_opt(b, "BLOCK_MASK")
                .map(decode_hex_str)
                .transpose()?
                .map(|m| BASE64_STANDARD.encode(m));
            let size = seg_len.unwrap_or_else(|| u32::try_from(raw_data.len()).unwrap_or(0));
            let lsm = u8::try_from(cc >> 4).ok().filter(|&v| v > 0);
            segments.push(MemorySegment {
                id: format!("{app_id}_AS-{block_id}"),
                kind: MemorySegmentKind::Absolute,
                name: row_opt(b, "BLOCK_NAME").map(ToString::to_string),
                size,
                address: seg_addr,
                offset: None,
                load_state_machine: lsm,
                data_base64: Some(data_b64),
                mask_base64: mask_b64,
            });
        }

        let lsm = cc >> 4;
        let low = cc & 0x0F;
        match cc {
            7 => {
                if let Some(paras) = paragraphs_by_block.get(block_id) {
                    let obj_idx = paras.get(&2).and_then(|(v, _)| *v).unwrap_or(0);
                    let prop_id = paras.get(&3).and_then(|(v, _)| *v).unwrap_or(0);
                    let inline = paras.get(&18).and_then(|(_, bin)| *bin).unwrap_or("");
                    if !inline.is_empty() {
                        ld_steps.push(format!(
                            "<LdCtrlCompareProp ObjIdx=\"{obj_idx}\" PropId=\"{prop_id}\" InlineData=\"{}\" />",
                            xml_escape(inline)
                        ));
                    }
                }
            }
            12 => ld_steps.push("<LdCtrlRestart />".to_string()),
            14 => ld_steps.push("<LdCtrlConnect />".to_string()),
            15 => ld_steps.push("<LdCtrlDisconnect />".to_string()),
            _ => match low {
                1 => ld_steps.push(format!("<LdCtrlLoad LsmIdx=\"{lsm}\" />")),
                2 => ld_steps.push(format!("<LdCtrlLoadCompleted LsmIdx=\"{lsm}\" />")),
                4 => ld_steps.push(format!("<LdCtrlUnload LsmIdx=\"{lsm}\" />")),
                3 => {
                    if let (Some(st), Some(addr)) = (seg_type, seg_addr) {
                        if st == 0 || st == 1 {
                            let size = seg_len.unwrap_or(0);
                            let access = row_u32(b, "ACCESS_ATTRIBUTES").unwrap_or(0);
                            let mem_type = row_u32(b, "MEMORY_TYPE").unwrap_or(0);
                            let seg_flags = row_u32(b, "MEMORY_ATTRIBUTES").unwrap_or(0);
                            ld_steps.push(format!(
                                "<LdCtrlAbsSegment LsmIdx=\"{lsm}\" SegType=\"{st}\" Address=\"{addr}\" Size=\"{size}\" Access=\"{access}\" MemType=\"{mem_type}\" SegFlags=\"{seg_flags}\" />"
                            ));
                        } else if st == 2 && (1..=4).contains(&lsm) {
                            ld_steps.push(format!(
                                "<LdCtrlTaskSegment LsmIdx=\"{lsm}\" Address=\"{addr}\" />"
                            ));
                        }
                    }
                }
                _ => {}
            },
        }
    }

    if segments.is_empty()
        && let Some(hex_data) =
            row_opt(app_row, "EEPROM_DATA").or_else(|| row_opt(app_row, "ORIGINAL_DATA"))
    {
        let raw_data = decode_hex_str(hex_data)?;
        let start_addr = mask_row.and_then(|m| row_u32(m, "USER_EEPROM_START"));
        let size = u32::try_from(raw_data.len()).unwrap_or(0);
        segments.push(MemorySegment {
            id: format!("{app_id}_AS-EEPROM"),
            kind: MemorySegmentKind::Absolute,
            name: Some("EEPROM".to_string()),
            size,
            address: start_addr,
            offset: None,
            load_state_machine: Some(3),
            data_base64: Some(BASE64_STANDARD.encode(&raw_data)),
            mask_base64: None,
        });
    }

    let raw_load_procedures_xml = (!ld_steps.is_empty()).then(|| {
        format!(
            "<LoadProcedures><LoadProcedure>{}</LoadProcedure></LoadProcedures>",
            ld_steps.join("")
        )
    });

    Ok((segments, raw_load_procedures_xml))
}

struct VdParamNode {
    param_id: String,
    param_ref_id: String,
    name: String,
    text: String,
    parent_param_id: Option<String>,
    parent_param_value: Option<String>,
    is_dummy: bool,
    is_hidden: bool,
    display_order: i64,
    param_number: i64,
}

struct VdComObjectNode {
    com_obj_ref_id: String,
    parent_param_id: Option<String>,
    parent_param_value: Option<String>,
    display_order: i64,
    object_number: u32,
}

fn build_parameters(
    app_id: &str,
    program_id: &str,
    segments: &[MemorySegment],
    tables: &ExImTables,
    translations: &TranslationIndex<'_>,
) -> (
    Vec<ParameterTypeDef>,
    Vec<ParameterDef>,
    Vec<ParameterRefDef>,
    Vec<VdParamNode>,
) {
    let mut lov_by_pt: HashMap<&str, Vec<&ExImRow>> = HashMap::new();
    if let Some(lov_rows) = tables.get("parameter_list_of_values") {
        for r in lov_rows {
            if let Some(pt_id) = row_opt(r, "PARAMETER_TYPE_ID") {
                lov_by_pt.entry(pt_id).or_default().push(r);
            }
        }
        for list in lov_by_pt.values_mut() {
            list.sort_by_key(|r| {
                (
                    row_i64(r, "DISPLAY_ORDER").unwrap_or(0),
                    row_i64(r, "PARAMETER_VALUE").unwrap_or(0),
                    row_i64(r, "LIST_OF_VALUE_ID").unwrap_or(0),
                )
            });
        }
    }

    let mut pt_rows_by_id: HashMap<&str, &ExImRow> = HashMap::new();
    let mut base_pt_by_id: HashMap<String, ParameterTypeDef> = HashMap::new();
    let mut parameter_types = Vec::new();

    if let Some(pt_rows) = tables.get("parameter_type") {
        for r in pt_rows {
            if let Some(pt_id) = row_opt(r, "PARAMETER_TYPE_ID") {
                pt_rows_by_id.insert(pt_id, r);
                if row_opt(r, "PROGRAM_ID").is_none_or(|p| p == program_id) {
                    let pt_def = convert_parameter_type(
                        app_id,
                        pt_id,
                        r,
                        None,
                        lov_by_pt.get(pt_id).map(Vec::as_slice).unwrap_or(&[]),
                        translations,
                    );
                    base_pt_by_id.insert(pt_id.to_string(), pt_def.clone());
                    parameter_types.push(pt_def);
                }
            }
        }
    }

    let mut specialized_pt_ids: HashMap<(String, u32), String> = HashMap::new();
    let mut parameters = Vec::new();
    let mut parameter_refs = Vec::new();
    let mut param_nodes = Vec::new();

    let mut param_rows: Vec<&ExImRow> = tables
        .get("parameter")
        .map(|rows| {
            rows.iter()
                .filter(|r| row_opt(r, "PROGRAM_ID") == Some(program_id))
                .collect()
        })
        .unwrap_or_default();
    param_rows.sort_by_key(|r| {
        (
            row_i64(r, "PARAMETER_DISPLAY_ORDER").unwrap_or(0),
            row_i64(r, "PARAMETER_NUMBER").unwrap_or(0),
            row_i64(r, "PARAMETER_ID").unwrap_or(0),
        )
    });

    for r in param_rows {
        let Some(raw_pid) = row_opt(r, "PARAMETER_ID") else {
            continue;
        };
        let raw_pt_id = row_opt(r, "PARAMETER_TYPE_ID").unwrap_or("0");
        let base_pt = base_pt_by_id.get(raw_pt_id).cloned().or_else(|| {
            pt_rows_by_id.get(raw_pt_id).map(|pt_row| {
                let pt_def = convert_parameter_type(
                    app_id,
                    raw_pt_id,
                    pt_row,
                    None,
                    lov_by_pt.get(raw_pt_id).map(Vec::as_slice).unwrap_or(&[]),
                    translations,
                );
                parameter_types.push(pt_def.clone());
                base_pt_by_id.insert(raw_pt_id.to_string(), pt_def.clone());
                pt_def
            })
        });

        let pt_row = pt_rows_by_id.get(raw_pt_id).copied();
        let pt_atomic = pt_row
            .and_then(|pt| row_u32(pt, "ATOMIC_TYPE_NUMBER"))
            .unwrap_or(0);
        let param_size = row_u32(r, "PARAMETER_SIZE").unwrap_or(0);

        // A VD parameter's bit width can be narrower than its shared ParameterType's size.
        let param_type_id = if let Some(base) = &base_pt {
            let base_bits = parameter_type_bit_size(&base.kind);
            if param_size > 0 && base_bits.is_some_and(|b| b != param_size) {
                let key = (raw_pt_id.to_string(), param_size);
                if let Some(existing) = specialized_pt_ids.get(&key) {
                    existing.clone()
                } else if let Some(pt_r) = pt_row {
                    let mut spec = convert_parameter_type(
                        app_id,
                        raw_pt_id,
                        pt_r,
                        Some(param_size),
                        lov_by_pt.get(raw_pt_id).map(Vec::as_slice).unwrap_or(&[]),
                        translations,
                    );
                    spec.id = format!("{}_S{param_size}", base.id);
                    let spec_id = spec.id.clone();
                    parameter_types.push(spec);
                    specialized_pt_ids.insert(key, spec_id.clone());
                    spec_id
                } else {
                    base.id.clone()
                }
            } else {
                base.id.clone()
            }
        } else {
            format!("{app_id}_PT-{raw_pt_id}")
        };

        let p_id = format!("{app_id}_P-{raw_pid}");
        let pr_id = format!("{p_id}_R-{raw_pid}");
        let name = row_opt(r, "PARAMETER_NAME").unwrap_or(raw_pid).to_string();
        let text = translations
            .get("10", raw_pid, row_opt(r, "PARAMETER_DESCRIPTION"))
            .or_else(|| Some(name.clone()));
        let suffix_text = row_opt(r, "PARAMETER_LABEL").map(ToString::to_string);
        let access = map_access(row_opt(r, "PARAMETER_HIGH_ACCESS"))
            .or_else(|| map_access(row_opt(r, "PARAMETER_LOW_ACCESS")))
            .or_else(|| pt_row.and_then(|pt| map_access(row_opt(pt, "PARAMETER_TYPE_HIGH_ACCESS"))))
            .or_else(|| pt_row.and_then(|pt| map_access(row_opt(pt, "PARAMETER_TYPE_LOW_ACCESS"))));

        let default_value = row_opt(r, "PARAMETER_DEFAULT_LONG")
            .or_else(|| row_opt(r, "PARAMETER_DEFAULT_STRING"))
            .or_else(|| row_opt(r, "PARAMETER_DEFAULT_DOUBLE"))
            .map(ToString::to_string);

        let address_space = row_opt(r, "ADDRESS_SPACE");
        let binds_eeprom = match address_space {
            Some("2") => true,
            Some("0") | Some("1") => false,
            _ => row_u32(r, "PARAMETER_ADDRESS").is_some(),
        };

        let (code_segment, offset, bit_offset) = if binds_eeprom
            && let Some(param_addr) = row_u32(r, "PARAMETER_ADDRESS")
            && let Some((seg_id, seg_offset)) = find_segment_for_address(segments, param_addr)
        {
            let bo = row_opt(r, "PARAMETER_BITOFFSET").and_then(|s| s.trim().parse::<u8>().ok());
            (Some(seg_id), Some(seg_offset), bo)
        } else {
            (None, None, None)
        };

        parameters.push(ParameterDef {
            id: p_id.clone(),
            name: name.clone(),
            parameter_type: param_type_id,
            text: text.clone(),
            suffix_text: suffix_text.clone(),
            access: access.clone(),
            default_value: default_value.clone(),
            initial_value: default_value,
            code_segment,
            offset,
            bit_offset,
        });
        parameter_refs.push(ParameterRefDef {
            id: pr_id.clone(),
            ref_id: p_id,
            text: None,
            suffix_text: None,
            value: None,
            access: None,
        });

        let is_dummy = pt_atomic == 0;
        let is_hidden = access.as_deref() == Some("None");
        param_nodes.push(VdParamNode {
            param_id: raw_pid.to_string(),
            param_ref_id: pr_id,
            name,
            text: text.unwrap_or_else(|| raw_pid.to_string()),
            parent_param_id: row_opt(r, "PAR_PARAMETER_ID").map(ToString::to_string),
            parent_param_value: row_opt(r, "PARENT_PARM_VALUE").map(ToString::to_string),
            is_dummy,
            is_hidden,
            display_order: row_i64(r, "PARAMETER_DISPLAY_ORDER").unwrap_or(0),
            param_number: row_i64(r, "PARAMETER_NUMBER").unwrap_or(0),
        });
    }

    (parameter_types, parameters, parameter_refs, param_nodes)
}

fn find_segment_for_address(segments: &[MemorySegment], addr: u32) -> Option<(String, u32)> {
    let mut best: Option<(&MemorySegment, u32)> = None;
    for seg in segments {
        let Some(base) = seg.address else {
            continue;
        };
        if addr >= base && addr - base < seg.size {
            let offset = addr - base;
            let is_app_lsm = seg.load_state_machine == Some(3);
            if best.is_none() || is_app_lsm {
                best = Some((seg, offset));
                if is_app_lsm {
                    break;
                }
            }
        }
    }
    best.map(|(seg, off)| (seg.id.clone(), off))
}

fn parameter_type_bit_size(kind: &ParameterTypeKind) -> Option<u32> {
    match kind {
        ParameterTypeKind::Number { size_in_bit, .. } => Some(*size_in_bit),
        ParameterTypeKind::Restriction { size_in_bit, .. } => *size_in_bit,
        ParameterTypeKind::Text { size_in_bit } => *size_in_bit,
        _ => None,
    }
}

fn convert_parameter_type(
    app_id: &str,
    pt_id: &str,
    row: &ExImRow,
    override_size_in_bit: Option<u32>,
    lov_rows: &[&ExImRow],
    translations: &TranslationIndex<'_>,
) -> ParameterTypeDef {
    let atomic = row_u32(row, "ATOMIC_TYPE_NUMBER").unwrap_or(0);
    let size_in_bit = override_size_in_bit
        .or_else(|| row_u32(row, "PARAMETER_TYPE_SIZE"))
        .unwrap_or(8);
    let name = row_opt(row, "PARAMETER_TYPE_NAME")
        .unwrap_or(pt_id)
        .to_string();

    let kind = match atomic {
        0 => ParameterTypeKind::None,
        1 | 2 => ParameterTypeKind::Number {
            size_in_bit,
            signed: atomic == 2,
            min_inclusive: row_i64(row, "PARAMETER_MINIMUM_VALUE"),
            max_inclusive: row_i64(row, "PARAMETER_MAXIMUM_VALUE"),
        },
        3 => ParameterTypeKind::Text {
            size_in_bit: Some(size_in_bit),
        },
        4 | 6 => {
            let enumerations = lov_rows
                .iter()
                .filter_map(|lov| {
                    let lov_id = row_opt(lov, "LIST_OF_VALUE_ID")?;
                    let value = row_opt(lov, "PARAMETER_VALUE")?.to_string();
                    let text = translations
                        .get("11", lov_id, row_opt(lov, "DISPLAYED_VALUE"))
                        .unwrap_or_else(|| value.clone());
                    Some(ParameterEnumOption {
                        id: format!("{app_id}_EN-{lov_id}"),
                        text,
                        value,
                    })
                })
                .collect();
            ParameterTypeKind::Restriction {
                base: Some("Value".to_string()),
                size_in_bit: Some(size_in_bit),
                enumerations,
            }
        }
        5 => ParameterTypeKind::Float {
            encoding: Some("IEEE-754 Single".to_string()),
            min_inclusive: row_opt(row, "PARAMETER_MINIMUM_DOUBLE_VALUE").map(ToString::to_string),
            max_inclusive: row_opt(row, "PARAMETER_MAXIMUM_DOUBLE_VALUE").map(ToString::to_string),
        },
        other => ParameterTypeKind::Other(format!("VdAtomicType-{other}")),
    };

    ParameterTypeDef {
        id: format!("{app_id}_PT-{pt_id}"),
        name,
        kind,
    }
}

fn build_com_objects(
    app_id: &str,
    program_id: &str,
    tables: &ExImTables,
    translations: &TranslationIndex<'_>,
) -> (
    Vec<ComObjectDef>,
    Vec<ComObjectRefDef>,
    Vec<VdComObjectNode>,
) {
    let mut obj_type_name_by_code: HashMap<&str, &str> = HashMap::new();
    if let Some(rows) = tables.get("object_type") {
        for r in rows {
            if let (Some(code), Some(name)) = (
                row_opt(r, "OBJECT_TYPE_CODE"),
                row_opt(r, "OBJECT_TYPE_NAME"),
            ) {
                obj_type_name_by_code.insert(code, name);
            }
        }
    }

    let mut co_rows: Vec<&ExImRow> = tables
        .get("communication_object")
        .map(|rows| {
            rows.iter()
                .filter(|r| row_opt(r, "PROGRAM_ID") == Some(program_id))
                .collect()
        })
        .unwrap_or_default();
    co_rows.sort_by_key(|r| {
        (
            row_u32(r, "OBJECT_NUMBER").unwrap_or(0),
            row_u32(r, "OBJECT_ID").unwrap_or(0),
        )
    });

    let mut com_objects = Vec::with_capacity(co_rows.len());
    let mut com_object_refs = Vec::with_capacity(co_rows.len());
    let mut com_object_nodes = Vec::with_capacity(co_rows.len());

    for r in co_rows {
        let Some(raw_oid) = row_opt(r, "OBJECT_ID") else {
            continue;
        };
        let o_id = format!("{app_id}_O-{raw_oid}");
        let or_id = format!("{o_id}_R-{raw_oid}");
        let number = row_u32(r, "OBJECT_NUMBER").unwrap_or(0);
        let name = translations
            .get("20", raw_oid, row_opt(r, "OBJECT_NAME"))
            .unwrap_or_else(|| format!("Object {number}"));
        let function_text = translations.get("22", raw_oid, row_opt(r, "OBJECT_FUNCTION"));
        let object_size = row_opt(r, "OBJECT_TYPE")
            .and_then(|code| obj_type_name_by_code.get(code).copied())
            .map(ToString::to_string);

        let flag = |key: &str| row_opt(r, key) == Some("1");
        com_objects.push(ComObjectDef {
            id: o_id.clone(),
            name: name.clone(),
            text: Some(name),
            number,
            function_text,
            object_size,
            datapoint_type: None,
            read_flag: flag("OBJECT_READENABLED"),
            write_flag: flag("OBJECT_WRITEENABLED"),
            communication_flag: flag("OBJECT_COMMENABLED"),
            transmit_flag: flag("OBJECT_TRANSENABLED"),
            update_flag: flag("OBJECT_UPDATEENABLED"),
            read_on_init_flag: flag("OBJECT_READONINIT"),
        });
        com_object_refs.push(ComObjectRefDef {
            id: or_id.clone(),
            ref_id: o_id,
            text: None,
            function_text: None,
            object_size: None,
            datapoint_type: None,
            read_flag: None,
            write_flag: None,
            communication_flag: None,
            transmit_flag: None,
            update_flag: None,
            read_on_init_flag: None,
        });

        com_object_nodes.push(VdComObjectNode {
            com_obj_ref_id: or_id,
            parent_param_id: row_opt(r, "PARAMETER_ID").map(ToString::to_string),
            parent_param_value: row_opt(r, "PARENT_PARAMETER_VALUE").map(ToString::to_string),
            display_order: row_i64(r, "OBJECT_DISPLAY_ORDER").unwrap_or(0),
            object_number: number,
        });
    }

    (com_objects, com_object_refs, com_object_nodes)
}

enum DynamicItem<'a> {
    Param(&'a VdParamNode),
    ComObject(&'a VdComObjectNode),
}

impl<'a> DynamicItem<'a> {
    fn parent_val(&self) -> Option<&'a str> {
        match self {
            DynamicItem::Param(p) => p.parent_param_value.as_deref(),
            DynamicItem::ComObject(c) => c.parent_param_value.as_deref(),
        }
    }

    fn sort_key(&self) -> (u8, i64, i64, &str) {
        match self {
            DynamicItem::Param(p) => (0, p.display_order, p.param_number, &p.param_id),
            DynamicItem::ComObject(c) => (
                1,
                c.display_order,
                i64::from(c.object_number),
                &c.com_obj_ref_id,
            ),
        }
    }
}

fn build_dynamic_xml(param_nodes: &[VdParamNode], com_object_nodes: &[VdComObjectNode]) -> String {
    let mut param_by_id: HashMap<&str, &VdParamNode> = HashMap::with_capacity(param_nodes.len());
    let mut children_by_parent: HashMap<Option<&str>, Vec<&VdParamNode>> = HashMap::new();
    for p in param_nodes {
        param_by_id.insert(p.param_id.as_str(), p);
    }
    for p in param_nodes {
        let parent_key = p
            .parent_param_id
            .as_deref()
            .filter(|pid| param_by_id.contains_key(pid));
        children_by_parent.entry(parent_key).or_default().push(p);
    }

    let mut cos_by_parent: HashMap<Option<&str>, Vec<&VdComObjectNode>> = HashMap::new();
    for co in com_object_nodes {
        let parent_key = co
            .parent_param_id
            .as_deref()
            .filter(|pid| param_by_id.contains_key(pid));
        cos_by_parent.entry(parent_key).or_default().push(co);
    }

    let mut xml = String::from("<Dynamic><ChannelIndependentBlock>");
    emit_children_under_parent(None, None, &children_by_parent, &cos_by_parent, &mut xml, 0);
    xml.push_str("</ChannelIndependentBlock></Dynamic>");
    xml
}

fn emit_children_under_parent(
    parent_id: Option<&str>,
    parent_ref_id: Option<&str>,
    children_by_parent: &HashMap<Option<&str>, Vec<&VdParamNode>>,
    cos_by_parent: &HashMap<Option<&str>, Vec<&VdComObjectNode>>,
    xml: &mut String,
    depth: usize,
) {
    if depth > 64 {
        return;
    }

    let mut items: Vec<DynamicItem<'_>> = Vec::new();
    if let Some(params) = children_by_parent.get(&parent_id) {
        items.extend(params.iter().copied().map(DynamicItem::Param));
    }
    if let Some(cos) = cos_by_parent.get(&parent_id) {
        items.extend(cos.iter().copied().map(DynamicItem::ComObject));
    }
    items.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));

    let mut unconditional = Vec::new();
    let mut conditional_groups: BTreeMap<&str, Vec<DynamicItem<'_>>> = BTreeMap::new();
    for item in items {
        if let (Some(_), Some(val)) = (parent_ref_id, item.parent_val()) {
            conditional_groups.entry(val).or_default().push(item);
        } else {
            unconditional.push(item);
        }
    }

    for item in unconditional {
        emit_dynamic_item(
            item,
            parent_id.is_none(),
            children_by_parent,
            cos_by_parent,
            xml,
            depth,
        );
    }

    if let Some(pref_id) = parent_ref_id
        && !conditional_groups.is_empty()
    {
        xml.push_str(&format!("<choose ParamRefId=\"{}\">", xml_escape(pref_id)));
        for (val, group_items) in conditional_groups {
            xml.push_str(&format!("<when test=\"{}\">", xml_escape(val)));
            for item in group_items {
                emit_dynamic_item(item, false, children_by_parent, cos_by_parent, xml, depth);
            }
            xml.push_str("</when>");
        }
        xml.push_str("</choose>");
    }
}

fn emit_dynamic_item(
    item: DynamicItem<'_>,
    is_root: bool,
    children_by_parent: &HashMap<Option<&str>, Vec<&VdParamNode>>,
    cos_by_parent: &HashMap<Option<&str>, Vec<&VdComObjectNode>>,
    xml: &mut String,
    depth: usize,
) {
    match item {
        DynamicItem::Param(p) => {
            if is_root && p.is_dummy && !p.is_hidden {
                xml.push_str(&format!(
                    "<ParameterBlock Id=\"PB-{}\" Name=\"{}\" Text=\"{}\">",
                    xml_escape(&p.param_id),
                    xml_escape(&p.name),
                    xml_escape(&p.text),
                ));
                emit_children_under_parent(
                    Some(&p.param_id),
                    Some(&p.param_ref_id),
                    children_by_parent,
                    cos_by_parent,
                    xml,
                    depth + 1,
                );
                xml.push_str("</ParameterBlock>");
            } else {
                if !p.is_dummy {
                    xml.push_str(&format!(
                        "<ParameterRefRef RefId=\"{}\" />",
                        xml_escape(&p.param_ref_id)
                    ));
                }
                emit_children_under_parent(
                    Some(&p.param_id),
                    Some(&p.param_ref_id),
                    children_by_parent,
                    cos_by_parent,
                    xml,
                    depth + 1,
                );
            }
        }
        DynamicItem::ComObject(co) => {
            xml.push_str(&format!(
                "<ComObjectRefRef RefId=\"{}\" />",
                xml_escape(&co.com_obj_ref_id)
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::ZipWriter;
    use zip::unstable::write::FileOptionsExt;
    use zip::write::SimpleFileOptions;

    use super::*;

    const SAMPLE_EXIM: &str = "\
EX-IM
N C:\\Program Files\\Ets\\Database\\ets.vd_
K ETS3
D 2011-05-10 15:13:41
V 4.9
H virtual_device
-------------------------------------
T 3 manufacturer
C1 T3 1 4 N MANUFACTURER_ID
C2 T3 3 50 Y MANUFACTURER_NAME
R 1 T 3 manufacturer
9
Hager Electro
T 7 hw_product
C1 T7 1 4 N PRODUCT_ID
C2 T7 1 4 N MANUFACTURER_ID
C3 T7 3 50 Y PRODUCT_NAME
C4 T7 1 4 Y PRODUCT_VERSION_NUMBER
C5 T7 3 20 Y PRODUCT_SERIAL_NUMBER
R 1 T 7 hw_product
100
9
Demo Hardware
1
9 // DEMO-1
T 8 catalog_entry
C1 T8 1 4 N CATALOG_ENTRY_ID
C2 T8 1 4 N PRODUCT_ID
C3 T8 1 4 N MANUFACTURER_ID
C4 T8 3 50 Y ORDER_NUMBER
C5 T8 3 50 Y ENTRY_NAME
R 1 T 8 catalog_entry
200
100
9
DEMO-1
Demo Meter
T 10 mask
C1 T10 1 4 N MASK_ID
C2 T10 1 4 N MASK_VERSION
C3 T10 3 20 Y MASK_VERSION_NAME
C4 T10 1 4 Y USER_EEPROM_START
R 1 T 10 mask
20005
1793
7.1
16384
T 12 application_program
C1 T12 1 4 N PROGRAM_ID
C2 T12 1 4 N MASK_ID
C3 T12 3 50 Y PROGRAM_NAME
C4 T12 1 4 Y PROGRAM_VERSION
C5 T12 1 4 Y DEVICE_TYPE
C6 T12 1 4 Y MANUFACTURER_ID
C7 T12 1 4 Y DYNAMIC_MANAGEMENT
C8 T12 1 4 Y PROGRAM_TYPE
R 1 T 12 application_program
300
20005
Demo App
16
8326
9
0
0
T 13 virtual_device
C1 T13 1 4 N VIRTUAL_DEVICE_ID
C2 T13 1 4 N CATALOG_ENTRY_ID
C3 T13 1 4 N PROGRAM_ID
R 1 T 13 virtual_device
400
200
300
T 36 product_to_program
C1 T36 1 4 N PROD2PROG_ID
C2 T36 1 4 N PRODUCT_ID
C3 T36 1 4 N PROGRAM_ID
R 1 T 36 product_to_program
500
100
300
T 21 parameter_type
C1 T21 1 4 N PARAMETER_TYPE_ID
C2 T21 1 4 N ATOMIC_TYPE_NUMBER
C3 T21 1 4 N PROGRAM_ID
C4 T21 3 50 Y PARAMETER_TYPE_NAME
C5 T21 1 4 Y PARAMETER_TYPE_SIZE
C6 T21 1 4 Y PARAMETER_MINIMUM_VALUE
C7 T21 1 4 Y PARAMETER_MAXIMUM_VALUE
R 1 T 21 parameter_type
600
0
300
dummy



R 2 T 21 parameter_type
601
4
300
enum8
8
0
7
R 3 T 21 parameter_type
602
1
300
u8
8
0
255
T 22 parameter_list_of_values
C1 T22 1 4 N LIST_OF_VALUE_ID
C2 T22 1 4 N PARAMETER_TYPE_ID
C3 T22 1 4 N PARAMETER_VALUE
C4 T22 3 50 Y DISPLAYED_VALUE
C5 T22 1 4 Y DISPLAY_ORDER
R 1 T 22 parameter_list_of_values
700
601
0
Off
0
R 2 T 22 parameter_list_of_values
701
601
1
On
1
T 23 parameter
C1 T23 1 4 N PARAMETER_ID
C2 T23 1 4 N PROGRAM_ID
C3 T23 1 4 N PARAMETER_TYPE_ID
C4 T23 1 4 N PARAMETER_NUMBER
C5 T23 3 50 Y PARAMETER_NAME
C6 T23 1 4 Y PARAMETER_LOW_ACCESS
C7 T23 1 4 Y PARAMETER_HIGH_ACCESS
C8 T23 1 4 Y PAR_PARAMETER_ID
C9 T23 3 32 Y PARENT_PARM_VALUE
C10 T23 1 4 Y PARAMETER_SIZE
C11 T23 1 4 Y PARAMETER_DISPLAY_ORDER
C12 T23 1 4 Y PARAMETER_ADDRESS
C13 T23 1 4 Y PARAMETER_BITOFFSET
C14 T23 3 50 Y PARAMETER_DESCRIPTION
C15 T23 1 4 Y PARAMETER_DEFAULT_LONG
C16 T23 1 4 Y ADDRESS_SPACE
R 1 T 23 parameter
800
300
600
1
Page_Main
2
2



100


General

0
R 2 T 23 parameter
801
300
601
2
Mode
2
2
800

3
110
17404
1
Operating Mode
1
2
R 3 T 23 parameter
802
300
602
3
Delay
2
2
801
1
8
120
17405
0
Delay Time
5
2
R 4 T 23 parameter
803
300
602
4
set_invisible
0
0


8
130


1
1
R 5 T 23 parameter
804
300
600
5
is_invisible
0
0
803
0
0
140


###
0
1
T 24 object_type
C1 T24 1 4 N OBJECT_TYPE_CODE
C2 T24 3 20 Y OBJECT_TYPE_NAME
C3 T24 1 4 Y LENGTH_IN_BIT
R 1 T 24 object_type
0
1 Bit
1
T 26 communication_object
C1 T26 1 4 N OBJECT_ID
C2 T26 1 4 N PROGRAM_ID
C3 T26 1 4 N PARAMETER_ID
C4 T26 3 32 Y PARENT_PARAMETER_VALUE
C5 T26 1 4 N OBJECT_NUMBER
C6 T26 3 50 Y OBJECT_NAME
C7 T26 3 50 Y OBJECT_FUNCTION
C8 T26 1 4 N OBJECT_TYPE
C9 T26 1 4 N OBJECT_READENABLED
C10 T26 1 4 N OBJECT_WRITEENABLED
C11 T26 1 4 N OBJECT_COMMENABLED
C12 T26 1 4 N OBJECT_TRANSENABLED
C13 T26 1 4 N OBJECT_UPDATEENABLED
R 1 T 26 communication_object
900
300
801
1
0
Switch
Command
0
1
1
1
0
0
R 2 T 26 communication_object
901
300
804

1
HiddenObj
Hidden
0
0
0
0
0
0
T 30 text_attribute
C1 T30 1 4 N TEXT_ATTRIBUTE_ID
C2 T30 1 4 N LANGUAGE_ID
C3 T30 1 4 N COLUMN_ID
C4 T30 1 4 N ENTITY_ID
C5 T30 3 80 Y TEXT_ATTRIBUTE_TEXT
R 1 T 30 text_attribute
1000
1033
10
801
Mode (EN)
T 40 s19_block
C1 T40 1 4 N BLOCK_ID
C2 T40 1 4 N BLOCK_NUMBER
C3 T40 1 4 N PROGRAM_ID
C4 T40 3 30 Y BLOCK_NAME
C5 T40 1 4 N CONTROL_CODE
C6 T40 1 4 N SEGMENT_TYPE
C7 T40 1 4 N SEGMENT_ADDRESS
C8 T40 1 4 N SEGMENT_LENGTH
C9 T40 1 4 N ACCESS_ATTRIBUTES
C10 T40 1 4 N MEMORY_TYPE
C11 T40 1 4 N MEMORY_ATTRIBUTES
C12 T40 3 200 Y BLOCK_DATA
R 1 T 40 s19_block
1
1
300
Compare
7
0
0
0
0
0
0

R 2 T 40 s19_block
2
2
300
AppMem
51
0
17404
4
255
3
128
00000000
R 3 T 40 s19_block
3
3
300
AppTask
51
2
17404
0
0
0
0

T 41 s19_block_paragraph
C1 T41 1 4 N S19_BLOCK_PARAGRAPH_ID
C2 T41 1 4 N BLOCK_ID
C3 T41 1 4 N PT_COLUMN_ID
C4 T41 1 4 N DATA_LONG
C5 T41 3 50 Y DATA_BINARY
R 1 T 41 s19_block_paragraph
1
1
2
0

R 2 T 41 s19_block_paragraph
2
1
3
78

R 3 T 41 s19_block_paragraph
3
1
18
0
00010203
";

    fn build_encrypted_vd_zip(password: Option<&str>, payload: &[u8]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let options = match password {
                Some(pw) => SimpleFileOptions::default().with_deprecated_encryption(pw.as_bytes()),
                None => SimpleFileOptions::default(),
            };
            zip.start_file("Program Files/Ets/Database/ets.vd_", options)
                .expect("start zip file");
            zip.write_all(payload).expect("write payload");
            zip.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn parses_plaintext_exim_with_bitfields_translations_and_load_procedures() {
        let parsed = parse_vd(Cursor::new(SAMPLE_EXIM.as_bytes()), None).expect("parse plaintext");
        assert_eq!(parsed.products.len(), 1);
        assert_eq!(parsed.products[0].order_number, "DEMO-1");
        assert_eq!(parsed.applications.len(), 1);

        let app = &parsed.applications[0];
        assert_eq!(app.mask_version, MaskVersion::new(0x0701));
        assert!(!app.has_dca_or_plugin);
        assert_eq!(app.segments.len(), 1);
        assert_eq!(app.segments[0].address, Some(17404));
        assert_eq!(app.segments[0].size, 4);

        let mode_param = app
            .parameters
            .iter()
            .find(|p| p.name == "Mode")
            .expect("Mode param");
        assert_eq!(mode_param.text.as_deref(), Some("Mode (EN)"));
        assert_eq!(mode_param.offset, Some(0));
        assert_eq!(mode_param.bit_offset, Some(1));
        let mode_pt = app
            .parameter_types
            .iter()
            .find(|pt| pt.id == mode_param.parameter_type)
            .expect("Mode specialized type");
        assert!(matches!(
            mode_pt.kind,
            ParameterTypeKind::Restriction {
                size_in_bit: Some(3),
                ..
            }
        ));

        let lp = app
            .raw_load_procedures_xml
            .as_deref()
            .expect("load procedures");
        assert!(
            lp.contains("<LdCtrlCompareProp ObjIdx=\"0\" PropId=\"78\" InlineData=\"00010203\" />")
        );
        assert!(
            lp.contains(
                "<LdCtrlAbsSegment LsmIdx=\"3\" SegType=\"0\" Address=\"17404\" Size=\"4\""
            )
        );
        assert!(lp.contains("<LdCtrlTaskSegment LsmIdx=\"3\" Address=\"17404\" />"));

        let dyn_xml = app.raw_dynamic_xml.as_deref().expect("dynamic xml");
        assert!(dyn_xml.contains("<ParameterBlock Id=\"PB-800\""));
        assert!(dyn_xml.contains("<choose ParamRefId="));
        assert!(dyn_xml.contains("<ComObjectRefRef RefId=\""));
    }

    #[test]
    fn decrypts_vd_zip_with_orleander_and_felidae_passwords() {
        let zip_orleander = build_encrypted_vd_zip(Some("Orleander"), SAMPLE_EXIM.as_bytes());
        let parsed1 =
            parse_catalog_archive(Cursor::new(&zip_orleander), None).expect("decrypt Orleander");
        assert_eq!(parsed1.products[0].order_number, "DEMO-1");

        let zip_felidae = build_encrypted_vd_zip(Some("Felidae"), SAMPLE_EXIM.as_bytes());
        let parsed2 =
            parse_catalog_archive(Cursor::new(&zip_felidae), None).expect("decrypt Felidae");
        assert_eq!(parsed2.products[0].order_number, "DEMO-1");

        let zip_unknown = build_encrypted_vd_zip(Some("WrongSecret"), SAMPLE_EXIM.as_bytes());
        let err = parse_catalog_archive(Cursor::new(&zip_unknown), None)
            .expect_err("reject unknown password");
        assert!(matches!(err, CatalogError::InvalidPassword));

        let parsed_override = parse_catalog_archive(Cursor::new(&zip_unknown), Some("WrongSecret"))
            .expect("decrypt with caller-provided password");
        assert_eq!(parsed_override.products[0].order_number, "DEMO-1");
    }
}
