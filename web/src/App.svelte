<script lang="ts">
  import {
    connectEventStream,
    getHealth,
    getProjectTopology,
    listCatalogProducts,
    listGroupAddresses,
    listJobs,
    listProjects,
  } from './lib/api/client';
  import type {
    CatalogProduct,
    CommissioningJob,
    DeviceRecord,
    GroupAddressRecord,
    HealthResponse,
    ProjectSummary,
    ProjectTopology,
    WsEvent,
  } from './lib/api/types';
  import BottomConsoleDrawer from './lib/components/ui/BottomConsoleDrawer.svelte';
  import CommandPalette from './lib/components/ui/CommandPalette.svelte';
  import Icon, { type IconName } from './lib/components/ui/Icon.svelte';
  import CatalogView from './lib/components/views/CatalogView.svelte';
  import DiagnosticsView from './lib/components/views/DiagnosticsView.svelte';
  import FloorPlanView from './lib/components/views/FloorPlanView.svelte';
  import GroupAddressesView from './lib/components/views/GroupAddressesView.svelte';
  import OverviewView from './lib/components/views/OverviewView.svelte';
  import TopologyView from './lib/components/views/TopologyView.svelte';
  import GatewayWizardModal from './lib/components/wizards/GatewayWizardModal.svelte';
  import ImportWizardModal from './lib/components/wizards/ImportWizardModal.svelte';
  import type { DrawerTab, ThemeMode, TimestampedTelegram, ViewId } from './lib/types/ui';

  interface NavItem {
    id: ViewId;
    label: string;
    icon: IconName;
  }

  const NAV_ITEMS: NavItem[] = [
    { id: 'overview', label: 'Projects', icon: 'grid' },
    { id: 'topology', label: 'Devices', icon: 'cpu' },
    { id: 'floorplans', label: 'Floor Plan', icon: 'map' },
    { id: 'gas', label: 'Group Addresses', icon: 'network' },
    { id: 'catalog', label: 'Catalog', icon: 'package' },
    { id: 'diagnostics', label: 'Diagnostics', icon: 'activity' },
  ];

  function readInitialTheme(): ThemeMode {
    try {
      const saved = window.localStorage.getItem('wkx.theme');
      if (saved === 'light' || saved === 'dark') return saved;
    } catch {
      // Ignore storage access failure
    }
    return 'dark';
  }

  let activeView = $state<ViewId>('overview');
  let sidebarCollapsed = $state(false);
  let theme = $state<ThemeMode>(readInitialTheme());
  let paletteOpen = $state(false);
  let gatewayWizardOpen = $state(false);
  let importWizardOpen = $state(false);
  let drawerOpen = $state(false);
  let drawerTab = $state<DrawerTab>('monitor');

  let health = $state<HealthResponse | null>(null);
  let healthError = $state<string | null>(null);

  let catalogProducts = $state.raw<CatalogProduct[]>([]);
  let projects = $state.raw<ProjectSummary[]>([]);
  let activeProjectId = $state<number | null>(null);
  let activeTopology = $state.raw<ProjectTopology | null>(null);
  let topologyLoading = $state(false);
  let selectedDeviceId = $state<string | null>(null);
  let groupAddresses = $state.raw<GroupAddressRecord[]>([]);
  let jobs = $state.raw<CommissioningJob[]>([]);
  let telegrams = $state.raw<TimestampedTelegram[]>([]);
  let nextTelegramSeq = 1;

  const configuredGateway = $derived(health?.configured_gateway ?? null);
  const topologyDevices = $derived(activeTopology?.devices ?? []);

  $effect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      window.localStorage.setItem('wkx.theme', theme);
    } catch {
      // Ignore storage error
    }
  });

  async function loadHealth() {
    healthError = null;
    try {
      health = await getHealth();
    } catch (err) {
      healthError = err instanceof Error ? err.message : String(err);
    }
  }

  async function loadCatalog() {
    try {
      catalogProducts = await listCatalogProducts();
    } catch {
      // Surfaced via health if backend unreachable
    }
  }

  async function loadProjects() {
    try {
      const list = await listProjects();
      projects = list;
      if (
        list.length > 0 &&
        (activeProjectId === null || !list.some((p) => p.id === activeProjectId))
      ) {
        activeProjectId = list[0].id;
      }
    } catch {
      // Ignore when backend unreachable
    }
  }

  async function loadJobs() {
    try {
      jobs = await listJobs();
    } catch {
      // Ignore
    }
  }

  async function loadTopology(projectId: number | null) {
    if (projectId === null) {
      activeTopology = null;
      selectedDeviceId = null;
      return;
    }
    topologyLoading = true;
    try {
      const loaded = await getProjectTopology(projectId);
      if (activeProjectId !== projectId) return;
      activeTopology = loaded;
      if (
        loaded.devices.length > 0 &&
        (!selectedDeviceId || !loaded.devices.some((d) => d.id === selectedDeviceId))
      ) {
        selectedDeviceId = loaded.devices[0].id;
      } else if (loaded.devices.length === 0) {
        selectedDeviceId = null;
      }
    } catch {
      if (activeProjectId === projectId) {
        activeTopology = null;
      }
    } finally {
      if (activeProjectId === projectId) {
        topologyLoading = false;
      }
    }
  }

  async function loadGroupAddresses(projectId: number | null) {
    if (projectId === null) {
      groupAddresses = [];
      return;
    }
    try {
      const loaded = await listGroupAddresses(projectId);
      if (activeProjectId === projectId) {
        groupAddresses = loaded;
      }
    } catch {
      if (activeProjectId === projectId) {
        groupAddresses = [];
      }
    }
  }

  function handleWsEvent(event: WsEvent) {
    if (event.type === 'gateway_status') {
      if (health) {
        health = {
          ...health,
          configured_gateway: event.payload.gateway,
        };
      }
    } else if (event.type === 'job_progress') {
      const incoming = event.payload;
      const idx = jobs.findIndex((j) => j.id === incoming.id);
      if (idx >= 0) {
        const next = [...jobs];
        next[idx] = incoming;
        jobs = next;
      } else {
        jobs = [incoming, ...jobs];
      }
    } else if (event.type === 'bus_telegram') {
      const now = Date.now();
      const entry: TimestampedTelegram = {
        seqId: nextTelegramSeq++,
        receivedAt: new Date(now).toLocaleTimeString(),
        receivedAtMs: now,
        telegram: event.payload,
      };
      telegrams = [entry, ...telegrams].slice(0, 250);
    }
  }

  function handleSelectProject(projectId: number) {
    activeProjectId = projectId;
    activeView = 'topology';
  }

  function handleSelectDeviceFromPalette(device: DeviceRecord) {
    selectedDeviceId = device.id;
    activeView = 'topology';
  }

  function handleSelectGroupAddressFromPalette(_ga: GroupAddressRecord) {
    activeView = 'gas';
  }

  function handleCommissionStarted(job: CommissioningJob) {
    const idx = jobs.findIndex((j) => j.id === job.id);
    if (idx === -1) {
      jobs = [job, ...jobs];
    }
    drawerTab = 'jobs';
  }

  function handleBatchStarted(batchJobs: CommissioningJob[]) {
    const seen = new Set(jobs.map((j) => j.id));
    const added = batchJobs.filter((j) => !seen.has(j.id));
    if (added.length > 0) {
      jobs = [...added.reverse(), ...jobs];
    }
    drawerTab = 'jobs';
    drawerOpen = true;
  }

  function handleGlobalKeydown(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      paletteOpen = !paletteOpen;
    } else if (e.ctrlKey && e.key === '`') {
      e.preventDefault();
      drawerOpen = !drawerOpen;
    }
  }

  function navBadge(id: ViewId): string | null {
    if (id === 'overview' && projects.length > 0) return String(projects.length);
    if (id === 'topology' && topologyDevices.length > 0) return String(topologyDevices.length);
    if (id === 'gas' && groupAddresses.length > 0) return String(groupAddresses.length);
    if (id === 'catalog' && catalogProducts.length > 0) return String(catalogProducts.length);
    return null;
  }

  $effect(() => {
    void loadHealth();
    void loadCatalog();
    void loadProjects();
    void loadJobs();
    const disconnect = connectEventStream(handleWsEvent, (open) => {
      if (open) void loadJobs();
    });
    return disconnect;
  });

  $effect(() => {
    void loadTopology(activeProjectId);
    void loadGroupAddresses(activeProjectId);
  });
</script>

<svelte:window onkeydown={handleGlobalKeydown} />

<div class="app-shell">
  <!-- Global Top Console Bar -->
  <header class="topbar">
    <div class="topbar-left">
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        title={sidebarCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
        onclick={() => (sidebarCollapsed = !sidebarCollapsed)}
      >
        <Icon name="panel-left" size={16} />
      </button>

      <div class="brand">
        <span class="brand-badge">
          <Icon name="network" size={14} />
        </span>
        <span class="brand-name">wkx</span>
      </div>

      {#if projects.length > 0}
        <div class="project-switcher">
          <Icon name="folder" size={13} />
          <select
            class="select select-sm"
            aria-label="Active project"
            value={activeProjectId ?? ''}
            onchange={(e) => {
              const val = Number(e.currentTarget.value);
              if (!Number.isNaN(val) && val > 0) {
                activeProjectId = val;
              }
            }}
          >
            {#each projects as proj (proj.id)}
              <option value={proj.id}>
                {proj.name} ({proj.device_count}d / {proj.group_address_count}ga)
              </option>
            {/each}
          </select>
        </div>
      {/if}
    </div>

    <div class="topbar-center">
      <button
        type="button"
        class="cmd-trigger"
        onclick={() => (paletteOpen = true)}
      >
        <span class="cmd-trigger-left">
          <Icon name="search" size={13} />
          <span>Jump to device, GA, or project...</span>
        </span>
        <span class="kbd">⌘K</span>
      </button>
    </div>

    <div class="topbar-right">
      <button
        type="button"
        class="btn btn-secondary btn-sm gateway-pill"
        onclick={() => (gatewayWizardOpen = true)}
        title="Configure KNX Gateway"
      >
        <span class="led {configuredGateway ? 'led-green' : 'led-amber'}"></span>
        <span class="mono">{configuredGateway ?? 'Connect Gateway'}</span>
      </button>

      <button
        type="button"
        class="btn btn-primary btn-sm"
        onclick={() => (importWizardOpen = true)}
      >
        <Icon name="upload" size={13} />
        Import
      </button>

      <button
        type="button"
        class="btn btn-ghost btn-sm"
        title={theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'}
        onclick={() => (theme = theme === 'dark' ? 'light' : 'dark')}
      >
        <Icon name={theme === 'dark' ? 'sun' : 'moon'} size={15} />
      </button>
    </div>
  </header>

  <!-- Middle Workspace (Sidebar + Active View) -->
  <div class="workspace-row">
    <nav
      class="sidebar"
      class:collapsed={sidebarCollapsed}
      aria-label="Primary console navigation"
    >
      <div class="nav-list">
        {#each NAV_ITEMS as item (item.id)}
          <button
            type="button"
            class="nav-item"
            class:active={activeView === item.id}
            title={item.label}
            onclick={() => (activeView = item.id)}
          >
            <span class="nav-item-left">
              <Icon name={item.icon} size={16} />
              {#if !sidebarCollapsed}
                <span class="truncate">{item.label}</span>
              {/if}
            </span>
            {#if !sidebarCollapsed && navBadge(item.id)}
              <span class="nav-badge mono">{navBadge(item.id)}</span>
            {/if}
          </button>
        {/each}
      </div>

      {#if !sidebarCollapsed}
        <div class="sidebar-footer">
          <button
            type="button"
            class="nav-item"
            onclick={() => (gatewayWizardOpen = true)}
          >
            <span class="nav-item-left">
              <Icon name="radio" size={15} />
              <span class="truncate">Gateway Setup</span>
            </span>
            <span class="led {configuredGateway ? 'led-green' : 'led-amber'}"></span>
          </button>
        </div>
      {/if}
    </nav>

    <main class="main-stage canvas-grid">
      {#if activeView === 'overview'}
        <OverviewView
          {healthError}
          {configuredGateway}
          {projects}
          {activeProjectId}
          onRefreshHealth={loadHealth}
          onProjectsUpdated={loadProjects}
          onSelectProject={handleSelectProject}
          onOpenGatewayWizard={() => (gatewayWizardOpen = true)}
          onOpenImportWizard={() => (importWizardOpen = true)}
        />
      {:else if activeView === 'topology'}
        <TopologyView
          {activeProjectId}
          topology={activeTopology}
          {topologyLoading}
          {catalogProducts}
          {groupAddresses}
          {configuredGateway}
          {jobs}
          {telegrams}
          {selectedDeviceId}
          onSelectDevice={(id) => (selectedDeviceId = id)}
          onTopologyChanged={() => {
            void loadTopology(activeProjectId);
            void loadProjects();
          }}
          onOpenGatewayWizard={() => (gatewayWizardOpen = true)}
          onCommissionStarted={handleCommissionStarted}
          onGroupAddressesChanged={() => void loadGroupAddresses(activeProjectId)}
        />
      {:else if activeView === 'gas'}
        <GroupAddressesView
          {activeProjectId}
          {groupAddresses}
          {configuredGateway}
          {telegrams}
          onSelectDevice={(deviceId) => {
            selectedDeviceId = deviceId;
            activeView = 'topology';
          }}
          onGroupAddressesUpdated={() => {
            void loadGroupAddresses(activeProjectId);
            void loadProjects();
          }}
        />
      {:else if activeView === 'catalog'}
        <CatalogView
          {catalogProducts}
          topology={activeTopology}
          onOpenImportWizard={() => (importWizardOpen = true)}
          onCatalogImported={loadCatalog}
        />
      {:else if activeView === 'diagnostics'}
        <DiagnosticsView
          {activeProjectId}
          topology={activeTopology}
          {configuredGateway}
          onSelectDevice={(deviceId) => {
            selectedDeviceId = deviceId;
            activeView = 'topology';
          }}
          onBatchStarted={handleBatchStarted}
          onTopologyChanged={() =>
            void Promise.all([
              loadProjects(),
              loadTopology(activeProjectId),
              loadGroupAddresses(activeProjectId),
            ])}
          onOpenGatewayWizard={() => (gatewayWizardOpen = true)}
        />
      {:else if activeView === 'floorplans'}
        <FloorPlanView
          {activeProjectId}
          topology={activeTopology}
          {groupAddresses}
          {telegrams}
          onSelectDevice={(deviceId) => {
            selectedDeviceId = deviceId;
            activeView = 'topology';
          }}
        />
      {/if}
    </main>
  </div>

  <!-- Persistent Bottom Console Drawer -->
  <BottomConsoleDrawer
    open={drawerOpen}
    activeTab={drawerTab}
    onToggleOpen={() => (drawerOpen = !drawerOpen)}
    onChangeTab={(tab) => (drawerTab = tab)}
    {telegrams}
    onClearTelegrams={() => (telegrams = [])}
    {jobs}
    onRefreshJobs={loadJobs}
    {configuredGateway}
  />

  <GatewayWizardModal
    open={gatewayWizardOpen}
    {configuredGateway}
    onClose={() => (gatewayWizardOpen = false)}
    onSaved={loadHealth}
  />

  <ImportWizardModal
    open={importWizardOpen}
    onClose={() => (importWizardOpen = false)}
    onImported={() => {
      void loadProjects();
      void loadCatalog();
    }}
  />

  <CommandPalette
    open={paletteOpen}
    onClose={() => (paletteOpen = false)}
    {projects}
    devices={topologyDevices}
    {groupAddresses}
    onSelectProject={handleSelectProject}
    onSelectDevice={handleSelectDeviceFromPalette}
    onSelectGroupAddress={handleSelectGroupAddressFromPalette}
    onNavigate={(view) => (activeView = view)}
    onToggleDrawer={(tab) => {
      drawerTab = tab;
      drawerOpen = !drawerOpen;
    }}
  />
</div>

<style>
  .app-shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg-canvas);
    color: var(--text-primary);
  }

  .topbar {
    height: var(--topbar-height);
    flex-shrink: 0;
    padding: 0 16px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: grid;
    grid-template-columns: 1fr minmax(240px, 380px) 1fr;
    align-items: center;
    gap: 14px;
    z-index: var(--z-header);
  }

  .topbar-left,
  .topbar-right {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .topbar-right {
    justify-content: flex-end;
  }

  .brand {
    display: inline-flex;
    align-items: center;
    gap: 9px;
    flex-shrink: 0;
  }

  .brand-badge {
    width: 28px;
    height: 28px;
    border-radius: var(--radius-sm);
    background: var(--accent-gradient);
    color: var(--text-inverse);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    box-shadow: var(--shadow-sm);
  }

  .brand-name {
    font-size: 16px;
    font-weight: 700;
    letter-spacing: -0.025em;
  }

  .project-switcher {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    color: var(--text-muted);
    min-width: 0;
    margin-left: 4px;
  }

  .project-switcher .select {
    max-width: 240px;
  }

  .topbar-center {
    display: flex;
    justify-content: center;
  }

  .cmd-trigger {
    width: 100%;
    height: 34px;
    padding: 0 12px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-default);
    background: var(--bg-recessed);
    color: var(--text-muted);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 12.5px;
    cursor: pointer;
    box-shadow: var(--inset-shadow);
    transition: border-color 0.14s ease, color 0.14s ease, background-color 0.14s ease;
  }

  .cmd-trigger:hover {
    border-color: var(--border-strong);
    background: var(--bg-elevated);
    color: var(--text-secondary);
  }

  .cmd-trigger-left {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .cmd-trigger-left span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .gateway-pill {
    cursor: pointer;
  }

  .gateway-pill:hover {
    background: var(--bg-hover);
  }

  .workspace-row {
    flex: 1;
    min-height: 0;
    display: flex;
  }

  .sidebar {
    width: var(--sidebar-width);
    flex-shrink: 0;
    border-right: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 16px 12px;
    transition: width 0.14s ease;
  }

  .sidebar.collapsed {
    width: var(--sidebar-rail-width);
    padding: 16px 10px;
  }

  .nav-list {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .nav-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    height: 38px;
    padding: 0 11px;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-secondary);
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
    text-align: left;
    transition: background-color 0.14s ease, color 0.14s ease;
  }

  .sidebar.collapsed .nav-item {
    justify-content: center;
    padding: 0;
  }

  .nav-item:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .nav-item.active {
    background: var(--accent-dim);
    color: var(--accent-text);
    font-weight: 600;
  }

  .nav-item-left {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .nav-badge {
    font-size: 11.5px;
    color: var(--text-muted);
  }

  .nav-item.active .nav-badge {
    color: var(--accent-text);
  }

  .sidebar-footer {
    padding: 12px 10px 4px;
    border-top: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 7px;
    font-size: 12px;
  }

  .main-stage {
    flex: 1;
    min-width: 0;
    min-height: 0;
  }
</style>
