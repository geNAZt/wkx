import type {
  ApiErrorBody,
  BusMonitorStatus,
  CatalogApplicationSummary,
  CatalogProduct,
  ComObjectFlags,
  CommissioningJob,
  DcaAppRecord,
  DcaSessionInfo,
  DeviceDcaInfo,
  DeviceDescriptorProbeResponse,
  DeviceIdentifyResponse,
  DeviceInfoResponse,
  DeviceDiffResponse,
  DeviceLinkRecord,
  DeviceLiveReadResponse,
  DeviceRecord,
  DiscoveredGateway,
  EvaluatedDeviceSchema,
  FloorPlanPinRecord,
  FloorPlanRecord,
  GroupAddressLinkUsage,
  GroupAddressRecord,
  GroupValueEvent,
  HealthResponse,
  KnxProdImportSummary,
  KnxProjImportSummary,
  LineScanResponse,
  MergeProjectsSummary,
  OnlineCatalogResponse,
  ProgModeScanResponse,
  ProjectSummary,
  ProjectTopology,
  RestartDeviceResponse,
  TunnelingCheckResult,
  UnloadDeviceResponse,
  UploadDeviceFromBusResponse,
  WsEvent,
} from './types';

export function appBasePath(): string {
  const path = window.location.pathname;
  if (path.endsWith('/')) return path;
  const slash = path.lastIndexOf('/');
  return slash >= 0 ? path.slice(0, slash + 1) : '/';
}

export function apiUrl(path: string): string {
  return `${appBasePath()}${path.replace(/^\/+/, '')}`;
}

export function wsUrl(path: string): string {
  const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${protocol}//${window.location.host}${apiUrl(path)}`;
}

async function parseError(response: Response): Promise<Error> {
  let message = `HTTP ${response.status}`;
  try {
    const errBody = (await response.json()) as Partial<ApiErrorBody>;
    if (errBody.error) {
      message = errBody.error;
    }
  } catch {
    // Ignore non-JSON error body
  }
  return new Error(message);
}

async function requestJson<T>(url: string, init?: RequestInit): Promise<T> {
  const response = await fetch(apiUrl(url), {
    headers: {
      'Content-Type': 'application/json',
      ...init?.headers,
    },
    ...init,
  });

  if (!response.ok) {
    throw await parseError(response);
  }

  return (await response.json()) as T;
}

async function requestMultipart<T>(url: string, formData: FormData): Promise<T> {
  const response = await fetch(apiUrl(url), {
    method: 'POST',
    body: formData,
  });

  if (!response.ok) {
    throw await parseError(response);
  }

  return (await response.json()) as T;
}

export function getHealth(): Promise<HealthResponse> {
  return requestJson<HealthResponse>('/api/v1/health');
}

export function discoverGateways(timeoutMs = 2000): Promise<DiscoveredGateway[]> {
  return requestJson<DiscoveredGateway[]>('/api/v1/knx/discover', {
    method: 'POST',
    body: JSON.stringify({ timeout_ms: timeoutMs }),
  });
}

export function testGatewayConnection(
  endpoint: string,
  timeoutMs = 3000,
): Promise<TunnelingCheckResult> {
  return requestJson<TunnelingCheckResult>('/api/v1/knx/test-connection', {
    method: 'POST',
    body: JSON.stringify({ endpoint, timeout_ms: timeoutMs }),
  });
}

export function listCatalogProducts(): Promise<CatalogProduct[]> {
  return requestJson<CatalogProduct[]>('/api/v1/catalog/products');
}

export function listCatalogApplications(opts?: {
  manufacturer_id?: string;
  application_number?: number;
}): Promise<CatalogApplicationSummary[]> {
  const params = new URLSearchParams();
  if (opts?.manufacturer_id && opts.manufacturer_id.trim().length > 0) {
    params.set('manufacturer_id', opts.manufacturer_id.trim());
  }
  if (opts?.application_number !== undefined) {
    params.set('application_number', String(opts.application_number));
  }
  const qs = params.toString();
  return requestJson<CatalogApplicationSummary[]>(
    `/api/v1/catalog/applications${qs ? `?${qs}` : ''}`,
  );
}

export function searchOnlineCatalog(opts?: {
  q?: string;
  source?: string;
  refresh?: boolean;
}): Promise<OnlineCatalogResponse> {
  const params = new URLSearchParams();
  if (opts?.q && opts.q.trim().length > 0) {
    params.set('q', opts.q.trim());
  }
  if (opts?.source && opts.source.trim().length > 0) {
    params.set('source', opts.source.trim());
  }
  if (opts?.refresh) {
    params.set('refresh', 'true');
  }
  const qs = params.toString();
  return requestJson<OnlineCatalogResponse>(
    `/api/v1/catalog/online${qs ? `?${qs}` : ''}`,
  );
}

export function importCatalogFromUrl(
  url: string,
): Promise<KnxProdImportSummary> {
  return requestJson<KnxProdImportSummary>('/api/v1/catalog/online/import', {
    method: 'POST',
    body: JSON.stringify({ url }),
  });
}

const CATALOG_CHUNK_THRESHOLD_BYTES = 4 * 1024 * 1024;
const CATALOG_CHUNK_SIZE_BYTES = 4 * 1024 * 1024;

export interface CatalogUploadProgress {
  loaded: number;
  total: number;
  phase: 'uploading' | 'importing';
}

export async function importKnxProd(
  file: File,
  opts?: {
    password?: string;
    onProgress?: (info: CatalogUploadProgress) => void;
  },
): Promise<KnxProdImportSummary> {
  const password = opts?.password?.trim();
  if (file.size <= CATALOG_CHUNK_THRESHOLD_BYTES) {
    opts?.onProgress?.({ loaded: 0, total: file.size, phase: 'uploading' });
    const form = new FormData();
    form.append('file', file);
    if (password && password.length > 0) {
      form.append('password', password);
    }
    opts?.onProgress?.({ loaded: file.size, total: file.size, phase: 'importing' });
    return requestMultipart<KnxProdImportSummary>('/api/v1/catalog/import', form);
  }

  const { upload_id } = await requestJson<{ upload_id: string }>(
    '/api/v1/catalog/import/init',
    { method: 'POST' },
  );

  for (let offset = 0; offset < file.size; offset += CATALOG_CHUNK_SIZE_BYTES) {
    const end = Math.min(offset + CATALOG_CHUNK_SIZE_BYTES, file.size);
    const chunk = file.slice(offset, end);
    const resp = await fetch(
      apiUrl(`/api/v1/catalog/import/chunk/${encodeURIComponent(upload_id)}`),
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/octet-stream' },
        body: chunk,
      },
    );
    if (!resp.ok) {
      throw await parseError(resp);
    }
    opts?.onProgress?.({ loaded: end, total: file.size, phase: 'uploading' });
  }

  opts?.onProgress?.({ loaded: file.size, total: file.size, phase: 'importing' });
  return requestJson<KnxProdImportSummary>(
    `/api/v1/catalog/import/finish/${encodeURIComponent(upload_id)}`,
    {
      method: 'POST',
      body: JSON.stringify(password ? { password } : {}),
    },
  );
}

export function listProjects(): Promise<ProjectSummary[]> {
  return requestJson<ProjectSummary[]>('/api/v1/projects');
}

export function importKnxProj(
  file: File,
  password?: string,
): Promise<KnxProjImportSummary> {
  const form = new FormData();
  form.append('file', file);
  if (password && password.trim().length > 0) {
    form.append('password', password.trim());
  }
  return requestMultipart<KnxProjImportSummary>('/api/v1/projects/import', form);
}

export function setGateway(
  gateway: string | null,
): Promise<{ configured_gateway: string | null }> {
  return requestJson<{ configured_gateway: string | null }>(
    '/api/v1/knx/gateway',
    {
      method: 'PUT',
      body: JSON.stringify({ gateway }),
    },
  );
}

export function createProject(name: string): Promise<ProjectSummary> {
  return requestJson<ProjectSummary>('/api/v1/projects', {
    method: 'POST',
    body: JSON.stringify({ name }),
  });
}

export function mergeProjects(
  name: string,
  sourceProjectIds: number[],
  deleteSources = false,
): Promise<MergeProjectsSummary> {
  return requestJson<MergeProjectsSummary>('/api/v1/projects/merge', {
    method: 'POST',
    body: JSON.stringify({
      name,
      source_project_ids: sourceProjectIds,
      delete_sources: deleteSources,
    }),
  });
}

export function getProjectTopology(
  projectId: number,
): Promise<ProjectTopology> {
  return requestJson<ProjectTopology>(
    `/api/v1/projects/${projectId}/topology`,
  );
}

export function projectExportKnxprojUrl(projectId: number): string {
  return apiUrl(`/api/v1/projects/${projectId}/export/knxproj`);
}

export function createDevice(
  projectId: number,
  input: {
    line_id: string;
    individual_address: string;
    name: string;
    description?: string;
    product_ref_id?: string;
  },
): Promise<DeviceRecord> {
  return requestJson<DeviceRecord>(`/api/v1/projects/${projectId}/devices`, {
    method: 'POST',
    body: JSON.stringify(input),
  });
}

export function updateDevice(
  deviceId: string,
  input: {
    individual_address?: string;
    name?: string;
    description?: string;
    product_ref_id?: string;
    application_program_id?: string;
  },
): Promise<DeviceRecord> {
  return requestJson<DeviceRecord>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}`,
    {
      method: 'PATCH',
      body: JSON.stringify(input),
    },
  );
}

export async function deleteDevice(deviceId: string): Promise<void> {
  const response = await fetch(
    apiUrl(`/api/v1/devices/${encodeURIComponent(deviceId)}`),
    {
      method: 'DELETE',
    },
  );
  if (!response.ok) {
    throw await parseError(response);
  }
}

export function getDeviceSchema(
  deviceId: string,
): Promise<EvaluatedDeviceSchema> {
  return requestJson<EvaluatedDeviceSchema>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/schema`,
  );
}

export function patchDeviceParameters(
  deviceId: string,
  parameters: Record<string, string>,
): Promise<EvaluatedDeviceSchema> {
  return requestJson<EvaluatedDeviceSchema>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/parameters`,
    {
      method: 'PATCH',
      body: JSON.stringify({ parameters }),
    },
  );
}

export function getDeviceDiff(deviceId: string): Promise<DeviceDiffResponse> {
  return requestJson<DeviceDiffResponse>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/diff`,
  );
}

export function listGroupAddresses(
  projectId: number,
): Promise<GroupAddressRecord[]> {
  return requestJson<GroupAddressRecord[]>(
    `/api/v1/projects/${projectId}/group-addresses`,
  );
}

export function createGroupAddress(
  projectId: number,
  input: {
    address: string;
    name: string;
    datapoint_type?: string;
    description?: string;
  },
): Promise<GroupAddressRecord> {
  return requestJson<GroupAddressRecord>(
    `/api/v1/projects/${projectId}/group-addresses`,
    {
      method: 'POST',
      body: JSON.stringify(input),
    },
  );
}

export function listDeviceLinks(
  deviceId: string,
): Promise<DeviceLinkRecord[]> {
  return requestJson<DeviceLinkRecord[]>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/links`,
  );
}

export function setDeviceLink(
  deviceId: string,
  comObjectRefId: string,
  groupAddressId: string,
  isSending: boolean,
): Promise<DeviceLinkRecord[]> {
  return requestJson<DeviceLinkRecord[]>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/links`,
    {
      method: 'PUT',
      body: JSON.stringify({
        com_object_ref_id: comObjectRefId,
        group_address_id: groupAddressId,
        is_sending: isSending,
      }),
    },
  );
}

export function deleteDeviceLink(
  deviceId: string,
  comObjectRefId: string,
  groupAddressId: string,
): Promise<DeviceLinkRecord[]> {
  return requestJson<DeviceLinkRecord[]>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/links`,
    {
      method: 'DELETE',
      body: JSON.stringify({
        com_object_ref_id: comObjectRefId,
        group_address_id: groupAddressId,
        is_sending: false,
      }),
    },
  );
}

export function setDeviceComObjectFlags(
  deviceId: string,
  comObjectRefId: string,
  flags: Partial<ComObjectFlags>,
): Promise<EvaluatedDeviceSchema> {
  return requestJson<EvaluatedDeviceSchema>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/com-object-flags`,
    {
      method: 'PUT',
      body: JSON.stringify({
        com_object_ref_id: comObjectRefId,
        ...flags,
      }),
    },
  );
}

export function resetDeviceComObjectFlags(
  deviceId: string,
  comObjectRefId: string,
): Promise<EvaluatedDeviceSchema> {
  return requestJson<EvaluatedDeviceSchema>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/com-object-flags`,
    {
      method: 'DELETE',
      body: JSON.stringify({
        com_object_ref_id: comObjectRefId,
      }),
    },
  );
}

export function commissionDevice(
  deviceId: string,
  mode: 'pa' | 'partial' | 'full',
  gateway?: string,
): Promise<CommissioningJob> {
  return requestJson<CommissioningJob>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/commission`,
    {
      method: 'POST',
      body: JSON.stringify({ mode, gateway }),
    },
  );
}

export function probeDeviceDescriptor(
  deviceId: string,
  gateway?: string,
): Promise<DeviceDescriptorProbeResponse> {
  return requestJson<DeviceDescriptorProbeResponse>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/read-descriptor`,
    {
      method: 'POST',
      body: JSON.stringify({ gateway }),
    },
  );
}

export function readDeviceLive(
  deviceId: string,
  gateway?: string,
): Promise<DeviceLiveReadResponse> {
  return requestJson<DeviceLiveReadResponse>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/read-live`,
    {
      method: 'POST',
      body: JSON.stringify({ gateway }),
    },
  );
}

export function identifyDevice(
  deviceId: string,
  gateway?: string,
  blinks = 5,
): Promise<DeviceIdentifyResponse> {
  return requestJson<DeviceIdentifyResponse>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/identify`,
    {
      method: 'POST',
      body: JSON.stringify({ gateway, blinks }),
    },
  );
}

export function listJobs(): Promise<CommissioningJob[]> {
  return requestJson<CommissioningJob[]>('/api/v1/jobs');
}

export function getJob(jobId: number): Promise<CommissioningJob> {
  return requestJson<CommissioningJob>(`/api/v1/jobs/${jobId}`);
}

export function connectEventStream(
  onEvent: (event: WsEvent) => void,
  onStatusChange?: (open: boolean) => void,
): () => void {
  const url = wsUrl('/ws');
  let ws: WebSocket | null = null;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  let disposed = false;
  let backoffMs = 1000;

  function connect() {
    if (disposed) return;
    ws = new WebSocket(url);
    ws.onopen = () => {
      backoffMs = 1000;
      onStatusChange?.(true);
    };
    ws.onmessage = (msg) => {
      try {
        const parsed = JSON.parse(String(msg.data)) as WsEvent;
        onEvent(parsed);
      } catch {
        // Ignore malformed WS message
      }
    };
    ws.onclose = () => {
      onStatusChange?.(false);
      if (disposed) return;
      const delay = backoffMs;
      backoffMs = backoffMs === 1000 ? 2000 : 5000;
      reconnectTimer = setTimeout(connect, delay);
    };
  }

  connect();

  return () => {
    disposed = true;
    if (reconnectTimer !== null) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    ws?.close();
  };
}

export function getBusMonitorStatus(): Promise<BusMonitorStatus> {
  return requestJson<BusMonitorStatus>('/api/v1/knx/monitor/status');
}

export function startBusMonitor(gateway?: string): Promise<BusMonitorStatus> {
  return requestJson<BusMonitorStatus>('/api/v1/knx/monitor/start', {
    method: 'POST',
    body: JSON.stringify(gateway ? { gateway } : {}),
  });
}

export function stopBusMonitor(): Promise<BusMonitorStatus> {
  return requestJson<BusMonitorStatus>('/api/v1/knx/monitor/stop', {
    method: 'POST',
  });
}

export function getLatestGroupValues(): Promise<Record<string, GroupValueEvent>> {
  return requestJson<Record<string, GroupValueEvent>>('/api/v1/knx/group-values');
}

export function getGroupValueHistory(address: string): Promise<GroupValueEvent[]> {
  return requestJson<GroupValueEvent[]>(
    `/api/v1/knx/group-values/history?address=${encodeURIComponent(address)}`,
  );
}

export function readGroupValue(
  address: string,
  gateway?: string,
): Promise<GroupValueEvent | null> {
  return requestJson<GroupValueEvent | null>('/api/v1/knx/group-read', {
    method: 'POST',
    body: JSON.stringify(gateway ? { address, gateway } : { address }),
  });
}

export function writeGroupValue(
  address: string,
  payloadHex: string,
  isShort?: boolean,
  gateway?: string,
): Promise<GroupValueEvent> {
  return requestJson<GroupValueEvent>('/api/v1/knx/group-write', {
    method: 'POST',
    body: JSON.stringify({
      address,
      payload_hex: payloadHex,
      is_short: isShort,
      gateway,
    }),
  });
}

export function listProjectGroupAddressUsages(
  projectId: number,
): Promise<Record<string, GroupAddressLinkUsage[]>> {
  return requestJson<Record<string, GroupAddressLinkUsage[]>>(
    `/api/v1/projects/${projectId}/group-address-usages`,
  );
}

export function scanProgrammingMode(
  gateway?: string,
  timeoutMs = 2000,
): Promise<ProgModeScanResponse> {
  return requestJson<ProgModeScanResponse>('/api/v1/knx/diagnostics/prog-mode', {
    method: 'POST',
    body: JSON.stringify({ gateway, timeout_ms: timeoutMs }),
  });
}

export function readDeviceInfo(
  pa: string,
  gateway?: string,
): Promise<DeviceInfoResponse> {
  return requestJson<DeviceInfoResponse>('/api/v1/knx/diagnostics/device-info', {
    method: 'POST',
    body: JSON.stringify({ pa, gateway }),
  });
}

export function scanLine(opts: {
  area: number;
  line: number;
  start_device?: number;
  end_device?: number;
  timeout_ms?: number;
  gateway?: string;
}): Promise<LineScanResponse> {
  return requestJson<LineScanResponse>('/api/v1/knx/diagnostics/line-scan', {
    method: 'POST',
    body: JSON.stringify(opts),
  });
}

export function restartBusDevice(
  pa: string,
  gateway?: string,
): Promise<RestartDeviceResponse> {
  return requestJson<RestartDeviceResponse>('/api/v1/knx/diagnostics/restart', {
    method: 'POST',
    body: JSON.stringify({ pa, gateway }),
  });
}

export function unloadBusDevice(
  pa: string,
  gateway?: string,
): Promise<UnloadDeviceResponse> {
  return requestJson<UnloadDeviceResponse>('/api/v1/knx/diagnostics/unload', {
    method: 'POST',
    body: JSON.stringify({ pa, gateway }),
  });
}

export function uploadDeviceFromBus(
  projectId: number,
  pa: string,
  gateway?: string,
): Promise<UploadDeviceFromBusResponse> {
  return requestJson<UploadDeviceFromBusResponse>(
    `/api/v1/projects/${projectId}/devices/upload-from-bus`,
    {
      method: 'POST',
      body: JSON.stringify({ pa, gateway }),
    },
  );
}

export function commissionBatch(
  projectId: number,
  deviceIds: string[],
  mode: 'partial' | 'full',
  gateway?: string,
): Promise<CommissioningJob[]> {
  return requestJson<CommissioningJob[]>(
    `/api/v1/projects/${projectId}/commission-batch`,
    {
      method: 'POST',
      body: JSON.stringify({ device_ids: deviceIds, mode, gateway }),
    },
  );
}

export function listFloorPlans(projectId: number): Promise<FloorPlanRecord[]> {
  return requestJson<FloorPlanRecord[]>(`/api/v1/projects/${projectId}/floor-plans`);
}

export function uploadFloorPlan(
  projectId: number,
  file: File,
  opts?: { name?: string; width?: number; height?: number },
): Promise<FloorPlanRecord> {
  const form = new FormData();
  form.append('file', file);
  if (opts?.name) form.append('name', opts.name);
  if (opts?.width) form.append('width', String(opts.width));
  if (opts?.height) form.append('height', String(opts.height));
  return requestMultipart<FloorPlanRecord>(
    `/api/v1/projects/${projectId}/floor-plans`,
    form,
  );
}

export function floorPlanImageUrl(floorPlanId: string): string {
  return apiUrl(`/api/v1/floor-plans/${encodeURIComponent(floorPlanId)}/image`);
}

export function renameFloorPlan(
  floorPlanId: string,
  name: string,
): Promise<FloorPlanRecord> {
  return requestJson<FloorPlanRecord>(
    `/api/v1/floor-plans/${encodeURIComponent(floorPlanId)}`,
    {
      method: 'PATCH',
      body: JSON.stringify({ name }),
    },
  );
}

export async function deleteFloorPlan(floorPlanId: string): Promise<void> {
  const response = await fetch(
    apiUrl(`/api/v1/floor-plans/${encodeURIComponent(floorPlanId)}`),
    {
      method: 'DELETE',
    },
  );
  if (!response.ok) {
    throw await parseError(response);
  }
}

export function listFloorPlanPins(floorPlanId: string): Promise<FloorPlanPinRecord[]> {
  return requestJson<FloorPlanPinRecord[]>(
    `/api/v1/floor-plans/${encodeURIComponent(floorPlanId)}/pins`,
  );
}

export function upsertFloorPlanPin(
  floorPlanId: string,
  pin: {
    device_id: string;
    x_norm: number;
    y_norm: number;
    label?: string | null;
    color?: string | null;
  },
): Promise<FloorPlanPinRecord> {
  return requestJson<FloorPlanPinRecord>(
    `/api/v1/floor-plans/${encodeURIComponent(floorPlanId)}/pins`,
    {
      method: 'PUT',
      body: JSON.stringify(pin),
    },
  );
}

export async function deleteFloorPlanPin(
  floorPlanId: string,
  deviceId: string,
): Promise<void> {
  const response = await fetch(
    apiUrl(
      `/api/v1/floor-plans/${encodeURIComponent(floorPlanId)}/pins/${encodeURIComponent(deviceId)}`,
    ),
    { method: 'DELETE' },
  );
  if (!response.ok) {
    throw await parseError(response);
  }
}

export function listDcaApps(): Promise<DcaAppRecord[]> {
  return requestJson<DcaAppRecord[]>('/api/v1/dca');
}

export function importDcaApp(file: File): Promise<DcaAppRecord> {
  const form = new FormData();
  form.append('file', file);
  return requestMultipart<DcaAppRecord>('/api/v1/dca/import', form);
}

export async function deleteDcaApp(appId: string): Promise<void> {
  const response = await fetch(
    apiUrl(`/api/v1/dca/${encodeURIComponent(appId)}`),
    {
      method: 'DELETE',
    },
  );
  if (!response.ok) {
    throw await parseError(response);
  }
}

export function dcaAppIconUrl(appId: string): string {
  return apiUrl(`/api/v1/dca/${encodeURIComponent(appId)}/icon`);
}

export function getDeviceDcaInfo(deviceId: string): Promise<DeviceDcaInfo> {
  return requestJson<DeviceDcaInfo>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/dca`,
  );
}

export function createDcaSession(
  deviceId: string,
  appId: string,
): Promise<DcaSessionInfo> {
  return requestJson<DcaSessionInfo>(
    `/api/v1/devices/${encodeURIComponent(deviceId)}/dca/session`,
    {
      method: 'POST',
      body: JSON.stringify({ app_id: appId }),
    },
  );
}
