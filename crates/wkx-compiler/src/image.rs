use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Cursor;
use std::net::Ipv4Addr;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wkx_catalog::{
    ApplicationProgramRecord, ComObjectLinkRecord, MemorySegmentKind, ParameterTypeKind,
};
use wkx_knx::{GroupAddress, MaskVersion};

use crate::dynamic::evaluate_dynamic;
use crate::error::CompilerError;
use crate::schema::{
    EvaluatedComObject, EvaluatedDeviceSchema, EvaluatedParameter, object_size_to_knx_type_code,
};

/// Compiled memory segments and System B KNX tables for a device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompiledMemoryImage {
    pub application_id: String,
    pub mask_version: MaskVersion,
    pub segments: Vec<CompiledSegment>,
    pub address_table: CompiledTable,
    pub association_table: CompiledTable,
    pub group_object_table: CompiledTable,
    pub overall_sha256: String,
}

impl CompiledMemoryImage {
    /// Overlays raw segment bytes read from a live device onto this image and recalculates hashes.
    pub fn apply_live_segment_bytes(&mut self, live_segments: &HashMap<String, Vec<u8>>) {
        for seg in &mut self.segments {
            if let Some(live) = live_segments.get(&seg.id) {
                seg.data = live.clone();
                seg.sha256 = sha256_hex(&seg.data);
            }
        }
        self.overall_sha256 = compute_overall_hash(
            &self.segments,
            &self.address_table,
            &self.association_table,
            &self.group_object_table,
        );
    }
}

/// Compiled parameter/code memory segment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompiledSegment {
    pub id: String,
    pub kind: MemorySegmentKind,
    pub address: Option<u32>,
    pub offset: Option<u32>,
    pub load_state_machine: Option<u8>,
    pub data: Vec<u8>,
    pub sha256: String,
}

/// Compiled KNX system table (`address_table`, `association_table`, `group_object_table`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompiledTable {
    pub name: String,
    pub entry_count: u16,
    pub data: Vec<u8>,
    pub sha256: String,
}

/// Recommended commissioning action based on comparing previous vs next images.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum DownloadRecommendation {
    None,
    Partial,
    Full,
}

/// Contiguous changed byte range within a segment or table.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ByteRangeDiff {
    pub offset: usize,
    pub length: usize,
}

/// Diff summary for a single segment or table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SegmentDiff {
    pub name: String,
    pub previous_sha256: Option<String>,
    pub next_sha256: String,
    pub changed_ranges: Vec<ByteRangeDiff>,
}

/// Complete offline diff between two compiled memory images.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImageDiff {
    pub recommendation: DownloadRecommendation,
    pub segment_diffs: Vec<SegmentDiff>,
    pub table_diffs: Vec<SegmentDiff>,
}

/// Compiles active parameters and ComObject links into memory segments and System B (`07B0`) tables.
///
/// Bit-offset convention: big-endian byte order, MSB-first bit offset within each byte where
/// `bit_offset = 0` refers to bit 7 (`0x80`).
pub fn compile_memory_image(
    app: &ApplicationProgramRecord,
    schema: &EvaluatedDeviceSchema,
    com_object_links: &[ComObjectLinkRecord],
    group_addresses: &HashMap<String, GroupAddress>,
) -> Result<CompiledMemoryImage, CompilerError> {
    let mut segment_buffers: BTreeMap<String, (&wkx_catalog::MemorySegment, Vec<u8>)> =
        BTreeMap::new();

    for seg in &app.segments {
        let mut buf = if let Some(b64) = &seg.data_base64 {
            let decoded = BASE64_STANDARD.decode(b64.trim())?;
            let target_len = usize::try_from(seg.size).unwrap_or(decoded.len());
            let mut resized = vec![0u8; target_len];
            let copy_len = decoded.len().min(target_len);
            resized[..copy_len].copy_from_slice(&decoded[..copy_len]);
            resized
        } else {
            vec![0u8; usize::try_from(seg.size).unwrap_or(0)]
        };
        if buf.len() < usize::try_from(seg.size).unwrap_or(0) {
            buf.resize(usize::try_from(seg.size).unwrap_or(0), 0);
        }
        segment_buffers.insert(seg.id.clone(), (seg, buf));
    }

    for ch in &schema.channels {
        for block in &ch.blocks {
            for param in &block.parameters {
                pack_parameter_into_segments(param, &mut segment_buffers)?;
            }
        }
    }

    patch_system7_group_object_table(
        app,
        schema,
        com_object_links,
        group_addresses,
        &mut segment_buffers,
    );

    let mut segments = Vec::with_capacity(segment_buffers.len());
    for (id, (meta, data)) in segment_buffers {
        let sha256 = sha256_hex(&data);
        segments.push(CompiledSegment {
            id,
            kind: meta.kind,
            address: meta.address,
            offset: meta.offset,
            load_state_machine: meta.load_state_machine,
            data,
            sha256,
        });
    }

    let (address_table, association_table) =
        build_address_and_association_tables(schema, com_object_links, group_addresses)?;
    let group_object_table = build_group_object_table(schema)?;

    let overall_sha256 = compute_overall_hash(
        &segments,
        &address_table,
        &association_table,
        &group_object_table,
    );

    Ok(CompiledMemoryImage {
        application_id: app.id.clone(),
        mask_version: app.mask_version,
        segments,
        address_table,
        association_table,
        group_object_table,
        overall_sha256,
    })
}

fn pack_parameter_into_segments(
    param: &EvaluatedParameter,
    segment_buffers: &mut BTreeMap<String, (&wkx_catalog::MemorySegment, Vec<u8>)>,
) -> Result<(), CompilerError> {
    let (Some(seg_id), Some(byte_offset)) = (&param.code_segment, param.offset) else {
        return Ok(());
    };
    let bit_offset = param.bit_offset.unwrap_or(0);
    if bit_offset > 7 {
        return Err(CompilerError::ImageBuild(format!(
            "invalid bit_offset {} for parameter '{}'",
            bit_offset, param.param_ref_id
        )));
    }

    let (_, buf) = segment_buffers.get_mut(seg_id).ok_or_else(|| {
        CompilerError::ImageBuild(format!(
            "parameter '{}' references unknown CodeSegment '{}'",
            param.param_ref_id, seg_id
        ))
    })?;

    let byte_off = usize::try_from(byte_offset)
        .map_err(|_| CompilerError::ImageBuild("offset overflow".to_string()))?;

    match &param.kind {
        ParameterTypeKind::Number {
            size_in_bit,
            signed,
            min_inclusive,
            max_inclusive,
        } => {
            let val_i64 =
                param
                    .value
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| CompilerError::InvalidValue {
                        param: param.param_ref_id.clone(),
                        detail: format!("expected integer, got '{}'", param.value),
                    })?;
            if let Some(min) = min_inclusive
                && val_i64 < *min
            {
                return Err(CompilerError::InvalidValue {
                    param: param.param_ref_id.clone(),
                    detail: format!("{val_i64} < minInclusive {min}"),
                });
            }
            if let Some(max) = max_inclusive
                && val_i64 > *max
            {
                return Err(CompilerError::InvalidValue {
                    param: param.param_ref_id.clone(),
                    detail: format!("{val_i64} > maxInclusive {max}"),
                });
            }
            if !*signed && val_i64 < 0 {
                return Err(CompilerError::InvalidValue {
                    param: param.param_ref_id.clone(),
                    detail: format!("unsigned parameter cannot be negative ({val_i64})"),
                });
            }
            pack_bits_be(buf, byte_off, bit_offset, *size_in_bit, val_i64 as u64)?;
        }
        ParameterTypeKind::Restriction { size_in_bit, .. } => {
            let bits = size_in_bit.unwrap_or(8);
            let val_i64 =
                param
                    .value
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| CompilerError::InvalidValue {
                        param: param.param_ref_id.clone(),
                        detail: format!("expected enum integer value, got '{}'", param.value),
                    })?;
            pack_bits_be(buf, byte_off, bit_offset, bits, val_i64 as u64)?;
        }
        ParameterTypeKind::IpAddress { .. } => {
            if bit_offset != 0 {
                return Err(CompilerError::ImageBuild(format!(
                    "IPv4 parameter '{}' must be byte-aligned",
                    param.param_ref_id
                )));
            }
            let ip: Ipv4Addr =
                param
                    .value
                    .trim()
                    .parse()
                    .map_err(|_| CompilerError::InvalidValue {
                        param: param.param_ref_id.clone(),
                        detail: format!("invalid IPv4 address '{}'", param.value),
                    })?;
            if byte_off + 4 > buf.len() {
                return Err(CompilerError::ImageBuild(format!(
                    "IPv4 parameter '{}' out of bounds for segment '{}'",
                    param.param_ref_id, seg_id
                )));
            }
            buf[byte_off..byte_off + 4].copy_from_slice(&ip.octets());
        }
        ParameterTypeKind::Text { size_in_bit } => {
            if bit_offset != 0 {
                return Err(CompilerError::ImageBuild(format!(
                    "Text parameter '{}' must be byte-aligned",
                    param.param_ref_id
                )));
            }
            let byte_len = usize::try_from(size_in_bit.unwrap_or(0) / 8)
                .map_err(|_| CompilerError::ImageBuild("text length overflow".to_string()))?;
            if byte_off + byte_len > buf.len() {
                return Err(CompilerError::ImageBuild(format!(
                    "Text parameter '{}' out of bounds for segment '{}'",
                    param.param_ref_id, seg_id
                )));
            }
            buf[byte_off..byte_off + byte_len].fill(0);
            let raw_bytes = param.value.as_bytes();
            let copy_len = raw_bytes.len().min(byte_len);
            buf[byte_off..byte_off + copy_len].copy_from_slice(&raw_bytes[..copy_len]);
        }
        ParameterTypeKind::Float { .. } | ParameterTypeKind::None | ParameterTypeKind::Other(_) => {
        }
    }

    Ok(())
}

/// Unpacks `size_in_bit` bits (1..=64) from `buf` in big-endian, MSB-first order.
///
/// When `signed` is true and `size_in_bit < 64`, applies two's-complement sign extension.
pub fn unpack_bits_be(
    buf: &[u8],
    byte_offset: usize,
    bit_offset: u8,
    size_in_bit: u32,
    signed: bool,
) -> Result<i64, CompilerError> {
    if size_in_bit == 0 || size_in_bit > 64 {
        return Err(CompilerError::ImageBuild(format!(
            "unsupported bit width {size_in_bit} (expected 1..=64)"
        )));
    }
    let width = usize::try_from(size_in_bit).unwrap_or(0);
    let start_bit = byte_offset * 8 + usize::from(bit_offset);
    if start_bit + width > buf.len() * 8 {
        return Err(CompilerError::ImageBuild(format!(
            "bit read [{start_bit}..{}) exceeds segment size ({} bits)",
            start_bit + width,
            buf.len() * 8
        )));
    }

    let mut raw = 0u64;
    for i in 0..width {
        let src_total_bit = start_bit + i;
        let src_byte = src_total_bit / 8;
        let src_bit_msb0 = src_total_bit % 8;
        let mask = 1u8 << (7 - src_bit_msb0);
        raw = (raw << 1) | u64::from((buf[src_byte] & mask) != 0);
    }

    if signed && width < 64 {
        let sign_bit = 1u64 << (width - 1);
        if (raw & sign_bit) != 0 {
            let ext_mask = !0u64 << width;
            return Ok((raw | ext_mask) as i64);
        }
    }

    Ok(raw as i64)
}

/// Decodes parameter values from live segment bytes via fixpoint evaluation of `<Dynamic>`.
///
/// Re-evaluates `<Dynamic>` up to 4 passes so `choose`/`when` branches controlled by decoded
/// parameters activate and decode their child parameters as well.
pub fn decode_parameters_from_segments(
    app: &ApplicationProgramRecord,
    segment_data: &HashMap<String, Vec<u8>>,
) -> Result<HashMap<String, String>, CompilerError> {
    let mut decoded = HashMap::new();

    for _pass in 0..4 {
        let schema = evaluate_dynamic(app, &decoded)?;
        let mut changed = false;

        for channel in &schema.channels {
            for block in &channel.blocks {
                for param in &block.parameters {
                    let (Some(seg_id), Some(byte_offset)) = (&param.code_segment, param.offset)
                    else {
                        continue;
                    };
                    let Some(buf) = segment_data.get(seg_id) else {
                        continue;
                    };
                    let bit_offset = param.bit_offset.unwrap_or(0);
                    if bit_offset > 7 {
                        continue;
                    }
                    let Ok(byte_off) = usize::try_from(byte_offset) else {
                        continue;
                    };

                    let next_value = match &param.kind {
                        ParameterTypeKind::Number {
                            size_in_bit,
                            signed,
                            min_inclusive,
                            max_inclusive,
                        } => {
                            let val =
                                unpack_bits_be(buf, byte_off, bit_offset, *size_in_bit, *signed)?;
                            let in_range = min_inclusive.is_none_or(|min| val >= min)
                                && max_inclusive.is_none_or(|max| val <= max);
                            in_range.then(|| val.to_string())
                        }
                        ParameterTypeKind::Restriction {
                            size_in_bit,
                            enumerations,
                            ..
                        } => {
                            let bits = size_in_bit.unwrap_or(8);
                            let val = unpack_bits_be(buf, byte_off, bit_offset, bits, false)?;
                            let val_str = val.to_string();
                            let is_allowed = enumerations.is_empty()
                                || enumerations.iter().any(|opt| opt.value.trim() == val_str);
                            is_allowed.then_some(val_str)
                        }
                        ParameterTypeKind::IpAddress { .. } => {
                            if bit_offset == 0 && byte_off + 4 <= buf.len() {
                                Some(
                                    Ipv4Addr::new(
                                        buf[byte_off],
                                        buf[byte_off + 1],
                                        buf[byte_off + 2],
                                        buf[byte_off + 3],
                                    )
                                    .to_string(),
                                )
                            } else {
                                None
                            }
                        }
                        ParameterTypeKind::Text { size_in_bit } => {
                            let byte_len =
                                usize::try_from(size_in_bit.unwrap_or(0) / 8).unwrap_or(0);
                            if bit_offset == 0 && byte_off + byte_len <= buf.len() {
                                let raw = &buf[byte_off..byte_off + byte_len];
                                let trimmed = match raw.iter().position(|&b| b == 0) {
                                    Some(idx) => &raw[..idx],
                                    None => raw,
                                };
                                Some(String::from_utf8_lossy(trimmed).into_owned())
                            } else {
                                None
                            }
                        }
                        ParameterTypeKind::Float { .. }
                        | ParameterTypeKind::None
                        | ParameterTypeKind::Other(_) => None,
                    };

                    if let Some(val) = next_value {
                        let prev = decoded.get(&param.param_ref_id);
                        if prev != Some(&val) {
                            decoded.insert(param.param_ref_id.clone(), val);
                            changed = true;
                        }
                    }
                }
            }
        }

        if !changed {
            break;
        }
    }

    Ok(decoded)
}

/// Packs `size_in_bit` bits (1..=64) from `value` into `buf` in big-endian, MSB-first order.
pub fn pack_bits_be(
    buf: &mut [u8],
    byte_offset: usize,
    bit_offset: u8,
    size_in_bit: u32,
    value: u64,
) -> Result<(), CompilerError> {
    if size_in_bit == 0 || size_in_bit > 64 {
        return Err(CompilerError::ImageBuild(format!(
            "unsupported bit width {size_in_bit} (expected 1..=64)"
        )));
    }
    let width = usize::try_from(size_in_bit).unwrap_or(0);
    let start_bit = byte_offset * 8 + usize::from(bit_offset);
    if start_bit + width > buf.len() * 8 {
        return Err(CompilerError::ImageBuild(format!(
            "bit write [{start_bit}..{}) exceeds segment size ({} bits)",
            start_bit + width,
            buf.len() * 8
        )));
    }

    for i in 0..width {
        let src_bit = width - 1 - i;
        let bit_is_set = ((value >> src_bit) & 1) == 1;
        let dst_total_bit = start_bit + i;
        let dst_byte = dst_total_bit / 8;
        let dst_bit_msb0 = dst_total_bit % 8;
        let mask = 1u8 << (7 - dst_bit_msb0);
        if bit_is_set {
            buf[dst_byte] |= mask;
        } else {
            buf[dst_byte] &= !mask;
        }
    }

    Ok(())
}

fn build_address_and_association_tables(
    schema: &EvaluatedDeviceSchema,
    com_object_links: &[ComObjectLinkRecord],
    group_addresses: &HashMap<String, GroupAddress>,
) -> Result<(CompiledTable, CompiledTable), CompilerError> {
    let active_co_asap: HashMap<&str, u16> = schema
        .active_com_objects
        .iter()
        .filter_map(|co| {
            u16::try_from(co.number)
                .ok()
                .map(|n| (co.com_object_ref_id.as_str(), n))
        })
        .collect();

    let mut unique_gas: BTreeSet<GroupAddress> = BTreeSet::new();
    let mut resolved_links: Vec<(GroupAddress, u16)> = Vec::new();

    for link in com_object_links {
        let Some(&asap) = active_co_asap.get(link.com_object_ref_id.as_str()) else {
            continue;
        };
        let Some(&ga) = group_addresses.get(&link.group_address_ref_id) else {
            continue;
        };
        unique_gas.insert(ga);
        resolved_links.push((ga, asap));
    }

    let ga_count = u16::try_from(unique_gas.len())
        .map_err(|_| CompilerError::ImageBuild("too many group addresses for u16 count".into()))?;
    let mut addr_bytes = Vec::with_capacity(2 + unique_gas.len() * 2);
    addr_bytes.extend_from_slice(&ga_count.to_be_bytes());

    let mut ga_to_tsap: HashMap<GroupAddress, u16> = HashMap::with_capacity(unique_gas.len());
    for (idx, ga) in unique_gas.into_iter().enumerate() {
        let tsap = u16::try_from(idx + 1)
            .map_err(|_| CompilerError::ImageBuild("TSAP overflow".into()))?;
        ga_to_tsap.insert(ga, tsap);
        addr_bytes.extend_from_slice(&ga.to_be_bytes());
    }

    let mut assoc_pairs: BTreeSet<(u16, u16)> = BTreeSet::new();
    for (ga, asap) in resolved_links {
        if let Some(&tsap) = ga_to_tsap.get(&ga) {
            assoc_pairs.insert((tsap, asap));
        }
    }

    let assoc_count = u16::try_from(assoc_pairs.len()).map_err(|_| {
        CompilerError::ImageBuild("too many association entries for u16 count".into())
    })?;
    let mut assoc_bytes = Vec::with_capacity(2 + assoc_pairs.len() * 4);
    assoc_bytes.extend_from_slice(&assoc_count.to_be_bytes());
    for (tsap, asap) in assoc_pairs {
        assoc_bytes.extend_from_slice(&tsap.to_be_bytes());
        assoc_bytes.extend_from_slice(&asap.to_be_bytes());
    }

    let addr_sha = sha256_hex(&addr_bytes);
    let assoc_sha = sha256_hex(&assoc_bytes);

    Ok((
        CompiledTable {
            name: "address_table".to_string(),
            entry_count: ga_count,
            data: addr_bytes,
            sha256: addr_sha,
        },
        CompiledTable {
            name: "association_table".to_string(),
            entry_count: assoc_count,
            data: assoc_bytes,
            sha256: assoc_sha,
        },
    ))
}

fn build_group_object_table(
    schema: &EvaluatedDeviceSchema,
) -> Result<CompiledTable, CompilerError> {
    let mut cos: Vec<_> = schema.active_com_objects.iter().collect();
    cos.sort_by_key(|co| co.number);

    let count = u16::try_from(cos.len())
        .map_err(|_| CompilerError::ImageBuild("too many ComObjects for u16 count".into()))?;
    let mut data = Vec::with_capacity(2 + cos.len() * 2);
    data.extend_from_slice(&count.to_be_bytes());

    for co in cos {
        data.push(co.flags.to_system_b_config_byte());
        data.push(object_size_to_knx_type_code(co.object_size.as_deref()));
    }

    let sha256 = sha256_hex(&data);
    Ok(CompiledTable {
        name: "group_object_table".to_string(),
        entry_count: count,
        data,
        sha256,
    })
}

fn system7_group_object_table_address(raw_load_procedures_xml: &str) -> Option<u32> {
    let mut reader = Reader::from_reader(Cursor::new(raw_load_procedures_xml.as_bytes()));
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    loop {
        buf.clear();
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e) | Event::Empty(e))
                if e.local_name().as_ref() == b"LdCtrlTaskSegment" =>
            {
                if xml_attr_str(&e, b"LsmIdx").as_deref() == Some("3")
                    && let Some(addr_str) = xml_attr_str(&e, b"Address")
                    && let Ok(addr) = addr_str.trim().parse::<u32>()
                {
                    return Some(addr);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    None
}

fn xml_attr_str(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.local_name().as_ref() == name {
            return String::from_utf8(attr.value.into_owned()).ok();
        }
    }
    None
}

fn patch_system7_group_object_table(
    app: &ApplicationProgramRecord,
    schema: &EvaluatedDeviceSchema,
    com_object_links: &[ComObjectLinkRecord],
    group_addresses: &HashMap<String, GroupAddress>,
    segment_buffers: &mut BTreeMap<String, (&wkx_catalog::MemorySegment, Vec<u8>)>,
) {
    if !matches!(app.mask_version.raw(), 0x0701 | 0x0705) {
        return;
    }
    let Some(got_addr) = app
        .raw_load_procedures_xml
        .as_deref()
        .and_then(system7_group_object_table_address)
    else {
        return;
    };

    let Some((_, buf)) = segment_buffers
        .values_mut()
        .find(|(meta, buf)| meta.address == Some(got_addr) && buf.len() >= 3)
    else {
        return;
    };

    let linked_ref_ids: HashSet<&str> = com_object_links
        .iter()
        .filter(|l| group_addresses.contains_key(&l.group_address_ref_id))
        .map(|l| l.com_object_ref_id.as_str())
        .collect();
    let active_by_idx: HashMap<usize, &EvaluatedComObject> = schema
        .active_com_objects
        .iter()
        .map(|co| (co.number as usize, co))
        .collect();

    let entry_count = usize::from(buf[0]);
    for idx in 0..entry_count {
        let entry_off = 3 + idx * 4;
        if entry_off + 4 > buf.len() {
            break;
        }
        if let Some(co) = active_by_idx.get(&idx) {
            let is_linked = linked_ref_ids.contains(co.com_object_ref_id.as_str());
            let mut flags = co.flags;
            // ETS enables the Communication bit on System 7 only when a ComObject has GA link(s).
            flags.communication = co.flags.communication && is_linked;
            buf[entry_off + 2] = flags.to_system_7_config_byte(buf[entry_off + 2]);
            if let Some(size) = co.object_size.as_deref() {
                buf[entry_off + 3] = object_size_to_knx_type_code(Some(size));
            }
        } else {
            buf[entry_off + 2] &= !0x04;
        }
    }
}

fn compute_overall_hash(
    segments: &[CompiledSegment],
    address_table: &CompiledTable,
    association_table: &CompiledTable,
    group_object_table: &CompiledTable,
) -> String {
    let mut hasher = Sha256::new();
    for seg in segments {
        hasher.update(seg.id.as_bytes());
        hasher.update(seg.sha256.as_bytes());
    }
    hasher.update(address_table.sha256.as_bytes());
    hasher.update(association_table.sha256.as_bytes());
    hasher.update(group_object_table.sha256.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    format!("{digest:x}")
}

/// Computes segment- and table-level byte diffs between a previous and next compiled image.
pub fn diff_images(
    previous: Option<&CompiledMemoryImage>,
    next: &CompiledMemoryImage,
) -> ImageDiff {
    let Some(prev) = previous else {
        let segment_diffs = next
            .segments
            .iter()
            .map(|s| SegmentDiff {
                name: s.id.clone(),
                previous_sha256: None,
                next_sha256: s.sha256.clone(),
                changed_ranges: if s.data.is_empty() {
                    Vec::new()
                } else {
                    vec![ByteRangeDiff {
                        offset: 0,
                        length: s.data.len(),
                    }]
                },
            })
            .collect();
        let table_diffs = [
            &next.address_table,
            &next.association_table,
            &next.group_object_table,
        ]
        .into_iter()
        .map(|t| SegmentDiff {
            name: t.name.clone(),
            previous_sha256: None,
            next_sha256: t.sha256.clone(),
            changed_ranges: vec![ByteRangeDiff {
                offset: 0,
                length: t.data.len(),
            }],
        })
        .collect();
        return ImageDiff {
            recommendation: DownloadRecommendation::Full,
            segment_diffs,
            table_diffs,
        };
    };

    if prev.overall_sha256 == next.overall_sha256 {
        return ImageDiff {
            recommendation: DownloadRecommendation::None,
            segment_diffs: Vec::new(),
            table_diffs: Vec::new(),
        };
    }

    let prev_segs: HashMap<&str, &CompiledSegment> =
        prev.segments.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut segment_diffs = Vec::new();
    let mut requires_full = prev.segments.len() != next.segments.len();

    for next_seg in &next.segments {
        match prev_segs.get(next_seg.id.as_str()) {
            Some(prev_seg) if prev_seg.sha256 == next_seg.sha256 => {}
            Some(prev_seg) => {
                if prev_seg.data.len() != next_seg.data.len() {
                    requires_full = true;
                }
                segment_diffs.push(SegmentDiff {
                    name: next_seg.id.clone(),
                    previous_sha256: Some(prev_seg.sha256.clone()),
                    next_sha256: next_seg.sha256.clone(),
                    changed_ranges: compute_byte_ranges(&prev_seg.data, &next_seg.data),
                });
            }
            None => {
                requires_full = true;
                segment_diffs.push(SegmentDiff {
                    name: next_seg.id.clone(),
                    previous_sha256: None,
                    next_sha256: next_seg.sha256.clone(),
                    changed_ranges: vec![ByteRangeDiff {
                        offset: 0,
                        length: next_seg.data.len(),
                    }],
                });
            }
        }
    }

    let mut table_diffs = Vec::new();
    for (prev_tbl, next_tbl) in [
        (&prev.address_table, &next.address_table),
        (&prev.association_table, &next.association_table),
        (&prev.group_object_table, &next.group_object_table),
    ] {
        if prev_tbl.sha256 != next_tbl.sha256 {
            if next_tbl.name == "group_object_table" {
                requires_full = true;
            }
            table_diffs.push(SegmentDiff {
                name: next_tbl.name.clone(),
                previous_sha256: Some(prev_tbl.sha256.clone()),
                next_sha256: next_tbl.sha256.clone(),
                changed_ranges: compute_byte_ranges(&prev_tbl.data, &next_tbl.data),
            });
        }
    }

    let recommendation = if requires_full {
        DownloadRecommendation::Full
    } else {
        DownloadRecommendation::Partial
    };

    ImageDiff {
        recommendation,
        segment_diffs,
        table_diffs,
    }
}

fn compute_byte_ranges(prev: &[u8], next: &[u8]) -> Vec<ByteRangeDiff> {
    let max_len = prev.len().max(next.len());
    let mut ranges = Vec::new();
    let mut current_start: Option<usize> = None;

    for i in 0..max_len {
        let same = prev.get(i) == next.get(i);
        match (same, current_start) {
            (false, None) => current_start = Some(i),
            (true, Some(start)) => {
                ranges.push(ByteRangeDiff {
                    offset: start,
                    length: i - start,
                });
                current_start = None;
            }
            _ => {}
        }
    }
    if let Some(start) = current_start {
        ranges.push(ByteRangeDiff {
            offset: start,
            length: max_len - start,
        });
    }
    ranges
}

#[cfg(test)]
mod tests {
    use wkx_catalog::{
        ApplicationProgramRecord, ComObjectDef, ComObjectLinkRecord, ComObjectRefDef,
        MemorySegment, MemorySegmentKind, ParameterDef, ParameterRefDef, ParameterTypeDef,
        ParameterTypeKind,
    };
    use wkx_knx::{GroupAddress, MaskVersion};

    use super::*;
    use crate::dynamic::evaluate_dynamic;

    #[test]
    fn golden_bit_packing_and_system_b_tables() {
        let app = ApplicationProgramRecord {
            id: "A-GOLDEN".to_string(),
            manufacturer_id: "M-00FA".to_string(),
            name: "Golden Test".to_string(),
            application_number: Some(1),
            application_version: Some(1),
            program_type: None,
            mask_version: MaskVersion::new(0x07B0),
            load_procedure_style: None,
            is_secure_enabled: false,
            has_dca_or_plugin: false,
            dca_plugin_reason: None,
            segments: vec![MemorySegment {
                id: "SEG-P".to_string(),
                kind: MemorySegmentKind::Relative,
                name: Some("Params".to_string()),
                size: 8,
                address: None,
                offset: Some(0),
                load_state_machine: Some(4),
                data_base64: None,
                mask_base64: None,
            }],
            parameter_types: vec![
                ParameterTypeDef {
                    id: "PT-BIT1".to_string(),
                    name: "Bit1".to_string(),
                    kind: ParameterTypeKind::Number {
                        size_in_bit: 1,
                        signed: false,
                        min_inclusive: Some(0),
                        max_inclusive: Some(1),
                    },
                },
                ParameterTypeDef {
                    id: "PT-NIBBLE".to_string(),
                    name: "Nibble".to_string(),
                    kind: ParameterTypeKind::Number {
                        size_in_bit: 4,
                        signed: false,
                        min_inclusive: Some(0),
                        max_inclusive: Some(15),
                    },
                },
                ParameterTypeDef {
                    id: "PT-U16".to_string(),
                    name: "U16".to_string(),
                    kind: ParameterTypeKind::Number {
                        size_in_bit: 16,
                        signed: false,
                        min_inclusive: None,
                        max_inclusive: None,
                    },
                },
                ParameterTypeDef {
                    id: "PT-IP".to_string(),
                    name: "IP".to_string(),
                    kind: ParameterTypeKind::IpAddress {
                        address_type: Some("HostAddress".to_string()),
                    },
                },
            ],
            parameters: vec![
                ParameterDef {
                    id: "P-1".to_string(),
                    name: "Flag".to_string(),
                    parameter_type: "PT-BIT1".to_string(),
                    text: None,
                    suffix_text: None,
                    access: None,
                    default_value: Some("1".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-P".to_string()),
                    offset: Some(0),
                    bit_offset: Some(0),
                },
                ParameterDef {
                    id: "P-2".to_string(),
                    name: "Nibble".to_string(),
                    parameter_type: "PT-NIBBLE".to_string(),
                    text: None,
                    suffix_text: None,
                    access: None,
                    default_value: Some("5".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-P".to_string()),
                    offset: Some(0),
                    bit_offset: Some(4),
                },
                ParameterDef {
                    id: "P-3".to_string(),
                    name: "Word".to_string(),
                    parameter_type: "PT-U16".to_string(),
                    text: None,
                    suffix_text: None,
                    access: None,
                    default_value: Some("4660".to_string()), // 0x1234
                    initial_value: None,
                    code_segment: Some("SEG-P".to_string()),
                    offset: Some(1),
                    bit_offset: Some(0),
                },
                ParameterDef {
                    id: "P-4".to_string(),
                    name: "Ip".to_string(),
                    parameter_type: "PT-IP".to_string(),
                    text: None,
                    suffix_text: None,
                    access: None,
                    default_value: Some("192.168.1.38".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-P".to_string()),
                    offset: Some(3),
                    bit_offset: Some(0),
                },
            ],
            parameter_refs: vec![
                ParameterRefDef {
                    id: "P-1_R-1".to_string(),
                    ref_id: "P-1".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-2_R-1".to_string(),
                    ref_id: "P-2".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-3_R-1".to_string(),
                    ref_id: "P-3".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-4_R-1".to_string(),
                    ref_id: "P-4".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
            ],
            com_objects: vec![ComObjectDef {
                id: "O-1".to_string(),
                name: "Sw".to_string(),
                text: None,
                number: 2,
                function_text: None,
                object_size: Some("1 Bit".to_string()),
                datapoint_type: Some("DPST-1-1".to_string()),
                read_flag: true,
                write_flag: true,
                communication_flag: true,
                transmit_flag: false,
                update_flag: false,
                read_on_init_flag: false,
            }],
            com_object_refs: vec![ComObjectRefDef {
                id: "O-1_R-1".to_string(),
                ref_id: "O-1".to_string(),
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
            }],
            raw_dynamic_xml: None,
            raw_load_procedures_xml: None,
        };

        let ga1 = GroupAddress::new_3level(1, 0, 1).expect("GA 1/0/1"); // 0x0801
        let ga2 = GroupAddress::new_3level(1, 0, 2).expect("GA 1/0/2"); // 0x0802
        let ga_map = HashMap::from([("GA-1".to_string(), ga1), ("GA-2".to_string(), ga2)]);
        let links = vec![
            ComObjectLinkRecord {
                com_object_ref_id: "O-1_R-1".to_string(),
                group_address_ref_id: "GA-1".to_string(),
                is_sending: true,
            },
            ComObjectLinkRecord {
                com_object_ref_id: "O-1_R-1".to_string(),
                group_address_ref_id: "GA-2".to_string(),
                is_sending: false,
            },
        ];

        let schema = evaluate_dynamic(&app, &HashMap::new()).expect("eval schema");
        let img = compile_memory_image(&app, &schema, &links, &ga_map).expect("compile image");

        // byte 0: bit0=1 (0x80) | nibble5 at bit4..8 (0x05) => 0x85
        // byte 1..3: 0x12, 0x34
        // byte 3..7: 192, 168, 1, 38
        // byte 7: 0x00
        assert_eq!(
            img.segments[0].data,
            vec![0x85, 0x12, 0x34, 192, 168, 1, 38, 0x00]
        );

        // Address Table: count=2 (0x0002), 1/0/1 (0x0801), 1/0/2 (0x0802)
        assert_eq!(
            img.address_table.data,
            vec![0x00, 0x02, 0x08, 0x01, 0x08, 0x02]
        );
        // Association Table: count=2 (0x0002), (tsap=1, asap=2), (tsap=2, asap=2)
        assert_eq!(
            img.association_table.data,
            vec![0x00, 0x02, 0x00, 0x01, 0x00, 0x02, 0x00, 0x02, 0x00, 0x02]
        );
        // Group Object Table: count=1 (0x0001), config=0b0001_1100 (0x1C), type=0 (1 Bit)
        assert_eq!(img.group_object_table.data, vec![0x00, 0x01, 0x1C, 0x00]);

        // Diff tests: None -> Partial -> Full
        assert_eq!(
            diff_images(Some(&img), &img).recommendation,
            DownloadRecommendation::None
        );
        assert_eq!(
            diff_images(None, &img).recommendation,
            DownloadRecommendation::Full
        );

        let schema_mod = evaluate_dynamic(
            &app,
            &HashMap::from([("P-3_R-1".to_string(), "4661".to_string())]),
        )
        .expect("eval modified");
        let img_mod =
            compile_memory_image(&app, &schema_mod, &links, &ga_map).expect("compile modified");
        let diff = diff_images(Some(&img), &img_mod);
        assert_eq!(diff.recommendation, DownloadRecommendation::Partial);
        assert_eq!(diff.segment_diffs.len(), 1);
        assert_eq!(
            diff.segment_diffs[0].changed_ranges,
            vec![ByteRangeDiff {
                offset: 2,
                length: 1
            }]
        );
    }

    #[test]
    fn round_trip_pack_and_decode_parameters() {
        let mut buf = vec![0u8; 16];
        pack_bits_be(&mut buf, 0, 0, 1, 1).expect("pack bit");
        pack_bits_be(&mut buf, 0, 1, 7, 42).expect("pack 7-bit unsigned");
        pack_bits_be(&mut buf, 1, 0, 16, (-1234i16) as u16 as u64).expect("pack i16");

        assert_eq!(unpack_bits_be(&buf, 0, 0, 1, false).expect("bit"), 1);
        assert_eq!(unpack_bits_be(&buf, 0, 1, 7, false).expect("u7"), 42);
        assert_eq!(unpack_bits_be(&buf, 1, 0, 16, true).expect("i16"), -1234);

        let app = ApplicationProgramRecord {
            id: "M-0083_A-RT".to_string(),
            manufacturer_id: "M-0083".to_string(),
            name: "RoundTrip".to_string(),
            application_number: Some(1),
            application_version: Some(1),
            program_type: None,
            mask_version: MaskVersion::new(0x0705),
            load_procedure_style: None,
            is_secure_enabled: false,
            has_dca_or_plugin: false,
            dca_plugin_reason: None,
            segments: vec![MemorySegment {
                id: "SEG-1".to_string(),
                name: Some("SEG-1".to_string()),
                kind: MemorySegmentKind::Absolute,
                address: Some(0x4638),
                offset: None,
                size: 16,
                load_state_machine: None,
                data_base64: None,
                mask_base64: None,
            }],
            parameter_types: vec![
                ParameterTypeDef {
                    id: "PT-SIGNED".to_string(),
                    name: "Signed16".to_string(),
                    kind: ParameterTypeKind::Number {
                        size_in_bit: 16,
                        signed: true,
                        min_inclusive: Some(-32768),
                        max_inclusive: Some(32767),
                    },
                },
                ParameterTypeDef {
                    id: "PT-ENUM".to_string(),
                    name: "Mode".to_string(),
                    kind: ParameterTypeKind::Restriction {
                        base: Some("Value".to_string()),
                        size_in_bit: Some(4),
                        enumerations: vec![],
                    },
                },
                ParameterTypeDef {
                    id: "PT-IP".to_string(),
                    name: "Ip".to_string(),
                    kind: ParameterTypeKind::IpAddress {
                        address_type: Some("Unicast".to_string()),
                    },
                },
                ParameterTypeDef {
                    id: "PT-TEXT".to_string(),
                    name: "Label".to_string(),
                    kind: ParameterTypeKind::Text {
                        size_in_bit: Some(64),
                    },
                },
            ],
            parameters: vec![
                ParameterDef {
                    id: "P-1".to_string(),
                    name: "TempOffset".to_string(),
                    parameter_type: "PT-SIGNED".to_string(),
                    text: Some("Temp offset".to_string()),
                    suffix_text: None,
                    access: None,
                    default_value: Some("0".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(0),
                    bit_offset: Some(0),
                },
                ParameterDef {
                    id: "P-2".to_string(),
                    name: "Mode".to_string(),
                    parameter_type: "PT-ENUM".to_string(),
                    text: Some("Mode".to_string()),
                    suffix_text: None,
                    access: None,
                    default_value: Some("1".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(2),
                    bit_offset: Some(4),
                },
                ParameterDef {
                    id: "P-3".to_string(),
                    name: "HostIp".to_string(),
                    parameter_type: "PT-IP".to_string(),
                    text: Some("Host IP".to_string()),
                    suffix_text: None,
                    access: None,
                    default_value: Some("0.0.0.0".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(3),
                    bit_offset: Some(0),
                },
                ParameterDef {
                    id: "P-4".to_string(),
                    name: "Label".to_string(),
                    parameter_type: "PT-TEXT".to_string(),
                    text: Some("Label".to_string()),
                    suffix_text: None,
                    access: None,
                    default_value: Some("".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(7),
                    bit_offset: Some(0),
                },
            ],
            parameter_refs: vec![
                ParameterRefDef {
                    id: "P-1_R-1".to_string(),
                    ref_id: "P-1".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-2_R-2".to_string(),
                    ref_id: "P-2".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-3_R-3".to_string(),
                    ref_id: "P-3".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-4_R-4".to_string(),
                    ref_id: "P-4".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
            ],
            com_objects: vec![],
            com_object_refs: vec![],
            raw_dynamic_xml: Some(
                r#"<Dynamic><ChannelIndependentBlock><ParameterBlock Id="PB-1" Name="General">
                    <ParameterRefRef RefId="P-1_R-1" />
                    <ParameterRefRef RefId="P-2_R-2" />
                    <ParameterRefRef RefId="P-3_R-3" />
                    <ParameterRefRef RefId="P-4_R-4" />
                </ParameterBlock></ChannelIndependentBlock></Dynamic>"#
                    .to_string(),
            ),
            raw_load_procedures_xml: None,
        };

        let expected = HashMap::from([
            ("P-1_R-1".to_string(), "-25".to_string()),
            ("P-2_R-2".to_string(), "11".to_string()),
            ("P-3_R-3".to_string(), "192.168.1.50".to_string()),
            ("P-4_R-4".to_string(), "Hallway".to_string()),
        ]);
        let schema = evaluate_dynamic(&app, &expected).expect("evaluate");
        let img = compile_memory_image(&app, &schema, &[], &HashMap::new()).expect("compile");
        let seg_map = HashMap::from([("SEG-1".to_string(), img.segments[0].data.clone())]);

        let decoded = decode_parameters_from_segments(&app, &seg_map).expect("decode");
        assert_eq!(decoded, expected);
    }

    #[test]
    fn patches_system7_group_object_table_flags_and_size() {
        let raw_got: [u8; 11] = [
            2, 0x07, 0x00, // System 7 Group Object Table header (2 entries)
            0x07, 0x8E, 0x0F, 0x07, // #0: RAM 0x078E, cfg=0x0F (T=0), type=1 Byte
            0x08, 0x02, 0x0F, 0x08, // #1: RAM 0x0802, cfg=0x0F (T=0), type=2 Bytes
        ];
        let app = ApplicationProgramRecord {
            id: "M-0083_A-SYS7-GOT".to_string(),
            manufacturer_id: "M-0083".to_string(),
            name: "Sys7Got".to_string(),
            application_number: Some(1),
            application_version: Some(1),
            program_type: None,
            mask_version: MaskVersion::new(0x0705),
            load_procedure_style: None,
            is_secure_enabled: false,
            has_dca_or_plugin: false,
            dca_plugin_reason: None,
            segments: vec![MemorySegment {
                id: "SEG-4400".to_string(),
                name: Some("AS-4400".to_string()),
                kind: MemorySegmentKind::Absolute,
                address: Some(17408),
                offset: None,
                size: 11,
                load_state_machine: None,
                data_base64: Some(BASE64_STANDARD.encode(raw_got)),
                mask_base64: None,
            }],
            parameter_types: vec![],
            parameters: vec![],
            parameter_refs: vec![],
            com_objects: vec![
                ComObjectDef {
                    id: "CO-0".to_string(),
                    name: "Out0".to_string(),
                    text: Some("Light".to_string()),
                    number: 0,
                    function_text: Some("Dimming".to_string()),
                    object_size: Some("1 Byte".to_string()),
                    datapoint_type: None,
                    communication_flag: true,
                    read_flag: true,
                    write_flag: false,
                    transmit_flag: true,
                    update_flag: false,
                    read_on_init_flag: false,
                },
                ComObjectDef {
                    id: "CO-1".to_string(),
                    name: "Lux".to_string(),
                    text: Some("Lux".to_string()),
                    number: 1,
                    function_text: Some("Value".to_string()),
                    object_size: Some("2 Bytes".to_string()),
                    datapoint_type: Some("DPST-9-4".to_string()),
                    communication_flag: true,
                    read_flag: true,
                    write_flag: false,
                    transmit_flag: true,
                    update_flag: false,
                    read_on_init_flag: false,
                },
            ],
            com_object_refs: vec![
                ComObjectRefDef {
                    id: "CO-0_R-0".to_string(),
                    ref_id: "CO-0".to_string(),
                    text: None,
                    function_text: Some("Switching".to_string()),
                    object_size: Some("1 Bit".to_string()),
                    datapoint_type: Some("DPST-1-1".to_string()),
                    read_flag: None,
                    write_flag: None,
                    communication_flag: None,
                    transmit_flag: None,
                    update_flag: None,
                    read_on_init_flag: None,
                },
                ComObjectRefDef {
                    id: "CO-1_R-1".to_string(),
                    ref_id: "CO-1".to_string(),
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
                },
            ],
            raw_dynamic_xml: Some(
                r#"<Dynamic><ChannelIndependentBlock>
                    <ComObjectRefRef RefId="CO-0_R-0" />
                    <ComObjectRefRef RefId="CO-1_R-1" />
                </ChannelIndependentBlock></Dynamic>"#
                    .to_string(),
            ),
            raw_load_procedures_xml: Some(
                r#"<LoadProcedures><LoadProcedure><LdCtrlTaskSegment LsmIdx="3" Address="17408" /></LoadProcedure></LoadProcedures>"#
                    .to_string(),
            ),
        };

        let schema = evaluate_dynamic(&app, &HashMap::new()).expect("evaluate");
        let unlinked_img =
            compile_memory_image(&app, &schema, &[], &HashMap::new()).expect("compile unlinked");
        assert_eq!(
            unlinked_img.segments[0].data,
            vec![
                2, 0x07, 0x00, // header preserved
                0x07, 0x8E, 0x4B, 0x00, // #0: unlinked -> C=0, T=1 (0x4B), 1 Bit (0x00)
                0x08, 0x02, 0x4B, 0x08, // #1: unlinked -> C=0, T=1 (0x4B), 2 Bytes (0x08)
            ]
        );

        let ga_map = HashMap::from([(
            "GA-1".to_string(),
            GroupAddress::new_3level(1, 0, 1).expect("ga"),
        )]);
        let links = vec![ComObjectLinkRecord {
            com_object_ref_id: "CO-0_R-0".to_string(),
            group_address_ref_id: "GA-1".to_string(),
            is_sending: true,
        }];
        let linked_img =
            compile_memory_image(&app, &schema, &links, &ga_map).expect("compile linked");
        assert_eq!(
            linked_img.segments[0].data,
            vec![
                2, 0x07, 0x00, // header preserved
                0x07, 0x8E, 0x4F, 0x00, // #0: linked -> C=1, T=1 (0x4F), 1 Bit (0x00)
                0x08, 0x02, 0x4B, 0x08, // #1: unlinked -> C=0, T=1 (0x4B), 2 Bytes (0x08)
            ]
        );

        let diff = diff_images(Some(&unlinked_img), &linked_img);
        assert_eq!(diff.recommendation, DownloadRecommendation::Partial);
        assert_eq!(diff.segment_diffs.len(), 1);
        assert_eq!(diff.segment_diffs[0].name, "SEG-4400");
        assert_eq!(diff.segment_diffs[0].changed_ranges.len(), 1);
    }

    #[test]
    fn decode_parameters_skips_out_of_range_bytes_so_compile_uses_defaults() {
        let app = ApplicationProgramRecord {
            id: "M-0083_A-RANGE-TEST".to_string(),
            manufacturer_id: "M-0083".to_string(),
            name: "RangeTest".to_string(),
            application_number: Some(1),
            application_version: Some(1),
            program_type: None,
            mask_version: MaskVersion::new(0x0705),
            load_procedure_style: None,
            is_secure_enabled: false,
            has_dca_or_plugin: false,
            dca_plugin_reason: None,
            segments: vec![MemorySegment {
                id: "SEG-1".to_string(),
                name: None,
                kind: MemorySegmentKind::Absolute,
                address: Some(0x4000),
                offset: None,
                size: 2,
                load_state_machine: None,
                data_base64: None,
                mask_base64: None,
            }],
            parameter_types: vec![
                ParameterTypeDef {
                    id: "PT-MinTwo".to_string(),
                    name: "MinTwo".to_string(),
                    kind: ParameterTypeKind::Number {
                        size_in_bit: 8,
                        signed: false,
                        min_inclusive: Some(2),
                        max_inclusive: Some(60),
                    },
                },
                ParameterTypeDef {
                    id: "PT-Choice".to_string(),
                    name: "Choice".to_string(),
                    kind: ParameterTypeKind::Restriction {
                        base: Some("Value".to_string()),
                        size_in_bit: Some(8),
                        enumerations: vec![
                            wkx_catalog::ParameterEnumOption {
                                id: "E-1".to_string(),
                                text: "One".to_string(),
                                value: "1".to_string(),
                            },
                            wkx_catalog::ParameterEnumOption {
                                id: "E-2".to_string(),
                                text: "Two".to_string(),
                                value: "2".to_string(),
                            },
                        ],
                    },
                },
            ],
            parameters: vec![
                ParameterDef {
                    id: "P-1".to_string(),
                    name: "StartupDelay".to_string(),
                    parameter_type: "PT-MinTwo".to_string(),
                    text: Some("Startup Delay".to_string()),
                    suffix_text: None,
                    access: None,
                    default_value: Some("2".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(0),
                    bit_offset: Some(0),
                },
                ParameterDef {
                    id: "P-2".to_string(),
                    name: "Mode".to_string(),
                    parameter_type: "PT-Choice".to_string(),
                    text: Some("Mode".to_string()),
                    suffix_text: None,
                    access: None,
                    default_value: Some("1".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(1),
                    bit_offset: Some(0),
                },
            ],
            parameter_refs: vec![
                ParameterRefDef {
                    id: "P-1_R-1".to_string(),
                    ref_id: "P-1".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-2_R-2".to_string(),
                    ref_id: "P-2".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
            ],
            com_objects: vec![],
            com_object_refs: vec![],
            raw_dynamic_xml: Some(
                r#"<Dynamic><ChannelIndependentBlock><ParameterBlock Id="PB-1" Name="General">
                    <ParameterRefRef RefId="P-1_R-1" />
                    <ParameterRefRef RefId="P-2_R-2" />
                </ParameterBlock></ChannelIndependentBlock></Dynamic>"#
                    .to_string(),
            ),
            raw_load_procedures_xml: None,
        };

        // Blank zeroed memory yields 0 (< minInclusive 2 and not in enum {1, 2}) -> must be skipped
        let blank = HashMap::from([("SEG-1".to_string(), vec![0x00, 0x00])]);
        let decoded = decode_parameters_from_segments(&app, &blank).expect("decode blank");
        assert!(
            decoded.is_empty(),
            "out-of-range raw bytes must not be stored: {decoded:?}"
        );

        // Compiling with decoded values should now fall back cleanly to catalog defaults (2, 1)
        let schema = evaluate_dynamic(&app, &decoded).expect("evaluate with defaults");
        let img = compile_memory_image(&app, &schema, &[], &HashMap::new())
            .expect("compile succeeds with defaults");
        assert_eq!(img.segments[0].data, vec![2, 1]);
    }
}
