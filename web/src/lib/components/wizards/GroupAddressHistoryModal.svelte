<script lang="ts">
  import { untrack } from 'svelte';
  import {
    getBusMonitorStatus,
    getGroupValueHistory,
    readGroupValue,
    startBusMonitor,
    writeGroupValue,
  } from '../../api/client';
  import type { GroupValueEvent } from '../../api/types';
  import type { TimestampedTelegram } from '../../types/ui';
  import { encodeDptValue, formatDptValue, isBooleanDpt } from '../../utils/dpt';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    open: boolean;
    address: string;
    name: string;
    datapointType: string | null;
    objectSize: string | null;
    configuredGateway: string | null;
    telegrams: TimestampedTelegram[];
    onClose: () => void;
    onValueUpdated?: (event: GroupValueEvent) => void;
  }

  let {
    open,
    address,
    name,
    datapointType,
    objectSize,
    configuredGateway,
    telegrams,
    onClose,
    onValueUpdated = undefined,
  }: Props = $props();

  let loading = $state(false);
  let reading = $state(false);
  let writing = $state(false);
  let writeInput = $state('');
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let serverHistory = $state<GroupValueEvent[]>([]);
  let baseSeqId = $state(0);

  const booleanType = $derived(isBooleanDpt(datapointType, objectSize));

  $effect(() => {
    if (open && address) {
      untrack(() => {
        void loadHistory(address);
      });
    }
  });

  async function loadHistory(targetAddr: string) {
    loading = true;
    error = null;
    note = null;
    baseSeqId = telegrams[0]?.seqId ?? 0;
    try {
      const list = await getGroupValueHistory(targetAddr);
      if (address !== targetAddr) return;
      serverHistory = list;
    } catch (err) {
      if (address !== targetAddr) return;
      error = err instanceof Error ? err.message : String(err);
    } finally {
      if (address === targetAddr) {
        loading = false;
      }
    }
    if (configuredGateway) {
      try {
        const status = await getBusMonitorStatus();
        if (!status.running) {
          await startBusMonitor(configuredGateway);
        }
      } catch {
        // Ignore transient gateway error
      }
    }
  }

  const liveRows = $derived.by((): GroupValueEvent[] => {
    const extra: GroupValueEvent[] = [];
    for (const entry of telegrams) {
      if (entry.seqId <= baseSeqId) break;
      const t = entry.telegram;
      if (
        t.is_group &&
        t.destination === address &&
        t.message_code === 'L_Data.ind' &&
        (t.apci === 'GroupValueWrite' ||
          t.apci === 'GroupValueResponse' ||
          t.apci === 'GroupValueRead')
      ) {
        extra.push({
          timestamp_ms: entry.receivedAtMs,
          source: t.source,
          destination: t.destination,
          apci: t.apci,
          payload_hex: t.payload_hex,
        });
      }
    }
    return [...extra, ...serverHistory];
  });

  const latestValueEvent = $derived(
    liveRows.find(
      (ev) =>
        (ev.apci === 'GroupValueWrite' || ev.apci === 'GroupValueResponse') &&
        ev.payload_hex.length > 0,
    ) ?? null,
  );

  async function handleReadNow() {
    if (!configuredGateway) return;
    reading = true;
    error = null;
    note = null;
    try {
      const ev = await readGroupValue(address, configuredGateway);
      if (ev) {
        serverHistory = [
          ev,
          ...serverHistory.filter(
            (existing) =>
              !(
                existing.source === ev.source &&
                existing.apci === ev.apci &&
                existing.payload_hex === ev.payload_hex &&
                Math.abs(existing.timestamp_ms - ev.timestamp_ms) < 500
              ),
          ),
        ];
        onValueUpdated?.(ev);
      } else {
        note = 'No device responded to GroupValueRead on the bus.';
      }
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      reading = false;
    }
  }

  async function handleWriteRaw(payloadHex: string, isShort: boolean) {
    if (!configuredGateway) return;
    writing = true;
    error = null;
    note = null;
    try {
      const ev = await writeGroupValue(address, payloadHex, isShort, configuredGateway);
      serverHistory = [
        ev,
        ...serverHistory.filter(
          (existing) =>
            !(
              existing.apci === ev.apci &&
              existing.payload_hex === ev.payload_hex &&
              Math.abs(existing.timestamp_ms - ev.timestamp_ms) < 500
            ),
        ),
      ];
      onValueUpdated?.(ev);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      writing = false;
    }
  }

  async function handleWriteSubmit(e: SubmitEvent) {
    e.preventDefault();
    try {
      const encoded = encodeDptValue(writeInput, datapointType, objectSize);
      await handleWriteRaw(encoded.payload_hex, encoded.is_short);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  function formatTime(tsMs: number): string {
    return new Date(tsMs).toLocaleTimeString();
  }

  function eventTypeLabel(apci: string): string {
    if (apci === 'GroupValueWrite') return 'Write';
    if (apci === 'GroupValueResponse') return 'Response';
    if (apci === 'GroupValueRead') return 'Read';
    return apci;
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label={`Live history for ${address}`}
    tabindex="-1"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') onClose();
    }}
  >
    <div class="modal-box history-modal-box">
      <header class="modal-header">
        <div>
          <h2 class="modal-title">
            <span class="mono">{address}</span> · {name}
          </h2>
          <div class="muted" style="font-size: 12px; margin-top: 2px;">
            {datapointType ?? objectSize ?? 'Live Group Address History'}
          </div>
        </div>
        <button type="button" class="btn btn-ghost btn-sm" aria-label="Close" onclick={onClose}>
          <Icon name="x" size={16} />
        </button>
      </header>

      <div class="modal-body">
        <div class="summary-card">
          <div>
            <div class="muted" style="font-size: 11.5px; text-transform: uppercase; letter-spacing: 0.04em;">
              Current Value
            </div>
            <div class="current-val-row">
              <strong class="current-val-text">
                {latestValueEvent
                  ? formatDptValue(latestValueEvent.payload_hex, datapointType, objectSize)
                  : '—'}
              </strong>
              {#if latestValueEvent}
                <span class="mono muted" style="font-size: 12px;">
                  0x{latestValueEvent.payload_hex.toUpperCase()} · from {latestValueEvent.source} · {formatTime(latestValueEvent.timestamp_ms)}
                </span>
              {/if}
            </div>
          </div>

          <div class="summary-actions">
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              disabled={!configuredGateway || reading || writing}
              onclick={() => void handleReadNow()}
            >
              <Icon name="refresh" size={13} />
              {reading ? 'Reading...' : 'Read Now'}
            </button>
          </div>
        </div>

        {#if configuredGateway}
          <form class="write-bar" onsubmit={handleWriteSubmit}>
            <span class="micro-label" style="white-space: nowrap;">Send Value</span>
            {#if booleanType}
              <button
                type="button"
                class="btn btn-secondary btn-sm"
                disabled={writing}
                onclick={() => void handleWriteRaw('01', true)}
              >
                <Icon name="zap" size={12} />
                Send On (1)
              </button>
              <button
                type="button"
                class="btn btn-secondary btn-sm"
                disabled={writing}
                onclick={() => void handleWriteRaw('00', true)}
              >
                Send Off (0)
              </button>
            {/if}
            <input
              class="input input-sm mono write-input"
              type="text"
              placeholder={booleanType ? 'Or hex (e.g. 0x01)' : 'Value (e.g. 50, 21.5) or 0x...'}
              bind:value={writeInput}
            />
            <button
              type="submit"
              class="btn btn-primary btn-sm"
              disabled={writing || !writeInput.trim()}
            >
              {writing ? 'Sending...' : 'Write'}
            </button>
          </form>
        {/if}

        {#if error}
          <div class="banner banner-err">{error}</div>
        {/if}
        {#if note}
          <div class="banner banner-warn">{note}</div>
        {/if}

        <div class="history-table-wrap">
          {#if loading && liveRows.length === 0}
            <div class="empty-state" style="padding: 24px;">
              <span class="muted">Loading history...</span>
            </div>
          {:else if liveRows.length === 0}
            <div class="empty-state" style="padding: 24px;">
              <Icon name="activity" size={22} />
              <span>
                No group telegrams recorded yet for <strong class="mono">{address}</strong>. Wait for bus traffic or click <strong>Read Now</strong>.
              </span>
            </div>
          {:else}
            <table class="data-table">
              <thead>
                <tr>
                  <th>Time</th>
                  <th>Type</th>
                  <th>Source</th>
                  <th>Value</th>
                  <th>Raw Hex</th>
                </tr>
              </thead>
              <tbody>
                {#each liveRows as ev, idx (`${ev.timestamp_ms}-${ev.source}-${ev.apci}-${idx}`)}
                  <tr>
                    <td class="mono muted">{formatTime(ev.timestamp_ms)}</td>
                    <td>
                      <span
                        class="pill {ev.apci === 'GroupValueWrite'
                          ? 'pill-cyan'
                          : ev.apci === 'GroupValueResponse'
                            ? 'pill-green'
                            : ''}"
                      >
                        {eventTypeLabel(ev.apci)}
                      </span>
                    </td>
                    <td class="mono">{ev.source}</td>
                    <td>
                      <strong>
                        {ev.payload_hex
                          ? formatDptValue(ev.payload_hex, datapointType, objectSize)
                          : '—'}
                      </strong>
                    </td>
                    <td class="mono muted">
                      {ev.payload_hex ? `0x${ev.payload_hex.toUpperCase()}` : '—'}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        </div>
      </div>

      <footer class="modal-footer">
        <div></div>
        <div class="footer-right">
          <button type="button" class="btn btn-primary btn-sm" onclick={onClose}>Close</button>
        </div>
      </footer>
    </div>
  </div>
{/if}

<style>
  .history-modal-box {
    max-width: 720px;
  }

  .current-val-row {
    display: flex;
    align-items: baseline;
    gap: 10px;
    margin-top: 4px;
    flex-wrap: wrap;
  }

  .current-val-text {
    font-size: 20px;
    font-weight: 600;
    color: var(--text-primary);
  }

  .summary-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .write-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-panel);
    flex-wrap: wrap;
  }

  .write-input {
    flex: 1;
    min-width: 150px;
  }

  .history-table-wrap {
    max-height: 360px;
    overflow-y: auto;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-panel);
  }
</style>
