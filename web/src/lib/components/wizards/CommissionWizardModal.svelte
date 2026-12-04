<script lang="ts">
  import { untrack } from 'svelte';
  import {
    commissionDevice,
    getDeviceDiff,
    probeDeviceDescriptor,
  } from '../../api/client';
  import type {
    CommissioningJob,
    DeviceDescriptorProbeResponse,
    DeviceDiffResponse,
    DeviceRecord,
  } from '../../api/types';
  import Icon from '../ui/Icon.svelte';

  type ActionMode = 'partial' | 'full' | 'pa';

  interface Props {
    open: boolean;
    device: DeviceRecord;
    configuredGateway: string | null;
    jobs: CommissioningJob[];
    initialMode?: ActionMode;
    onClose: () => void;
    onOpenGatewayWizard: () => void;
    onJobStarted: (job: CommissioningJob) => void;
  }

  let {
    open,
    device,
    configuredGateway,
    jobs,
    initialMode = undefined,
    onClose,
    onOpenGatewayWizard,
    onJobStarted,
  }: Props = $props();

  let step = $state<1 | 2 | 3>(1);
  let mode = $state<ActionMode>('partial');

  let checking = $state(false);
  let probeResult = $state<DeviceDescriptorProbeResponse | null>(null);
  let probeError = $state<string | null>(null);
  let diffResult = $state<DeviceDiffResponse | null>(null);
  let diffError = $state<string | null>(null);
  let showTechDetails = $state(false);

  let starting = $state(false);
  let startError = $state<string | null>(null);
  let startedJobId = $state<number | null>(null);

  const liveJob = $derived(
    startedJobId === null ? null : (jobs.find((j) => j.id === startedJobId) ?? null),
  );

  $effect(() => {
    if (open) {
      probeResult = null;
      probeError = null;
      diffResult = null;
      diffError = null;
      showTechDetails = false;
      starting = false;
      startError = null;
      startedJobId = null;
      if (initialMode) {
        mode = initialMode;
        untrack(() => {
          void runPreflight();
        });
      } else {
        mode = 'partial';
        step = 1;
      }
    }
  });

  async function runPreflight() {
    step = 2;
    checking = true;
    probeResult = null;
    probeError = null;
    diffResult = null;
    diffError = null;

    if (!configuredGateway) {
      checking = false;
      return;
    }

    const diffTask =
      mode === 'pa'
        ? Promise.resolve(null)
        : getDeviceDiff(device.id).catch((err) => {
            diffError = err instanceof Error ? err.message : String(err);
            return null;
          });

    const probeTask =
      mode === 'pa'
        ? Promise.resolve(null)
        : probeDeviceDescriptor(device.id, configuredGateway).catch((err) => {
            probeError = err instanceof Error ? err.message : String(err);
            return null;
          });

    const [loadedDiff, loadedProbe] = await Promise.all([diffTask, probeTask]);
    diffResult = loadedDiff;
    probeResult = loadedProbe;
    checking = false;
  }

  async function startCommissioning() {
    if (!configuredGateway) return;
    starting = true;
    startError = null;
    try {
      const job = await commissionDevice(device.id, mode, configuredGateway);
      startedJobId = job.id;
      step = 3;
      onJobStarted(job);
    } catch (err) {
      startError = err instanceof Error ? err.message : String(err);
    } finally {
      starting = false;
    }
  }

  function changedCount(diff: DeviceDiffResponse): number {
    return (
      diff.diff.segment_diffs.filter((s) => s.changed_ranges.length > 0).length +
      diff.diff.table_diffs.filter((t) => t.changed_ranges.length > 0).length
    );
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label="Download to Device"
    tabindex="-1"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') onClose();
    }}
  >
    <div class="modal-box">
      <header class="modal-header">
        <div>
          <h2 class="modal-title">
            {#if mode === 'pa'}
              Assign Address · <span class="mono">{device.individual_address}</span>
            {:else if mode === 'full'}
              Full Download · <span class="mono">{device.individual_address}</span>
            {:else}
              Partial Download · <span class="mono">{device.individual_address}</span>
            {/if}
          </h2>
          <div class="wizard-stepper" style="margin-top: 6px;">
            {#if !initialMode}
              <span class="wizard-step" class:active={step === 1} class:done={step > 1}>
                <span class="wizard-step-num">1</span> Action
              </span>
              <span>›</span>
            {/if}
            <span class="wizard-step" class:active={step === 2} class:done={step > 2}>
              <span class="wizard-step-num">{initialMode ? '1' : '2'}</span> Pre-flight Check
            </span>
            <span>›</span>
            <span class="wizard-step" class:active={step === 3}>
              <span class="wizard-step-num">{initialMode ? '2' : '3'}</span> Progress
            </span>
          </div>
        </div>
        <button type="button" class="btn btn-ghost btn-sm" aria-label="Close" onclick={onClose}>
          <Icon name="x" size={16} />
        </button>
      </header>

      <div class="modal-body">
        {#if step === 1}
          <span class="muted">Choose what to write to this device:</span>
          <div class="cards-stack">
            <button
              type="button"
              class="choice-card"
              class:selected={mode === 'partial'}
              onclick={() => (mode = 'partial')}
            >
              <div>
                <div class="choice-title">
                  Update Changes <span class="pill pill-green" style="margin-left: 6px;">Recommended</span>
                </div>
                <div class="muted" style="font-size: 12.5px;">
                  Writes only modified parameters and links, then reads them back to verify.
                </div>
              </div>
            </button>

            <button
              type="button"
              class="choice-card"
              class:selected={mode === 'full'}
              onclick={() => (mode = 'full')}
            >
              <div>
                <div class="choice-title">Full Download</div>
                <div class="muted" style="font-size: 12.5px;">
                  Reloads the entire application memory, group tables, and parameters.
                </div>
              </div>
            </button>

            <button
              type="button"
              class="choice-card"
              class:selected={mode === 'pa'}
              onclick={() => (mode = 'pa')}
            >
              <div>
                <div class="choice-title">Assign Physical Address ({device.individual_address})</div>
                <div class="muted" style="font-size: 12.5px;">
                  Waits up to 2 minutes and checks every second until you press the programming button.
                </div>
              </div>
            </button>
          </div>
        {:else if step === 2}
          {#if !configuredGateway}
            <div class="banner banner-warn">
              <span>No KNX gateway connected yet.</span>
              <button
                type="button"
                class="btn btn-primary btn-sm"
                onclick={() => {
                  onClose();
                  onOpenGatewayWizard();
                }}
              >
                Connect Gateway
              </button>
            </div>
          {:else if checking}
            <div class="empty-state" style="padding: 26px 16px;">
              <span>Checking if <strong class="mono">{device.individual_address}</strong> is online and preparing changes...</span>
            </div>
          {:else}
            {#if mode === 'pa'}
              <div class="banner banner-warn">
                <span>
                  After clicking <strong>Assign Address</strong>, wkx will poll the KNX bus every second for up to 2 minutes until it detects a device in programming mode (press the programming button on only one device, now or while waiting) and assign <strong class="mono">{device.individual_address}</strong>.
                </span>
              </div>
            {:else}
              {#if probeResult}
                <div class="banner {probeResult.matches === false ? 'banner-err' : 'banner-ok'}">
                  <span>
                    {probeResult.matches === false
                      ? `Hardware mismatch: device reported mask ${probeResult.actual_mask_version}, expected ${probeResult.expected_mask_version ?? 'unknown'}.`
                      : `Device ${probeResult.individual_address} is online and compatible (mask ${probeResult.actual_mask_version}).`}
                  </span>
                </div>
              {:else if probeError}
                <div class="banner banner-err">
                  <span>{probeError}</span>
                </div>
              {/if}

              {#if diffResult}
                <div class="summary-card">
                  <div>
                    <div style="font-weight: 600;">Ready to update</div>
                    <div class="muted" style="font-size: 12.5px; margin-top: 2px;">
                      {changedCount(diffResult)} configuration section(s) changed · Suggested mode: {diffResult.diff.recommendation}
                    </div>
                  </div>
                  <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    onclick={() => (showTechDetails = !showTechDetails)}
                  >
                    {showTechDetails ? 'Hide details' : 'Technical details'}
                  </button>
                </div>

                {#if showTechDetails}
                  <div class="tech-box mono">
                    <div>Image SHA-256: {diffResult.overall_sha256}</div>
                    {#each diffResult.diff.segment_diffs as seg (seg.name)}
                      <div>
                        Segment {seg.name}: {seg.changed_ranges.length} changed range(s)
                      </div>
                    {/each}
                    {#each diffResult.diff.table_diffs as tbl (tbl.name)}
                      <div>
                        Table {tbl.name}: {tbl.changed_ranges.length} changed range(s)
                      </div>
                    {/each}
                  </div>
                {/if}
              {:else if diffError}
                <div class="banner banner-err">{diffError}</div>
              {/if}
            {/if}

            {#if startError}
              <div class="banner banner-err">{startError}</div>
            {/if}
          {/if}
        {:else if liveJob}
          <div class="progress-card">
            <div class="progress-head">
              <span class="pill {liveJob.status === 'completed'
                ? 'pill-green'
                : liveJob.status === 'failed'
                  ? 'pill-red'
                  : 'pill-cyan'}">
                <span class="led {liveJob.status === 'completed'
                  ? 'led-green'
                  : liveJob.status === 'failed'
                    ? 'led-red'
                    : 'led-cyan led-pulse'}"></span>
                {liveJob.status === 'completed'
                  ? 'Completed'
                  : liveJob.status === 'failed'
                    ? 'Failed'
                    : 'In Progress'}
              </span>
              <span class="mono muted">{liveJob.progress_step} / {liveJob.total_steps}</span>
            </div>

            <div class="progress-track">
              <div
                class="progress-fill"
                class:failed={liveJob.status === 'failed'}
                style:width="{liveJob.total_steps > 0
                  ? Math.min(100, Math.round((liveJob.progress_step / liveJob.total_steps) * 100))
                  : 0}%"
              ></div>
            </div>

            <div style="font-size: 13px;">{liveJob.message}</div>

            {#if liveJob.error}
              <div class="banner banner-err">{liveJob.error}</div>
            {/if}
          </div>
        {/if}
      </div>

      <footer class="modal-footer">
        <div>
          {#if step === 2 && !initialMode}
            <button type="button" class="btn btn-secondary btn-sm" onclick={() => (step = 1)}>
              Back
            </button>
          {/if}
        </div>

        <div class="footer-right">
          {#if step === 1}
            <button type="button" class="btn btn-ghost btn-sm" onclick={onClose}>Cancel</button>
            <button type="button" class="btn btn-primary btn-sm" onclick={runPreflight}>
              Continue
            </button>
          {:else if step === 2}
            <button type="button" class="btn btn-ghost btn-sm" onclick={onClose}>Cancel</button>
            {#if configuredGateway}
              <button
                type="button"
                class="btn btn-secondary btn-sm"
                disabled={checking}
                onclick={runPreflight}
              >
                Re-check
              </button>
              <button
                type="button"
                class="btn btn-primary btn-sm"
                disabled={checking || starting || probeResult?.matches === false}
                onclick={startCommissioning}
              >
                {starting
                  ? 'Starting...'
                  : mode === 'pa'
                    ? 'Assign Address'
                    : 'Start Download'}
              </button>
            {/if}
          {:else}
            {#if liveJob?.status === 'failed'}
              <button type="button" class="btn btn-secondary btn-sm" onclick={runPreflight}>
                Try Again
              </button>
            {/if}
            <button type="button" class="btn btn-primary btn-sm" onclick={onClose}>
              {liveJob?.status === 'completed' || liveJob?.status === 'failed' ? 'Done' : 'Close & Run in Background'}
            </button>
          {/if}
        </div>
      </footer>
    </div>
  </div>
{/if}

<style>
  .cards-stack {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .choice-title {
    font-weight: 600;
    color: var(--text-primary);
    margin-bottom: 3px;
  }

  .summary-card {
    padding: 14px 16px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .tech-box {
    padding: 12px 14px;
    border-radius: var(--radius-sm);
    background: var(--bg-recessed);
    border: 1px solid var(--border-subtle);
    font-size: 11.5px;
    color: var(--text-secondary);
    display: flex;
    flex-direction: column;
    gap: 4px;
    word-break: break-all;
  }

  .progress-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px;
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
  }

  .progress-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .progress-track {
    height: 8px;
    border-radius: 999px;
    background: var(--bg-recessed);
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

  .footer-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
