<script lang="ts">
  import { getDeviceDcaInfo } from '../../api/client';
  import type { DeviceDcaInfo } from '../../api/types';
  import DcaUiOverlay from '../ui/DcaUiOverlay.svelte';
  import Icon from '../ui/Icon.svelte';

  const params =
    typeof window !== 'undefined' ? new URLSearchParams(window.location.search) : new URLSearchParams();
  const deviceId = params.get('device') ?? '';
  const initialAppId = params.get('app');
  const deviceLabel = params.get('label');

  let dcaInfo = $state.raw<DeviceDcaInfo | null>(null);
  let loading = $state(true);
  let loadError = $state<string | null>(null);

  function syncThemeFromStorage() {
    try {
      const saved = window.localStorage.getItem('wkx.theme');
      document.documentElement.dataset.theme = saved === 'light' ? 'light' : 'dark';
    } catch {
      document.documentElement.dataset.theme = 'dark';
    }
  }

  async function loadDcaInfo() {
    if (!deviceId) {
      loadError = 'Missing device ID in pop-out URL.';
      loading = false;
      return;
    }
    try {
      dcaInfo = await getDeviceDcaInfo(deviceId);
      loadError = null;
    } catch (err) {
      loadError = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    syncThemeFromStorage();
    void loadDcaInfo();

    const notifyClosed = () => {
      try {
        window.opener?.postMessage(
          { type: 'wkx_dca_window_closed', deviceId },
          window.location.origin,
        );
      } catch {
        // Ignore cross-window teardown errors
      }
    };
    window.addEventListener('beforeunload', notifyClosed);
    return () => {
      window.removeEventListener('beforeunload', notifyClosed);
      notifyClosed();
    };
  });

  $effect(() => {
    const appName =
      dcaInfo?.matching_apps.find((a) => a.app_id === initialAppId)?.name ??
      dcaInfo?.matching_apps[0]?.name ??
      'DCA';
    document.title = `${appName} — ${deviceLabel || deviceId || 'Device'} | wkx`;
  });

  function handleBinaryDataChanged() {
    void loadDcaInfo();
    try {
      window.opener?.postMessage(
        { type: 'wkx_dca_binary_changed', deviceId },
        window.location.origin,
      );
    } catch {
      // Ignore opener messaging errors
    }
  }
</script>

<main class="dca-popout-shell">
  {#if loading}
    <div class="dca-popout-state">
      <Icon name="activity" size={24} />
      <strong>Loading Device Configuration App...</strong>
      <p class="muted">Connecting to {deviceLabel || deviceId}</p>
    </div>
  {:else if loadError}
    <div class="dca-popout-state">
      <Icon name="shield-alert" size={24} />
      <strong>Failed to load DCA</strong>
      <p class="muted">{loadError}</p>
      <button type="button" class="btn btn-secondary btn-sm" onclick={() => void loadDcaInfo()}>
        Retry
      </button>
    </div>
  {:else if dcaInfo && dcaInfo.matching_apps.length > 0}
    <DcaUiOverlay
      {deviceId}
      {dcaInfo}
      standalone={true}
      {initialAppId}
      {deviceLabel}
      onBinaryDataChanged={handleBinaryDataChanged}
    />
  {:else}
    <div class="dca-popout-state">
      <Icon name="package" size={24} />
      <strong>No matching DCA installed</strong>
      <p class="muted">No `.etsapp` DCA package matches device {deviceLabel || deviceId}.</p>
    </div>
  {/if}
</main>

<style>
  .dca-popout-shell {
    min-height: 100vh;
    height: 100vh;
    background: var(--bg-canvas);
    color: var(--text-primary);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .dca-popout-state {
    margin: auto;
    padding: 32px;
    border: 1px dashed var(--border-subtle);
    border-radius: var(--radius-md);
    background: var(--bg-panel);
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    max-width: 440px;
  }
</style>
