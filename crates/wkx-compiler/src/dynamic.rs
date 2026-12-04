use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};
use wkx_catalog::{
    ApplicationProgramRecord, ComObjectDef, ComObjectRefDef, ParameterDef, ParameterRefDef,
    ParameterTypeDef, ParameterTypeKind,
};

use crate::condition::matches_when_test;
use crate::error::CompilerError;
use crate::schema::{
    ComObjectFlags, EvaluatedChannel, EvaluatedComObject, EvaluatedDeviceSchema,
    EvaluatedParameter, EvaluatedParameterBlock, EvaluatedSeparator,
};

struct CatalogIndex<'a> {
    param_types: HashMap<&'a str, &'a ParameterTypeDef>,
    params: HashMap<&'a str, &'a ParameterDef>,
    param_refs: HashMap<&'a str, &'a ParameterRefDef>,
    com_objs: HashMap<&'a str, &'a ComObjectDef>,
    com_obj_refs: HashMap<&'a str, &'a ComObjectRefDef>,
}

impl<'a> CatalogIndex<'a> {
    fn from_app(app: &'a ApplicationProgramRecord) -> Self {
        Self {
            param_types: app
                .parameter_types
                .iter()
                .map(|t| (t.id.as_str(), t))
                .collect(),
            params: app.parameters.iter().map(|p| (p.id.as_str(), p)).collect(),
            param_refs: app
                .parameter_refs
                .iter()
                .map(|r| (r.id.as_str(), r))
                .collect(),
            com_objs: app.com_objects.iter().map(|c| (c.id.as_str(), c)).collect(),
            com_obj_refs: app
                .com_object_refs
                .iter()
                .map(|c| (c.id.as_str(), c))
                .collect(),
        }
    }
}

#[derive(Debug, Clone)]
struct ChooseFrame {
    param_value: String,
    any_when_matched: bool,
    in_when: bool,
    when_visible: bool,
}

#[derive(Default)]
struct EvalContext {
    channels: Vec<EvaluatedChannel>,
    channel_stack: Vec<usize>,
    block_stack: Vec<(usize, usize)>,
    choose_stack: Vec<ChooseFrame>,
    module_defs: HashMap<String, String>,
    seen_param_refs: HashSet<String>,
    seen_com_obj_refs: HashSet<String>,
}

impl EvalContext {
    fn is_visible(&self) -> bool {
        self.choose_stack
            .iter()
            .all(|f| f.in_when && f.when_visible)
    }

    fn ensure_channel(&mut self, id: &str, name: &str, text: &str) -> usize {
        if let Some(pos) = self.channels.iter().position(|c| c.id == id) {
            return pos;
        }
        let idx = self.channels.len();
        self.channels.push(EvaluatedChannel {
            id: id.to_string(),
            name: name.to_string(),
            text: text.to_string(),
            blocks: Vec::new(),
        });
        idx
    }

    fn current_or_default_channel(&mut self) -> usize {
        if let Some(&idx) = self.channel_stack.last() {
            return idx;
        }
        self.ensure_channel("general", "General", "General")
    }

    fn push_block(&mut self, id: String, name: String, text: String) {
        let ch_idx = self.current_or_default_channel();
        let block_idx = self.channels[ch_idx].blocks.len();
        self.channels[ch_idx].blocks.push(EvaluatedParameterBlock {
            id,
            name,
            text,
            parameters: Vec::new(),
            separators: Vec::new(),
        });
        self.block_stack.push((ch_idx, block_idx));
    }

    fn current_or_default_block(&mut self) -> (usize, usize) {
        if let Some(&pair) = self.block_stack.last() {
            return pair;
        }
        let ch_idx = self.current_or_default_channel();
        if let Some(pos) = self.channels[ch_idx]
            .blocks
            .iter()
            .position(|b| b.id == "default")
        {
            return (ch_idx, pos);
        }
        let block_idx = self.channels[ch_idx].blocks.len();
        self.channels[ch_idx].blocks.push(EvaluatedParameterBlock {
            id: "default".to_string(),
            name: "Parameters".to_string(),
            text: "Parameters".to_string(),
            parameters: Vec::new(),
            separators: Vec::new(),
        });
        (ch_idx, block_idx)
    }
}

/// Evaluates an ApplicationProgram's `<Dynamic>` tree against parameter overrides.
pub fn evaluate_dynamic(
    app: &ApplicationProgramRecord,
    overrides: &HashMap<String, String>,
) -> Result<EvaluatedDeviceSchema, CompilerError> {
    let index = CatalogIndex::from_app(app);
    let resolved_values = resolve_all_parameter_values(app, &index, overrides);

    let mut ctx = EvalContext::default();
    let mut active_com_objects = Vec::new();

    if let Some(dynamic_xml) = &app.raw_dynamic_xml {
        evaluate_xml_fragment(
            dynamic_xml,
            &index,
            &resolved_values,
            &mut ctx,
            &mut active_com_objects,
            0,
        )?;
    } else {
        // Fallback when no <Dynamic> section exists: expose all ParameterRefs and ComObjectRefs.
        for pref in &app.parameter_refs {
            add_evaluated_param(&pref.id, &index, &resolved_values, &mut ctx);
        }
        for cref in &app.com_object_refs {
            add_evaluated_com_object(&cref.id, &index, &mut ctx, &mut active_com_objects);
        }
    }

    // Drop empty blocks/channels generated by hidden branches
    for ch in &mut ctx.channels {
        ch.blocks
            .retain(|b| !b.parameters.is_empty() || !b.separators.is_empty());
    }
    ctx.channels.retain(|ch| !ch.blocks.is_empty());

    Ok(EvaluatedDeviceSchema {
        application_id: app.id.clone(),
        application_name: app.name.clone(),
        mask_version: app.mask_version,
        channels: ctx.channels,
        active_com_objects,
        resolved_values,
    })
}

fn resolve_all_parameter_values(
    app: &ApplicationProgramRecord,
    index: &CatalogIndex<'_>,
    overrides: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut resolved = HashMap::with_capacity(app.parameter_refs.len());

    for pref in &app.parameter_refs {
        let base_param = index.params.get(pref.ref_id.as_str()).copied();
        let val = overrides
            .get(&pref.id)
            .cloned()
            .or_else(|| base_param.and_then(|p| overrides.get(&p.id).cloned()))
            .or_else(|| pref.value.clone())
            .or_else(|| base_param.and_then(|p| p.default_value.clone()))
            .or_else(|| base_param.and_then(|p| p.initial_value.clone()))
            .unwrap_or_default();
        resolved.insert(pref.id.clone(), val);
    }

    resolved
}

fn evaluate_xml_fragment(
    xml_str: &str,
    index: &CatalogIndex<'_>,
    resolved_values: &HashMap<String, String>,
    ctx: &mut EvalContext,
    active_com_objects: &mut Vec<EvaluatedComObject>,
    recursion_depth: usize,
) -> Result<(), CompilerError> {
    if recursion_depth > 16 {
        return Err(CompilerError::Evaluation(
            "maximum <Module>/<Repeat> expansion depth exceeded".to_string(),
        ));
    }

    let mut xml = Reader::from_reader(Cursor::new(xml_str.as_bytes()));
    xml.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut active_module: Option<(String, HashMap<String, String>)> = None;

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Start(e) => {
                let local = e.local_name();
                match local.as_ref() {
                    b"ModuleDef" => {
                        let id = attr_or_empty(&e, b"Id")?;
                        let mut cap_buf = Vec::new();
                        let raw = capture_element_xml(&mut xml, &mut cap_buf, &e)?;
                        if !id.is_empty() {
                            ctx.module_defs.insert(id, raw);
                        }
                    }
                    b"Module" => {
                        let ref_id = attr_or_empty(&e, b"RefId")?;
                        active_module = Some((ref_id, HashMap::new()));
                    }
                    b"NumericArg" | b"StringArg" => {
                        if let Some((_, args)) = active_module.as_mut()
                            && let (Some(key), Some(val)) = (
                                attr_opt(&e, b"RefId")?.or(attr_opt(&e, b"Name")?),
                                attr_opt(&e, b"Value")?,
                            )
                        {
                            args.insert(key, val);
                        }
                    }
                    b"Repeat" => {
                        let count = attr_opt(&e, b"Count")?
                            .and_then(|s| s.parse::<usize>().ok())
                            .unwrap_or(1)
                            .min(512);
                        let mut cap_buf = Vec::new();
                        let raw = capture_element_xml(&mut xml, &mut cap_buf, &e)?;
                        if ctx.is_visible() {
                            let inner = strip_outer_tag(&raw);
                            for idx in 0..count {
                                let expanded = inner
                                    .replace("{{i}}", &idx.to_string())
                                    .replace("{{index}}", &(idx + 1).to_string());
                                evaluate_xml_fragment(
                                    &expanded,
                                    index,
                                    resolved_values,
                                    ctx,
                                    active_com_objects,
                                    recursion_depth + 1,
                                )?;
                            }
                        }
                    }
                    b"ChannelIndependentBlock" => {
                        if ctx.is_visible() {
                            let ch_idx = ctx.ensure_channel("general", "General", "General");
                            ctx.channel_stack.push(ch_idx);
                        }
                    }
                    b"Channel" => {
                        if ctx.is_visible() {
                            let id = attr_or_empty(&e, b"Id")?;
                            let name = attr_or_empty(&e, b"Name")?;
                            let text = attr_opt(&e, b"Text")?.unwrap_or_else(|| name.clone());
                            let ch_idx = ctx.ensure_channel(&id, &name, &text);
                            ctx.channel_stack.push(ch_idx);
                        }
                    }
                    b"ParameterBlock" => {
                        if ctx.is_visible() {
                            let id = attr_or_empty(&e, b"Id")?;
                            let name = attr_or_empty(&e, b"Name")?;
                            let text = attr_opt(&e, b"Text")?.unwrap_or_else(|| name.clone());
                            ctx.push_block(id, name, text);
                        }
                    }
                    b"choose" => {
                        let param_ref_id = attr_or_empty(&e, b"ParamRefId")?;
                        let param_value = resolved_values
                            .get(&param_ref_id)
                            .cloned()
                            .unwrap_or_default();
                        ctx.choose_stack.push(ChooseFrame {
                            param_value,
                            any_when_matched: false,
                            in_when: false,
                            when_visible: false,
                        });
                    }
                    b"when" => {
                        let test_attr = attr_opt(&e, b"test")?;
                        let is_default = attr_opt(&e, b"default")?
                            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
                        if let Some(frame) = ctx.choose_stack.last_mut() {
                            let matched = if let Some(test_expr) = test_attr {
                                matches_when_test(&test_expr, &frame.param_value)
                            } else {
                                is_default && !frame.any_when_matched
                            };
                            if matched {
                                frame.any_when_matched = true;
                            }
                            frame.in_when = true;
                            frame.when_visible = matched;
                        }
                    }
                    b"ParameterRefRef" => {
                        if ctx.is_visible()
                            && let Some(ref_id) = attr_opt(&e, b"RefId")?
                        {
                            add_evaluated_param(&ref_id, index, resolved_values, ctx);
                        }
                    }
                    b"ParameterSeparator" => {
                        if ctx.is_visible() {
                            add_evaluated_separator(&e, ctx)?;
                        }
                    }
                    b"ComObjectRefRef" => {
                        if ctx.is_visible()
                            && let Some(ref_id) = attr_opt(&e, b"RefId")?
                        {
                            add_evaluated_com_object(&ref_id, index, ctx, active_com_objects);
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(e) => {
                let local = e.local_name();
                match local.as_ref() {
                    b"NumericArg" | b"StringArg" => {
                        if let Some((_, args)) = active_module.as_mut()
                            && let (Some(key), Some(val)) = (
                                attr_opt(&e, b"RefId")?.or(attr_opt(&e, b"Name")?),
                                attr_opt(&e, b"Value")?,
                            )
                        {
                            args.insert(key, val);
                        }
                    }
                    b"Module" => {
                        if ctx.is_visible() {
                            let ref_id = attr_or_empty(&e, b"RefId")?;
                            expand_module(
                                &ref_id,
                                &HashMap::new(),
                                index,
                                resolved_values,
                                ctx,
                                active_com_objects,
                                recursion_depth,
                            )?;
                        }
                    }
                    b"ParameterRefRef" => {
                        if ctx.is_visible()
                            && let Some(ref_id) = attr_opt(&e, b"RefId")?
                        {
                            add_evaluated_param(&ref_id, index, resolved_values, ctx);
                        }
                    }
                    b"ParameterSeparator" => {
                        if ctx.is_visible() {
                            add_evaluated_separator(&e, ctx)?;
                        }
                    }
                    b"ComObjectRefRef" => {
                        if ctx.is_visible()
                            && let Some(ref_id) = attr_opt(&e, b"RefId")?
                        {
                            add_evaluated_com_object(&ref_id, index, ctx, active_com_objects);
                        }
                    }
                    _ => {}
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                b"Module" => {
                    if let Some((ref_id, args)) = active_module.take()
                        && ctx.is_visible()
                    {
                        expand_module(
                            &ref_id,
                            &args,
                            index,
                            resolved_values,
                            ctx,
                            active_com_objects,
                            recursion_depth,
                        )?;
                    }
                }
                b"when" => {
                    if let Some(frame) = ctx.choose_stack.last_mut() {
                        frame.in_when = false;
                        frame.when_visible = false;
                    }
                }
                b"choose" => {
                    ctx.choose_stack.pop();
                }
                b"ParameterBlock" => {
                    if ctx.is_visible() {
                        ctx.block_stack.pop();
                    }
                }
                b"Channel" | b"ChannelIndependentBlock" => {
                    if ctx.is_visible() {
                        ctx.channel_stack.pop();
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

fn expand_module(
    ref_id: &str,
    args: &HashMap<String, String>,
    index: &CatalogIndex<'_>,
    resolved_values: &HashMap<String, String>,
    ctx: &mut EvalContext,
    active_com_objects: &mut Vec<EvaluatedComObject>,
    recursion_depth: usize,
) -> Result<(), CompilerError> {
    let Some(template) = ctx.module_defs.get(ref_id).cloned() else {
        return Ok(());
    };
    let mut expanded = strip_outer_tag(&template).to_string();
    for (k, v) in args {
        expanded = expanded.replace(&format!("{{{{{k}}}}}"), v);
    }
    evaluate_xml_fragment(
        &expanded,
        index,
        resolved_values,
        ctx,
        active_com_objects,
        recursion_depth + 1,
    )
}

fn add_evaluated_param(
    param_ref_id: &str,
    index: &CatalogIndex<'_>,
    resolved_values: &HashMap<String, String>,
    ctx: &mut EvalContext,
) {
    if !ctx.seen_param_refs.insert(param_ref_id.to_string()) {
        return;
    }
    let Some(pref) = index.param_refs.get(param_ref_id).copied() else {
        return;
    };
    let Some(param) = index.params.get(pref.ref_id.as_str()).copied() else {
        return;
    };
    let kind = index
        .param_types
        .get(param.parameter_type.as_str())
        .map(|pt| pt.kind.clone())
        .unwrap_or(ParameterTypeKind::None);

    let value = resolved_values
        .get(param_ref_id)
        .cloned()
        .unwrap_or_default();
    let text = pref
        .text
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| param.text.as_deref().filter(|s| !s.trim().is_empty()))
        .map(ToString::to_string)
        .unwrap_or_else(|| param.name.clone());
    let suffix_text = pref
        .suffix_text
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            param
                .suffix_text
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        })
        .map(ToString::to_string);
    let access = pref.access.clone().or_else(|| param.access.clone());

    let (ch_idx, block_idx) = ctx.current_or_default_block();
    ctx.channels[ch_idx].blocks[block_idx]
        .parameters
        .push(EvaluatedParameter {
            param_ref_id: param_ref_id.to_string(),
            parameter_id: param.id.clone(),
            name: param.name.clone(),
            text,
            suffix_text,
            value,
            access,
            kind,
            code_segment: param.code_segment.clone(),
            offset: param.offset,
            bit_offset: param.bit_offset,
        });
}

fn add_evaluated_separator(e: &BytesStart<'_>, ctx: &mut EvalContext) -> Result<(), CompilerError> {
    let Some(text) = attr_opt(e, b"Text")?.map(|s| s.trim().to_string()) else {
        return Ok(());
    };
    if text.is_empty() {
        return Ok(());
    }

    let id = attr_or_empty(e, b"Id")?;
    let ui_hint = attr_opt(e, b"UIHint")?.filter(|s| !s.trim().is_empty());
    let (ch_idx, block_idx) = ctx.current_or_default_block();
    let block = &mut ctx.channels[ch_idx].blocks[block_idx];
    let after_param_ref_id = block.parameters.last().map(|p| p.param_ref_id.clone());
    block.separators.push(EvaluatedSeparator {
        id,
        text,
        ui_hint,
        after_param_ref_id,
    });
    Ok(())
}

fn add_evaluated_com_object(
    com_obj_ref_id: &str,
    index: &CatalogIndex<'_>,
    ctx: &mut EvalContext,
    active_com_objects: &mut Vec<EvaluatedComObject>,
) {
    if !ctx.seen_com_obj_refs.insert(com_obj_ref_id.to_string()) {
        return;
    }
    let Some(cref) = index.com_obj_refs.get(com_obj_ref_id).copied() else {
        return;
    };
    let Some(base) = index.com_objs.get(cref.ref_id.as_str()).copied() else {
        return;
    };

    let flags = ComObjectFlags {
        communication: cref.communication_flag.unwrap_or(base.communication_flag),
        read: cref.read_flag.unwrap_or(base.read_flag),
        write: cref.write_flag.unwrap_or(base.write_flag),
        transmit: cref.transmit_flag.unwrap_or(base.transmit_flag),
        update: cref.update_flag.unwrap_or(base.update_flag),
        read_on_init: cref.read_on_init_flag.unwrap_or(base.read_on_init_flag),
    };

    active_com_objects.push(EvaluatedComObject {
        com_object_ref_id: com_obj_ref_id.to_string(),
        com_object_id: base.id.clone(),
        number: base.number,
        name: base.name.clone(),
        text: cref
            .text
            .clone()
            .or_else(|| base.text.clone())
            .unwrap_or_else(|| base.name.clone()),
        function_text: cref
            .function_text
            .clone()
            .or_else(|| base.function_text.clone()),
        object_size: cref
            .object_size
            .clone()
            .or_else(|| base.object_size.clone()),
        datapoint_type: cref
            .datapoint_type
            .clone()
            .or_else(|| base.datapoint_type.clone()),
        flags,
    });
}

fn attr_opt(e: &BytesStart<'_>, key: &[u8]) -> Result<Option<String>, CompilerError> {
    match e.try_get_attribute(key)? {
        Some(attr) => Ok(Some(attr.unescape_value()?.into_owned())),
        None => Ok(None),
    }
}

fn attr_or_empty(e: &BytesStart<'_>, key: &[u8]) -> Result<String, CompilerError> {
    Ok(attr_opt(e, key)?.unwrap_or_default())
}

fn capture_element_xml<R: std::io::BufRead>(
    reader: &mut Reader<R>,
    buf: &mut Vec<u8>,
    start: &BytesStart<'_>,
) -> Result<String, CompilerError> {
    let mut writer = Writer::new(Vec::new());
    writer
        .write_event(Event::Start(start.to_owned()))
        .map_err(|err| CompilerError::Evaluation(format!("XML write error: {err}")))?;

    let mut depth: usize = 0;
    loop {
        buf.clear();
        match reader.read_event_into(buf)? {
            Event::Start(e) => {
                depth += 1;
                writer
                    .write_event(Event::Start(e))
                    .map_err(|err| CompilerError::Evaluation(format!("XML write error: {err}")))?;
            }
            Event::End(e) => {
                writer
                    .write_event(Event::End(e))
                    .map_err(|err| CompilerError::Evaluation(format!("XML write error: {err}")))?;
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Event::Empty(e) => {
                writer
                    .write_event(Event::Empty(e))
                    .map_err(|err| CompilerError::Evaluation(format!("XML write error: {err}")))?;
            }
            Event::Text(e) => {
                writer
                    .write_event(Event::Text(e))
                    .map_err(|err| CompilerError::Evaluation(format!("XML write error: {err}")))?;
            }
            Event::CData(e) => {
                writer
                    .write_event(Event::CData(e))
                    .map_err(|err| CompilerError::Evaluation(format!("XML write error: {err}")))?;
            }
            Event::Comment(_) | Event::PI(_) | Event::Decl(_) | Event::DocType(_) => {}
            Event::Eof => {
                return Err(CompilerError::Evaluation(
                    "unexpected EOF inside <ModuleDef> or <Repeat>".to_string(),
                ));
            }
        }
    }

    String::from_utf8(writer.into_inner()).map_err(|err| {
        CompilerError::Evaluation(format!("captured XML contains invalid UTF-8: {err}"))
    })
}

fn strip_outer_tag(raw: &str) -> &str {
    let Some(open_end) = raw.find('>') else {
        return raw;
    };
    let Some(close_start) = raw.rfind("</") else {
        return raw;
    };
    if close_start <= open_end + 1 {
        return "";
    }
    &raw[open_end + 1..close_start]
}

#[cfg(test)]
mod tests {
    use wkx_catalog::{
        ApplicationProgramRecord, ComObjectDef, ComObjectRefDef, MemorySegment, MemorySegmentKind,
        ParameterDef, ParameterEnumOption, ParameterRefDef, ParameterTypeDef, ParameterTypeKind,
    };
    use wkx_knx::MaskVersion;

    use super::*;

    fn sample_app(dynamic_xml: &str) -> ApplicationProgramRecord {
        ApplicationProgramRecord {
            id: "A-TEST".to_string(),
            manufacturer_id: "M-00FA".to_string(),
            name: "Test Actor".to_string(),
            application_number: Some(1),
            application_version: Some(1),
            program_type: Some("ApplicationProgram".to_string()),
            mask_version: MaskVersion::new(0x07B0),
            load_procedure_style: Some("MergedProcedure".to_string()),
            is_secure_enabled: false,
            has_dca_or_plugin: false,
            dca_plugin_reason: None,
            segments: vec![MemorySegment {
                id: "SEG-1".to_string(),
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
                    id: "PT-MODE".to_string(),
                    name: "Mode".to_string(),
                    kind: ParameterTypeKind::Restriction {
                        base: Some("Value".to_string()),
                        size_in_bit: Some(8),
                        enumerations: vec![
                            ParameterEnumOption {
                                id: "E-0".to_string(),
                                text: "Disabled".to_string(),
                                value: "0".to_string(),
                            },
                            ParameterEnumOption {
                                id: "E-1".to_string(),
                                text: "Switch".to_string(),
                                value: "1".to_string(),
                            },
                            ParameterEnumOption {
                                id: "E-2".to_string(),
                                text: "Timer".to_string(),
                                value: "2".to_string(),
                            },
                        ],
                    },
                },
                ParameterTypeDef {
                    id: "PT-U16".to_string(),
                    name: "Delay".to_string(),
                    kind: ParameterTypeKind::Number {
                        size_in_bit: 16,
                        signed: false,
                        min_inclusive: Some(0),
                        max_inclusive: Some(3600),
                    },
                },
            ],
            parameters: vec![
                ParameterDef {
                    id: "P-MODE".to_string(),
                    name: "Mode".to_string(),
                    parameter_type: "PT-MODE".to_string(),
                    text: Some("Operating Mode".to_string()),
                    suffix_text: None,
                    access: None,
                    default_value: Some("1".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(0),
                    bit_offset: Some(0),
                },
                ParameterDef {
                    id: "P-DELAY".to_string(),
                    name: "Delay".to_string(),
                    parameter_type: "PT-U16".to_string(),
                    text: Some("Off Delay".to_string()),
                    suffix_text: Some("s".to_string()),
                    access: None,
                    default_value: Some("60".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(1),
                    bit_offset: Some(0),
                },
                ParameterDef {
                    id: "P-FALLBACK".to_string(),
                    name: "Fallback".to_string(),
                    parameter_type: "PT-U16".to_string(),
                    text: Some("Fallback".to_string()),
                    suffix_text: None,
                    access: None,
                    default_value: Some("5".to_string()),
                    initial_value: None,
                    code_segment: Some("SEG-1".to_string()),
                    offset: Some(3),
                    bit_offset: Some(0),
                },
            ],
            parameter_refs: vec![
                ParameterRefDef {
                    id: "P-MODE_R-1".to_string(),
                    ref_id: "P-MODE".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-DELAY_R-1".to_string(),
                    ref_id: "P-DELAY".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
                ParameterRefDef {
                    id: "P-FALLBACK_R-1".to_string(),
                    ref_id: "P-FALLBACK".to_string(),
                    text: None,
                    suffix_text: None,
                    value: None,
                    access: None,
                },
            ],
            com_objects: vec![ComObjectDef {
                id: "O-1".to_string(),
                name: "Switch".to_string(),
                text: Some("Channel A".to_string()),
                number: 1,
                function_text: Some("On/Off".to_string()),
                object_size: Some("1 Bit".to_string()),
                datapoint_type: Some("DPST-1-1".to_string()),
                read_flag: false,
                write_flag: true,
                communication_flag: true,
                transmit_flag: false,
                update_flag: false,
                read_on_init_flag: false,
            }],
            com_object_refs: vec![ComObjectRefDef {
                id: "O-1_R-1".to_string(),
                ref_id: "O-1".to_string(),
                text: Some("Channel A Switch".to_string()),
                function_text: None,
                object_size: None,
                datapoint_type: None,
                read_flag: Some(true),
                write_flag: None,
                communication_flag: None,
                transmit_flag: None,
                update_flag: None,
                read_on_init_flag: None,
            }],
            raw_dynamic_xml: Some(dynamic_xml.to_string()),
            raw_load_procedures_xml: None,
        }
    }

    #[test]
    fn evaluates_choose_when_and_default_branch() {
        let dyn_xml = r#"<Dynamic>
          <Channel Id="CH-A" Name="Channel A" Text="Channel A">
            <ParameterBlock Id="PB-1" Name="General" Text="General">
              <ParameterRefRef RefId="P-MODE_R-1" />
              <choose ParamRefId="P-MODE_R-1">
                <when test="1">
                  <ComObjectRefRef RefId="O-1_R-1" />
                </when>
                <when test="2">
                  <ParameterRefRef RefId="P-DELAY_R-1" />
                  <ComObjectRefRef RefId="O-1_R-1" />
                </when>
                <when default="true">
                  <ParameterRefRef RefId="P-FALLBACK_R-1" />
                </when>
              </choose>
            </ParameterBlock>
          </Channel>
        </Dynamic>"#;

        let app = sample_app(dyn_xml);

        // Mode = 1 (default): only P-MODE_R-1 + O-1_R-1 active
        let s1 = evaluate_dynamic(&app, &HashMap::new()).expect("eval mode 1");
        assert_eq!(s1.channels[0].blocks[0].parameters.len(), 1);
        assert_eq!(s1.active_com_objects.len(), 1);
        assert!(s1.active_com_objects[0].flags.read);
        assert_eq!(s1.active_com_objects[0].text, "Channel A Switch");

        // Mode = 2: P-MODE_R-1 + P-DELAY_R-1 + O-1_R-1 active
        let s2 = evaluate_dynamic(
            &app,
            &HashMap::from([("P-MODE_R-1".to_string(), "2".to_string())]),
        )
        .expect("eval mode 2");
        assert_eq!(s2.channels[0].blocks[0].parameters.len(), 2);
        assert_eq!(
            s2.channels[0].blocks[0].parameters[1].param_ref_id,
            "P-DELAY_R-1"
        );
        assert_eq!(s2.active_com_objects.len(), 1);

        // Mode = 0: hits <when default="true"> -> P-FALLBACK_R-1 active, ComObject inactive
        let s0 = evaluate_dynamic(
            &app,
            &HashMap::from([("P-MODE_R-1".to_string(), "0".to_string())]),
        )
        .expect("eval mode 0");
        assert_eq!(s0.channels[0].blocks[0].parameters.len(), 2);
        assert_eq!(
            s0.channels[0].blocks[0].parameters[1].param_ref_id,
            "P-FALLBACK_R-1"
        );
        assert!(s0.active_com_objects.is_empty());
    }

    #[test]
    fn expands_module_def_and_repeat() {
        let dyn_xml = r#"<Dynamic>
          <ModuleDef Id="MD-CH">
            <Channel Id="CH-{{n}}" Name="Ch {{n}}" Text="Channel {{n}}">
              <ParameterBlock Id="PB-{{n}}" Name="Block" Text="Block">
                <ParameterRefRef RefId="P-MODE_R-1" />
              </ParameterBlock>
            </Channel>
          </ModuleDef>
          <Module Id="M-1" RefId="MD-CH">
            <NumericArg Name="n" Value="1" />
          </Module>
          <Repeat Id="REP-1" Count="2">
            <Channel Id="CH-R{{index}}" Name="R{{index}}" Text="R{{index}}">
              <ParameterBlock Id="PB-R{{index}}" Name="R" Text="R">
                <ParameterRefRef RefId="P-DELAY_R-1" />
              </ParameterBlock>
            </Channel>
          </Repeat>
        </Dynamic>"#;

        let app = sample_app(dyn_xml);
        let schema = evaluate_dynamic(&app, &HashMap::new()).expect("eval module/repeat");
        // Channel 1 from Module, Channel R1 from Repeat (R2 deduplicates P-DELAY_R-1 so empty block dropped)
        assert_eq!(schema.channels.len(), 2);
        assert_eq!(schema.channels[0].id, "CH-1");
        assert_eq!(schema.channels[1].id, "CH-R1");
    }

    #[test]
    fn emits_separators_suffix_and_empty_text_fallback() {
        let dyn_xml = r#"<Dynamic>
          <Channel Id="CH-A" Name="Channel A" Text="Channel A">
            <ParameterBlock Id="PB-1" Name="General" Text="General">
              <ParameterSeparator Id="PS-1" Text="Timing Section" UIHint="Headline" />
              <ParameterRefRef RefId="P-DELAY_R-1" />
              <ParameterSeparator Id="PS-2" Text="Delay applies after presence ends." />
            </ParameterBlock>
          </Channel>
        </Dynamic>"#;

        let mut app = sample_app(dyn_xml);
        app.parameter_refs[1].text = Some(String::new());
        let schema = evaluate_dynamic(&app, &HashMap::new()).expect("eval separators");
        let block = &schema.channels[0].blocks[0];
        assert_eq!(block.parameters[0].text, "Off Delay");
        assert_eq!(block.parameters[0].suffix_text.as_deref(), Some("s"));
        assert_eq!(block.separators.len(), 2);
        assert_eq!(block.separators[0].after_param_ref_id, None);
        assert_eq!(block.separators[0].ui_hint.as_deref(), Some("Headline"));
        assert_eq!(
            block.separators[1].after_param_ref_id.as_deref(),
            Some("P-DELAY_R-1")
        );
    }
}
