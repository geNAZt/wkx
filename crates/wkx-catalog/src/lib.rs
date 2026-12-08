pub mod error;
pub mod etsapp;
pub mod knxprod;
pub mod knxproj;
pub mod knxproj_export;
pub mod master;
pub mod model;
pub mod vd;
mod xml_util;

pub use error::CatalogError;
pub use etsapp::{EtsAppManifest, matches_application_program, parse_etsapp};
pub use knxprod::{index_hardware_programs, parse_knxprod, parse_knxprod_streaming};
pub use knxproj::{parse_ets_project_dir, parse_ets_project_store, parse_knxproj};
pub use knxproj_export::{
    ExportArea, ExportComObject, ExportComObjectFlags, ExportComObjectLink, ExportDevice,
    ExportDpt, ExportGroupAddress, ExportLine, ExportManufacturer, ExportProduct,
    ExportProjectData, export_knxproj,
};
pub use master::parse_master_xml;
pub use model::*;
pub use vd::{is_vd_archive, parse_catalog_archive, parse_vd};

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use wkx_knx::{DptId, GroupAddress, IndividualAddress, MaskVersion};
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let options = SimpleFileOptions::default();
            for (name, content) in entries {
                zip.start_file(*name, options).expect("start zip file");
                zip.write_all(content).expect("write zip entry");
            }
            zip.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn parses_master_xml_fixture() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <MasterData Version="232">
    <DatapointTypes>
      <DatapointType Id="DPT-1" Number="1" Name="1.xxx" Text="1-bit" SizeInBit="1">
        <DatapointSubtypes>
          <DatapointSubtype Id="DPST-1-1" Number="1" Name="DPT_Switch" Text="switch" />
        </DatapointSubtypes>
      </DatapointType>
    </DatapointTypes>
    <MaskVersions>
      <MaskVersion Id="MV-07B0" MaskVersion="1968" Name="System B" ManagementModel="SystemB" MediumTypeRefId="MT-0" />
    </MaskVersions>
    <Manufacturers>
      <Manufacturer Id="M-0083" KnxManufacturerId="131" Name="MDT technologies" />
    </Manufacturers>
  </MasterData>
</KNX>"#;

        let master = parse_master_xml(Cursor::new(xml.as_bytes())).expect("parse master");
        assert_eq!(master.version.as_deref(), Some("232"));
        assert_eq!(master.datapoint_types.len(), 1);
        assert_eq!(
            master.datapoint_types[0].subtypes[0].dpt_id,
            Some(DptId::new(1, Some(1)))
        );
        assert_eq!(
            master.mask_versions[0].mask_version,
            MaskVersion::new(0x07B0)
        );
        assert_eq!(master.manufacturers[0].knx_manufacturer_id, 131);
    }

    #[test]
    fn parses_clean_knxprod_and_flags_dca() {
        let hardware_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-00FA">
      <Hardware>
        <Hardware Id="M-00FA_H-1" Name="Switch 4x" HasIndividualAddress="true" HasApplicationProgram="true">
          <Products>
            <Product Id="M-00FA_H-1_P-SW4" Text="4-fold Switch Actuator" OrderNumber="SW-400" DefaultLanguage="en-US" />
          </Products>
          <Hardware2Programs>
            <Hardware2Program Id="M-00FA_H-1_HP-1" MediumTypes="MT-0">
              <ApplicationProgramRef RefId="M-00FA_A-0100-10-ABCD" />
            </Hardware2Program>
          </Hardware2Programs>
        </Hardware>
      </Hardware>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;

        let app_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <ManufacturerData>
    <Manufacturer RefId="M-00FA">
      <ApplicationPrograms>
        <ApplicationProgram Id="M-00FA_A-0100-10-ABCD" ApplicationNumber="256" ApplicationVersion="16" MaskVersion="MV-07B0" Name="Switch App" LoadProcedureStyle="MergedProcedure">
          <Static>
            <Code>
              <RelativeSegment Id="M-00FA_A-0100-10-ABCD_RS-04-0000" Name="Parameters" Size="16" Offset="0" LoadStateMachine="4" />
            </Code>
            <ParameterTypes>
              <ParameterType Id="PT-1" Name="Enable">
                <TypeRestriction Base="Value" SizeInBit="8">
                  <Enumeration Id="EN-0" Text="Disabled" Value="0" />
                  <Enumeration Id="EN-1" Text="Enabled" Value="1" />
                </TypeRestriction>
              </ParameterType>
            </ParameterTypes>
            <Parameters>
              <Parameter Id="P-1" Name="ChA_Mode" ParameterType="PT-1" Text="Channel A" Value="1">
                <Memory CodeSegment="M-00FA_A-0100-10-ABCD_RS-04-0000" Offset="0" BitOffset="0" />
              </Parameter>
            </Parameters>
            <ParameterRefs>
              <ParameterRef Id="P-1_R-1" RefId="P-1" />
            </ParameterRefs>
            <ComObjectTable>
              <ComObject Id="O-1" Name="ChA_Switch" Number="0" ObjectSize="1 Bit" DatapointType="DPST-1-1" CommunicationFlag="Enabled" WriteFlag="Enabled" />
            </ComObjectTable>
            <ComObjectRefs>
              <ComObjectRef Id="O-1_R-1" RefId="O-1" />
            </ComObjectRefs>
            <LoadProcedures>
              <LoadProcedure MergeId="2"><LdCtrlLoad /></LoadProcedure>
            </LoadProcedures>
          </Static>
          <Dynamic>
            <ChannelIndependentBlock />
          </Dynamic>
        </ApplicationProgram>
      </ApplicationPrograms>
    </Manufacturer>
  </ManufacturerData>
</KNX>"#;

        let clean_zip = build_zip(&[
            ("M-00FA/Hardware.xml", hardware_xml),
            ("M-00FA/M-00FA_A-0100-10-ABCD.xml", app_xml),
        ]);
        let parsed = parse_knxprod(Cursor::new(&clean_zip)).expect("parse clean knxprod");
        assert_eq!(parsed.products.len(), 1);
        assert_eq!(parsed.products[0].order_number, "SW-400");
        assert_eq!(parsed.applications.len(), 1);
        let app = &parsed.applications[0];
        assert_eq!(app.mask_version, MaskVersion::new(0x07B0));
        assert!(!app.has_dca_or_plugin);
        assert!(app.raw_dynamic_xml.is_some());
        assert!(app.raw_load_procedures_xml.is_some());
        assert_eq!(app.parameters[0].offset, Some(0));

        // Now add a .dll plugin entry and verify DCA/plugin detection triggers
        let plugin_zip = build_zip(&[
            ("M-00FA/Hardware.xml", hardware_xml),
            ("M-00FA/M-00FA_A-0100-10-ABCD.xml", app_xml),
            ("M-00FA/Baggage/VendorPlugin.dll", b"MZ"),
        ]);
        let parsed_plugin = parse_knxprod(Cursor::new(&plugin_zip)).expect("parse plugin knxprod");
        assert!(parsed_plugin.applications[0].has_dca_or_plugin);
        assert!(
            parsed_plugin.applications[0]
                .dca_plugin_reason
                .as_deref()
                .is_some_and(|r| r.contains("VendorPlugin.dll"))
        );
    }

    #[test]
    fn parses_knxproj_topology_and_group_addresses() {
        let project_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <Project Id="P-0001">
    <ProjectInformation Name="Home Automation" />
  </Project>
</KNX>"#;

        let zero_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<KNX xmlns="http://knx.org/xml/project/20">
  <Project Id="P-0001">
    <Installations>
      <Installation>
        <Topology>
          <Area Id="A-1" Address="1" Name="Main Area">
            <Line Id="L-1" Address="1" Name="TP Line" MediumTypeRefId="MT-0">
              <DeviceInstance Id="D-1" Address="12" Name="Hallway Switch" ProductRefId="M-00FA_H-1_P-SW4" Hardware2ProgramRefId="M-00FA_H-1_HP-1" ApplicationProgramLoaded="true">
                <ParameterInstanceRefs>
                  <ParameterInstanceRef RefId="P-1_R-1" Value="1" />
                </ParameterInstanceRefs>
                <ComObjectInstanceRefs>
                  <ComObjectInstanceRef RefId="O-1_R-1" Links="GA-1 GA-2" />
                </ComObjectInstanceRefs>
              </DeviceInstance>
            </Line>
          </Area>
        </Topology>
        <GroupAddresses>
          <GroupRanges>
            <GroupRange Id="GR-1" Name="Lighting" RangeStart="2048" RangeEnd="2303">
              <GroupAddress Id="GA-1" Address="2049" Name="Hallway Light" DatapointType="DPST-1-1" />
              <GroupAddress Id="GA-2" Address="1/0/2" Name="All Off" DatapointType="DPST-1-1" />
            </GroupRange>
          </GroupRanges>
        </GroupAddresses>
      </Installation>
    </Installations>
  </Project>
</KNX>"#;

        let proj_zip = build_zip(&[
            ("P-0001/project.xml", project_xml),
            ("P-0001/0.xml", zero_xml),
        ]);
        let parsed = parse_knxproj(Cursor::new(&proj_zip), None).expect("parse knxproj");
        assert_eq!(parsed.name, "Home Automation");
        assert_eq!(parsed.areas.len(), 1);
        assert_eq!(parsed.lines.len(), 1);
        assert_eq!(parsed.devices.len(), 1);
        assert_eq!(
            parsed.devices[0].individual_address,
            IndividualAddress::new(1, 1, 12).expect("valid PA")
        );
        assert_eq!(parsed.devices[0].parameter_values.len(), 1);
        assert_eq!(parsed.devices[0].com_object_links.len(), 2);
        assert!(parsed.devices[0].com_object_links[0].is_sending);
        assert!(!parsed.devices[0].com_object_links[1].is_sending);
        assert_eq!(parsed.group_addresses.len(), 2);
        assert_eq!(
            parsed.group_addresses[0].address,
            GroupAddress::new_3level(1, 0, 1).expect("GA 1/0/1")
        );
        assert_eq!(
            parsed.group_addresses[1].address,
            GroupAddress::new_3level(1, 0, 2).expect("GA 1/0/2")
        );
    }

    #[test]
    fn parses_ets6_project_store_short_xml_layout() {
        let root = std::env::temp_dir().join(format!("wkx_ets6_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        let proj_dir = root.join("P-0042");
        let incomplete_dir = root.join("P-FFFF");
        let app_dir = proj_dir.join("M-0083").join("M-0083_A-0017-22-E2BF");
        std::fs::create_dir_all(&app_dir).expect("create app dir");
        std::fs::create_dir_all(&incomplete_dir).expect("create incomplete dir");

        let p_xml = br#"<KNX><Proj Id="P-0042"><ProjInfo Name="Synthetic ETS6" GroupAddressStyle="ThreeLevel" /></Proj></KNX>"#;
        let g_xml = br#"<GAs><GRs><GR Id="P-0042-0_GR-1" Name="Lights"><GA Id="P-0042-0_GA-10" Address="2049" Name="Hallway" DatapointType="DPST-1-1" /></GR></GRs></GAs>"#;
        let mut area_xml = vec![0xEF, 0xBB, 0xBF];
        area_xml.extend_from_slice(
            br#"<Area Id="P-0042-0_A-1" Address="1" Name="Area 1">
  <Line Id="P-0042-0_L-1" Address="1" Name="Line 1">
    <Segment Id="P-0042-0_S-1" Number="0" MediumTypeRefId="MT-0">
      <DI Id="P-0042-0_DI-1" Address="12" Name="Switch" ProductRefId="M-0083_H-6-2_P-DEMO" Hardware2ProgramRefId="M-0083_H-6-2_HP-0017-22-E2BF" ApplicationProgramLoaded="true">
        <PIs><PI RefId="P-1_R-1" Value="2" /></PIs>
        <CIs><CI RefId="O-1_R-10" Links="GA-10" /></CIs>
      </DI>
    </Segment>
  </Line>
</Area>"#,
        );
        let h_xml = br#"<H>
  <H Id="M-0083_H-6-2" Name="Demo Actuator" HasIndividualAddress="true" HasApplicationProgram="true">
    <Prods><Prod Id="M-0083_H-6-2_P-DEMO" Text="Demo 4ch" OrderNumber="DEMO-01" DefaultLanguage="en-US" /></Prods>
    <H2Ps><H2P Id="M-0083_H-6-2_HP-0017-22-E2BF" MediumTypes="MT-0"><APR RefId="M-0083_A-0017-22-E2BF" /></H2P></H2Ps>
  </H>
</H>"#;
        let a_xml = br#"<KNX><ManufacturerData><Manufacturer RefId="M-0083"><APS>
  <AP Id="M-0083_A-0017-22-E2BF" Name="Demo App" ApplicationNumber="23" ApplicationVersion="34" MaskVersion="MV-07B0">
    <Static>
      <Code><AS Id="AS-1" Name="Memory" Size="4" Address="4096"><Data>AQIDBA==</Data></AS></Code>
      <PTS>
        <PT Id="PT-MODE" Name="Mode"><TR SizeInBit="8"><Enumeration Id="EN-1" Text="Normal" Value="1" /></TR></PT>
      </PTS>
      <PS>
        <P Id="P-1" Name="ModeParam" ParameterType="PT-MODE" Value="1"><M CodeSegment="AS-1" Offset="0" BitOffset="0" /></P>
      </PS>
      <PRS><PR Id="P-1_R-1" RefId="P-1" /></PRS>
      <COT><CO Id="O-1" Name="Switch" Number="0" ObjectSize="1 Bit" /></COT>
      <CORS><COR Id="O-1_R-10" RefId="O-1" /></CORS>
    </Static>
    <Dynamic><ChannelIndependentBlock><ParameterRefRef RefId="P-1_R-1" /></ChannelIndependentBlock></Dynamic>
  </AP>
</APS></Manufacturer></ManufacturerData></KNX>"#;

        std::fs::write(proj_dir.join("P"), p_xml).expect("write P");
        std::fs::write(proj_dir.join("G"), g_xml).expect("write G");
        std::fs::write(proj_dir.join("P-0042-0_A-1"), &area_xml).expect("write area");
        std::fs::write(proj_dir.join("P-0042-0_A-1.ets5hash"), b"ignored").expect("write hash");
        std::fs::write(proj_dir.join("M-0083").join("H"), h_xml).expect("write H");
        std::fs::write(app_dir.join("A"), a_xml).expect("write A");

        let store_projects = parse_ets_project_store(&root).expect("parse ets6 store");
        assert_eq!(store_projects.len(), 1);
        let parsed = &store_projects[0];
        assert_eq!(parsed.project_id, "P-0042");
        assert_eq!(parsed.name, "Synthetic ETS6");
        assert_eq!(parsed.areas.len(), 1);
        assert_eq!(parsed.lines.len(), 1);
        assert_eq!(parsed.lines[0].medium_type_ref_id.as_deref(), Some("MT-0"));
        assert_eq!(parsed.devices.len(), 1);
        assert_eq!(
            parsed.devices[0].individual_address,
            IndividualAddress::new(1, 1, 12).expect("valid PA")
        );
        assert_eq!(parsed.devices[0].parameter_values.len(), 1);
        assert_eq!(parsed.devices[0].com_object_links.len(), 1);
        assert_eq!(
            parsed.devices[0].com_object_links[0].group_address_ref_id,
            "GA-10"
        );
        assert_eq!(parsed.group_addresses.len(), 1);
        assert_eq!(parsed.catalog_products.len(), 1);
        assert_eq!(parsed.catalog_products[0].manufacturer_id, "M-0083");
        assert_eq!(parsed.catalog_applications.len(), 1);
        assert_eq!(parsed.catalog_applications[0].segments.len(), 1);
        assert_eq!(parsed.catalog_applications[0].parameters.len(), 1);
        assert_eq!(parsed.catalog_applications[0].com_objects.len(), 1);

        let _ = std::fs::remove_dir_all(&root);
    }
}
