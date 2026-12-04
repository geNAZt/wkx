use std::collections::HashSet;
use std::io::{BufReader, Read, Seek};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::error::CatalogError;
use crate::xml_util::{attr_bool, attr_opt, strip_utf8_bom};

/// Parsed metadata and optional icon extracted from an ETS `.etsapp` archive.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EtsAppManifest {
    pub app_id: String,
    pub name: String,
    pub assembly_name: String,
    pub is_64bit_compatible: bool,
    pub icon_path: Option<String>,
    pub icon_bytes: Option<Vec<u8>>,
    pub target_application_ids: Vec<String>,
    pub bound_assemblies: Vec<String>,
}

/// Parses an ETS `.etsapp` ZIP archive (`AddInManifest.xml`, optional `.config`, and icon).
pub fn parse_etsapp<R: Read + Seek>(reader: R) -> Result<EtsAppManifest, CatalogError> {
    let mut archive = ZipArchive::new(reader)?;

    let mut manifest_entry_name: Option<String> = None;
    let mut entry_lookup: Vec<(String, String)> = Vec::with_capacity(archive.len());
    for idx in 0..archive.len() {
        let file = archive.by_index(idx)?;
        if file.is_dir() {
            continue;
        }
        let raw_name = file.name().to_string();
        let norm = normalize_zip_path(&raw_name);
        if norm.eq_ignore_ascii_case("AddInManifest.xml") {
            manifest_entry_name = Some(raw_name.clone());
        }
        entry_lookup.push((norm, raw_name));
    }

    let manifest_name = manifest_entry_name.ok_or_else(|| {
        CatalogError::InvalidArchive(
            "archive does not contain AddInManifest.xml (not a valid .etsapp)".to_string(),
        )
    })?;

    let mut manifest = {
        let file = archive.by_name(&manifest_name)?;
        parse_addin_manifest_xml(BufReader::new(file))?
    };

    if let Some(ref icon_path) = manifest.icon_path {
        let icon_norm = normalize_zip_path(icon_path);
        if let Some((_, actual_name)) = entry_lookup
            .iter()
            .find(|(norm, _)| norm.eq_ignore_ascii_case(&icon_norm))
        {
            let mut file = archive.by_name(actual_name)?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            if !bytes.is_empty() {
                manifest.icon_bytes = Some(bytes);
            }
        }
    }

    let expected_config = normalize_zip_path(&format!("{}.config", manifest.assembly_name));
    if let Some((_, config_name)) = entry_lookup
        .iter()
        .find(|(norm, _)| norm.eq_ignore_ascii_case(&expected_config))
    {
        let file = archive.by_name(config_name)?;
        manifest.bound_assemblies = parse_binding_redirect_assemblies(BufReader::new(file))?;
    }

    Ok(manifest)
}

/// Checks whether a manifest `<ApplicationProgram Id="..." />` pattern matches a catalog `app_id`.
///
/// Patterns ending in `-0000` act as ETS hash-wildcard prefixes (for example
/// `M-0083_A-0155-40-0000` matches `M-0083_A-0155-40-4D9F-O00EF`), whereas patterns without
/// `-0000` require an exact case-insensitive match.
pub fn matches_application_program(pattern: &str, app_id: &str) -> bool {
    let pat = pattern.trim().to_ascii_uppercase();
    let app = app_id.trim().to_ascii_uppercase();
    if pat.is_empty() || app.is_empty() {
        return false;
    }

    if let Some(prefix) = pat.strip_suffix("-0000") {
        if !app.starts_with(prefix) {
            return false;
        }
        let rest = &app[prefix.len()..];
        rest.is_empty() || rest.starts_with('-')
    } else {
        pat == app
    }
}

fn normalize_zip_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches('/').to_string()
}

#[derive(Default)]
struct ManifestBuilder {
    app_id: Option<String>,
    assembly_name: Option<String>,
    icon_path: Option<String>,
    is_64bit_compatible: Option<bool>,
    en_name: Option<String>,
    fallback_name: Option<String>,
    target_apps: Vec<String>,
    seen_targets: HashSet<String>,
    in_device_config: bool,
}

impl ManifestBuilder {
    fn handle_start(&mut self, e: &BytesStart<'_>, is_empty: bool) -> Result<(), CatalogError> {
        match e.local_name().as_ref() {
            b"Knxapp" => {
                self.app_id = attr_opt(e, b"AppId")?.filter(|s| !s.trim().is_empty());
                self.assembly_name =
                    attr_opt(e, b"AddInAssembly")?.filter(|s| !s.trim().is_empty());
                self.icon_path = attr_opt(e, b"Icon")?.filter(|s| !s.trim().is_empty());
            }
            b"Configuration" => {
                if let Some(val) = attr_bool(e, b"Is64BitCompatible")? {
                    self.is_64bit_compatible = Some(val);
                }
            }
            b"DisplayName" => {
                let lang = attr_opt(e, b"LanguageId")?.unwrap_or_default();
                if let Some(name) = attr_opt(e, b"Name")?.map(|s| s.trim().to_string())
                    && !name.is_empty()
                {
                    if lang.eq_ignore_ascii_case("en-US") {
                        self.en_name = Some(name);
                    } else if self.fallback_name.is_none() {
                        self.fallback_name = Some(name);
                    }
                }
            }
            b"DeviceConfiguration" if !is_empty => {
                self.in_device_config = true;
            }
            b"ApplicationProgram" if self.in_device_config => {
                if let Some(id) = attr_opt(e, b"Id")?.map(|s| s.trim().to_string())
                    && !id.is_empty()
                    && self.seen_targets.insert(id.to_ascii_uppercase())
                {
                    self.target_apps.push(id);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn parse_addin_manifest_xml<R: std::io::BufRead>(
    mut reader_src: R,
) -> Result<EtsAppManifest, CatalogError> {
    strip_utf8_bom(&mut reader_src)?;
    let mut xml = Reader::from_reader(reader_src);
    xml.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut builder = ManifestBuilder::default();

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Start(e) => builder.handle_start(&e, false)?,
            Event::Empty(e) => builder.handle_start(&e, true)?,
            Event::End(e) => {
                if e.local_name().as_ref() == b"DeviceConfiguration" {
                    builder.in_device_config = false;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    let app_id = builder.app_id.ok_or_else(|| {
        CatalogError::InvalidArchive("AddInManifest.xml is missing Knxapp/@AppId".to_string())
    })?;
    let assembly_name = builder.assembly_name.ok_or_else(|| {
        CatalogError::InvalidArchive(
            "AddInManifest.xml is missing Knxapp/@AddInAssembly".to_string(),
        )
    })?;
    let name = builder
        .en_name
        .or(builder.fallback_name)
        .unwrap_or_else(|| app_id.clone());

    Ok(EtsAppManifest {
        app_id,
        name,
        assembly_name,
        is_64bit_compatible: builder.is_64bit_compatible.unwrap_or(true),
        icon_path: builder.icon_path,
        icon_bytes: None,
        target_application_ids: builder.target_apps,
        bound_assemblies: Vec::new(),
    })
}

fn parse_binding_redirect_assemblies<R: std::io::BufRead>(
    mut reader_src: R,
) -> Result<Vec<String>, CatalogError> {
    strip_utf8_bom(&mut reader_src)?;
    let mut xml = Reader::from_reader(reader_src);
    xml.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Start(e) | Event::Empty(e) => {
                if e.local_name().as_ref() == b"assemblyIdentity"
                    && let Some(name) = attr_opt(&e, b"name")?.map(|s| s.trim().to_string())
                    && !name.is_empty()
                    && seen.insert(name.to_ascii_lowercase())
                {
                    out.push(name);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn build_etsapp_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            for (name, data) in entries {
                zip.start_file(*name, opts).expect("start zip file");
                zip.write_all(data).expect("write zip entry");
            }
            zip.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn parses_etsapp_manifest_config_and_icon() {
        let manifest_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<Knxapp AppId="M0083-A0158" Icon="images\knxapp.png" AddInAssembly="Mdt-DaliDCAPlus.dll">
  <Configuration Is64BitCompatible="true" />
  <DisplayNames>
    <DisplayName LanguageId="de-DE" Name="MDT DALI DE" />
    <DisplayName LanguageId="en-US" Name="SCN-DA641(2).04" />
  </DisplayNames>
  <DeviceConfiguration>
    <ApplicationProgram Id="M-0083_A-0154-40-0000" />
    <ApplicationProgram Id="M-0083_A-0155-40-0000" />
  </DeviceConfiguration>
</Knxapp>"#;

        let config_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<configuration>
  <runtime>
    <assemblyBinding xmlns="urn:schemas-microsoft-com:asm.v1">
      <dependentAssembly>
        <assemblyIdentity name="Knx.Ets.Xml.ObjectModel" publicKeyToken="61439873ec5e1159" />
      </dependentAssembly>
      <dependentAssembly>
        <assemblyIdentity name="Knx.Falcon" publicKeyToken="61439873ec5e1159" />
      </dependentAssembly>
      <dependentAssembly>
        <assemblyIdentity name="Knx.Falcon" publicKeyToken="61439873ec5e1159" />
      </dependentAssembly>
    </assemblyBinding>
  </runtime>
</configuration>"#;

        let png = b"\x89PNG\r\n\x1a\nFAKEICON";
        let archive = build_etsapp_zip(&[
            ("AddInManifest.xml", manifest_xml),
            ("MDT-DaliDcaPlus.dll.config", config_xml),
            ("Images/knxapp.png", png),
        ]);

        let parsed = parse_etsapp(Cursor::new(archive)).expect("parse etsapp");
        assert_eq!(parsed.app_id, "M0083-A0158");
        assert_eq!(parsed.name, "SCN-DA641(2).04");
        assert_eq!(parsed.assembly_name, "Mdt-DaliDCAPlus.dll");
        assert!(parsed.is_64bit_compatible);
        assert_eq!(parsed.icon_bytes.as_deref(), Some(png.as_slice()));
        assert_eq!(
            parsed.target_application_ids,
            vec![
                "M-0083_A-0154-40-0000".to_string(),
                "M-0083_A-0155-40-0000".to_string(),
            ]
        );
        assert_eq!(
            parsed.bound_assemblies,
            vec![
                "Knx.Ets.Xml.ObjectModel".to_string(),
                "Knx.Falcon".to_string(),
            ]
        );
    }

    #[test]
    fn rejects_zip_without_addin_manifest() {
        let archive = build_etsapp_zip(&[("dummy.txt", b"hello")]);
        let err = parse_etsapp(Cursor::new(archive)).expect_err("should reject");
        assert!(matches!(err, CatalogError::InvalidArchive(_)));
    }

    #[test]
    fn matches_wildcard_application_program_ids() {
        assert!(matches_application_program(
            "M-0083_A-0155-40-0000",
            "M-0083_A-0155-40-4D9F-O00EF"
        ));
        assert!(matches_application_program(
            "m-0083_a-0155-40-0000",
            "M-0083_A-0155-40-0000"
        ));
        assert!(!matches_application_program(
            "M-0083_A-0155-40-0000",
            "M-0083_A-0155-41-0000"
        ));
        assert!(!matches_application_program(
            "M-0083_A-0155-40-ABCD",
            "M-0083_A-0155-40-4D9F"
        ));
    }
}
