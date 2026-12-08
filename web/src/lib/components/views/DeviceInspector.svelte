<script lang="ts">
  import {
    dcaAppIconUrl,
    deleteDevice,
    deleteDeviceLink,
    getBusMonitorStatus,
    getDeviceDcaInfo,
    getDeviceDiff,
    getDeviceSchema,
    getLatestGroupValues,
    identifyDevice,
    listCatalogApplications,
    listDeviceLinks,
    patchDeviceParameters,
    readDeviceLive,
    readGroupValue,
    resetDeviceComObjectFlags,
    setDeviceComObjectFlags,
    setDeviceLink,
    startBusMonitor,
    updateDevice,
  } from '../../api/client';
  import type {
    CatalogApplicationSummary,
    ComObjectFlags,
    CommissioningJob,
    DeviceDcaInfo,
    DeviceDiffResponse,
    DeviceLinkRecord,
    DeviceRecord,
    EvaluatedComObject,
    EvaluatedDeviceSchema,
    EvaluatedParameter,
    EvaluatedParameterBlock,
    EvaluatedSeparator,
    GroupAddressRecord,
    GroupValueEvent,
  } from '../../api/types';
  import type { TimestampedTelegram } from '../../types/ui';
  import { formatDptValue } from '../../utils/dpt';
  import CollapsiblePane from '../ui/CollapsiblePane.svelte';
  import Icon from '../ui/Icon.svelte';
  import CommissionWizardModal from '../wizards/CommissionWizardModal.svelte';
  import GroupAddressHistoryModal from '../wizards/GroupAddressHistoryModal.svelte';

  interface Props {
    device: DeviceRecord;
    productName: string | null;
    groupAddresses: GroupAddressRecord[];
    configuredGateway: string | null;
    jobs: CommissioningJob[];
    telegrams: TimestampedTelegram[];
    onOpenGatewayWizard: () => void;
    onCommissionStarted: (job: CommissioningJob) => void;
    onGroupAddressesChanged?: () => void;
    onTopologyChanged?: () => void;
    onDeviceDeleted?: (deviceId: string) => void;
  }

  type InspectorTab = 'parameters' | 'comobjects' | 'dca';

  let {
    device,
    productName,
    groupAddresses,
    configuredGateway,
    jobs,
    telegrams,
    onOpenGatewayWizard,
    onCommissionStarted,
    onGroupAddressesChanged = undefined,
    onTopologyChanged = undefined,
    onDeviceDeleted = undefined,
  }: Props = $props();

  let subtab = $state<InspectorTab>('parameters');
  let schema = $state.raw<EvaluatedDeviceSchema | null>(null);
  let links = $state.raw<DeviceLinkRecord[]>([]);

  let loadingSchema = $state(false);
  let savingParams = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  let activeChannelId = $state<string | null>(null);
  let paramFilter = $state('');
  let showAdvanced = $state(false);
  let dirtyValues = $state<Record<string, string>>({});
  let commissionWizardOpen = $state(false);
  let commissionMode = $state<'partial' | 'full' | 'pa'>('partial');
  let deviceDiff = $state.raw<DeviceDiffResponse | null>(null);
  let dcaInfo = $state.raw<DeviceDcaInfo | null>(null);
  let dcaPopupBlocked = $state(false);
  let readingLive = $state(false);
  let identifying = $state(false);
  let deletingDevice = $state(false);
  let liveSyncStatus = $state<'idle' | 'synced' | 'offline'>('idle');
  let liveSyncError = $state<string | null>(null);

  // Application version switcher modal state
  let appSwitchOpen = $state(false);
  let catalogApps = $state.raw<CatalogApplicationSummary[]>([]);
  let loadingApps = $state(false);
  let appSwitchSearch = $state('');
  let selectedAppId = $state<string | null>(null);
  let switchingApp = $state(false);
  let appSwitchError = $state<string | null>(null);

  // Quick-link & drag-drop state
  let gaTrayOpen = $state(false);
  let gaSearch = $state('');
  let dragOverComObjectId = $state<string | null>(null);
  let pendingGaByCo = $state<Record<string, string>>({});
  let latestGroupValues = $state<Record<string, GroupValueEvent>>({});
  let readingGa = $state<Record<string, boolean>>({});
  let lastTelegramSeq = 0;
  let historyModal = $state<{
    address: string;
    name: string;
    dpt: string | null;
    objectSize: string | null;
  } | null>(null);

  const currentDeviceId = $derived(device.id);
  let loadedDeviceId: string | null = null;
  let lastSyncedJobId: number | null = null;

  $effect(() => {
    const devId = currentDeviceId;
    if (devId === loadedDeviceId) return;
    loadedDeviceId = devId;
    lastSyncedJobId = null;
    subtab = 'parameters';
    dirtyValues = {};
    deviceDiff = null;
    dcaInfo = null;
    dcaPopupBlocked = false;
    readingLive = false;
    identifying = false;
    deletingDevice = false;
    liveSyncStatus = 'idle';
    liveSyncError = null;
    appSwitchOpen = false;
    appSwitchError = null;
    error = null;
    notice = null;
    activeChannelId = null;
    void loadDeviceDetails(devId);
  });

  $effect(() => {
    if (typeof window === 'undefined') return;
    const onMessage = (ev: MessageEvent) => {
      if (ev.origin !== window.location.origin || !ev.data || typeof ev.data !== 'object') return;
      const msg = ev.data as { type?: string; deviceId?: string };
      if (msg.deviceId !== device.id) return;
      if (msg.type === 'wkx_dca_binary_changed') {
        void refreshDcaInfo(device.id);
      }
    };
    window.addEventListener('message', onMessage);
    return () => {
      window.removeEventListener('message', onMessage);
    };
  });

  function openDcaPopout(appId: string) {
    if (typeof window === 'undefined') return;
    const label = device.individual_address
      ? `${device.individual_address} · ${device.name}`
      : device.name || device.id;
    const qs = new URLSearchParams({
      dca_window: '1',
      device: device.id,
      app: appId,
      label,
    });
    const url = `/?${qs.toString()}`;
    const win = window.open(
      url,
      `wkx-dca-${device.id}-${appId}`,
      'width=1200,height=820,resizable=yes,scrollbars=yes',
    );
    if (win) {
      dcaPopupBlocked = false;
      win.focus();
    } else {
      dcaPopupBlocked = true;
    }
  }

  $effect(() => {
    if (subtab !== 'comobjects') return;
    void loadGroupValuesAndMonitor();
  });

  $effect(() => {
    const list = telegrams;
    if (list.length === 0) return;
    const newestSeq = list[0].seqId;
    if (newestSeq <= lastTelegramSeq) return;
    const updates: Record<string, GroupValueEvent> = {};
    for (const entry of list) {
      if (entry.seqId <= lastTelegramSeq) break;
      const t = entry.telegram;
      if (
        t.is_group &&
        t.message_code === 'L_Data.ind' &&
        (t.apci === 'GroupValueWrite' || t.apci === 'GroupValueResponse') &&
        t.payload_hex.length > 0 &&
        !(t.destination in updates)
      ) {
        updates[t.destination] = {
          timestamp_ms: entry.receivedAtMs,
          source: t.source,
          destination: t.destination,
          apci: t.apci,
          payload_hex: t.payload_hex,
        };
      }
    }
    lastTelegramSeq = newestSeq;
    if (Object.keys(updates).length > 0) {
      latestGroupValues = { ...latestGroupValues, ...updates };
    }
  });

  async function loadGroupValuesAndMonitor() {
    try {
      const values = await getLatestGroupValues();
      latestGroupValues = { ...values, ...latestGroupValues };
    } catch {
      // Ignore transient error loading group values
    }
    if (configuredGateway) {
      try {
        const status = await getBusMonitorStatus();
        if (!status.running) {
          await startBusMonitor(configuredGateway);
        }
      } catch {
        // Ignore if gateway already occupied or unavailable
      }
    }
  }

  async function readLinkedGroupValues(coLinks: DeviceLinkRecord[]) {
    if (!configuredGateway || coLinks.length === 0) return;
    const uniqueAddrs = [...new Set(coLinks.map((l) => l.group_address))];
    const nextBusy = { ...readingGa };
    for (const addr of uniqueAddrs) nextBusy[addr] = true;
    readingGa = nextBusy;
    try {
      for (const addr of uniqueAddrs) {
        const ev = await readGroupValue(addr, configuredGateway);
        if (ev) {
          latestGroupValues = { ...latestGroupValues, [addr]: ev };
        }
      }
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      const done = { ...readingGa };
      for (const addr of uniqueAddrs) delete done[addr];
      readingGa = done;
    }
  }

  async function refreshDiff(deviceId: string) {
    try {
      const loadedDiff = await getDeviceDiff(deviceId);
      if (device.id !== deviceId) return;
      deviceDiff = loadedDiff;
    } catch {
      if (device.id !== deviceId) return;
      deviceDiff = null;
    }
  }

  async function syncFromDevice(
    deviceId: string,
    options?: { force?: boolean; showNotice?: boolean },
  ) {
    if (!configuredGateway || !device.application_program_id) return;
    readingLive = true;
    liveSyncError = null;
    if (options?.showNotice) {
      error = null;
      notice = null;
    }
    try {
      const res = await readDeviceLive(deviceId, configuredGateway);
      if (device.id !== deviceId) return;
      if (options?.force) {
        dirtyValues = {};
      }
      if (options?.force || dirtyCount === 0) {
        schema = res.schema;
        links = res.links;
        if (res.schema.channels.length > 0 && !activeChannelId) {
          activeChannelId = res.schema.channels[0].id;
        }
      }
      liveSyncStatus = 'synced';
      if (options?.showNotice) {
        notice = `Uploaded from device ${res.individual_address} into database: ${res.parameters_synced} parameter(s), ${res.links_synced} link(s), ${res.group_addresses_read.length} group address(es).`;
      }
      void refreshDiff(deviceId);
      onGroupAddressesChanged?.();
      onTopologyChanged?.();
    } catch (err) {
      if (device.id !== deviceId) return;
      liveSyncStatus = 'offline';
      liveSyncError = err instanceof Error ? err.message : String(err);
      if (options?.showNotice) {
        error = liveSyncError;
      }
    } finally {
      if (device.id === deviceId) {
        readingLive = false;
      }
    }
  }

  async function handleUploadFromDevice() {
    if (readingLive || !configuredGateway || !device.application_program_id) return;
    if (dirtyCount > 0) {
      const confirmed = window.confirm(
        `Discard ${dirtyCount} unsaved edit(s) and upload live data from ${device.individual_address} into the database?`,
      );
      if (!confirmed) return;
    }
    await syncFromDevice(device.id, { force: true, showNotice: true });
  }

  async function handleIdentifyDevice() {
    if (identifying || readingLive || !configuredGateway) return;
    const deviceId = device.id;
    identifying = true;
    error = null;
    notice = null;
    try {
      const res = await identifyDevice(deviceId, configuredGateway, 5);
      if (device.id !== deviceId) return;
      notice = `Blinked programming LED on ${res.individual_address} (${res.blinks_completed}x).`;
    } catch (err) {
      if (device.id !== deviceId) return;
      error = err instanceof Error ? err.message : String(err);
    } finally {
      if (device.id === deviceId) {
        identifying = false;
      }
    }
  }

  async function refreshDcaInfo(deviceId: string) {
    try {
      const loaded = await getDeviceDcaInfo(deviceId);
      if (device.id !== deviceId) return;
      dcaInfo = loaded;
    } catch {
      if (device.id !== deviceId) return;
      dcaInfo = null;
    }
  }

  async function loadDeviceDetails(deviceId: string) {
    loadingSchema = true;
    error = null;
    try {
      const [loadedSchema, loadedLinks] = await Promise.all([
        getDeviceSchema(deviceId),
        listDeviceLinks(deviceId),
      ]);
      if (device.id !== deviceId) return;
      schema = loadedSchema;
      links = loadedLinks;
      if (loadedSchema.channels.length > 0 && !activeChannelId) {
        activeChannelId = loadedSchema.channels[0].id;
      }
      void refreshDiff(deviceId);
      void refreshDcaInfo(deviceId);
      if (configuredGateway && device.application_program_id) {
        void syncFromDevice(deviceId);
      }
    } catch (err) {
      if (device.id !== deviceId) return;
      schema = null;
      links = [];
      error = err instanceof Error ? err.message : String(err);
    } finally {
      if (device.id === deviceId) {
        loadingSchema = false;
      }
    }
  }

  const displayTitle = $derived(
    (device.name && device.name.trim()) ||
      productName ||
      schema?.application_name ||
      device.individual_address,
  );

  const dirtyCount = $derived(Object.keys(dirtyValues).length);

  const savedDiffCount = $derived.by(() => {
    if (!deviceDiff || deviceDiff.diff.recommendation === 'None') return 0;
    const sum =
      deviceDiff.diff.segment_diffs.reduce((acc, s) => acc + s.changed_ranges.length, 0) +
      deviceDiff.diff.table_diffs.reduce((acc, t) => acc + t.changed_ranges.length, 0);
    return sum > 0 ? sum : 1;
  });

  const pendingChangesCount = $derived(dirtyCount + savedDiffCount);

  const isSynced = $derived(
    device.application_program_loaded &&
      device.communication_part_loaded &&
      device.parameters_loaded &&
      pendingChangesCount === 0,
  );

  const lastCompletedJobId = $derived(
    jobs.find((j) => j.device_id === device.id && j.status === 'completed')?.id ?? null,
  );

  $effect(() => {
    const completedId = lastCompletedJobId;
    const devId = currentDeviceId;
    if (completedId !== null && completedId !== lastSyncedJobId) {
      lastSyncedJobId = completedId;
      void refreshDiff(devId);
      onTopologyChanged?.();
    }
  });

  const selectedChannel = $derived.by(() => {
    if (!schema || schema.channels.length === 0) return null;
    return schema.channels.find((c) => c.id === activeChannelId) ?? schema.channels[0];
  });

  interface BlockView {
    block: EvaluatedParameterBlock;
    params: EvaluatedParameter[];
    leadingSeparators: EvaluatedSeparator[];
    trailingSeparatorsByParam: Record<string, EvaluatedSeparator[]>;
  }

  const visibleBlocks = $derived.by((): BlockView[] => {
    if (!selectedChannel) return [];
    const q = paramFilter.trim().toLowerCase();
    const out: BlockView[] = [];

    for (const block of selectedChannel.blocks) {
      const visibleSet = new Set<string>();
      const visibleParams: EvaluatedParameter[] = [];
      const nearestVisibleForParam = new Map<string, string | null>();
      let lastVisible: string | null = null;

      for (const p of block.parameters) {
        const isInternal = p.access === 'None';
        const matchesFilter =
          !q ||
          (p.text || p.name).toLowerCase().includes(q) ||
          p.param_ref_id.toLowerCase().includes(q) ||
          p.parameter_id.toLowerCase().includes(q);
        const visible = (!isInternal || showAdvanced) && matchesFilter;
        if (visible) {
          visibleSet.add(p.param_ref_id);
          visibleParams.push(p);
          lastVisible = p.param_ref_id;
        }
        nearestVisibleForParam.set(p.param_ref_id, lastVisible);
      }

      const leadingSeparators: EvaluatedSeparator[] = [];
      const trailingSeparatorsByParam: Record<string, EvaluatedSeparator[]> = {};
      for (const sep of block.separators ?? []) {
        if (q && !sep.text.toLowerCase().includes(q)) continue;
        const anchor = sep.after_param_ref_id
          ? (nearestVisibleForParam.get(sep.after_param_ref_id) ?? null)
          : null;
        if (anchor && visibleSet.has(anchor)) {
          (trailingSeparatorsByParam[anchor] ??= []).push(sep);
        } else {
          leadingSeparators.push(sep);
        }
      }

      if (visibleParams.length > 0 || leadingSeparators.length > 0) {
        out.push({
          block,
          params: visibleParams,
          leadingSeparators,
          trailingSeparatorsByParam,
        });
      }
    }

    return out;
  });

  const filteredGaTray = $derived.by(() => {
    const q = gaSearch.trim().toLowerCase();
    if (!q) return groupAddresses;
    return groupAddresses.filter(
      (ga) =>
        ga.address.toLowerCase().includes(q) ||
        ga.name.toLowerCase().includes(q) ||
        (ga.datapoint_type?.toLowerCase().includes(q) ?? false),
    );
  });

  function currentParamValue(param: EvaluatedParameter): string {
    return dirtyValues[param.param_ref_id] ?? param.value;
  }

  function setParamValue(paramRefId: string, originalValue: string, nextValue: string) {
    if (nextValue === originalValue) {
      const copy = { ...dirtyValues };
      delete copy[paramRefId];
      dirtyValues = copy;
    } else {
      dirtyValues = { ...dirtyValues, [paramRefId]: nextValue };
    }
  }

  function isBooleanPair(param: EvaluatedParameter): boolean {
    if (typeof param.kind !== 'object' || !('Restriction' in param.kind)) return false;
    const opts = param.kind.Restriction.enumerations;
    if (opts.length !== 2) return false;
    const normalized = opts.map((o) => o.text.trim().toLowerCase());
    const pairs: [string, string][] = [
      ['disabled', 'enabled'],
      ['disable', 'enable'],
      ['no', 'yes'],
      ['off', 'on'],
      ['inactive', 'active'],
      ['not active', 'active'],
      ['false', 'true'],
    ];
    return pairs.some(
      ([a, b]) =>
        (normalized[0] === a && normalized[1] === b) ||
        (normalized[0] === b && normalized[1] === a),
    );
  }

  function paramHint(param: EvaluatedParameter): string {
    if (typeof param.kind === 'object' && 'Number' in param.kind) {
      const n = param.kind.Number;
      if (n.min_inclusive !== null && n.max_inclusive !== null) {
        return `${n.min_inclusive}–${n.max_inclusive}`;
      }
    }
    return '';
  }

  type FlagKey = keyof ComObjectFlags;
  const FLAG_DEFS: { key: FlagKey; label: string; title: string }[] = [
    { key: 'communication', label: 'C', title: 'Communication enabled' },
    { key: 'read', label: 'R', title: 'Read (answer GroupValueRead)' },
    { key: 'write', label: 'W', title: 'Write (accept GroupValueWrite)' },
    { key: 'transmit', label: 'T', title: 'Transmit (send GroupValueWrite on change)' },
    { key: 'update', label: 'U', title: 'Update (accept GroupValueResponse)' },
    { key: 'read_on_init', label: 'I', title: 'Read on Init' },
  ];

  async function toggleCoFlag(co: EvaluatedComObject, key: FlagKey) {
    error = null;
    try {
      schema = await setDeviceComObjectFlags(device.id, co.com_object_ref_id, {
        [key]: !co.flags[key],
      });
      void refreshDiff(device.id);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function resetCoFlags(co: EvaluatedComObject) {
    error = null;
    try {
      schema = await resetDeviceComObjectFlags(device.id, co.com_object_ref_id);
      void refreshDiff(device.id);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function saveDirtyParameters() {
    if (dirtyCount === 0) return;
    savingParams = true;
    error = null;
    notice = null;
    try {
      schema = await patchDeviceParameters(device.id, dirtyValues);
      dirtyValues = {};
      notice = 'Changes saved. Use Partial Download when ready to apply them.';
      void refreshDiff(device.id);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      savingParams = false;
    }
  }

  function linksForCo(coRefId: string): DeviceLinkRecord[] {
    return links.filter((l) => l.com_object_ref_id === coRefId);
  }

  async function attachGaToCo(coRefId: string, gaId: string) {
    if (!gaId) return;
    error = null;
    try {
      const existing = linksForCo(coRefId);
      const isSending = existing.length === 0;
      links = await setDeviceLink(device.id, coRefId, gaId, isSending);
      pendingGaByCo = { ...pendingGaByCo, [coRefId]: '' };
      void refreshDiff(device.id);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function toggleSending(link: DeviceLinkRecord) {
    error = null;
    try {
      links = await setDeviceLink(
        device.id,
        link.com_object_ref_id,
        link.group_address_id,
        !link.is_sending,
      );
      void refreshDiff(device.id);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function removeLink(link: DeviceLinkRecord) {
    error = null;
    try {
      links = await deleteDeviceLink(device.id, link.com_object_ref_id, link.group_address_id);
      void refreshDiff(device.id);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function openCommission(mode: 'partial' | 'full' | 'pa') {
    if ((mode === 'partial' || mode === 'full') && dirtyCount > 0) {
      await saveDirtyParameters();
      if (error) return;
    }
    commissionMode = mode;
    commissionWizardOpen = true;
  }

  async function handleDeleteDevice() {
    const confirmed = window.confirm(
      `Delete device "${device.name || device.individual_address}" (${device.individual_address})? This also removes its parameters, group links, and DCA data.`,
    );
    if (!confirmed) return;

    deletingDevice = true;
    error = null;
    try {
      await deleteDevice(device.id);
      onDeviceDeleted?.(device.id);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      deletingDevice = false;
    }
  }

  function formatAppVersion(v: number | null): string {
    if (v === null || v === undefined) return '—';
    return `v${Math.floor(v / 16)}.${v % 16}`;
  }

  async function openAppSwitcher() {
    appSwitchOpen = true;
    appSwitchError = null;
    appSwitchSearch = '';
    selectedAppId = device.application_program_id;
    loadingApps = true;
    try {
      catalogApps = await listCatalogApplications();
    } catch (e) {
      appSwitchError = e instanceof Error ? e.message : String(e);
    } finally {
      loadingApps = false;
    }
  }

  async function handleConfirmAppSwitch() {
    if (!selectedAppId || selectedAppId === device.application_program_id || switchingApp) return;
    switchingApp = true;
    appSwitchError = null;
    try {
      await updateDevice(device.id, { application_program_id: selectedAppId });
      appSwitchOpen = false;
      notice = `Switched application program to ${selectedAppId}`;
      onTopologyChanged?.();
      await loadDeviceDetails(device.id);
    } catch (e) {
      appSwitchError = e instanceof Error ? e.message : String(e);
    } finally {
      switchingApp = false;
    }
  }

  const currentCatalogApp = $derived(
    catalogApps.find((a) => a.id === device.application_program_id) ?? null,
  );

  const appSwitchGroups = $derived.by(() => {
    const q = appSwitchSearch.trim().toLowerCase();
    const filtered = q
      ? catalogApps.filter(
          (a) =>
            a.name.toLowerCase().includes(q) ||
            a.id.toLowerCase().includes(q) ||
            a.mask_version.toLowerCase().includes(q) ||
            formatAppVersion(a.application_version).toLowerCase().includes(q),
        )
      : catalogApps;

    const cur = currentCatalogApp;
    const sameProgram: CatalogApplicationSummary[] = [];
    const sameMfr: CatalogApplicationSummary[] = [];
    const others: CatalogApplicationSummary[] = [];

    for (const app of filtered) {
      if (
        cur &&
        app.manufacturer_id === cur.manufacturer_id &&
        cur.application_number !== null &&
        app.application_number === cur.application_number
      ) {
        sameProgram.push(app);
      } else if (cur && app.manufacturer_id === cur.manufacturer_id) {
        sameMfr.push(app);
      } else {
        others.push(app);
      }
    }

    return { sameProgram, sameMfr, others };
  });

  function handleCoDrop(e: DragEvent, co: EvaluatedComObject) {
    e.preventDefault();
    dragOverComObjectId = null;
    const gaId = e.dataTransfer?.getData('text/plain');
    if (gaId) {
      void attachGaToCo(co.com_object_ref_id, gaId);
    }
  }
</script>

<div class="inspector-shell">
  <!-- Clean Device Header -->
  <header class="inspector-header">
    <div class="inspector-identity">
      <span class="device-icon-well">
        <Icon name="cpu" size={18} />
      </span>
      <div class="inspector-title-block">
        <div class="inspector-title-row">
          <span class="pa-badge mono">{device.individual_address}</span>
          <h2 class="inspector-name">{displayTitle}</h2>
          <span class="pill {isSynced ? 'pill-green' : 'pill-amber'}">
            <span class="led {isSynced ? 'led-green' : 'led-amber'}"></span>
            {isSynced ? 'Synced' : 'Needs download'}
          </span>
          {#if readingLive}
            <span class="pill pill-cyan">
              <span class="led led-cyan led-pulse"></span>
              Reading device...
            </span>
          {:else if liveSyncStatus === 'synced'}
            <span class="pill pill-green" title="Parameters and links match live device memory">
              <span class="led led-green"></span>
              Live
            </span>
          {:else if liveSyncStatus === 'offline'}
            <span class="pill" title={liveSyncError ?? 'Device could not be reached for live read'}>
              Offline
            </span>
          {/if}
        </div>
        <div class="inspector-meta-row">
          {#if schema}
            <span class="muted">
              {schema.application_name} · Mask <span class="mono">{schema.mask_version}</span>
            </span>
          {:else if device.application_program_id}
            <span class="muted mono">{device.application_program_id}</span>
          {:else}
            <span class="muted">No application program assigned</span>
          {/if}
          <button
            type="button"
            class="btn-link-inline"
            onclick={() => void openAppSwitcher()}
          >
            {device.application_program_id ? 'Switch version' : 'Assign application'}
          </button>
        </div>
      </div>
    </div>

    <div class="header-cta">
      <div class="action-btn-group" role="group" aria-label="Device commissioning actions">
        <button
          type="button"
          class="icon-action-btn"
          disabled={readingLive || !configuredGateway || !device.application_program_id}
          aria-label="Upload from Device to Database"
          data-tooltip={readingLive ? 'Uploading from device...' : 'Upload from Device to Database'}
          onclick={() => void handleUploadFromDevice()}
        >
          <Icon name="upload" size={15} />
        </button>
        <button
          type="button"
          class="icon-action-btn"
          class:has-pending={pendingChangesCount > 0}
          aria-label={pendingChangesCount > 0
            ? `Partial Download (${pendingChangesCount} pending)`
            : 'Partial Download'}
          data-tooltip={pendingChangesCount > 0
            ? `Partial Download (${pendingChangesCount} pending)`
            : 'Partial Download'}
          onclick={() => void openCommission('partial')}
        >
          <Icon name="zap" size={15} />
          {#if pendingChangesCount > 0}
            <span class="action-badge mono">{pendingChangesCount}</span>
          {/if}
        </button>

        <button
          type="button"
          class="icon-action-btn"
          aria-label="Full Download"
          data-tooltip="Full Download"
          onclick={() => void openCommission('full')}
        >
          <Icon name="download" size={15} />
        </button>

        <button
          type="button"
          class="icon-action-btn"
          aria-label="Assign Physical Address"
          data-tooltip="Assign Physical Address"
          onclick={() => void openCommission('pa')}
        >
          <Icon name="radio" size={15} />
        </button>

        <button
          type="button"
          class="icon-action-btn"
          class:is-identifying={identifying}
          disabled={identifying || readingLive || !configuredGateway}
          aria-label="Identify Device (Blink Programming LED)"
          data-tooltip={identifying
            ? 'Blinking programming LED...'
            : 'Identify Device (Blink Programming LED)'}
          onclick={() => void handleIdentifyDevice()}
        >
          <Icon name="lightbulb" size={15} />
        </button>

        <button
          type="button"
          class="icon-action-btn icon-action-btn-danger"
          aria-label="Delete Device"
          data-tooltip="Delete Device"
          disabled={deletingDevice}
          onclick={() => void handleDeleteDevice()}
        >
          <Icon name="trash" size={15} />
        </button>
      </div>
    </div>
  </header>

  <!-- Sub-navigation -->
  <div class="inspector-tabs">
    <div class="segmented" role="tablist" aria-label="Device settings views">
      <button
        type="button"
        class="segmented-btn"
        class:active={subtab === 'parameters'}
        onclick={() => (subtab = 'parameters')}
      >
        <Icon name="sliders" size={13} />
        Parameters
        {#if dirtyCount > 0}
          <span class="pill pill-amber mono">{dirtyCount}</span>
        {/if}
      </button>

      <button
        type="button"
        class="segmented-btn"
        class:active={subtab === 'comobjects'}
        onclick={() => (subtab = 'comobjects')}
      >
        <Icon name="link" size={13} />
        Group Links
        {#if schema}
          <span class="tab-count mono">{schema.active_com_objects.length}</span>
        {/if}
      </button>

      {#if dcaInfo && dcaInfo.matching_apps.length > 0}
        <button
          type="button"
          class="segmented-btn"
          class:active={subtab === 'dca'}
          onclick={() => (subtab = 'dca')}
        >
          <Icon name="cpu" size={13} />
          DCA
          <span class="tab-count mono">{dcaInfo.matching_apps.length}</span>
        </button>
      {/if}
    </div>
  </div>

  {#if error}
    <div class="banner banner-err" style="margin: 12px 24px 0;">
      <span>{error}</span>
      <button type="button" class="btn btn-ghost btn-sm" onclick={() => (error = null)}>
        <Icon name="x" size={12} />
      </button>
    </div>
  {/if}

  {#if notice}
    <div class="banner banner-ok" style="margin: 12px 24px 0;">
      <span>{notice}</span>
      <button type="button" class="btn btn-ghost btn-sm" onclick={() => (notice = null)}>
        <Icon name="x" size={12} />
      </button>
    </div>
  {/if}

  <!-- Tab Body -->
  <div class="inspector-body">
    {#if loadingSchema}
      <div class="empty-state">
        <span>Loading device settings...</span>
      </div>
    {:else if subtab === 'parameters'}
      {#if !schema || schema.channels.length === 0}
        <div class="empty-state">
          <Icon name="sliders" size={24} />
          <span>No configurable parameters for this device.</span>
        </div>
      {:else}
        <div class="param-split">
          <CollapsiblePane label="Categories" width="240px" storageKey="wkx.pane.inspector-categories">
            <div class="channel-list">
              {#each schema.channels as ch (ch.id)}
                <button
                  type="button"
                  class="channel-item"
                  class:active={selectedChannel?.id === ch.id}
                  onclick={() => (activeChannelId = ch.id)}
                >
                  <span class="truncate">{ch.text || ch.name || ch.id}</span>
                  <span class="muted">{ch.blocks.length}</span>
                </button>
              {/each}
            </div>
          </CollapsiblePane>

          <div class="param-content">
            <div class="param-toolbar">
              <div class="param-search">
                <Icon name="search" size={13} />
                <input
                  class="input input-sm"
                  type="text"
                  placeholder="Search settings..."
                  bind:value={paramFilter}
                />
                <button
                  type="button"
                  class="btn btn-sm {showAdvanced ? 'btn-primary' : 'btn-ghost'}"
                  onclick={() => (showAdvanced = !showAdvanced)}
                  title="Show hidden internal parameters and technical IDs"
                >
                  Advanced
                </button>
              </div>

              {#if dirtyCount > 0}
                <div class="dirty-bar">
                  <span class="pill pill-amber">{dirtyCount} unsaved</span>
                  <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    onclick={() => (dirtyValues = {})}
                  >
                    Discard
                  </button>
                  <button
                    type="button"
                    class="btn btn-primary btn-sm"
                    disabled={savingParams}
                    onclick={saveDirtyParameters}
                  >
                    <Icon name="check" size={12} />
                    {savingParams ? 'Saving...' : 'Save Changes'}
                  </button>
                </div>
              {/if}
            </div>

            {#if selectedChannel}
              <div class="blocks-stack">
                {#each visibleBlocks as bv (bv.block.id)}
                  <section class="panel">
                    <div class="panel-header">
                      <h3 class="panel-title">{bv.block.text || bv.block.name || bv.block.id}</h3>
                    </div>
                    <div class="param-rows">
                      {#each bv.leadingSeparators as sep (sep.id)}
                        <div class={sep.ui_hint === 'Headline' ? 'sep-headline' : 'sep-note'}>
                          {sep.text}
                        </div>
                      {/each}

                      {#each bv.params as param (param.param_ref_id)}
                        <div class="param-row" class:dirty={param.param_ref_id in dirtyValues}>
                          <div class="param-label-col">
                            <div class="param-label">
                              {#if param.param_ref_id in dirtyValues}
                                <span class="led led-amber"></span>
                              {/if}
                              <span>{param.text || param.name}</span>
                              {#if param.access === 'None'}
                                <span class="pill" style="font-size: 10px;">Internal</span>
                              {/if}
                            </div>
                            {#if showAdvanced}
                              <div class="param-sub mono muted">
                                {param.parameter_id}
                                {#if param.code_segment && param.offset !== null}
                                  · {param.code_segment}+0x{param.offset.toString(16)}
                                  {#if param.bit_offset !== null}
                                    :{param.bit_offset}
                                  {/if}
                                {/if}
                              </div>
                            {/if}
                          </div>

                          <div class="param-control-col">
                            {#if typeof param.kind === 'object' && 'Restriction' in param.kind}
                              {#if isBooleanPair(param)}
                                <div
                                  class="segmented"
                                  role="group"
                                  aria-label={param.text || param.name}
                                >
                                  {#each param.kind.Restriction.enumerations as opt (opt.id)}
                                    <button
                                      type="button"
                                      class="segmented-btn"
                                      class:active={currentParamValue(param) === opt.value}
                                      disabled={param.access === 'Read'}
                                      onclick={() =>
                                        setParamValue(param.param_ref_id, param.value, opt.value)}
                                    >
                                      {opt.text}
                                    </button>
                                  {/each}
                                </div>
                              {:else}
                                <select
                                  class="select"
                                  value={currentParamValue(param)}
                                  disabled={param.access === 'Read'}
                                  onchange={(e) =>
                                    setParamValue(
                                      param.param_ref_id,
                                      param.value,
                                      e.currentTarget.value,
                                    )}
                                >
                                  {#each param.kind.Restriction.enumerations as opt (opt.id)}
                                    <option value={opt.value}>{opt.text}</option>
                                  {/each}
                                </select>
                              {/if}
                            {:else if typeof param.kind === 'object' && 'Number' in param.kind}
                              <div class="number-field">
                                <input
                                  class="input mono"
                                  type="number"
                                  min={param.kind.Number.min_inclusive ?? undefined}
                                  max={param.kind.Number.max_inclusive ?? undefined}
                                  value={currentParamValue(param)}
                                  disabled={param.access === 'Read'}
                                  oninput={(e) =>
                                    setParamValue(
                                      param.param_ref_id,
                                      param.value,
                                      e.currentTarget.value,
                                    )}
                                />
                                {#if param.suffix_text}
                                  <span class="pill">{param.suffix_text}</span>
                                {/if}
                                {#if paramHint(param)}
                                  <span class="mono muted hint">{paramHint(param)}</span>
                                {/if}
                              </div>
                            {:else}
                              <div class="number-field">
                                <input
                                  class="input"
                                  type="text"
                                  value={currentParamValue(param)}
                                  disabled={param.access === 'Read'}
                                  oninput={(e) =>
                                    setParamValue(
                                      param.param_ref_id,
                                      param.value,
                                      e.currentTarget.value,
                                    )}
                                />
                                {#if param.suffix_text}
                                  <span class="pill">{param.suffix_text}</span>
                                {/if}
                              </div>
                            {/if}
                          </div>
                        </div>

                        {#each bv.trailingSeparatorsByParam[param.param_ref_id] ?? [] as sep (sep.id)}
                          <div class={sep.ui_hint === 'Headline' ? 'sep-headline' : 'sep-note'}>
                            {sep.text}
                          </div>
                        {/each}
                      {/each}
                    </div>
                  </section>
                {/each}
              </div>
            {/if}
          </div>
        </div>
      {/if}
    {:else if subtab === 'comobjects'}
      <div class="co-workspace">
        <div class="co-main">
          <div class="co-toolbar">
            <span class="muted" style="font-size: 12.5px;">
              Link device functions to Group Addresses ({schema?.active_com_objects.length ?? 0} active)
            </span>
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              onclick={() => (gaTrayOpen = !gaTrayOpen)}
            >
              <Icon name="network" size={12} />
              {gaTrayOpen ? 'Hide Drag Tray' : 'Drag & Drop Tray'}
            </button>
          </div>

          <div class="co-table-wrap">
            {#if !schema || schema.active_com_objects.length === 0}
              <div class="empty-state">
                <Icon name="link" size={24} />
                <span>No active functions for the current parameter settings.</span>
              </div>
            {:else}
              <table class="data-table">
                <thead>
                  <tr>
                    <th>#</th>
                    <th>Function</th>
                    <th>Flags</th>
                    <th>Linked Group Addresses</th>
                    <th>Current Value</th>
                    <th>Add Link</th>
                  </tr>
                </thead>
                <tbody>
                  {#each schema.active_com_objects as co (co.com_object_ref_id)}
                    {@const coLinks = linksForCo(co.com_object_ref_id)}
                    <tr
                      class:drop-target={dragOverComObjectId === co.com_object_ref_id}
                      ondragover={(e) => {
                        e.preventDefault();
                        dragOverComObjectId = co.com_object_ref_id;
                      }}
                      ondragleave={() => {
                        if (dragOverComObjectId === co.com_object_ref_id) {
                          dragOverComObjectId = null;
                        }
                      }}
                      ondrop={(e) => handleCoDrop(e, co)}
                    >
                      <td class="mono muted">{co.number}</td>
                      <td>
                        <div class="co-name">{co.text || co.name}</div>
                        {#if co.function_text}
                          <div class="muted" style="font-size: 12px;">{co.function_text}</div>
                        {/if}
                      </td>
                      <td>
                        <div class="flag-toggle-strip">
                          {#each FLAG_DEFS as def (def.key)}
                            <button
                              type="button"
                              class="flag-btn mono"
                              class:active={co.flags[def.key]}
                              title={`${def.title}: ${co.flags[def.key] ? 'ON' : 'OFF'} (click to toggle)`}
                              onclick={() => void toggleCoFlag(co, def.key)}
                            >
                              {def.label}
                            </button>
                          {/each}
                          <button
                            type="button"
                            class="flag-reset-btn"
                            title="Reset flags to catalog defaults"
                            onclick={() => void resetCoFlags(co)}
                          >
                            <Icon name="refresh" size={10} />
                          </button>
                        </div>
                      </td>
                      <td>
                        <div class="ga-pills-wrap">
                          {#each coLinks as link (link.group_address_id)}
                            <span class="ga-link-chip">
                              <button
                                type="button"
                                class="txrx-btn {link.is_sending ? 'tx' : 'rx'}"
                                title="Click to switch between Send and Listen"
                                onclick={() => toggleSending(link)}
                              >
                                {link.is_sending ? 'Send' : 'Listen'}
                              </button>
                              <button
                                type="button"
                                class="ga-open-btn"
                                title={`Show live data history for ${link.group_address}`}
                                onclick={() =>
                                  (historyModal = {
                                    address: link.group_address,
                                    name: link.group_address_name,
                                    dpt: co.datapoint_type ?? null,
                                    objectSize: co.object_size ?? null,
                                  })}
                              >
                                <span class="mono">{link.group_address}</span>
                                <span class="muted">{link.group_address_name}</span>
                              </button>
                              <button
                                type="button"
                                class="unlink-btn"
                                title="Remove link"
                                onclick={() => removeLink(link)}
                              >
                                ×
                              </button>
                            </span>
                          {/each}
                        </div>
                      </td>
                      <td>
                        {#if coLinks.length === 0}
                          <span class="muted">—</span>
                        {:else}
                          <div class="co-val-cell">
                            <div class="co-val-list">
                              {#each coLinks as link (link.group_address_id)}
                                {@const ev = latestGroupValues[link.group_address]}
                                <button
                                  type="button"
                                  class="val-chip"
                                  title={ev
                                    ? `${link.group_address}: 0x${ev.payload_hex.toUpperCase()} from ${ev.source} (click for history)`
                                    : `No value recorded yet for ${link.group_address} (click for history)`}
                                  onclick={() =>
                                    (historyModal = {
                                      address: link.group_address,
                                      name: link.group_address_name,
                                      dpt: co.datapoint_type ?? null,
                                      objectSize: co.object_size ?? null,
                                    })}
                                >
                                  {#if coLinks.length > 1}
                                    <span class="mono muted" style="font-size: 11px;">
                                      {link.group_address}
                                    </span>
                                  {/if}
                                  <span class="val-chip-text">
                                    {ev
                                      ? formatDptValue(
                                          ev.payload_hex,
                                          co.datapoint_type,
                                          co.object_size,
                                        )
                                      : '—'}
                                  </span>
                                </button>
                              {/each}
                            </div>
                            {#if configuredGateway}
                              <button
                                type="button"
                                class="val-read-btn"
                                title="Read current value from bus"
                                disabled={coLinks.some((l) => readingGa[l.group_address])}
                                onclick={() => void readLinkedGroupValues(coLinks)}
                              >
                                <Icon name="refresh" size={12} />
                              </button>
                            {/if}
                          </div>
                        {/if}
                      </td>
                      <td>
                        <select
                          class="select select-sm"
                          value={pendingGaByCo[co.com_object_ref_id] ?? ''}
                          onchange={(e) => {
                            const gaId = e.currentTarget.value;
                            if (gaId) void attachGaToCo(co.com_object_ref_id, gaId);
                          }}
                        >
                          <option value="">+ Link group...</option>
                          {#each groupAddresses as ga (ga.id)}
                            <option value={ga.id}>{ga.address} — {ga.name}</option>
                          {/each}
                        </select>
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            {/if}
          </div>
        </div>

        {#if gaTrayOpen}
          <aside class="ga-tray" aria-label="Drag Group Address tray">
            <div class="tray-head">
              <span class="micro-label">Drag onto any row to link</span>
              <input
                class="input input-sm"
                type="text"
                placeholder="Search groups..."
                bind:value={gaSearch}
              />
            </div>
            <div class="tray-list">
              {#if filteredGaTray.length === 0}
                <div class="muted" style="padding: 12px; font-size: 12px;">
                  No Group Addresses match.
                </div>
              {:else}
                {#each filteredGaTray as ga (ga.id)}
                  <div
                    class="tray-ga-chip"
                    role="listitem"
                    draggable="true"
                    ondragstart={(e) => {
                      e.dataTransfer?.setData('text/plain', ga.id);
                    }}
                  >
                    <span class="mono ga-addr">{ga.address}</span>
                    <span class="truncate">{ga.name}</span>
                  </div>
                {/each}
              {/if}
            </div>
          </aside>
        {/if}
      </div>
    {:else if subtab === 'dca' && dcaInfo && dcaInfo.matching_apps.length > 0}
      <div class="dca-tab-view">
        {#if dcaPopupBlocked}
          <div class="banner banner-warn">
            <span>
              Your browser blocked opening the DCA window. Allow popups for this site and click an
              application below again.
            </span>
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              onclick={() => (dcaPopupBlocked = false)}
            >
              Dismiss
            </button>
          </div>
        {/if}

        <section class="panel">
          <div class="panel-header">
            <div>
              <h4 class="panel-title">Device Configuration Apps ({dcaInfo.matching_apps.length})</h4>
              <p class="muted" style="margin: 2px 0 0;">
                Click an attached application to open it in its own DCA window.
              </p>
            </div>
          </div>

          <div class="dca-launcher-list">
            {#each dcaInfo.matching_apps as app (app.app_id)}
              <button
                type="button"
                class="dca-launcher-item"
                onclick={() => openDcaPopout(app.app_id)}
              >
                <div class="dca-launcher-left">
                  {#if app.has_icon}
                    <img
                      src={dcaAppIconUrl(app.app_id)}
                      alt={app.name}
                      class="dca-launcher-icon"
                    />
                  {:else}
                    <span class="icon-well cyan"><Icon name="cpu" size={16} /></span>
                  {/if}
                  <div class="dca-launcher-meta">
                    <div class="dca-launcher-title-row">
                      <strong>{app.name}</strong>
                      <span class="pill mono">{app.app_id}</span>
                      <span class="pill mono muted">{app.assembly_name}</span>
                    </div>
                    <div class="micro-label">
                      Targets: {app.target_application_ids.join(', ') || 'All attached'}
                      · Size: {(app.archive_size / 1024).toFixed(1)} KB
                    </div>
                  </div>
                </div>
                <span class="btn btn-primary btn-sm">
                  <Icon name="maximize" size={13} />
                  Open Window
                </span>
              </button>
            {/each}
          </div>
        </section>

        {#if dcaInfo.binary_data.length > 0}
          <section class="panel">
            <div class="panel-header">
              <h4 class="panel-title">Stored DCA Binary Data ({dcaInfo.binary_data.length})</h4>
            </div>
            <table class="data-table">
              <thead>
                <tr>
                  <th>Name</th>
                  <th>Size</th>
                  <th>Updated</th>
                </tr>
              </thead>
              <tbody>
                {#each dcaInfo.binary_data as item (item.name)}
                  <tr>
                    <td class="mono">{item.name}</td>
                    <td class="mono">{item.size} B</td>
                    <td class="mono muted">{item.updated_at}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </section>
        {/if}
      </div>
    {/if}
  </div>

  <CommissionWizardModal
    open={commissionWizardOpen}
    {device}
    {configuredGateway}
    {jobs}
    initialMode={commissionMode}
    onClose={() => (commissionWizardOpen = false)}
    {onOpenGatewayWizard}
    onJobStarted={onCommissionStarted}
  />

  <GroupAddressHistoryModal
    open={historyModal !== null}
    address={historyModal?.address ?? ''}
    name={historyModal?.name ?? ''}
    datapointType={historyModal?.dpt ?? null}
    objectSize={historyModal?.objectSize ?? null}
    {configuredGateway}
    {telegrams}
    onClose={() => (historyModal = null)}
    onValueUpdated={(ev) => {
      latestGroupValues = { ...latestGroupValues, [ev.destination]: ev };
    }}
  />

  {#if appSwitchOpen}
    <div
      class="modal-backdrop"
      role="presentation"
      onclick={(e) => {
        if (e.target === e.currentTarget && !switchingApp) appSwitchOpen = false;
      }}
    >
      <div class="modal-card" role="dialog" aria-modal="true" aria-label="Switch Application Version">
        <header class="modal-header">
          <div>
            <h2 class="modal-title">
              Switch Application · <span class="mono">{device.individual_address}</span>
            </h2>
            <div class="muted" style="font-size: 12.5px; margin-top: 2px;">
              Choose an installed application program version for {displayTitle}
            </div>
          </div>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            aria-label="Close"
            disabled={switchingApp}
            onclick={() => (appSwitchOpen = false)}
          >
            <Icon name="x" size={16} />
          </button>
        </header>

        <div class="modal-body" style="gap: 12px;">
          <input
            class="input"
            type="search"
            placeholder="Filter by application name, ID, version, or mask (e.g. 07B0)..."
            bind:value={appSwitchSearch}
          />

          {#if appSwitchError}
            <div class="banner banner-error">{appSwitchError}</div>
          {/if}

          {#if loadingApps}
            <div class="muted" style="padding: 18px 0;">Loading installed catalog applications...</div>
          {:else if catalogApps.length === 0}
            <div class="muted" style="padding: 18px 0;">
              No catalog applications imported yet. Import a `.knxprod` or `.vd*` file first.
            </div>
          {:else}
            <div class="app-switch-list">
              {#if appSwitchGroups.sameProgram.length > 0}
                <div class="micro-label" style="margin: 4px 0;">Versions of this application</div>
                {#each appSwitchGroups.sameProgram as app (app.id)}
                  <button
                    type="button"
                    class="choice-card"
                    class:selected={selectedAppId === app.id}
                    onclick={() => (selectedAppId = app.id)}
                  >
                    <div style="min-width: 0;">
                      <div class="choice-title">
                        {app.name}
                        <span class="pill pill-cyan mono" style="margin-left: 6px;">
                          {formatAppVersion(app.application_version)}
                        </span>
                        <span class="pill mono" style="margin-left: 4px;">{app.mask_version}</span>
                        {#if app.id === device.application_program_id}
                          <span class="pill pill-green" style="margin-left: 4px;">Current</span>
                        {/if}
                        {#if app.has_dca_or_plugin}
                          <span class="pill pill-amber" style="margin-left: 4px;">DCA</span>
                        {/if}
                      </div>
                      <div class="muted mono" style="font-size: 11.5px; margin-top: 2px;">
                        {app.id}
                      </div>
                    </div>
                  </button>
                {/each}
              {/if}

              {#if appSwitchGroups.sameMfr.length > 0}
                <div class="micro-label" style="margin: 8px 0 4px;">Same manufacturer</div>
                {#each appSwitchGroups.sameMfr as app (app.id)}
                  <button
                    type="button"
                    class="choice-card"
                    class:selected={selectedAppId === app.id}
                    onclick={() => (selectedAppId = app.id)}
                  >
                    <div style="min-width: 0;">
                      <div class="choice-title">
                        {app.name}
                        <span class="pill mono" style="margin-left: 6px;">
                          {formatAppVersion(app.application_version)}
                        </span>
                        <span class="pill mono" style="margin-left: 4px;">{app.mask_version}</span>
                        {#if app.id === device.application_program_id}
                          <span class="pill pill-green" style="margin-left: 4px;">Current</span>
                        {/if}
                      </div>
                      <div class="muted mono" style="font-size: 11.5px; margin-top: 2px;">
                        {app.id}
                      </div>
                    </div>
                  </button>
                {/each}
              {/if}

              {#if appSwitchGroups.others.length > 0}
                <div class="micro-label" style="margin: 8px 0 4px;">
                  {appSwitchGroups.sameProgram.length > 0 || appSwitchGroups.sameMfr.length > 0
                    ? 'Other installed applications'
                    : 'Installed applications'}
                </div>
                {#each appSwitchGroups.others as app (app.id)}
                  <button
                    type="button"
                    class="choice-card"
                    class:selected={selectedAppId === app.id}
                    onclick={() => (selectedAppId = app.id)}
                  >
                    <div style="min-width: 0;">
                      <div class="choice-title">
                        {app.name}
                        <span class="pill mono" style="margin-left: 6px;">
                          {formatAppVersion(app.application_version)}
                        </span>
                        <span class="pill mono" style="margin-left: 4px;">{app.mask_version}</span>
                        {#if app.id === device.application_program_id}
                          <span class="pill pill-green" style="margin-left: 4px;">Current</span>
                        {/if}
                      </div>
                      <div class="muted mono" style="font-size: 11.5px; margin-top: 2px;">
                        {app.id}
                      </div>
                    </div>
                  </button>
                {/each}
              {/if}

              {#if appSwitchGroups.sameProgram.length === 0 && appSwitchGroups.sameMfr.length === 0 && appSwitchGroups.others.length === 0}
                <div class="muted" style="padding: 12px 0;">No applications match "{appSwitchSearch}".</div>
              {/if}
            </div>
          {/if}
        </div>

        <footer class="modal-footer">
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            disabled={switchingApp}
            onclick={() => (appSwitchOpen = false)}
          >
            Cancel
          </button>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={
              switchingApp ||
              !selectedAppId ||
              selectedAppId === device.application_program_id
            }
            onclick={() => void handleConfirmAppSwitch()}
          >
            {switchingApp ? 'Switching...' : 'Switch Application'}
          </button>
        </footer>
      </div>
    </div>
  {/if}
</div>

<style>
  .inspector-shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .inspector-header {
    padding: 18px 24px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    flex-wrap: wrap;
  }

  .inspector-identity {
    display: flex;
    align-items: center;
    gap: 14px;
    min-width: 0;
  }

  .device-icon-well {
    width: 40px;
    height: 40px;
    border-radius: var(--radius-md);
    background: var(--accent-dim);
    color: var(--accent-text);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .inspector-title-block {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .inspector-title-row {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }

  .pa-badge {
    padding: 2px 9px;
    border-radius: var(--radius-pill);
    background: var(--accent-dim);
    color: var(--accent-text);
    font-size: 12.5px;
    font-weight: 600;
  }

  .inspector-name {
    margin: 0;
    font-size: 17px;
    font-weight: 600;
    letter-spacing: -0.015em;
  }

  .inspector-meta-row {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    font-size: 12.5px;
  }

  .btn-link-inline {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent-text);
    font: inherit;
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .btn-link-inline:hover {
    opacity: 0.85;
  }

  .app-switch-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 360px;
    overflow-y: auto;
    padding-right: 2px;
  }

  .header-cta {
    display: flex;
    align-items: center;
    gap: 8px;
    overflow: visible;
  }

  .action-btn-group {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }

  .icon-action-btn {
    position: relative;
    width: 34px;
    height: 34px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-default);
    background: var(--bg-elevated);
    color: var(--text-secondary);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    box-shadow: var(--shadow-sm);
    transition:
      background-color 140ms ease,
      border-color 140ms ease,
      color 140ms ease;
  }

  .icon-action-btn:hover:not(:disabled),
  .icon-action-btn:focus-visible {
    background: var(--bg-hover);
    border-color: var(--border-strong);
    color: var(--text-primary);
    outline: none;
  }

  .icon-action-btn:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .icon-action-btn.has-pending {
    background: var(--red-dim);
    border-color: var(--red-border);
    color: var(--red-text);
  }

  .icon-action-btn.has-pending:hover,
  .icon-action-btn.has-pending:focus-visible {
    background: rgba(239, 68, 68, 0.22);
    border-color: var(--red);
    color: var(--red-text);
  }

  .icon-action-btn.is-identifying {
    background: var(--amber-dim);
    border-color: var(--amber-border);
    color: var(--amber-text);
  }

  .icon-action-btn-danger:hover:not(:disabled),
  .icon-action-btn-danger:focus-visible {
    background: var(--red-dim);
    border-color: var(--red-border);
    color: var(--red-text);
  }

  .action-badge {
    position: absolute;
    top: -6px;
    right: -6px;
    min-width: 17px;
    height: 17px;
    padding: 0 4px;
    border-radius: var(--radius-pill);
    background: var(--red);
    color: var(--text-inverse);
    font-size: 10px;
    font-weight: 700;
    line-height: 17px;
    text-align: center;
    box-shadow: 0 0 0 2px var(--bg-panel);
    pointer-events: none;
  }

  .icon-action-btn[data-tooltip]::after {
    content: attr(data-tooltip);
    position: absolute;
    top: calc(100% + 8px);
    right: 0;
    padding: 5px 9px;
    border-radius: var(--radius-sm);
    background: var(--bg-elevated);
    border: 1px solid var(--border-default);
    color: var(--text-primary);
    font-size: 11.5px;
    font-weight: 500;
    white-space: nowrap;
    box-shadow: var(--shadow-elevated);
    opacity: 0;
    transform: translateY(-2px);
    pointer-events: none;
    transition:
      opacity 120ms ease,
      transform 120ms ease;
    z-index: 30;
  }

  .icon-action-btn[data-tooltip]:hover::after,
  .icon-action-btn[data-tooltip]:focus-visible::after {
    opacity: 1;
    transform: translateY(0);
  }

  .inspector-tabs {
    display: flex;
    align-items: center;
    padding: 10px 24px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    flex-shrink: 0;
  }

  .tab-count {
    font-size: 11px;
    padding: 0 6px;
    border-radius: var(--radius-pill);
    background: var(--bg-elevated);
    color: var(--text-muted);
  }

  .inspector-body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .param-split {
    flex: 1;
    min-height: 0;
    display: flex;
  }

  .channel-list {
    flex: 1;
    overflow-y: auto;
    padding: 4px 10px 16px;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .channel-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    height: 34px;
    padding: 0 10px;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-secondary);
    font-size: 12.5px;
    font-weight: 500;
    text-align: left;
    cursor: pointer;
    transition: background-color 0.12s ease, color 0.12s ease;
  }

  .channel-item:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .channel-item.active {
    background: var(--accent-dim);
    color: var(--accent-text);
    font-weight: 600;
  }

  .param-content {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 18px 24px 32px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .param-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    position: sticky;
    top: 0;
    z-index: 2;
    padding: 10px 14px;
    border-radius: var(--radius-md);
    background: var(--bg-panel);
    border: 1px solid var(--border-subtle);
    box-shadow: var(--shadow-sm);
  }

  .param-search {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
  }

  .dirty-bar {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .blocks-stack {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .param-rows {
    display: flex;
    flex-direction: column;
  }

  .param-row {
    display: grid;
    grid-template-columns: minmax(220px, 1.3fr) minmax(220px, 340px);
    gap: 18px;
    align-items: center;
    padding: 13px 20px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .param-row:last-child {
    border-bottom: none;
  }

  .param-row.dirty {
    background: var(--amber-dim);
  }

  .param-label {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 500;
  }

  .param-sub {
    font-size: 11px;
    margin-top: 2px;
  }

  .param-control-col .select,
  .param-control-col .input {
    width: 100%;
  }

  .number-field {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .hint {
    font-size: 11.5px;
    white-space: nowrap;
  }

  .sep-headline {
    padding: 11px 20px;
    background: var(--bg-elevated);
    border-bottom: 1px solid var(--border-subtle);
    font-size: 12px;
    font-weight: 600;
    color: var(--text-primary);
  }

  .sep-note {
    padding: 10px 20px;
    background: var(--bg-recessed);
    border-bottom: 1px solid var(--border-subtle);
    font-size: 12.5px;
    color: var(--text-secondary);
  }

  /* Group Links + Drag Tray */
  .co-workspace {
    flex: 1;
    min-height: 0;
    display: flex;
  }

  .co-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .co-toolbar {
    padding: 12px 24px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .co-table-wrap {
    flex: 1;
    overflow: auto;
  }

  tr.drop-target td {
    background: var(--accent-dim);
  }

  .co-name {
    font-weight: 600;
  }

  .ga-pills-wrap {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .ga-link-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 8px 3px 4px;
    border-radius: var(--radius-pill);
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    font-size: 12px;
  }

  .txrx-btn {
    padding: 1px 7px;
    border: none;
    border-radius: var(--radius-pill);
    font-size: 10.5px;
    font-weight: 600;
    cursor: pointer;
  }

  .txrx-btn.tx {
    background: var(--accent-dim);
    color: var(--accent-text);
  }

  .txrx-btn.rx {
    background: var(--green-dim);
    color: var(--green-text);
  }

  .ga-open-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: none;
    background: transparent;
    color: inherit;
    padding: 0;
    font: inherit;
    cursor: pointer;
  }

  .ga-open-btn:hover .mono {
    color: var(--accent-text);
    text-decoration: underline;
  }

  .co-val-cell {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .co-val-list {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .val-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 8px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 12px;
    cursor: pointer;
    text-align: left;
  }

  .val-chip:hover {
    border-color: var(--accent-border);
    background: var(--accent-dim);
  }

  .val-chip-text {
    font-weight: 600;
  }

  .val-read-btn {
    width: 24px;
    height: 24px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-subtle);
    background: transparent;
    color: var(--text-muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
  }

  .val-read-btn:hover:not(:disabled) {
    color: var(--text-primary);
    border-color: var(--border-default);
    background: var(--bg-hover);
  }

  .val-read-btn:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .unlink-btn {
    border: none;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    padding: 0 2px;
    font-size: 14px;
    line-height: 1;
  }

  .unlink-btn:hover {
    color: var(--red-text);
  }

  .ga-tray {
    width: 260px;
    flex-shrink: 0;
    border-left: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    flex-direction: column;
  }

  .tray-head {
    padding: 14px;
    border-bottom: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .tray-list {
    flex: 1;
    overflow-y: auto;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .tray-ga-chip {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
    font-size: 12px;
    cursor: grab;
    transition: border-color 0.12s ease, background-color 0.12s ease;
  }

  .tray-ga-chip:hover {
    border-color: var(--accent-border);
    background: var(--accent-dim);
  }

  .ga-addr {
    color: var(--accent-text);
    font-weight: 600;
    flex-shrink: 0;
  }

  .flag-toggle-strip {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }

  .flag-btn {
    width: 22px;
    height: 22px;
    padding: 0;
    border-radius: 4px;
    border: 1px solid var(--border-default);
    background: var(--bg-canvas);
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: background-color 0.12s ease, border-color 0.12s ease, color 0.12s ease;
  }

  .flag-btn:hover {
    border-color: var(--accent-border);
    color: var(--text-primary);
  }

  .flag-btn.active {
    background: var(--accent-dim);
    border-color: var(--accent-border);
    color: var(--accent-text);
  }

  .flag-reset-btn {
    width: 20px;
    height: 22px;
    padding: 0;
    border: none;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: 4px;
  }

  .flag-reset-btn:hover {
    color: var(--text-primary);
    background: var(--bg-hover);
  }

  .dca-tab-view {
    padding: 18px 24px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .dca-launcher-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 16px 16px;
  }

  .dca-launcher-item {
    width: 100%;
    text-align: left;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 14px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    color: var(--text-primary);
    cursor: pointer;
    transition: border-color 0.14s ease, background-color 0.14s ease;
  }

  .dca-launcher-item:hover {
    border-color: var(--accent-border);
    background: var(--bg-hover);
  }

  .dca-launcher-left {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .dca-launcher-icon {
    width: 32px;
    height: 32px;
    border-radius: var(--radius-sm);
    object-fit: contain;
    background: var(--bg-panel);
    border: 1px solid var(--border-subtle);
    padding: 2px;
    flex-shrink: 0;
  }

  .dca-launcher-meta {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .dca-launcher-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
</style>
