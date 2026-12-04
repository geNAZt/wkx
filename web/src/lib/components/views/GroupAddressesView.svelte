<script lang="ts">
  import { untrack } from 'svelte';
  import {
    createGroupAddress,
    getLatestGroupValues,
    listProjectGroupAddressUsages,
  } from '../../api/client';
  import type {
    GroupAddressLinkUsage,
    GroupAddressRecord,
    GroupValueEvent,
  } from '../../api/types';
  import type { TimestampedTelegram } from '../../types/ui';
  import { formatDptValue } from '../../utils/dpt';
  import Icon from '../ui/Icon.svelte';
  import GroupAddressHistoryModal from '../wizards/GroupAddressHistoryModal.svelte';

  interface Props {
    activeProjectId: number | null;
    groupAddresses: GroupAddressRecord[];
    configuredGateway: string | null;
    telegrams: TimestampedTelegram[];
    onGroupAddressesUpdated: () => void;
    onSelectDevice: (deviceId: string) => void;
  }

  interface MainGroupNode {
    main: string;
    count: number;
    middles: { middle: string; count: number }[];
  }

  let {
    activeProjectId,
    groupAddresses,
    configuredGateway,
    telegrams,
    onGroupAddressesUpdated,
    onSelectDevice,
  }: Props = $props();

  let selectedPrefix = $state<string | null>(null); // e.g. "2" or "2/1"
  let searchQuery = $state('');
  let showCreateForm = $state(false);
  let newAddress = $state('1/0/1');
  let newName = $state('');
  let newDpt = $state('DPST-1-1');
  let newDescription = $state('');
  let createBusy = $state(false);
  let createError = $state<string | null>(null);
  let copiedId = $state<string | null>(null);

  let usagesByGaId = $state<Record<string, GroupAddressLinkUsage[]>>({});
  let latestValues = $state<Record<string, GroupValueEvent>>({});
  let lastTelegramSeq = $state(0);
  let selectedGaForUsage = $state<GroupAddressRecord | null>(null);
  let historyModalGa = $state<GroupAddressRecord | null>(null);

  $effect(() => {
    const pid = activeProjectId;
    untrack(() => {
      if (pid === null) {
        usagesByGaId = {};
        selectedGaForUsage = null;
        return;
      }
      void loadUsagesAndValues(pid);
    });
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
      latestValues = { ...latestValues, ...updates };
    }
  });

  async function loadUsagesAndValues(projectId: number) {
    try {
      const [usages, values] = await Promise.all([
        listProjectGroupAddressUsages(projectId),
        getLatestGroupValues(),
      ]);
      if (activeProjectId !== projectId) return;
      usagesByGaId = usages;
      latestValues = { ...values, ...latestValues };
    } catch {
      // Ignore transient errors
    }
  }

  const treeNodes = $derived.by((): MainGroupNode[] => {
    const mainMap = new Map<string, { count: number; middles: Map<string, number> }>();
    for (const ga of groupAddresses) {
      const parts = ga.address.split('/');
      const main = parts[0] ?? '0';
      const middle = parts.length >= 2 ? parts[1] : null;
      let mainEntry = mainMap.get(main);
      if (!mainEntry) {
        mainEntry = { count: 0, middles: new Map() };
        mainMap.set(main, mainEntry);
      }
      mainEntry.count += 1;
      if (middle !== null) {
        mainEntry.middles.set(middle, (mainEntry.middles.get(middle) ?? 0) + 1);
      }
    }

    return Array.from(mainMap.entries())
      .sort(([a], [b]) => Number(a) - Number(b))
      .map(([main, data]) => ({
        main,
        count: data.count,
        middles: Array.from(data.middles.entries())
          .sort(([a], [b]) => Number(a) - Number(b))
          .map(([middle, count]) => ({ middle, count })),
      }));
  });

  const filteredGAs = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    return groupAddresses.filter((ga) => {
      if (selectedPrefix) {
        const parts = ga.address.split('/');
        if (selectedPrefix.includes('/')) {
          const [m, mid] = selectedPrefix.split('/');
          if (parts[0] !== m || parts[1] !== mid) return false;
        } else if (parts[0] !== selectedPrefix) {
          return false;
        }
      }
      if (!q) return true;
      return (
        ga.address.toLowerCase().includes(q) ||
        ga.name.toLowerCase().includes(q) ||
        (ga.datapoint_type?.toLowerCase().includes(q) ?? false) ||
        (ga.description?.toLowerCase().includes(q) ?? false)
      );
    });
  });

  const selectedUsages = $derived(
    selectedGaForUsage ? (usagesByGaId[selectedGaForUsage.id] ?? []) : [],
  );

  async function handleCreate(e: SubmitEvent) {
    e.preventDefault();
    if (!activeProjectId || !newAddress.trim() || !newName.trim()) return;
    createBusy = true;
    createError = null;
    try {
      await createGroupAddress(activeProjectId, {
        address: newAddress.trim(),
        name: newName.trim(),
        datapoint_type: newDpt.trim() || undefined,
        description: newDescription.trim() || undefined,
      });
      newName = '';
      newDescription = '';
      showCreateForm = false;
      onGroupAddressesUpdated();
    } catch (err) {
      createError = err instanceof Error ? err.message : String(err);
    } finally {
      createBusy = false;
    }
  }

  async function copyAddress(ga: GroupAddressRecord) {
    try {
      await navigator.clipboard.writeText(ga.address);
      copiedId = ga.id;
      setTimeout(() => {
        if (copiedId === ga.id) copiedId = null;
      }, 1200);
    } catch {
      // Clipboard unavailable
    }
  }

  function formatShortCoRef(refId: string): string {
    const idx = refId.indexOf('_O-');
    return idx >= 0 ? refId.slice(idx + 1) : refId;
  }
</script>

<div class="ga-split">
  <!-- Left 3-Level Hierarchy Tree -->
  <aside class="ga-tree-pane" aria-label="Group address hierarchy">
    <div class="tree-head">
      <span class="micro-label">3-Level Hierarchy</span>
    </div>

    <div class="tree-scroll">
      <button
        type="button"
        class="tree-node"
        class:active={selectedPrefix === null}
        onclick={() => (selectedPrefix = null)}
      >
        <span>All Group Addresses</span>
        <span class="mono muted">{groupAddresses.length}</span>
      </button>

      {#each treeNodes as node (node.main)}
        <div class="main-group">
          <button
            type="button"
            class="tree-node"
            class:active={selectedPrefix === node.main}
            onclick={() => (selectedPrefix = node.main)}
          >
            <span class="mono">{node.main}/*/*</span>
            <span class="mono muted">{node.count}</span>
          </button>

          {#each node.middles as mid (node.main + '/' + mid.middle)}
            <button
              type="button"
              class="tree-node sub"
              class:active={selectedPrefix === `${node.main}/${mid.middle}`}
              onclick={() => (selectedPrefix = `${node.main}/${mid.middle}`)}
            >
              <span class="mono">{node.main}/{mid.middle}/*</span>
              <span class="mono muted">{mid.count}</span>
            </button>
          {/each}
        </div>
      {/each}
    </div>
  </aside>

  <!-- Right GA Table + Where-Used -->
  <div class="ga-main-pane">
    <div class="ga-toolbar">
      <div class="toolbar-left">
        <span class="icon-well cyan"><Icon name="network" size={14} /></span>
        <div class="search-box">
          <Icon name="search" size={13} />
          <input
            class="input input-sm"
            type="text"
            placeholder="Filter GA address, name, DPT..."
            bind:value={searchQuery}
          />
        </div>
        <span class="pill mono">{filteredGAs.length} shown</span>
        {#if selectedPrefix}
          <button
            type="button"
            class="btn btn-ghost btn-sm mono"
            onclick={() => (selectedPrefix = null)}
          >
            Filter: {selectedPrefix}/* ×
          </button>
        {/if}
      </div>

      {#if activeProjectId !== null}
        <button
          type="button"
          class="btn btn-primary btn-sm"
          onclick={() => (showCreateForm = !showCreateForm)}
        >
          <Icon name="plus" size={13} />
          New Group Address
        </button>
      {/if}
    </div>

    {#if showCreateForm && activeProjectId !== null}
      <form class="create-ga-bar" onsubmit={handleCreate}>
        <input
          class="input input-sm mono"
          type="text"
          placeholder="1/0/1"
          bind:value={newAddress}
          required
          style="width: 96px;"
        />
        <input
          class="input input-sm"
          type="text"
          placeholder="Name (e.g. Kitchen Ceiling)"
          bind:value={newName}
          required
        />
        <input
          class="input input-sm mono"
          type="text"
          placeholder="DPST-1-1"
          bind:value={newDpt}
          style="width: 110px;"
        />
        <input
          class="input input-sm"
          type="text"
          placeholder="Description (optional)"
          bind:value={newDescription}
        />
        <button type="submit" class="btn btn-primary btn-sm" disabled={createBusy}>
          {createBusy ? 'Saving...' : 'Create'}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" onclick={() => (showCreateForm = false)}>
          Cancel
        </button>
      </form>
      {#if createError}
        <div class="banner banner-err" style="margin: 8px 14px 0;">{createError}</div>
      {/if}
    {/if}

    <div class="ga-table-scroll">
      {#if activeProjectId === null}
        <div class="empty-state">
          <span class="mono">Select a project to inspect Group Addresses.</span>
        </div>
      {:else if filteredGAs.length === 0}
        <div class="empty-state">
          <Icon name="network" size={24} />
          <span class="mono">No Group Addresses match the current view.</span>
        </div>
      {:else}
        <table class="data-table">
          <thead>
            <tr>
              <th>Address</th>
              <th>Name</th>
              <th>Type</th>
              <th>Live Value / Test</th>
              <th>Used By</th>
              <th>Description</th>
            </tr>
          </thead>
          <tbody>
            {#each filteredGAs as ga (ga.id)}
              {@const ev = latestValues[ga.address]}
              {@const links = usagesByGaId[ga.id] ?? []}
              {@const isSelected = selectedGaForUsage?.id === ga.id}
              <tr
                class:selected-row={isSelected}
                onclick={() => (selectedGaForUsage = isSelected ? null : ga)}
              >
                <td>
                  <button
                    type="button"
                    class="addr-copy-btn mono"
                    title="Copy group address"
                    onclick={(e) => {
                      e.stopPropagation();
                      void copyAddress(ga);
                    }}
                  >
                    <span>{ga.address}</span>
                    <Icon name={copiedId === ga.id ? 'check' : 'copy'} size={11} />
                  </button>
                </td>
                <td class="ga-name">{ga.name}</td>
                <td>
                  {#if ga.datapoint_type}
                    <span class="pill">{ga.datapoint_type}</span>
                  {:else}
                    <span class="muted">—</span>
                  {/if}
                </td>
                <td>
                  <button
                    type="button"
                    class="val-pill mono"
                    title="Inspect live history, Read, and Write values"
                    onclick={(e) => {
                      e.stopPropagation();
                      historyModalGa = ga;
                    }}
                  >
                    <Icon name="activity" size={11} />
                    <span>{ev ? formatDptValue(ev.payload_hex, ga.datapoint_type) : 'Read / Write'}</span>
                  </button>
                </td>
                <td>
                  {#if links.length > 0}
                    <span class="pill pill-green mono">{links.length} device{links.length === 1 ? '' : 's'}</span>
                  {:else}
                    <span class="muted">Unused</span>
                  {/if}
                </td>
                <td class="muted">{ga.description ?? '—'}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>

    {#if selectedGaForUsage}
      <section class="where-used-panel" aria-label="Where used cross reference">
        <div class="where-used-header">
          <div>
            <strong class="mono">{selectedGaForUsage.address}</strong>
            <span> · {selectedGaForUsage.name} — Linked Devices ({selectedUsages.length})</span>
          </div>
          <div style="display: flex; align-items: center; gap: 8px;">
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              onclick={() => (historyModalGa = selectedGaForUsage)}
            >
              <Icon name="activity" size={12} />
              History / Read / Write
            </button>
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              aria-label="Close cross reference"
              onclick={() => (selectedGaForUsage = null)}
            >
              <Icon name="x" size={14} />
            </button>
          </div>
        </div>

        {#if selectedUsages.length === 0}
          <div class="muted" style="padding: 8px 0; font-size: 12.5px;">
            No devices are currently linked to this Group Address.
          </div>
        {:else}
          <div class="usage-list">
            {#each selectedUsages as u (`${u.device_id}:${u.com_object_ref_id}`)}
              <button
                type="button"
                class="usage-chip"
                onclick={() => onSelectDevice(u.device_id)}
                title="Open device in Topology"
              >
                <span class="mono" style="font-weight: 600;">{u.individual_address}</span>
                <span>{u.device_name || 'Device'}</span>
                <span class="mono muted">{formatShortCoRef(u.com_object_ref_id)}</span>
                <span class="pill {u.is_sending ? 'pill-cyan' : ''}">
                  {u.is_sending ? 'Sending' : 'Listening'}
                </span>
                <Icon name="arrow-right" size={12} />
              </button>
            {/each}
          </div>
        {/if}
      </section>
    {/if}
  </div>
</div>

<GroupAddressHistoryModal
  open={historyModalGa !== null}
  address={historyModalGa?.address ?? ''}
  name={historyModalGa?.name ?? ''}
  datapointType={historyModalGa?.datapoint_type ?? null}
  objectSize={null}
  {configuredGateway}
  {telegrams}
  onClose={() => (historyModalGa = null)}
  onValueUpdated={(ev) => {
    latestValues = { ...latestValues, [ev.destination]: ev };
  }}
/>

<style>
  .ga-split {
    height: 100%;
    display: flex;
    min-width: 0;
  }

  .ga-tree-pane {
    width: 245px;
    flex-shrink: 0;
    border-right: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    flex-direction: column;
  }

  .tree-head {
    padding: 14px 16px 10px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .tree-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .main-group {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .tree-node {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    height: 34px;
    padding: 0 10px;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-secondary);
    font-size: 12.5px;
    text-align: left;
    cursor: pointer;
    transition: background-color 0.12s ease, color 0.12s ease;
  }

  .tree-node.sub {
    height: 30px;
    padding-left: 22px;
    font-size: 12px;
  }

  .tree-node:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .tree-node.active {
    background: var(--accent-dim);
    color: var(--accent-text);
    font-weight: 600;
  }

  .ga-main-pane {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .ga-toolbar {
    padding: 14px 20px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .toolbar-left {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }

  .search-box {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
  }

  .search-box .input {
    width: 260px;
  }

  .create-ga-bar {
    padding: 12px 20px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }

  .ga-table-scroll {
    flex: 1;
    overflow: auto;
  }

  .data-table tbody tr {
    cursor: pointer;
  }

  .selected-row {
    background: var(--accent-dim);
  }

  .addr-copy-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 9px;
    border-radius: var(--radius-pill);
    border: 1px solid transparent;
    background: var(--accent-dim);
    color: var(--accent-text);
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
    transition: background-color 0.12s ease;
  }

  .addr-copy-btn:hover {
    border-color: var(--accent-border);
  }

  .val-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 9px;
    border-radius: var(--radius-pill);
    border: 1px solid var(--border-default);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 12px;
    cursor: pointer;
  }

  .val-pill:hover {
    border-color: var(--accent-border);
    color: var(--accent-text);
  }

  .ga-name {
    font-weight: 600;
  }

  .where-used-panel {
    border-top: 1px solid var(--border-default);
    background: var(--bg-panel);
    padding: 12px 20px;
    max-height: 210px;
    overflow-y: auto;
  }

  .where-used-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 8px;
    font-size: 13px;
  }

  .usage-list {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .usage-chip {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border: 1px solid var(--border-default);
    border-radius: var(--radius-sm);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 12px;
    cursor: pointer;
  }

  .usage-chip:hover {
    border-color: var(--accent-border);
    background: var(--bg-hover);
  }
</style>
