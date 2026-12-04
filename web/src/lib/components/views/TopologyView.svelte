<script lang="ts">
  import { createDevice } from '../../api/client';
  import type {
    CatalogProduct,
    CommissioningJob,
    DeviceRecord,
    GroupAddressRecord,
    ProjectTopology,
  } from '../../api/types';
  import type { TimestampedTelegram } from '../../types/ui';
  import Icon from '../ui/Icon.svelte';
  import DeviceInspector from './DeviceInspector.svelte';

  interface Props {
    activeProjectId: number | null;
    topology: ProjectTopology | null;
    topologyLoading: boolean;
    catalogProducts: CatalogProduct[];
    groupAddresses: GroupAddressRecord[];
    configuredGateway: string | null;
    jobs: CommissioningJob[];
    telegrams: TimestampedTelegram[];
    selectedDeviceId: string | null;
    onSelectDevice: (deviceId: string | null) => void;
    onTopologyChanged: () => void;
    onOpenGatewayWizard: () => void;
    onCommissionStarted: (job: CommissioningJob) => void;
    onGroupAddressesChanged?: () => void;
  }

  let {
    activeProjectId,
    topology,
    topologyLoading,
    catalogProducts,
    groupAddresses,
    configuredGateway,
    jobs,
    telegrams,
    selectedDeviceId,
    onSelectDevice,
    onTopologyChanged,
    onOpenGatewayWizard,
    onCommissionStarted,
    onGroupAddressesChanged = undefined,
  }: Props = $props();

  let searchQuery = $state('');
  let showAddForm = $state(false);
  let newLineId = $state('');
  let newPa = $state('1.1.10');
  let newName = $state('');
  let newProductId = $state('');
  let createBusy = $state(false);
  let createError = $state<string | null>(null);
  let collapsedLines = $state<Record<string, boolean>>({});

  $effect(() => {
    if (topology && topology.lines.length > 0 && !newLineId) {
      newLineId = topology.lines[0].id;
    }
  });

  const productNames = $derived.by(() => {
    const map = new Map<string, string>();
    for (const prod of catalogProducts) {
      map.set(prod.id, prod.text || prod.order_number);
    }
    return map;
  });

  function friendlyDeviceName(dev: DeviceRecord): string {
    if (dev.name && dev.name.trim().length > 0) return dev.name;
    if (dev.product_ref_id) {
      const found = productNames.get(dev.product_ref_id);
      if (found) return found;
    }
    return dev.individual_address;
  }

  function isDeviceSynced(dev: DeviceRecord): boolean {
    return (
      dev.application_program_loaded &&
      dev.communication_part_loaded &&
      dev.parameters_loaded
    );
  }

  const filteredDeviceIds = $derived.by(() => {
    if (!topology) return new Set<string>();
    const q = searchQuery.trim().toLowerCase();
    if (!q) return new Set(topology.devices.map((d) => d.id));
    return new Set(
      topology.devices
        .filter(
          (d) =>
            d.individual_address.toLowerCase().includes(q) ||
            friendlyDeviceName(d).toLowerCase().includes(q) ||
            (d.product_ref_id?.toLowerCase().includes(q) ?? false),
        )
        .map((d) => d.id),
    );
  });

  const selectedDevice = $derived.by((): DeviceRecord | null => {
    if (!topology || topology.devices.length === 0) return null;
    if (selectedDeviceId) {
      const found = topology.devices.find((d) => d.id === selectedDeviceId);
      if (found) return found;
    }
    return topology.devices[0];
  });

  function toggleLine(lineId: string) {
    collapsedLines = { ...collapsedLines, [lineId]: !collapsedLines[lineId] };
  }

  async function handleAddDevice(e: SubmitEvent) {
    e.preventDefault();
    if (!activeProjectId || !newLineId || !newPa.trim() || !newName.trim()) return;
    createBusy = true;
    createError = null;
    try {
      const created = await createDevice(activeProjectId, {
        line_id: newLineId,
        individual_address: newPa.trim(),
        name: newName.trim(),
        product_ref_id: newProductId || undefined,
      });
      newName = '';
      showAddForm = false;
      await onTopologyChanged();
      onSelectDevice(created.id);
    } catch (err) {
      createError = err instanceof Error ? err.message : String(err);
    } finally {
      createBusy = false;
    }
  }
</script>

<div class="topology-split">
  <!-- Left Tree Sidebar -->
  <aside class="topo-tree-pane" aria-label="Project topology tree">
    {#if topology}
      <div class="pane-header">
        <div class="pane-title-wrap">
          <span class="icon-well green" style="width: 24px; height: 24px;">
            <Icon name="folder" size={12} />
          </span>
          <strong class="truncate">{topology.name}</strong>
        </div>
        <span class="pill mono">{topology.devices.length}</span>
      </div>
    {/if}

    <div class="tree-toolbar">
      <div class="tree-search">
        <Icon name="search" size={13} />
        <input
          class="input input-sm"
          type="text"
          placeholder="Filter PA, name, product..."
          bind:value={searchQuery}
        />
      </div>
      {#if activeProjectId !== null}
        <button
          type="button"
          class="btn btn-primary btn-sm"
          title="Add Device"
          onclick={() => (showAddForm = !showAddForm)}
        >
          <Icon name="plus" size={13} />
        </button>
      {/if}
    </div>

    {#if showAddForm && topology}
      <form class="add-device-form" onsubmit={handleAddDevice}>
        <div class="micro-label">Add Device Instance</div>
        <select class="select select-sm" bind:value={newLineId}>
          {#each topology.lines as line (line.id)}
            <option value={line.id}>Line {line.address} ({line.name || line.knx_id})</option>
          {/each}
        </select>
        <input class="input input-sm mono" type="text" placeholder="1.1.10" bind:value={newPa} required />
        <input class="input input-sm" type="text" placeholder="Device name" bind:value={newName} required />
        <select class="select select-sm" bind:value={newProductId}>
          <option value="">No catalog product</option>
          {#each catalogProducts as prod (prod.id)}
            <option value={prod.id}>{prod.order_number} — {prod.text}</option>
          {/each}
        </select>
        {#if createError}
          <div class="banner banner-err">{createError}</div>
        {/if}
        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-sm" disabled={createBusy}>
            {createBusy ? 'Adding...' : 'Add'}
          </button>
          <button type="button" class="btn btn-ghost btn-sm" onclick={() => (showAddForm = false)}>
            Cancel
          </button>
        </div>
      </form>
    {/if}

    <div class="tree-scroll">
      {#if activeProjectId === null}
        <div class="empty-state">
          <span class="mono">Select or import a project from the top bar.</span>
        </div>
      {:else if topologyLoading && !topology}
        <div class="empty-state">
          <span class="mono">Loading topology...</span>
        </div>
      {:else if topology}
        {#each topology.areas as area (area.id)}
          <div class="area-group">
            <div class="area-head">
              <span class="micro-label mono">Area {area.address}</span>
              <span class="truncate muted">{area.name || area.knx_id}</span>
            </div>

            {#each topology.lines.filter((l) => l.area_id === area.id) as line (line.id)}
              {@const lineDevices = topology.devices.filter(
                (d) => d.line_id === line.id && filteredDeviceIds.has(d.id),
              )}
              <div class="line-group">
                <button
                  type="button"
                  class="line-head"
                  onclick={() => toggleLine(line.id)}
                >
                  <span class="line-head-left">
                    <Icon
                      name={collapsedLines[line.id] ? 'chevron-right' : 'chevron-down'}
                      size={12}
                    />
                    <span class="mono">Line {area.address}.{line.address}</span>
                  </span>
                  <span class="mono muted">{lineDevices.length}</span>
                </button>

                {#if !collapsedLines[line.id]}
                  <div class="device-list">
                    {#each lineDevices as dev (dev.id)}
                      <button
                        type="button"
                        class="device-row"
                        class:active={selectedDevice?.id === dev.id}
                        onclick={() => onSelectDevice(dev.id)}
                      >
                        <span class="dev-pa mono">{dev.individual_address}</span>
                        <span class="dev-name truncate">
                          {friendlyDeviceName(dev)}
                        </span>
                        <span
                          class="led {isDeviceSynced(dev) ? 'led-green' : 'led-amber'}"
                          title={isDeviceSynced(dev) ? 'Synced' : 'Needs download'}
                        ></span>
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>
            {/each}
          </div>
        {/each}
      {/if}
    </div>
  </aside>

  <!-- Right Device Inspector -->
  <div class="topo-detail-pane">
    {#if selectedDevice}
      <DeviceInspector
        device={selectedDevice}
        productName={selectedDevice.product_ref_id
          ? (productNames.get(selectedDevice.product_ref_id) ?? null)
          : null}
        {groupAddresses}
        {configuredGateway}
        {jobs}
        {telegrams}
        {onOpenGatewayWizard}
        {onCommissionStarted}
        {onGroupAddressesChanged}
        {onTopologyChanged}
        onDeviceDeleted={(deletedId) => {
          if (selectedDeviceId === deletedId) {
            onSelectDevice(null);
          }
          onTopologyChanged();
        }}
      />
    {:else}
      <div class="empty-state" style="height: 100%;">
        <Icon name="cpu" size={28} />
        <span>Select a device from the topology tree to inspect parameters, links, diff, or commission.</span>
      </div>
    {/if}
  </div>
</div>

<style>
  .topology-split {
    height: 100%;
    display: flex;
    min-width: 0;
  }

  .topo-tree-pane {
    width: 320px;
    flex-shrink: 0;
    border-right: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    flex-direction: column;
  }

  .pane-header {
    padding: 14px 16px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .pane-title-wrap {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
    font-size: 13.5px;
  }

  .tree-toolbar {
    padding: 10px 12px;
    border-bottom: 1px solid var(--border-subtle);
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .tree-search {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-muted);
  }

  .tree-search .input {
    flex: 1;
  }

  .add-device-form {
    padding: 10px;
    border-bottom: 1px solid var(--border-default);
    background: var(--bg-elevated);
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  .form-actions {
    display: flex;
    gap: 6px;
  }

  .tree-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .area-group {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .area-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 8px;
    font-size: 11.5px;
  }

  .line-group {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .line-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    padding: 6px 8px;
    border: none;
    border-radius: var(--radius-sm);
    background: var(--bg-elevated);
    color: var(--text-secondary);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    transition: background-color 0.12s ease, color 0.12s ease;
  }

  .line-head:hover {
    color: var(--text-primary);
    background: var(--bg-hover);
  }

  .line-head-left {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .device-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding-left: 8px;
  }

  .device-row {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    height: 36px;
    padding: 0 10px;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    text-align: left;
    cursor: pointer;
    transition: background-color 0.12s ease, color 0.12s ease;
  }

  .device-row:hover {
    background: var(--bg-hover);
  }

  .device-row.active {
    background: var(--accent-dim);
    color: var(--accent-text);
  }

  .dev-pa {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--accent-text);
    width: 56px;
    flex-shrink: 0;
  }

  .dev-name {
    flex: 1;
    font-size: 12.5px;
    color: var(--text-primary);
  }

  .topo-detail-pane {
    flex: 1;
    min-width: 0;
  }
</style>
