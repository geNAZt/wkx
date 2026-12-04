<script lang="ts">
  import { untrack } from 'svelte';
  import {
    deleteFloorPlan,
    deleteFloorPlanPin,
    floorPlanImageUrl,
    getLatestGroupValues,
    listFloorPlanPins,
    listFloorPlans,
    listProjectGroupAddressUsages,
    renameFloorPlan,
    uploadFloorPlan,
    upsertFloorPlanPin,
  } from '../../api/client';
  import type {
    DeviceRecord,
    FloorPlanPinRecord,
    FloorPlanRecord,
    GroupAddressLinkUsage,
    GroupAddressRecord,
    GroupValueEvent,
    ProjectTopology,
  } from '../../api/types';
  import type { TimestampedTelegram } from '../../types/ui';
  import { formatDptValue } from '../../utils/dpt';
  import { renderPdfToPng } from '../../utils/pdf';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    activeProjectId: number | null;
    topology: ProjectTopology | null;
    groupAddresses: GroupAddressRecord[];
    telegrams: TimestampedTelegram[];
    onSelectDevice: (deviceId: string) => void;
  }

  const PIN_COLORS = ['#3b82f6', '#22c55e', '#f59e0b', '#ef4444', '#a855f7', '#06b6d4'];

  let {
    activeProjectId,
    topology,
    groupAddresses,
    telegrams,
    onSelectDevice,
  }: Props = $props();

  let floorPlans = $state<FloorPlanRecord[]>([]);
  let activeFloorId = $state<string | null>(null);
  let pins = $state<FloorPlanPinRecord[]>([]);
  let loadingPlans = $state(false);
  let uploading = $state(false);
  let uploadNotice = $state<string | null>(null);
  let error = $state<string | null>(null);

  let deviceSearch = $state('');
  let showLiveValues = $state(true);
  let selectedDeviceId = $state<string | null>(null);

  // Editing selected pin metadata
  let editLabel = $state('');
  let editColor = $state('#3b82f6');
  let savingPinMeta = $state(false);

  // Floor rename inline prompt
  let renamingFloorId = $state<string | null>(null);
  let renameValue = $state('');

  // Pan & zoom canvas state
  let zoom = $state(1);
  let panX = $state(0);
  let panY = $state(0);
  let panning = $state(false);
  let panStartX = $state(0);
  let panStartY = $state(0);
  let panOriginX = $state(0);
  let panOriginY = $state(0);

  // Pin pointer dragging
  let draggingDeviceId = $state<string | null>(null);
  let dragMoved = $state(false);
  let stageEl = $state<HTMLDivElement | null>(null);
  let fileInputEl = $state<HTMLInputElement | null>(null);

  // Live GA telemetry for placed pins
  let gaById = $derived.by(() => {
    const map = new Map<string, GroupAddressRecord>();
    for (const ga of groupAddresses) {
      map.set(ga.id, ga);
    }
    return map;
  });
  let usagesByDeviceId = $state<
    Record<string, { ga: GroupAddressRecord; usage: GroupAddressLinkUsage }[]>
  >({});
  let latestValues = $state<Record<string, GroupValueEvent>>({});
  let lastTelegramSeq = $state(0);

  const projectDevices = $derived(topology?.devices ?? []);

  const deviceById = $derived.by(() => {
    const map = new Map<string, DeviceRecord>();
    for (const d of projectDevices) {
      map.set(d.id, d);
    }
    return map;
  });

  const activeFloor = $derived(floorPlans.find((f) => f.id === activeFloorId) ?? null);

  const placedDeviceIds = $derived(new Set(pins.map((p) => p.device_id)));

  const filteredDevices = $derived.by(() => {
    const q = deviceSearch.trim().toLowerCase();
    return projectDevices.filter((d) => {
      if (!q) return true;
      return (
        d.individual_address.toLowerCase().includes(q) ||
        d.name.toLowerCase().includes(q) ||
        (d.product_ref_id?.toLowerCase().includes(q) ?? false)
      );
    });
  });

  const unplacedDevices = $derived(filteredDevices.filter((d) => !placedDeviceIds.has(d.id)));
  const placedDevices = $derived(filteredDevices.filter((d) => placedDeviceIds.has(d.id)));

  const selectedPin = $derived(
    selectedDeviceId ? (pins.find((p) => p.device_id === selectedDeviceId) ?? null) : null,
  );
  const selectedDevice = $derived(
    selectedDeviceId ? (deviceById.get(selectedDeviceId) ?? null) : null,
  );

  $effect(() => {
    const pid = activeProjectId;
    untrack(() => {
      if (pid === null) {
        floorPlans = [];
        activeFloorId = null;
        pins = [];
        usagesByDeviceId = {};
        return;
      }
      void loadProjectFloorData(pid);
    });
  });

  $effect(() => {
    const fid = activeFloorId;
    untrack(() => {
      selectedDeviceId = null;
      if (!fid) {
        pins = [];
        return;
      }
      void loadPins(fid);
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

  async function loadProjectFloorData(projectId: number) {
    loadingPlans = true;
    error = null;
    try {
      const [plans, usages, values] = await Promise.all([
        listFloorPlans(projectId),
        listProjectGroupAddressUsages(projectId),
        getLatestGroupValues(),
      ]);
      if (activeProjectId !== projectId) return;
      floorPlans = plans;
      if (plans.length > 0 && (!activeFloorId || !plans.some((p) => p.id === activeFloorId))) {
        activeFloorId = plans[0].id;
      } else if (plans.length === 0) {
        activeFloorId = null;
      }

      const byDev: Record<string, { ga: GroupAddressRecord; usage: GroupAddressLinkUsage }[]> = {};
      for (const [gaId, list] of Object.entries(usages)) {
        const ga = gaById.get(gaId);
        if (!ga) continue;
        for (const u of list) {
          if (!byDev[u.device_id]) byDev[u.device_id] = [];
          byDev[u.device_id].push({ ga, usage: u });
        }
      }
      usagesByDeviceId = byDev;
      latestValues = { ...values, ...latestValues };
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      if (activeProjectId === projectId) {
        loadingPlans = false;
      }
    }
  }

  async function loadPins(floorId: string) {
    try {
      const loaded = await listFloorPlanPins(floorId);
      if (activeFloorId !== floorId) return;
      pins = loaded;
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function handleFilePicked(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const rawFile = input.files?.[0];
    input.value = '';
    if (!rawFile || activeProjectId === null) return;

    uploading = true;
    error = null;
    uploadNotice = null;
    try {
      let fileToUpload = rawFile;
      let width: number | undefined;
      let height: number | undefined;
      const baseName = rawFile.name.replace(/\.[^.]+$/, '') || 'Floor Plan';

      if (
        rawFile.type === 'application/pdf' ||
        rawFile.name.toLowerCase().endsWith('.pdf')
      ) {
        const rendered = await renderPdfToPng(rawFile, 1);
        fileToUpload = rendered.file;
        width = rendered.width;
        height = rendered.height;
        if (rendered.pageCount > 1) {
          uploadNotice = `Imported page 1 of ${rendered.pageCount} from ${rawFile.name}.`;
        }
      }

      const created = await uploadFloorPlan(activeProjectId, fileToUpload, {
        name: baseName,
        width,
        height,
      });
      floorPlans = [...floorPlans, created];
      activeFloorId = created.id;
      resetViewport();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      uploading = false;
    }
  }

  async function submitRename(floor: FloorPlanRecord) {
    const trimmed = renameValue.trim();
    renamingFloorId = null;
    if (!trimmed || trimmed === floor.name) return;
    try {
      const updated = await renameFloorPlan(floor.id, trimmed);
      floorPlans = floorPlans.map((f) => (f.id === floor.id ? updated : f));
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function handleDeleteFloor(floor: FloorPlanRecord) {
    if (!window.confirm(`Delete floor plan "${floor.name}" and all its device pins?`)) return;
    try {
      await deleteFloorPlan(floor.id);
      const next = floorPlans.filter((f) => f.id !== floor.id);
      floorPlans = next;
      if (activeFloorId === floor.id) {
        activeFloorId = next[0]?.id ?? null;
      }
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  function resetViewport() {
    zoom = 1;
    panX = 0;
    panY = 0;
  }

  function handleCanvasWheel(e: WheelEvent) {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.12 : 0.9;
    zoom = Math.max(0.4, Math.min(4, zoom * factor));
  }

  function handleCanvasPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest('.pin-node, .pin-inspector')) return;
    panning = true;
    panStartX = e.clientX;
    panStartY = e.clientY;
    panOriginX = panX;
    panOriginY = panY;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function handleCanvasPointerMove(e: PointerEvent) {
    if (draggingDeviceId && stageEl) {
      const rect = stageEl.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        const x = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
        const y = Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height));
        dragMoved = true;
        pins = pins.map((p) =>
          p.device_id === draggingDeviceId ? { ...p, x_norm: x, y_norm: y } : p,
        );
      }
      return;
    }
    if (panning) {
      panX = panOriginX + (e.clientX - panStartX);
      panY = panOriginY + (e.clientY - panStartY);
    }
  }

  async function handleCanvasPointerUp(e: PointerEvent) {
    if (panning) {
      panning = false;
      try {
        (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
      } catch {
        // Ignore if not captured
      }
    }
    if (draggingDeviceId) {
      const devId = draggingDeviceId;
      draggingDeviceId = null;
      if (dragMoved && activeFloorId) {
        const pin = pins.find((p) => p.device_id === devId);
        if (pin) {
          try {
            await upsertFloorPlanPin(activeFloorId, {
              device_id: pin.device_id,
              x_norm: pin.x_norm,
              y_norm: pin.y_norm,
              label: pin.label,
              color: pin.color,
            });
          } catch (err) {
            error = err instanceof Error ? err.message : String(err);
          }
        }
      }
      dragMoved = false;
    }
  }

  function selectPin(pin: FloorPlanPinRecord) {
    selectedDeviceId = pin.device_id;
    editLabel = pin.label ?? '';
    editColor = pin.color ?? '#3b82f6';
  }

  async function placeDevice(deviceId: string, xNorm = 0.5, yNorm = 0.5) {
    if (!activeFloorId) return;
    try {
      const existing = pins.find((p) => p.device_id === deviceId);
      const saved = await upsertFloorPlanPin(activeFloorId, {
        device_id: deviceId,
        x_norm: Math.max(0, Math.min(1, xNorm)),
        y_norm: Math.max(0, Math.min(1, yNorm)),
        label: existing?.label ?? null,
        color: existing?.color ?? '#3b82f6',
      });
      const idx = pins.findIndex((p) => p.device_id === deviceId);
      if (idx >= 0) {
        const next = [...pins];
        next[idx] = saved;
        pins = next;
      } else {
        pins = [...pins, saved];
      }
      selectPin(saved);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  function handleStageDrop(e: DragEvent) {
    e.preventDefault();
    const deviceId = e.dataTransfer?.getData('text/plain');
    if (!deviceId || !stageEl || !activeFloorId) return;
    const rect = stageEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const x = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const y = Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height));
    void placeDevice(deviceId, x, y);
  }

  async function handleSavePinMeta(e: SubmitEvent) {
    e.preventDefault();
    if (!activeFloorId || !selectedPin) return;
    savingPinMeta = true;
    try {
      const saved = await upsertFloorPlanPin(activeFloorId, {
        device_id: selectedPin.device_id,
        x_norm: selectedPin.x_norm,
        y_norm: selectedPin.y_norm,
        label: editLabel.trim() || null,
        color: editColor,
      });
      pins = pins.map((p) => (p.device_id === saved.device_id ? saved : p));
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      savingPinMeta = false;
    }
  }

  async function handleRemovePin(deviceId: string) {
    if (!activeFloorId) return;
    try {
      await deleteFloorPlanPin(activeFloorId, deviceId);
      pins = pins.filter((p) => p.device_id !== deviceId);
      if (selectedDeviceId === deviceId) {
        selectedDeviceId = null;
      }
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  function livePinBadge(deviceId: string): string | null {
    if (!showLiveValues) return null;
    const links = usagesByDeviceId[deviceId];
    if (!links || links.length === 0) return null;
    for (const item of links) {
      const ev = latestValues[item.ga.address];
      if (ev && ev.payload_hex) {
        return formatDptValue(ev.payload_hex, item.ga.datapoint_type);
      }
    }
    return null;
  }
</script>

<div class="fp-shell">
  <!-- Top Floor Bar -->
  <div class="fp-topbar">
    <div class="fp-tabs">
      <span class="icon-well cyan"><Icon name="map" size={14} /></span>
      {#each floorPlans as fp (fp.id)}
        {#if renamingFloorId === fp.id}
          <form
            class="rename-inline"
            onsubmit={(e) => {
              e.preventDefault();
              void submitRename(fp);
            }}
          >
            <input class="input input-sm" type="text" bind:value={renameValue} />
            <button type="submit" class="btn btn-primary btn-sm">Save</button>
          </form>
        {:else}
          <div class="floor-tab-wrap" class:active={activeFloorId === fp.id}>
            <button
              type="button"
              class="btn btn-sm {activeFloorId === fp.id ? 'btn-primary' : 'btn-ghost'}"
              onclick={() => {
                activeFloorId = fp.id;
                resetViewport();
              }}
              ondblclick={() => {
                renamingFloorId = fp.id;
                renameValue = fp.name;
              }}
            >
              {fp.name}
            </button>
            {#if activeFloorId === fp.id}
              <button
                type="button"
                class="tab-icon-btn"
                title="Rename floor plan"
                onclick={() => {
                  renamingFloorId = fp.id;
                  renameValue = fp.name;
                }}
              >
                <Icon name="sliders" size={11} />
              </button>
              <button
                type="button"
                class="tab-icon-btn danger"
                title="Delete floor plan"
                onclick={() => void handleDeleteFloor(fp)}
              >
                <Icon name="trash" size={11} />
              </button>
            {/if}
          </div>
        {/if}
      {/each}

      {#if activeProjectId !== null}
        <input
          bind:this={fileInputEl}
          type="file"
          accept=".pdf,.png,.jpg,.jpeg,.webp,.svg,application/pdf,image/*"
          style="display: none;"
          onchange={handleFilePicked}
        />
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          disabled={uploading}
          onclick={() => fileInputEl?.click()}
        >
          <Icon name="upload" size={12} />
          {uploading ? 'Importing...' : 'Upload Floor Plan (PDF / Image)'}
        </button>
      {/if}
    </div>

    <div class="fp-controls">
      <button
        type="button"
        class="btn btn-sm {showLiveValues ? 'btn-primary' : 'btn-secondary'}"
        onclick={() => (showLiveValues = !showLiveValues)}
      >
        <Icon name="activity" size={12} />
        Live Values
      </button>
      {#if activeFloor}
        <div class="zoom-group">
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => (zoom = Math.max(0.4, zoom / 1.2))}
          >
            −
          </button>
          <span class="mono" style="font-size: 12px; min-width: 44px; text-align: center;">
            {Math.round(zoom * 100)}%
          </span>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => (zoom = Math.min(4, zoom * 1.2))}
          >
            +
          </button>
          <button type="button" class="btn btn-ghost btn-sm" onclick={resetViewport}>
            Fit
          </button>
        </div>
      {/if}
    </div>
  </div>

  {#if error}
    <div class="banner banner-err">
      <span>{error}</span>
      <button type="button" class="btn btn-ghost btn-sm" onclick={() => (error = null)}>
        <Icon name="x" size={12} />
      </button>
    </div>
  {/if}
  {#if uploadNotice}
    <div class="banner banner-info">
      <span>{uploadNotice}</span>
      <button type="button" class="btn btn-ghost btn-sm" onclick={() => (uploadNotice = null)}>
        <Icon name="x" size={12} />
      </button>
    </div>
  {/if}

  <div class="fp-workspace">
    <!-- Left Palette -->
    <aside class="fp-palette" aria-label="Floor plan devices">
      <div class="palette-head">
        <span class="micro-label">Drag device onto floor plan</span>
        <input
          class="input input-sm"
          type="text"
          placeholder="Search PA or name..."
          bind:value={deviceSearch}
        />
      </div>

      <div class="palette-scroll">
        {#if activeProjectId === null}
          <div class="muted" style="padding: 12px; font-size: 12px;">
            Select a project first.
          </div>
        {:else if !activeFloor}
          <div class="muted" style="padding: 12px; font-size: 12px;">
            Upload a PDF, PNG, JPG, or SVG floor plan to start placing devices.
          </div>
        {:else}
          <div class="palette-section-title micro-label">
            Unplaced ({unplacedDevices.length})
          </div>
          {#each unplacedDevices as dev (dev.id)}
            <div
              class="palette-item"
              role="listitem"
              draggable="true"
              ondragstart={(e) => {
                e.dataTransfer?.setData('text/plain', dev.id);
              }}
            >
              <div class="palette-item-info">
                <span class="mono" style="font-weight: 600;">{dev.individual_address}</span>
                <span class="truncate muted" style="font-size: 12px;">
                  {dev.name || dev.product_ref_id || 'Device'}
                </span>
              </div>
              <button
                type="button"
                class="btn btn-ghost btn-sm"
                title="Place in center of floor plan"
                onclick={() => void placeDevice(dev.id, 0.5, 0.5)}
              >
                <Icon name="plus" size={12} />
              </button>
            </div>
          {/each}

          {#if placedDevices.length > 0}
            <div class="palette-section-title micro-label" style="margin-top: 12px;">
              On This Floor ({placedDevices.length})
            </div>
            {#each placedDevices as dev (dev.id)}
              {@const pin = pins.find((p) => p.device_id === dev.id)}
              <button
                type="button"
                class="palette-item placed"
                class:selected={selectedDeviceId === dev.id}
                onclick={() => {
                  if (pin) selectPin(pin);
                }}
              >
                <span
                  class="color-dot"
                  style="background: {pin?.color ?? '#3b82f6'};"
                ></span>
                <div class="palette-item-info">
                  <span class="mono" style="font-weight: 600;">{dev.individual_address}</span>
                  <span class="truncate muted" style="font-size: 12px;">
                    {pin?.label || dev.name || 'Device'}
                  </span>
                </div>
              </button>
            {/each}
          {/if}
        {/if}
      </div>
    </aside>

    <!-- Map Canvas -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="fp-canvas"
      role="application"
      aria-label="Interactive KNX floor plan canvas"
      onwheel={handleCanvasWheel}
      onpointerdown={handleCanvasPointerDown}
      onpointermove={handleCanvasPointerMove}
      onpointerup={(e) => void handleCanvasPointerUp(e)}
      ondragover={(e) => e.preventDefault()}
      ondrop={handleStageDrop}
    >
      {#if loadingPlans}
        <div class="empty-state">
          <span>Loading floor plans...</span>
        </div>
      {:else if !activeFloor}
        <div class="empty-state">
          <Icon name="map" size={32} />
          <span>No floor plan uploaded for this project yet.</span>
          {#if activeProjectId !== null}
            <button
              type="button"
              class="btn btn-primary btn-sm"
              onclick={() => fileInputEl?.click()}
            >
              <Icon name="upload" size={13} />
              Upload PDF or Image Floor Plan
            </button>
          {/if}
        </div>
      {:else}
        <div
          bind:this={stageEl}
          class="map-stage"
          style="transform: translate({panX}px, {panY}px) scale({zoom});"
        >
          <img
            class="floor-img"
            src={floorPlanImageUrl(activeFloor.id)}
            alt={activeFloor.name}
            draggable="false"
          />

          {#each pins as pin (pin.device_id)}
            {@const dev = deviceById.get(pin.device_id)}
            {@const liveVal = livePinBadge(pin.device_id)}
            <button
              type="button"
              class="pin-node"
              class:selected={selectedDeviceId === pin.device_id}
              style="left: {pin.x_norm * 100}%; top: {pin.y_norm * 100}%; --pin-color: {pin.color ?? '#3b82f6'};"
              title={dev ? `${dev.individual_address} · ${pin.label || dev.name}` : pin.device_id}
              onpointerdown={(e) => {
                e.stopPropagation();
                draggingDeviceId = pin.device_id;
                dragMoved = false;
                selectPin(pin);
              }}
            >
              <span class="pin-circle"></span>
              <span class="pin-tag mono">
                {pin.label || dev?.individual_address || '?'}
              </span>
              {#if liveVal}
                <span class="pin-val mono">{liveVal}</span>
              {/if}
            </button>
          {/each}
        </div>
      {/if}

      {#if selectedPin && selectedDevice}
        {@const devLinks = usagesByDeviceId[selectedDevice.id] ?? []}
        <aside class="pin-inspector" aria-label="Selected device pin inspector">
          <header class="pin-ins-head">
            <div>
              <strong class="mono">{selectedDevice.individual_address}</strong>
              <div class="muted" style="font-size: 12px;">
                {selectedDevice.name || selectedDevice.product_ref_id || 'Device'}
              </div>
            </div>
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              onclick={() => (selectedDeviceId = null)}
            >
              <Icon name="x" size={14} />
            </button>
          </header>

          {#if devLinks.length > 0}
            <div class="pin-gas">
              {#each devLinks as item (`${item.ga.id}:${item.usage.com_object_ref_id}`)}
                {@const ev = latestValues[item.ga.address]}
                <div class="pin-ga-row">
                  <span class="mono">{item.ga.address}</span>
                  <span class="truncate muted" style="flex: 1;">{item.ga.name}</span>
                  <strong class="mono">
                    {ev ? formatDptValue(ev.payload_hex, item.ga.datapoint_type) : '—'}
                  </strong>
                </div>
              {/each}
            </div>
          {/if}

          <form class="pin-meta-form" onsubmit={handleSavePinMeta}>
            <input
              class="input input-sm"
              type="text"
              placeholder="Custom pin label (optional)"
              bind:value={editLabel}
            />
            <div class="swatch-row">
              {#each PIN_COLORS as color (color)}
                <button
                  type="button"
                  class="swatch"
                  class:active={editColor === color}
                  style="background: {color};"
                  aria-label={`Color ${color}`}
                  onclick={() => (editColor = color)}
                ></button>
              {/each}
              <button
                type="submit"
                class="btn btn-secondary btn-sm"
                disabled={savingPinMeta}
                style="margin-left: auto;"
              >
                {savingPinMeta ? '...' : 'Save'}
              </button>
            </div>
          </form>

          <footer class="pin-ins-foot">
            <button
              type="button"
              class="btn btn-primary btn-sm"
              onclick={() => onSelectDevice(selectedDevice.id)}
            >
              Open Device
              <Icon name="arrow-right" size={12} />
            </button>
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              style="color: #ef4444;"
              onclick={() => void handleRemovePin(selectedDevice.id)}
            >
              Remove Pin
            </button>
          </footer>
        </aside>
      {/if}
    </div>
  </div>
</div>

<style>
  .fp-shell {
    height: 100%;
    display: flex;
    flex-direction: column;
  }

  .fp-topbar {
    padding: 10px 18px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .fp-tabs {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .floor-tab-wrap {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 2px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-subtle);
    background: var(--bg-canvas);
  }

  .tab-icon-btn {
    border: none;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    padding: 4px 5px;
    border-radius: 4px;
    display: inline-flex;
    align-items: center;
  }

  .tab-icon-btn:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .tab-icon-btn.danger:hover {
    color: #ef4444;
  }

  .rename-inline {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .fp-controls {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .zoom-group {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    padding: 2px;
  }

  .banner {
    padding: 8px 18px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12.5px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .banner-err {
    background: rgba(239, 68, 68, 0.12);
  }

  .banner-info {
    background: var(--accent-dim);
  }

  .fp-workspace {
    flex: 1;
    min-height: 0;
    display: flex;
  }

  .fp-palette {
    width: 260px;
    flex-shrink: 0;
    border-right: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    flex-direction: column;
  }

  .palette-head {
    padding: 12px;
    border-bottom: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .palette-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .palette-section-title {
    padding: 2px 4px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  .palette-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 7px 9px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
    cursor: grab;
    text-align: left;
  }

  .palette-item.placed {
    cursor: pointer;
    justify-content: flex-start;
  }

  .palette-item.selected,
  .palette-item:hover {
    border-color: var(--accent-border);
  }

  .palette-item-info {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
    font-size: 12.5px;
  }

  .color-dot {
    width: 9px;
    height: 9px;
    border-radius: 999px;
    flex-shrink: 0;
  }

  .fp-canvas {
    flex: 1;
    position: relative;
    overflow: hidden;
    background:
      radial-gradient(circle at 1px 1px, var(--border-subtle) 1px, transparent 0) 0 0 / 22px 22px,
      var(--bg-canvas);
    display: flex;
    align-items: center;
    justify-content: center;
    user-select: none;
    cursor: grab;
  }

  .fp-canvas:active {
    cursor: grabbing;
  }

  .map-stage {
    position: relative;
    display: inline-block;
    transform-origin: center center;
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.35);
    border-radius: 6px;
    background: #ffffff;
  }

  .floor-img {
    display: block;
    max-width: 72vw;
    max-height: 76vh;
    width: auto;
    height: auto;
    border-radius: 6px;
    pointer-events: none;
  }

  .pin-node {
    position: absolute;
    transform: translate(-50%, -50%);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    border: none;
    background: transparent;
    padding: 0;
    cursor: move;
    z-index: 2;
  }

  .pin-circle {
    width: 18px;
    height: 18px;
    border-radius: 999px;
    background: var(--pin-color, #3b82f6);
    border: 2.5px solid #ffffff;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.45);
    transition: transform 0.12s ease;
  }

  .pin-node.selected .pin-circle,
  .pin-node:hover .pin-circle {
    transform: scale(1.22);
    box-shadow: 0 0 0 4px rgba(59, 130, 246, 0.35);
  }

  .pin-tag {
    padding: 1px 6px;
    border-radius: 999px;
    background: rgba(15, 23, 42, 0.88);
    color: #f8fafc;
    font-size: 10.5px;
    font-weight: 600;
    white-space: nowrap;
    box-shadow: 0 2px 6px rgba(0, 0, 0, 0.3);
  }

  .pin-val {
    padding: 1px 6px;
    border-radius: 999px;
    background: rgba(16, 185, 129, 0.92);
    color: #ffffff;
    font-size: 10.5px;
    font-weight: 600;
    white-space: nowrap;
  }

  .pin-inspector {
    position: absolute;
    right: 16px;
    bottom: 16px;
    width: 300px;
    background: var(--bg-panel);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    box-shadow: 0 12px 30px rgba(0, 0, 0, 0.35);
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    z-index: 10;
    cursor: default;
  }

  .pin-ins-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 8px;
  }

  .pin-gas {
    display: flex;
    flex-direction: column;
    gap: 5px;
    max-height: 120px;
    overflow-y: auto;
    padding: 6px 8px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1px solid var(--border-subtle);
  }

  .pin-ga-row {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
  }

  .pin-meta-form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .swatch-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .swatch {
    width: 18px;
    height: 18px;
    border-radius: 999px;
    border: 2px solid transparent;
    cursor: pointer;
    padding: 0;
  }

  .swatch.active {
    border-color: #ffffff;
    box-shadow: 0 0 0 2px var(--accent);
  }

  .pin-ins-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding-top: 6px;
    border-top: 1px solid var(--border-subtle);
  }
</style>
