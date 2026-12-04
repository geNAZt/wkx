<script lang="ts">
  import { getBusMonitorStatus, startBusMonitor, stopBusMonitor } from '../../api/client';
  import type { CommissioningJob } from '../../api/types';
  import type { DrawerTab, TimestampedTelegram } from '../../types/ui';
  import Icon from './Icon.svelte';

  interface Props {
    open: boolean;
    activeTab: DrawerTab;
    onToggleOpen: () => void;
    onChangeTab: (tab: DrawerTab) => void;
    telegrams: TimestampedTelegram[];
    onClearTelegrams: () => void;
    jobs: CommissioningJob[];
    onRefreshJobs: () => void;
    configuredGateway: string | null;
  }

  let {
    open,
    activeTab,
    onToggleOpen,
    onChangeTab,
    telegrams,
    onClearTelegrams,
    jobs,
    onRefreshJobs,
    configuredGateway,
  }: Props = $props();

  let monitorRunning = $state(false);
  let monitorBusy = $state(false);
  let monitorError = $state<string | null>(null);
  let filterText = $state('');
  let streamPaused = $state(false);
  let expanded = $state(false);

  $effect(() => {
    void (async () => {
      try {
        const status = await getBusMonitorStatus();
        monitorRunning = status.running;
      } catch {
        // Ignore startup check failure
      }
    })();
  });

  const activeJobsCount = $derived(
    jobs.filter((j) => j.status === 'running' || j.status === 'pending').length,
  );

  const visibleTelegrams = $derived.by(() => {
    const q = filterText.trim().toLowerCase();
    const list = streamPaused ? telegrams.slice(0, 250) : telegrams;
    if (!q) return list;
    return list.filter((entry) => {
      const t = entry.telegram;
      return (
        t.source.toLowerCase().includes(q) ||
        t.destination.toLowerCase().includes(q) ||
        t.apci.toLowerCase().includes(q) ||
        t.message_code.toLowerCase().includes(q) ||
        t.payload_hex.toLowerCase().includes(q)
      );
    });
  });

  async function handleStartMonitor() {
    monitorBusy = true;
    monitorError = null;
    try {
      const status = await startBusMonitor(configuredGateway ?? undefined);
      monitorRunning = status.running;
    } catch (err) {
      monitorError = err instanceof Error ? err.message : String(err);
    } finally {
      monitorBusy = false;
    }
  }

  async function handleStopMonitor() {
    monitorBusy = true;
    monitorError = null;
    try {
      const status = await stopBusMonitor();
      monitorRunning = status.running;
    } catch (err) {
      monitorError = err instanceof Error ? err.message : String(err);
    } finally {
      monitorBusy = false;
    }
  }

  function selectTab(tab: DrawerTab) {
    if (open && activeTab === tab) {
      onToggleOpen();
    } else {
      onChangeTab(tab);
      if (!open) onToggleOpen();
    }
  }

  function jobLedClass(status: string): string {
    if (status === 'completed') return 'led-green';
    if (status === 'failed') return 'led-red';
    if (status === 'running') return 'led-cyan led-pulse';
    return 'led-amber';
  }

  function jobPillClass(status: string): string {
    if (status === 'completed') return 'pill-green';
    if (status === 'failed') return 'pill-red';
    if (status === 'running') return 'pill-cyan';
    return 'pill-amber';
  }
</script>

<section class="drawer-shell" aria-label="Live Console Drawer">
  <div class="drawer-bar">
    <div class="drawer-bar-left">
      <button
        type="button"
        class="drawer-tab-btn"
        class:active={open && activeTab === 'monitor'}
        onclick={() => selectTab('monitor')}
      >
        <span class="led {monitorRunning ? 'led-green led-pulse' : 'led-idle'}"></span>
        <span>Bus Monitor</span>
        <span class="mono count-badge">{telegrams.length}</span>
      </button>

      <button
        type="button"
        class="drawer-tab-btn"
        class:active={open && activeTab === 'jobs'}
        onclick={() => selectTab('jobs')}
      >
        <span
          class="led {activeJobsCount > 0 ? 'led-cyan led-pulse' : jobs.length > 0 ? 'led-green' : 'led-idle'}"
        ></span>
        <span>Activity</span>
        <span class="mono count-badge">
          {activeJobsCount > 0 ? `${activeJobsCount} running` : jobs.length}
        </span>
      </button>
    </div>

    <div class="drawer-bar-right">
      {#if open}
        <button
          type="button"
          class="btn btn-ghost btn-sm"
          title={expanded ? 'Compact panel' : 'Maximize panel'}
          onclick={() => (expanded = !expanded)}
        >
          <Icon name="maximize" size={13} />
        </button>
      {/if}
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        title={open ? 'Collapse console (Ctrl+`)' : 'Expand console (Ctrl+`)'}
        onclick={onToggleOpen}
      >
        <Icon name={open ? 'chevron-down' : 'chevron-up'} size={14} />
      </button>
    </div>
  </div>

  {#if open}
    <div class="drawer-body" class:expanded>
      {#if activeTab === 'monitor'}
        <div class="drawer-toolbar">
          <div class="toolbar-group">
            {#if !monitorRunning}
              <button
                type="button"
                class="btn btn-primary btn-sm"
                disabled={monitorBusy || !configuredGateway}
                onclick={handleStartMonitor}
              >
                <Icon name="play" size={12} />
                {monitorBusy ? 'Connecting...' : 'Start Capture'}
              </button>
            {:else}
              <button
                type="button"
                class="btn btn-danger btn-sm"
                disabled={monitorBusy}
                onclick={handleStopMonitor}
              >
                <Icon name="square" size={12} />
                Stop Capture
              </button>
            {/if}

            <button
              type="button"
              class="btn btn-secondary btn-sm"
              onclick={() => (streamPaused = !streamPaused)}
            >
              {streamPaused ? 'Resume View' : 'Freeze View'}
            </button>

            <button
              type="button"
              class="btn btn-ghost btn-sm"
              disabled={telegrams.length === 0}
              onclick={onClearTelegrams}
            >
              <Icon name="trash" size={12} />
              Clear
            </button>
          </div>

          <div class="toolbar-group">
            <div class="search-wrap">
              <Icon name="filter" size={12} />
              <input
                class="input input-sm mono"
                type="text"
                placeholder="Filter PA, GA, APCI, hex..."
                bind:value={filterText}
              />
            </div>
            {#if !configuredGateway}
              <span class="pill pill-amber">Bind a gateway in Overview to capture</span>
            {/if}
          </div>
        </div>

        {#if monitorError}
          <div class="banner banner-err" style="margin: 8px 12px 0;">
            <span>{monitorError}</span>
            <button type="button" class="btn btn-ghost btn-sm" onclick={() => (monitorError = null)}>
              <Icon name="x" size={12} />
            </button>
          </div>
        {/if}

        <div class="drawer-scroll">
          {#if visibleTelegrams.length === 0}
            <div class="empty-state" style="padding: 28px;">
              <span class="mono">
                {telegrams.length === 0
                  ? 'No bus telegrams captured yet. Start capture or trigger live KNX traffic.'
                  : 'No telegrams match the current filter.'}
              </span>
            </div>
          {:else}
            <table class="data-table mono">
              <thead>
                <tr>
                  <th>Time</th>
                  <th>Code</th>
                  <th>Source</th>
                  <th>Dest</th>
                  <th>APCI</th>
                  <th>Payload</th>
                  <th>Raw cEMI</th>
                </tr>
              </thead>
              <tbody>
                {#each visibleTelegrams as entry (entry.seqId)}
                  <tr>
                    <td class="muted">{entry.receivedAt}</td>
                    <td><span class="pill">{entry.telegram.message_code}</span></td>
                    <td>{entry.telegram.source}</td>
                    <td>
                      <span class="pill {entry.telegram.is_group ? 'pill-cyan' : 'pill-amber'}">
                        {entry.telegram.destination}
                      </span>
                    </td>
                    <td>{entry.telegram.apci}</td>
                    <td class="accent-cell">{entry.telegram.payload_hex || '—'}</td>
                    <td class="muted truncate" style="max-width: 260px;">
                      {entry.telegram.raw_cemi_hex}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        </div>
      {:else}
        <div class="drawer-toolbar">
          <div class="toolbar-group">
            <span class="micro-label">Commissioning &amp; Flashing Queue</span>
          </div>
          <div class="toolbar-group">
            <button type="button" class="btn btn-secondary btn-sm" onclick={onRefreshJobs}>
              <Icon name="refresh" size={12} />
              Refresh Jobs
            </button>
          </div>
        </div>

        <div class="drawer-scroll">
          {#if jobs.length === 0}
            <div class="empty-state" style="padding: 28px;">
              <span class="mono">
                No commissioning jobs yet. Open a device in Topology &amp; Devices to flash or program PA.
              </span>
            </div>
          {:else}
            <table class="data-table">
              <thead>
                <tr>
                  <th>Job</th>
                  <th>Device</th>
                  <th>Mode</th>
                  <th>Status</th>
                  <th>Progress</th>
                  <th>Message</th>
                </tr>
              </thead>
              <tbody>
                {#each jobs as job (job.id)}
                  <tr>
                    <td class="mono muted">#{job.id}</td>
                    <td class="mono">{job.device_id}</td>
                    <td><span class="pill mono">{job.mode}</span></td>
                    <td>
                      <span class="pill {jobPillClass(job.status)}">
                        <span class="led {jobLedClass(job.status)}"></span>
                        {job.status}
                      </span>
                    </td>
                    <td>
                      <div class="progress-wrap">
                        <div class="progress-track">
                          <div
                            class="progress-fill"
                            class:failed={job.status === 'failed'}
                            style:width="{job.total_steps > 0
                              ? Math.min(100, Math.round((job.progress_step / job.total_steps) * 100))
                              : 0}%"
                          ></div>
                        </div>
                        <span class="mono muted">{job.progress_step}/{job.total_steps}</span>
                      </div>
                    </td>
                    <td>
                      <div>{job.message}</div>
                      {#if job.error}
                        <div class="error-text mono">{job.error}</div>
                      {/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        </div>
      {/if}
    </div>
  {/if}
</section>

<style>
  .drawer-shell {
    flex-shrink: 0;
    background: var(--bg-panel);
    border-top: 1px solid var(--border-subtle);
    z-index: var(--z-drawer);
    display: flex;
    flex-direction: column;
  }

  .drawer-bar {
    height: var(--drawer-bar-height);
    padding: 0 14px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    background: var(--bg-panel);
  }

  .drawer-bar-left,
  .drawer-bar-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .drawer-tab-btn {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    padding: 0 11px;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    background: transparent;
    color: var(--text-secondary);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    transition: background-color 0.12s ease, color 0.12s ease;
  }

  .drawer-tab-btn:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .drawer-tab-btn.active {
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-weight: 600;
  }

  .count-badge {
    padding: 0 6px;
    border-radius: var(--radius-pill);
    background: var(--bg-recessed);
    font-size: 11px;
    color: var(--text-muted);
  }

  .bar-meta {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    padding: 0 6px;
  }

  .drawer-body {
    height: 260px;
    border-top: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    background: var(--bg-canvas);
  }

  .drawer-body.expanded {
    height: 46vh;
  }

  .drawer-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
  }

  .toolbar-group {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .search-wrap {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-muted);
  }

  .drawer-scroll {
    flex: 1;
    overflow: auto;
  }

  .accent-cell {
    color: var(--accent-text);
  }

  .progress-wrap {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 140px;
  }

  .progress-track {
    flex: 1;
    height: 6px;
    border-radius: 3px;
    background: var(--bg-recessed);
    border: 1px solid var(--border-subtle);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    background: var(--accent);
    transition: width 0.2s ease;
  }

  .progress-fill.failed {
    background: var(--red);
  }

  .error-text {
    color: var(--red-text);
    font-size: 11px;
    margin-top: 2px;
  }
</style>
