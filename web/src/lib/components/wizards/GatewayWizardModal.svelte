<script lang="ts">
  import { discoverGateways, setGateway, testGatewayConnection } from '../../api/client';
  import type { DiscoveredGateway, TunnelingCheckResult } from '../../api/types';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    open: boolean;
    configuredGateway: string | null;
    onClose: () => void;
    onSaved: () => void;
  }

  let { open, configuredGateway, onClose, onSaved }: Props = $props();

  let step = $state<1 | 2 | 3>(1);
  let gateways = $state.raw<DiscoveredGateway[]>([]);
  let scanning = $state(false);
  let scanError = $state<string | null>(null);
  let manualMode = $state(false);
  let endpoint = $state('192.168.1.38:3671');

  let testing = $state(false);
  let testResult = $state<TunnelingCheckResult | null>(null);
  let testError = $state<string | null>(null);

  let saving = $state(false);
  let saveError = $state<string | null>(null);

  $effect(() => {
    if (open) {
      step = 1;
      scanError = null;
      testError = null;
      testResult = null;
      saveError = null;
      manualMode = false;
      endpoint = configuredGateway ?? gateways[0]?.endpoint ?? '192.168.1.38:3671';
      void runScan();
    }
  });

  async function runScan() {
    scanning = true;
    scanError = null;
    try {
      gateways = await discoverGateways(2000);
      if (gateways.length > 0 && !configuredGateway) {
        endpoint = gateways[0].endpoint;
      }
    } catch (err) {
      scanError = err instanceof Error ? err.message : String(err);
    } finally {
      scanning = false;
    }
  }

  async function goToVerify(chosenEndpoint?: string) {
    if (chosenEndpoint) {
      endpoint = chosenEndpoint;
    }
    const target = endpoint.trim();
    if (!target) return;
    step = 2;
    testing = true;
    testError = null;
    testResult = null;
    try {
      testResult = await testGatewayConnection(target, 3000);
    } catch (err) {
      testError = err instanceof Error ? err.message : String(err);
    } finally {
      testing = false;
    }
  }

  async function handleSave() {
    const target = endpoint.trim();
    if (!target) return;
    saving = true;
    saveError = null;
    try {
      await setGateway(target);
      step = 3;
      onSaved();
    } catch (err) {
      saveError = err instanceof Error ? err.message : String(err);
    } finally {
      saving = false;
    }
  }

  async function handleDisconnect() {
    saving = true;
    saveError = null;
    try {
      await setGateway(null);
      onSaved();
      onClose();
    } catch (err) {
      saveError = err instanceof Error ? err.message : String(err);
    } finally {
      saving = false;
    }
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label="Connect KNX Gateway"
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
          <h2 class="modal-title">Connect KNX Gateway</h2>
          <div class="wizard-stepper" style="margin-top: 6px;">
            <span class="wizard-step" class:active={step === 1} class:done={step > 1}>
              <span class="wizard-step-num">1</span> Find Gateway
            </span>
            <span>›</span>
            <span class="wizard-step" class:active={step === 2} class:done={step > 2}>
              <span class="wizard-step-num">2</span> Verify
            </span>
            <span>›</span>
            <span class="wizard-step" class:active={step === 3}>
              <span class="wizard-step-num">3</span> Ready
            </span>
          </div>
        </div>
        <button type="button" class="btn btn-ghost btn-sm" aria-label="Close" onclick={onClose}>
          <Icon name="x" size={16} />
        </button>
      </header>

      <div class="modal-body">
        {#if step === 1}
          <div class="step-intro">
            <span>Select a KNX IP interface on your local network or enter its address manually.</span>
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              disabled={scanning}
              onclick={runScan}
            >
              <Icon name="refresh" size={13} />
              {scanning ? 'Scanning...' : 'Scan Network'}
            </button>
          </div>

          {#if scanError}
            <div class="banner banner-err">{scanError}</div>
          {/if}

          {#if gateways.length > 0}
            <div class="cards-stack">
              {#each gateways as gw (gw.endpoint)}
                <button
                  type="button"
                  class="choice-card"
                  class:selected={!manualMode && endpoint === gw.endpoint}
                  onclick={() => {
                    manualMode = false;
                    endpoint = gw.endpoint;
                  }}
                >
                  <div>
                    <div class="choice-title">{gw.friendly_name}</div>
                    <div class="muted mono" style="font-size: 12px;">{gw.endpoint}</div>
                  </div>
                  {#if gw.supports_tunneling}
                    <span class="pill pill-green">Ready</span>
                  {/if}
                </button>
              {/each}
            </div>
          {:else if !scanning}
            <div class="banner banner-warn">
              No gateways found automatically. Enter your gateway IP below.
            </div>
          {/if}

          <div class="manual-section">
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              onclick={() => (manualMode = !manualMode)}
            >
              {manualMode || gateways.length === 0 ? 'Hide manual IP entry' : 'Enter IP address manually'}
            </button>

            {#if manualMode || gateways.length === 0}
              <input
                class="input mono"
                type="text"
                placeholder="192.168.1.38:3671"
                bind:value={endpoint}
              />
            {/if}
          </div>
        {:else if step === 2}
          {#if testing}
            <div class="empty-state" style="padding: 28px 16px;">
              <Icon name="radio" size={24} />
              <span>Testing connection to <strong class="mono">{endpoint}</strong>...</span>
            </div>
          {:else if testError}
            <div class="banner banner-err">
              <span>Could not reach {endpoint}: {testError}</span>
            </div>
          {:else if testResult}
            <div class="banner banner-ok">
              <span>
                Connected to <strong class="mono">{testResult.endpoint}</strong> — ready to communicate with your KNX bus.
              </span>
            </div>
          {/if}

          {#if saveError}
            <div class="banner banner-err">{saveError}</div>
          {/if}
        {:else}
          <div class="empty-state" style="padding: 24px 16px;">
            <span class="icon-well green" style="width: 44px; height: 44px;">
              <Icon name="check" size={20} />
            </span>
            <strong style="font-size: 15px; color: var(--text-primary);">Gateway Connected</strong>
            <span class="muted">
              <strong class="mono">{endpoint}</strong> is now active for bus monitoring and device programming.
            </span>
          </div>
        {/if}
      </div>

      <footer class="modal-footer">
        <div>
          {#if step === 1 && configuredGateway}
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              disabled={saving}
              onclick={handleDisconnect}
            >
              Disconnect current gateway
            </button>
          {:else if step === 2}
            <button type="button" class="btn btn-secondary btn-sm" onclick={() => (step = 1)}>
              Back
            </button>
          {/if}
        </div>

        <div class="footer-right">
          {#if step === 1}
            <button type="button" class="btn btn-ghost btn-sm" onclick={onClose}>Cancel</button>
            <button
              type="button"
              class="btn btn-primary btn-sm"
              disabled={!endpoint.trim()}
              onclick={() => goToVerify()}
            >
              Verify Connection
            </button>
          {:else if step === 2}
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              disabled={testing}
              onclick={() => goToVerify()}
            >
              Retry Test
            </button>
            <button
              type="button"
              class="btn btn-primary btn-sm"
              disabled={testing || saving || !testResult}
              onclick={handleSave}
            >
              {saving ? 'Saving...' : 'Use This Gateway'}
            </button>
          {:else}
            <button type="button" class="btn btn-primary btn-sm" onclick={onClose}>Done</button>
          {/if}
        </div>
      </footer>
    </div>
  </div>
{/if}

<style>
  .step-intro {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    color: var(--text-secondary);
    font-size: 13px;
  }

  .cards-stack {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .choice-title {
    font-weight: 600;
    color: var(--text-primary);
    margin-bottom: 2px;
  }

  .manual-section {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }

  .manual-section .input {
    width: 100%;
  }

  .footer-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
