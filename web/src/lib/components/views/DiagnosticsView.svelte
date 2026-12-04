<script lang="ts">
  import {
    commissionBatch,
    readDeviceInfo,
    restartBusDevice,
    scanLine,
    scanProgrammingMode,
    unloadBusDevice,
    uploadDeviceFromBus,
  } from '../../api/client';
  import type {
    CommissioningJob,
    DeviceInfoResponse,
    LineScanResponse,
    ProjectTopology,
  } from '../../api/types';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    activeProjectId: number | null;
    topology: ProjectTopology | null;
    configuredGateway: string | null;
    onSelectDevice: (deviceId: string) => void;
    onBatchStarted: (jobs: CommissioningJob[]) => void;
    onTopologyChanged?: () => void;
    onOpenGatewayWizard: () => void;
  }

  let {
    activeProjectId,
    topology,
    configuredGateway,
    onSelectDevice,
    onBatchStarted,
    onTopologyChanged = undefined,
    onOpenGatewayWizard,
  }: Props = $props();

  // Line scan state
  let scanArea = $state(1);
  let scanLineNum = $state(2);
  let scanStart = $state(1);
  let scanEnd = $state(32);
  let scanTimeoutMs = $state(250);
  let scanningLine = $state(false);
  let lineScanResult = $state<LineScanResponse | null>(null);
  let lineScanError = $state<string | null>(null);

  // Device info & lifecycle state
  let infoPa = $state('');
  let loadingInfo = $state(false);
  let actionBusy = $state<'restart' | 'unload' | null>(null);
  let deviceInfo = $state<DeviceInfoResponse | null>(null);
  let infoMessage = $state<string | null>(null);
  let infoError = $state<string | null>(null);

  // Programming mode finder state
  let scanningProg = $state(false);
  let progDevices = $state<string[]>([]);
  let progScanned = $state(false);
  let progError = $state<string | null>(null);

  // Batch commissioning state
  let selectedBatchIds = $state<Record<string, boolean>>({});
  let batchBusy = $state(false);
  let batchFeedback = $state<string | null>(null);
  let batchError = $state<string | null>(null);

  // Upload from bus to project DB state
  let uploadingPa = $state<string | null>(null);
  let uploadFeedback = $state<{
    message: string;
    warning: string | null;
    deviceId: string;
  } | null>(null);
  let uploadError = $state<string | null>(null);

  const projectDevices = $derived(topology?.devices ?? []);

  const deviceByPa = $derived.by(() => {
    const map = new Map<string, { id: string; name: string }>();
    for (const dev of projectDevices) {
      map.set(dev.individual_address, { id: dev.id, name: dev.name || dev.individual_address });
    }
    return map;
  });

  const commissionableDevices = $derived(
    projectDevices.filter((d) => d.application_program_id !== null),
  );

  const selectedBatchList = $derived(
    commissionableDevices.filter((d) => selectedBatchIds[d.id]).map((d) => d.id),
  );

  async function handleLineScan(e: SubmitEvent) {
    e.preventDefault();
    if (!configuredGateway) return;
    scanningLine = true;
    lineScanError = null;
    try {
      lineScanResult = await scanLine({
        area: scanArea,
        line: scanLineNum,
        start_device: scanStart,
        end_device: scanEnd,
        timeout_ms: scanTimeoutMs,
        gateway: configuredGateway,
      });
    } catch (err) {
      lineScanError = err instanceof Error ? err.message : String(err);
    } finally {
      scanningLine = false;
    }
  }

  async function handleReadInfo(targetPa?: string) {
    const pa = (targetPa ?? infoPa).trim();
    if (!pa || !configuredGateway) return;
    infoPa = pa;
    loadingInfo = true;
    infoError = null;
    infoMessage = null;
    try {
      deviceInfo = await readDeviceInfo(pa, configuredGateway);
    } catch (err) {
      infoError = err instanceof Error ? err.message : String(err);
    } finally {
      loadingInfo = false;
    }
  }

  async function handleRestartDevice() {
    const pa = infoPa.trim();
    if (!pa || !configuredGateway) return;
    actionBusy = 'restart';
    infoError = null;
    infoMessage = null;
    try {
      await restartBusDevice(pa, configuredGateway);
      infoMessage = `Sent A_Restart to ${pa}.`;
    } catch (err) {
      infoError = err instanceof Error ? err.message : String(err);
    } finally {
      actionBusy = null;
    }
  }

  async function handleUnloadDevice() {
    const pa = infoPa.trim();
    if (!pa || !configuredGateway) return;
    if (
      !window.confirm(
        `Unload ApplicationProgram, Address Table, and Association Table from ${pa} and restart it?`,
      )
    ) {
      return;
    }
    actionBusy = 'unload';
    infoError = null;
    infoMessage = null;
    try {
      const res = await unloadBusDevice(pa, configuredGateway);
      infoMessage = `Unloaded ${res.pa} (mask ${res.mask_version}) and restarted device.`;
      await handleReadInfo(pa);
    } catch (err) {
      infoError = err instanceof Error ? err.message : String(err);
    } finally {
      actionBusy = null;
    }
  }

  async function handleScanProgMode() {
    if (!configuredGateway) return;
    scanningProg = true;
    progError = null;
    try {
      const res = await scanProgrammingMode(configuredGateway);
      progDevices = res.devices;
      progScanned = true;
    } catch (err) {
      progError = err instanceof Error ? err.message : String(err);
    } finally {
      scanningProg = false;
    }
  }

  function selectAllBatch(checked: boolean) {
    const next: Record<string, boolean> = {};
    if (checked) {
      for (const dev of commissionableDevices) {
        next[dev.id] = true;
      }
    }
    selectedBatchIds = next;
  }

  async function handleBatchCommission(mode: 'partial' | 'full') {
    if (activeProjectId === null || !configuredGateway || selectedBatchList.length === 0) return;
    batchBusy = true;
    batchError = null;
    batchFeedback = null;
    try {
      const created = await commissionBatch(
        activeProjectId,
        selectedBatchList,
        mode,
        configuredGateway,
      );
      batchFeedback = `Queued ${created.length} sequential ${mode} commissioning job(s).`;
      onBatchStarted(created);
    } catch (err) {
      batchError = err instanceof Error ? err.message : String(err);
    } finally {
      batchBusy = false;
    }
  }

  async function handleUploadFromBus(targetPa?: string) {
    const pa = (targetPa ?? infoPa).trim();
    if (activeProjectId === null || !configuredGateway || !pa) return;
    uploadingPa = pa;
    uploadError = null;
    uploadFeedback = null;
    try {
      const res = await uploadDeviceFromBus(activeProjectId, pa, configuredGateway);
      const verb = res.created ? 'Uploaded' : 'Updated';
      const productLabel = res.matched_product_name ? ` (${res.matched_product_name})` : '';
      const syncSummary = res.live_read
        ? `: ${res.live_read.parameters_synced} parameter(s), ${res.live_read.links_synced} link(s), ${res.live_read.group_addresses_read.length} group address(es).`
        : '.';
      uploadFeedback = {
        message: `${verb} ${res.device.individual_address}${productLabel} in database${syncSummary}`,
        warning: res.warning,
        deviceId: res.device.id,
      };
      deviceInfo = res.device_info;
      infoPa = pa;
      onTopologyChanged?.();
    } catch (err) {
      uploadError = err instanceof Error ? err.message : String(err);
    } finally {
      uploadingPa = null;
    }
  }
</script>

<div class="diag-shell">
  {#if !configuredGateway}
    <div class="gateway-alert">
      <div style="display: flex; align-items: center; gap: 10px;">
        <Icon name="shield-alert" size={16} />
        <span>No KNXnet/IP gateway configured. Connect a gateway to run live bus diagnostics.</span>
      </div>
      <button type="button" class="btn btn-primary btn-sm" onclick={onOpenGatewayWizard}>
        Configure Gateway
      </button>
    </div>
  {/if}

  {#if uploadError}
    <div class="banner banner-err upload-banner">
      <span>{uploadError}</span>
      <button type="button" class="btn btn-ghost btn-sm" onclick={() => (uploadError = null)}>
        <Icon name="x" size={12} />
      </button>
    </div>
  {/if}

  {#if uploadFeedback}
    <div class="banner banner-ok upload-banner">
      <div class="upload-feedback-copy">
        <span>{uploadFeedback.message}</span>
        {#if uploadFeedback.warning}
          <span class="micro-label" style="color: #f59e0b;">{uploadFeedback.warning}</span>
        {/if}
      </div>
      <div style="display: flex; align-items: center; gap: 6px;">
        <button
          type="button"
          class="btn btn-primary btn-sm"
          onclick={() => {
            if (uploadFeedback) onSelectDevice(uploadFeedback.deviceId);
          }}
        >
          Open Device
          <Icon name="arrow-right" size={12} />
        </button>
        <button type="button" class="btn btn-ghost btn-sm" onclick={() => (uploadFeedback = null)}>
          <Icon name="x" size={12} />
        </button>
      </div>
    </div>
  {/if}

  <div class="diag-grid">
    <!-- Panel 1: Line Scan -->
    <section class="diag-card">
      <header class="card-head">
        <div class="card-title">
          <span class="icon-well cyan"><Icon name="search" size={14} /></span>
          <div>
            <strong>Line Scan</strong>
            <div class="micro-label">Probe Physical Addresses &amp; Mask Versions on a KNX Line</div>
          </div>
        </div>
      </header>

      <form class="scan-form" onsubmit={handleLineScan}>
        <label class="field">
          <span>Area</span>
          <input class="input input-sm mono" type="number" min="0" max="15" bind:value={scanArea} />
        </label>
        <label class="field">
          <span>Line</span>
          <input
            class="input input-sm mono"
            type="number"
            min="0"
            max="15"
            bind:value={scanLineNum}
          />
        </label>
        <label class="field">
          <span>Start</span>
          <input
            class="input input-sm mono"
            type="number"
            min="0"
            max="255"
            bind:value={scanStart}
          />
        </label>
        <label class="field">
          <span>End</span>
          <input class="input input-sm mono" type="number" min="0" max="255" bind:value={scanEnd} />
        </label>
        <label class="field">
          <span>Timeout ms</span>
          <input
            class="input input-sm mono"
            type="number"
            min="100"
            max="3000"
            step="50"
            bind:value={scanTimeoutMs}
          />
        </label>
        <div class="preset-row">
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => {
              scanStart = 1;
              scanEnd = 32;
            }}
          >
            1–32
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => {
              scanStart = 1;
              scanEnd = 64;
            }}
          >
            1–64
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => {
              scanStart = 1;
              scanEnd = 255;
            }}
          >
            1–255
          </button>
        </div>
        <button
          type="submit"
          class="btn btn-primary btn-sm"
          disabled={!configuredGateway || scanningLine}
        >
          <Icon name="search" size={12} />
          {scanningLine ? 'Scanning...' : 'Scan Line'}
        </button>
      </form>

      {#if lineScanError}
        <div class="banner banner-err">{lineScanError}</div>
      {/if}

      <div class="card-scroll">
        {#if lineScanResult}
          <div class="scan-summary micro-label">
            Scanned {lineScanResult.scanned} address(es) on {lineScanResult.area}.{lineScanResult.line}.*
            — <strong>{lineScanResult.found.length}</strong> responded
          </div>
          {#if lineScanResult.found.length === 0}
            <div class="empty-inline muted">No devices responded in the scanned range.</div>
          {:else}
            <table class="data-table">
              <thead>
                <tr>
                  <th>Address</th>
                  <th>Mask</th>
                  <th>Project Match</th>
                  <th style="text-align: right;">Actions</th>
                </tr>
              </thead>
              <tbody>
                {#each lineScanResult.found as dev (dev.individual_address)}
                  {@const match = deviceByPa.get(dev.individual_address)}
                  <tr>
                    <td class="mono" style="font-weight: 600;">{dev.individual_address}</td>
                    <td><span class="pill mono">{dev.mask_version}</span></td>
                    <td>
                      {#if match}
                        <button
                          type="button"
                          class="btn btn-ghost btn-sm"
                          onclick={() => onSelectDevice(match.id)}
                        >
                          {match.name}
                          <Icon name="arrow-right" size={11} />
                        </button>
                      {:else}
                        <span class="muted">Not in project</span>
                      {/if}
                    </td>
                    <td style="text-align: right;">
                      <div style="display: inline-flex; gap: 4px; justify-content: flex-end;">
                        <button
                          type="button"
                          class="btn btn-secondary btn-sm"
                          onclick={() => void handleReadInfo(dev.individual_address)}
                        >
                          Info
                        </button>
                        <button
                          type="button"
                          class="btn btn-primary btn-sm"
                          disabled={uploadingPa !== null || activeProjectId === null}
                          title="Upload device info, parameters, and links from bus into project database"
                          onclick={() => void handleUploadFromBus(dev.individual_address)}
                        >
                          <Icon name="upload" size={12} />
                          {uploadingPa === dev.individual_address ? 'Uploading...' : 'Upload to DB'}
                        </button>
                      </div>
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        {:else}
          <div class="empty-inline muted">
            Choose an Area/Line range above and click <strong>Scan Line</strong>.
          </div>
        {/if}
      </div>
    </section>

    <!-- Panel 2: Device Info & Lifecycle -->
    <section class="diag-card">
      <header class="card-head">
        <div class="card-title">
          <span class="icon-well green"><Icon name="cpu" size={14} /></span>
          <div>
            <strong>Device Info &amp; Lifecycle</strong>
            <div class="micro-label">Inspect properties, Load/Run states, Restart or Unload</div>
          </div>
        </div>
      </header>

      <div class="pa-bar">
        <input
          class="input input-sm mono"
          type="text"
          placeholder="PA (e.g. 1.2.10)"
          bind:value={infoPa}
          style="width: 120px;"
        />
        {#if projectDevices.length > 0}
          <select
            class="select select-sm"
            value=""
            onchange={(e) => {
              if (e.currentTarget.value) {
                void handleReadInfo(e.currentTarget.value);
              }
            }}
          >
            <option value="">Pick project device...</option>
            {#each projectDevices as dev (dev.id)}
              <option value={dev.individual_address}>
                {dev.individual_address} {dev.name ? `· ${dev.name}` : ''}
              </option>
            {/each}
          </select>
        {/if}
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={!configuredGateway || !infoPa.trim() || loadingInfo}
          onclick={() => void handleReadInfo()}
        >
          <Icon name="refresh" size={12} />
          {loadingInfo ? 'Reading...' : 'Read Info'}
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          disabled={!configuredGateway ||
            !infoPa.trim() ||
            activeProjectId === null ||
            uploadingPa !== null}
          title="Import/update this device from the KNX bus into the project database"
          onclick={() => void handleUploadFromBus()}
        >
          <Icon name="upload" size={12} />
          {uploadingPa === infoPa.trim() && uploadingPa !== null ? 'Uploading...' : 'Upload to DB'}
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          disabled={!configuredGateway || !infoPa.trim() || actionBusy !== null}
          onclick={() => void handleRestartDevice()}
          title="Send A_Restart to device"
        >
          {actionBusy === 'restart' ? 'Restarting...' : 'Restart'}
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-sm danger-btn"
          disabled={!configuredGateway || !infoPa.trim() || actionBusy !== null}
          onclick={() => void handleUnloadDevice()}
          title="Unload application and tables from device"
        >
          {actionBusy === 'unload' ? 'Unloading...' : 'Unload'}
        </button>
      </div>

      {#if infoError}
        <div class="banner banner-err">{infoError}</div>
      {/if}
      {#if infoMessage}
        <div class="banner banner-ok">{infoMessage}</div>
      {/if}

      <div class="card-scroll" style="padding: 14px 16px;">
        {#if deviceInfo}
          <div class="kv-grid">
            <div class="kv">
              <span class="micro-label">Individual Address</span>
              <strong class="mono">{deviceInfo.individual_address}</strong>
            </div>
            <div class="kv">
              <span class="micro-label">Mask Version</span>
              <strong class="mono">{deviceInfo.mask_version}</strong>
            </div>
            <div class="kv">
              <span class="micro-label">Manufacturer</span>
              <span class="mono">{deviceInfo.manufacturer_id ?? '—'}</span>
            </div>
            <div class="kv">
              <span class="micro-label">Serial Number</span>
              <span class="mono">{deviceInfo.serial_number_hex ?? '—'}</span>
            </div>
            <div class="kv">
              <span class="micro-label">Hardware Type</span>
              <span class="mono">{deviceInfo.hardware_type_hex ?? '—'}</span>
            </div>
            <div class="kv">
              <span class="micro-label">App Version</span>
              <span class="mono">
                {#if deviceInfo.application_number !== null}
                  #{deviceInfo.application_number} v{deviceInfo.application_version} ({deviceInfo.program_version_hex})
                {:else}
                  {deviceInfo.program_version_hex ?? '—'}
                {/if}
              </span>
            </div>
            <div class="kv">
              <span class="micro-label">Run State</span>
              <span class="pill">{deviceInfo.run_state ?? '—'}</span>
            </div>
            <div class="kv">
              <span class="micro-label">Programming LED</span>
              <span class="pill {deviceInfo.programming_mode ? 'pill-amber' : ''}">
                {deviceInfo.programming_mode === null
                  ? '—'
                  : deviceInfo.programming_mode
                    ? 'Active (ON)'
                    : 'Off'}
              </span>
            </div>
          </div>

          <div class="lsm-row">
            <span class="micro-label">Load States:</span>
            <span class="pill mono">Addr: {deviceInfo.load_state_addr_table ?? '—'}</span>
            <span class="pill mono">Assoc: {deviceInfo.load_state_assoc_table ?? '—'}</span>
            <span class="pill mono">App: {deviceInfo.load_state_app_program ?? '—'}</span>
          </div>
        {:else}
          <div class="empty-inline muted">
            Enter a Physical Address or pick a device to read live KNX properties and LSM states.
          </div>
        {/if}
      </div>
    </section>

    <!-- Panel 3: Programming Mode Finder -->
    <section class="diag-card">
      <header class="card-head">
        <div class="card-title">
          <span class="icon-well amber"><Icon name="radio" size={14} /></span>
          <div>
            <strong>Programming Mode Finder</strong>
            <div class="micro-label">Find all devices currently with their programming button ON</div>
          </div>
        </div>
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          disabled={!configuredGateway || scanningProg}
          onclick={() => void handleScanProgMode()}
        >
          <Icon name="radio" size={12} />
          {scanningProg ? 'Checking...' : 'Find Devices'}
        </button>
      </header>

      {#if progError}
        <div class="banner banner-err">{progError}</div>
      {/if}

      <div class="card-scroll" style="padding: 14px 16px;">
        {#if !progScanned}
          <div class="empty-inline muted">
            Press the physical programming button on one or more devices and click <strong>Find Devices</strong>.
          </div>
        {:else if progDevices.length === 0}
          <div class="empty-inline muted">No devices reported active Programming Mode.</div>
        {:else}
          <div class="prog-list">
            {#each progDevices as pa (pa)}
              {@const match = deviceByPa.get(pa)}
              <div class="prog-chip">
                <span class="mono" style="font-weight: 600;">{pa}</span>
                {#if match}
                  <span class="muted">· {match.name}</span>
                {/if}
                <button
                  type="button"
                  class="btn btn-secondary btn-sm"
                  onclick={() => void handleReadInfo(pa)}
                >
                  Read Info
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </section>

    <!-- Panel 4: Batch Commissioning -->
    <section class="diag-card">
      <header class="card-head">
        <div class="card-title">
          <span class="icon-well cyan"><Icon name="zap" size={14} /></span>
          <div>
            <strong>Batch Commissioning</strong>
            <div class="micro-label">
              Queue sequential Partial or Full downloads ({selectedBatchList.length} selected)
            </div>
          </div>
        </div>
        <div style="display: flex; align-items: center; gap: 6px;">
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            disabled={!configuredGateway || selectedBatchList.length === 0 || batchBusy}
            onclick={() => void handleBatchCommission('partial')}
          >
            Partial ({selectedBatchList.length})
          </button>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={!configuredGateway || selectedBatchList.length === 0 || batchBusy}
            onclick={() => void handleBatchCommission('full')}
          >
            Full ({selectedBatchList.length})
          </button>
        </div>
      </header>

      {#if batchError}
        <div class="banner banner-err">{batchError}</div>
      {/if}
      {#if batchFeedback}
        <div class="banner banner-ok">{batchFeedback}</div>
      {/if}

      <div class="batch-toolbar">
        <button type="button" class="btn btn-ghost btn-sm" onclick={() => selectAllBatch(true)}>
          Select All ({commissionableDevices.length})
        </button>
        <button type="button" class="btn btn-ghost btn-sm" onclick={() => selectAllBatch(false)}>
          Clear
        </button>
      </div>

      <div class="card-scroll">
        {#if activeProjectId === null || commissionableDevices.length === 0}
          <div class="empty-inline muted">
            Select a project with catalog-linked devices to batch commission.
          </div>
        {:else}
          <table class="data-table">
            <thead>
              <tr>
                <th style="width: 36px;"></th>
                <th>PA</th>
                <th>Device</th>
                <th>Status</th>
              </tr>
            </thead>
            <tbody>
              {#each commissionableDevices as dev (dev.id)}
                <tr>
                  <td>
                    <input
                      type="checkbox"
                      checked={Boolean(selectedBatchIds[dev.id])}
                      onchange={(e) => {
                        selectedBatchIds = {
                          ...selectedBatchIds,
                          [dev.id]: e.currentTarget.checked,
                        };
                      }}
                    />
                  </td>
                  <td class="mono" style="font-weight: 600;">{dev.individual_address}</td>
                  <td>{dev.name || dev.product_ref_id || 'Device'}</td>
                  <td>
                    {#if dev.last_flashed_image_hash}
                      <span class="pill pill-green">Synced</span>
                    {:else}
                      <span class="pill pill-amber">Unflashed</span>
                    {/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </div>
    </section>
  </div>
</div>

<style>
  .diag-shell {
    height: 100%;
    overflow-y: auto;
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .gateway-alert {
    padding: 10px 14px;
    border-radius: var(--radius-sm);
    border: 1px solid rgba(245, 158, 11, 0.35);
    background: rgba(245, 158, 11, 0.1);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .diag-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(460px, 1fr));
    gap: 16px;
  }

  .diag-card {
    background: var(--bg-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    min-height: 270px;
    max-height: 440px;
  }

  .card-head {
    padding: 12px 16px;
    border-bottom: 1px solid var(--border-subtle);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .card-title {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .scan-form,
  .pa-bar {
    padding: 10px 16px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-canvas);
    display: flex;
    align-items: flex-end;
    gap: 8px;
    flex-wrap: wrap;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 11px;
    color: var(--text-muted);
  }

  .field input {
    width: 68px;
  }

  .preset-row {
    display: inline-flex;
    gap: 2px;
  }

  .batch-toolbar {
    padding: 6px 12px;
    border-bottom: 1px solid var(--border-subtle);
    display: flex;
    gap: 6px;
    background: var(--bg-canvas);
  }

  .card-scroll {
    flex: 1;
    overflow: auto;
  }

  .scan-summary {
    padding: 8px 16px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .empty-inline {
    padding: 20px 16px;
    font-size: 12.5px;
  }

  .kv-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px 16px;
  }

  .kv {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .lsm-row {
    margin-top: 14px;
    padding-top: 10px;
    border-top: 1px solid var(--border-subtle);
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .prog-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .prog-chip {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 12px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-elevated);
  }

  .banner {
    padding: 8px 16px;
    font-size: 12.5px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .banner-ok {
    background: rgba(34, 197, 94, 0.1);
  }

  .banner-err {
    background: rgba(239, 68, 68, 0.12);
  }

  .danger-btn {
    color: #ef4444;
  }

  .upload-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }

  .upload-feedback-copy {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
</style>
