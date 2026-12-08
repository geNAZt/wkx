export interface HealthResponse {
  status: string;
  version: string;
  database: string;
  configured_gateway: string | null;
}

export interface DiscoveredGateway {
  endpoint: string;
  friendly_name: string;
  individual_address: string;
  knx_medium: number;
  serial_number: string;
  mac_address: string;
  supports_tunneling: boolean;
  supports_security: boolean;
}

export interface TunnelingCheckResult {
  endpoint: string;
  channel_id: number;
  assigned_individual_address: string;
  connection_state_ok: boolean;
  disconnected_cleanly: boolean;
}

export interface ApiErrorBody {
  error: string;
}

export interface CatalogProduct {
  id: string;
  hardware_id: string;
  manufacturer_id: string;
  order_number: string;
  text: string;
  default_language: string | null;
  application_program_id: string | null;
  application_name: string | null;
  mask_version: string | null;
  has_dca_or_plugin: boolean;
  dca_plugin_reason: string | null;
}

export interface CatalogApplicationSummary {
  id: string;
  manufacturer_id: string;
  name: string;
  mask_version: string;
  application_number: number | null;
  application_version: number | null;
  is_secure_enabled: boolean;
  has_dca_or_plugin: boolean;
  dca_plugin_reason: string | null;
}

export interface KnxProdImportSummary {
  manufacturers_imported: number;
  mask_versions_imported: number;
  datapoint_types_imported: number;
  products_imported: number;
  applications_imported: number;
  dca_or_plugin_warnings: string[];
}

export interface OnlineCatalogEntry {
  id: string;
  source: string;
  manufacturer: string;
  name: string;
  category: string | null;
  series: string | null;
  version: string | null;
  release_date: string | null;
  file_name: string;
  download_url: string;
}

export interface OnlineCatalogResponse {
  entries: OnlineCatalogEntry[];
  sources_loaded: string[];
  warnings: string[];
  cached: boolean;
}

export interface ProjectSummary {
  id: number;
  knx_project_id: string | null;
  name: string;
  created_at: string;
  device_count: number;
  group_address_count: number;
}

export interface MergeProjectsSummary {
  project: ProjectSummary;
  areas_merged: number;
  lines_merged: number;
  devices_merged: number;
  devices_deduplicated: number;
  group_addresses_merged: number;
  group_addresses_deduplicated: number;
  links_merged: number;
  floor_plans_merged: number;
}

export interface KnxProjImportSummary {
  project_id: number;
  knx_project_id: string;
  name: string;
  areas_imported: number;
  lines_imported: number;
  devices_imported: number;
  group_addresses_imported: number;
  catalog_products_imported: number;
  catalog_applications_imported: number;
}

export interface TopologyAreaRecord {
  id: string;
  project_id: number;
  knx_id: string;
  address: number;
  name: string;
}

export interface TopologyLineRecord {
  id: string;
  project_id: number;
  area_id: string;
  knx_id: string;
  address: number;
  name: string;
  medium_type_ref_id: string | null;
}

export interface DeviceRecord {
  id: string;
  project_id: number;
  line_id: string;
  knx_id: string;
  individual_address: string;
  name: string;
  description: string | null;
  product_ref_id: string | null;
  hardware2program_ref_id: string | null;
  application_program_id: string | null;
  serial_number: string | null;
  application_program_loaded: boolean;
  communication_part_loaded: boolean;
  parameters_loaded: boolean;
  last_flashed_image_hash: string | null;
}

export interface ProjectTopology {
  project_id: number;
  name: string;
  areas: TopologyAreaRecord[];
  lines: TopologyLineRecord[];
  devices: DeviceRecord[];
}

export interface GroupAddressRecord {
  id: string;
  project_id: number;
  knx_id: string;
  address: string;
  name: string;
  datapoint_type: string | null;
  description: string | null;
}

export interface DeviceLinkRecord {
  device_id: string;
  com_object_ref_id: string;
  group_address_id: string;
  group_address: string;
  group_address_name: string;
  is_sending: boolean;
}

export interface ParameterEnumOption {
  id: string;
  text: string;
  value: string;
}

export type ParameterTypeKind =
  | {
      Number: {
        size_in_bit: number;
        signed: boolean;
        min_inclusive: number | null;
        max_inclusive: number | null;
      };
    }
  | {
      Float: {
        encoding: string | null;
        min_inclusive: string | null;
        max_inclusive: string | null;
      };
    }
  | {
      Restriction: {
        base: string | null;
        size_in_bit: number | null;
        enumerations: ParameterEnumOption[];
      };
    }
  | { Text: { size_in_bit: number | null } }
  | { IpAddress: { address_type: string | null } }
  | 'None'
  | { Other: string };

export interface EvaluatedParameter {
  param_ref_id: string;
  parameter_id: string;
  name: string;
  text: string;
  suffix_text?: string | null;
  value: string;
  access: string | null;
  kind: ParameterTypeKind;
  code_segment: string | null;
  offset: number | null;
  bit_offset: number | null;
}

export interface EvaluatedSeparator {
  id: string;
  text: string;
  ui_hint: string | null;
  after_param_ref_id: string | null;
}

export interface EvaluatedParameterBlock {
  id: string;
  name: string;
  text: string;
  parameters: EvaluatedParameter[];
  separators?: EvaluatedSeparator[];
}

export interface EvaluatedChannel {
  id: string;
  name: string;
  text: string;
  blocks: EvaluatedParameterBlock[];
}

export interface ComObjectFlags {
  communication: boolean;
  read: boolean;
  write: boolean;
  transmit: boolean;
  update: boolean;
  read_on_init: boolean;
}

export interface EvaluatedComObject {
  com_object_ref_id: string;
  com_object_id: string;
  number: number;
  name: string;
  text: string;
  function_text: string | null;
  object_size: string | null;
  datapoint_type: string | null;
  flags: ComObjectFlags;
}

export interface EvaluatedDeviceSchema {
  application_id: string;
  application_name: string;
  mask_version: string;
  channels: EvaluatedChannel[];
  active_com_objects: EvaluatedComObject[];
  resolved_values: Record<string, string>;
}

export type DownloadRecommendation = 'None' | 'Partial' | 'Full';

export interface ByteRangeDiff {
  offset: number;
  length: number;
}

export interface SegmentDiff {
  name: string;
  previous_sha256: string | null;
  next_sha256: string;
  changed_ranges: ByteRangeDiff[];
}

export interface ImageDiff {
  recommendation: DownloadRecommendation;
  segment_diffs: SegmentDiff[];
  table_diffs: SegmentDiff[];
}

export interface DeviceDiffResponse {
  device_id: string;
  application_id: string;
  overall_sha256: string;
  diff: ImageDiff;
}

export interface CommissioningJob {
  id: number;
  device_id: string;
  mode: string;
  status: string;
  progress_step: number;
  total_steps: number;
  message: string;
  error: string | null;
  created_at: string;
  updated_at: string;
}

export interface BusTelegram {
  source: string;
  destination: string;
  is_group: boolean;
  message_code: string;
  apci: string;
  payload_hex: string;
  raw_cemi_hex: string;
}

export type WsEvent =
  | { type: 'bus_telegram'; payload: BusTelegram }
  | { type: 'job_progress'; payload: CommissioningJob }
  | {
      type: 'gateway_status';
      payload: { connected: boolean; gateway: string | null };
    };

export interface BusMonitorStatus {
  running: boolean;
  gateway: string | null;
}

export interface GroupValueEvent {
  timestamp_ms: number;
  source: string;
  destination: string;
  apci: string;
  payload_hex: string;
}

export interface GroupAddressLinkUsage {
  device_id: string;
  individual_address: string;
  device_name: string;
  com_object_ref_id: string;
  is_sending: boolean;
}

export interface DeviceDescriptorProbeResponse {
  device_id: string;
  individual_address: string;
  gateway: string;
  actual_mask_version: string;
  expected_mask_version: string | null;
  matches: boolean | null;
}

export interface DeviceIdentifyResponse {
  device_id: string;
  individual_address: string;
  mask_version: string;
  blinks_completed: number;
}

export interface DeviceLiveReadResponse {
  device_id: string;
  individual_address: string;
  mask_version: string;
  schema: EvaluatedDeviceSchema;
  links: DeviceLinkRecord[];
  group_addresses_read: string[];
  parameters_synced: number;
  links_synced: number;
}

export interface ProgModeScanResponse {
  devices: string[];
}

export interface DeviceInfoResponse {
  individual_address: string;
  mask_version: string;
  serial_number_hex: string | null;
  manufacturer_id: string | null;
  order_info_hex: string | null;
  hardware_type_hex: string | null;
  program_version_hex: string | null;
  application_number: number | null;
  application_version: number | null;
  load_state_addr_table: string | null;
  load_state_assoc_table: string | null;
  load_state_app_program: string | null;
  run_state: string | null;
  programming_mode: boolean | null;
}

export interface LineScanDevice {
  individual_address: string;
  mask_version: string;
}

export interface LineScanResponse {
  area: number;
  line: number;
  start_device: number;
  end_device: number;
  scanned: number;
  found: LineScanDevice[];
}

export interface RestartDeviceResponse {
  pa: string;
  restarted: boolean;
}

export interface UnloadDeviceResponse {
  pa: string;
  mask_version: string;
  unloaded: boolean;
}

export interface UploadDeviceFromBusResponse {
  device: DeviceRecord;
  created: boolean;
  matched_product_name: string | null;
  device_info: DeviceInfoResponse;
  live_read: DeviceLiveReadResponse | null;
  warning: string | null;
}

export interface DcaAppRecord {
  app_id: string;
  name: string;
  assembly_name: string;
  is_64bit_compatible: boolean;
  target_application_ids: string[];
  bound_assemblies: string[];
  has_icon: boolean;
  archive_size: number;
  created_at: string;
}

export interface DeviceBinaryDataSummary {
  name: string;
  size: number;
  updated_at: string;
}

export interface DcaSessionInfo {
  session_id: string;
  device_id: string;
  app_id: string;
  host_connected: boolean;
}

export interface DeviceDcaInfo {
  device_id: string;
  application_program_id: string | null;
  matching_apps: DcaAppRecord[];
  binary_data: DeviceBinaryDataSummary[];
  active_sessions: DcaSessionInfo[];
}

export interface DcaUiNode {
  id: string;
  kind:
    | 'panel'
    | 'grid'
    | 'stack'
    | 'tabs'
    | 'group'
    | 'toolbar'
    | 'expander'
    | 'label'
    | 'badge'
    | 'textbox'
    | 'button'
    | 'checkbox'
    | 'combobox'
    | 'slider'
    | 'datagrid'
    | 'progressbar'
    | 'image'
    | 'divider';
  text?: string | null;
  value?: string | null;
  tooltip?: string | null;
  orientation?: 'horizontal' | 'vertical' | null;
  checked?: boolean | null;
  collapsed?: boolean | null;
  enabled?: boolean | null;
  visible?: boolean | null;
  progress?: number | null;
  indeterminate?: boolean | null;
  min?: number | null;
  max?: number | null;
  step?: number | null;
  numeric_value?: number | null;
  options?: string[] | null;
  columns?: string[] | null;
  rows?: string[][] | null;
  selected_index?: number | null;
  hide_tab_bar?: boolean | null;
  layout_mode?: 'canvas' | 'grid' | null;
  grid_columns?: number | null;
  canvas_width?: number | null;
  canvas_height?: number | null;
  x?: number | null;
  y?: number | null;
  width?: number | null;
  height?: number | null;
  grid_row?: number | null;
  grid_col?: number | null;
  grid_row_span?: number | null;
  grid_col_span?: number | null;
  image_src?: string | null;
  children?: DcaUiNode[] | null;
}

export interface DcaDialogRequest {
  dialog_id: string;
  title: string;
  message: string;
  buttons: string[];
  icon?: 'info' | 'question' | 'warning' | 'error';
}

export interface DcaModalWindow {
  window_id: string;
  title: string;
  root?: DcaUiNode | null;
}

export interface DcaFileDialogRequest {
  dialog_id: string;
  mode: 'open' | 'save' | 'folder';
  title: string;
  filter: string;
  default_ext: string;
  suggested_filename: string;
}

export interface FloorPlanRecord {
  id: string;
  project_id: number;
  name: string;
  mime_type: string;
  width: number | null;
  height: number | null;
  sort_order: number;
  created_at: string;
}

export interface FloorPlanPinRecord {
  floor_plan_id: string;
  device_id: string;
  x_norm: number;
  y_norm: number;
  label: string | null;
  color: string | null;
}
