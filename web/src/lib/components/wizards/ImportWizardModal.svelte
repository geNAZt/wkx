<script lang="ts">
  import { importKnxProd, importKnxProj, type CatalogUploadProgress } from '../../api/client';
  import type { KnxProdImportSummary, KnxProjImportSummary } from '../../api/types';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    open: boolean;
    onClose: () => void;
    onImported: () => void;
  }

  type ImportKind = 'knxproj' | 'knxprod';

  let { open, onClose, onImported }: Props = $props();

  let step = $state<1 | 2 | 3>(1);
  let kind = $state<ImportKind>('knxproj');
  let password = $state('');
  let dragOver = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let projSummary = $state<KnxProjImportSummary | null>(null);
  let prodSummary = $state<KnxProdImportSummary | null>(null);
  let fileInput = $state<HTMLInputElement | null>(null);
  let uploadProgress = $state<CatalogUploadProgress | null>(null);

  function formatMb(bytes: number): string {
    return (bytes / (1024 * 1024)).toFixed(1);
  }

  $effect(() => {
    if (open) {
      step = 1;
      kind = 'knxproj';
      password = '';
      dragOver = false;
      busy = false;
      error = null;
      projSummary = null;
      prodSummary = null;
      uploadProgress = null;
    }
  });

  async function handleFile(file: File) {
    busy = true;
    error = null;
    projSummary = null;
    prodSummary = null;
    uploadProgress = null;
    try {
      if (kind === 'knxproj') {
        projSummary = await importKnxProj(file, password);
      } else {
        prodSummary = await importKnxProd(file, {
          onProgress: (info) => {
            uploadProgress = info;
          },
        });
      }
      step = 3;
      onImported();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
      uploadProgress = null;
    }
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label="Import KNX File"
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
          <h2 class="modal-title">Import KNX Data</h2>
          <div class="wizard-stepper" style="margin-top: 6px;">
            <span class="wizard-step" class:active={step === 1} class:done={step > 1}>
              <span class="wizard-step-num">1</span> Choose Type
            </span>
            <span>›</span>
            <span class="wizard-step" class:active={step === 2} class:done={step > 2}>
              <span class="wizard-step-num">2</span> Select File
            </span>
            <span>›</span>
            <span class="wizard-step" class:active={step === 3}>
              <span class="wizard-step-num">3</span> Summary
            </span>
          </div>
        </div>
        <button type="button" class="btn btn-ghost btn-sm" aria-label="Close" onclick={onClose}>
          <Icon name="x" size={16} />
        </button>
      </header>

      <div class="modal-body">
        {#if step === 1}
          <span class="muted">What would you like to import?</span>
          <div class="cards-stack">
            <button
              type="button"
              class="choice-card"
              class:selected={kind === 'knxproj'}
              onclick={() => {
                kind = 'knxproj';
                step = 2;
              }}
            >
              <div>
                <div class="choice-title">ETS Project (`.knxproj`)</div>
                <div class="muted" style="font-size: 12.5px;">
                  Adds rooms/topology, devices, parameters, and group addresses.
                </div>
              </div>
              <Icon name="chevron-right" size={16} />
            </button>

            <button
              type="button"
              class="choice-card"
              class:selected={kind === 'knxprod'}
              onclick={() => {
                kind = 'knxprod';
                step = 2;
              }}
            >
              <div>
                <div class="choice-title">Device Catalog (`.knxprod`, `.vd1`–`.vd5`)</div>
                <div class="muted" style="font-size: 12.5px;">
                  Adds manufacturer product definitions so you can add new devices.
                </div>
              </div>
              <Icon name="chevron-right" size={16} />
            </button>
          </div>
        {:else if step === 2}
          {#if kind === 'knxproj'}
            <label class="field-wrap">
              <span class="micro-label">Project Password (if encrypted)</span>
              <input
                class="input"
                type="password"
                placeholder="Leave blank if unprotected"
                bind:value={password}
              />
            </label>
          {/if}

          <div
            class="drop-area"
            class:drag-over={dragOver}
            role="region"
            aria-label="File drop area"
            ondragover={(e) => {
              e.preventDefault();
              dragOver = true;
            }}
            ondragleave={() => (dragOver = false)}
            ondrop={(e) => {
              e.preventDefault();
              dragOver = false;
              const file = e.dataTransfer?.files?.[0];
              if (file) void handleFile(file);
            }}
          >
            <span class="icon-well cyan" style="width: 40px; height: 40px;">
              <Icon name="upload" size={18} />
            </span>
            <div>
              <strong>
                {#if busy && uploadProgress}
                  {#if uploadProgress.phase === 'uploading'}
                    Uploading {formatMb(uploadProgress.loaded)} / {formatMb(uploadProgress.total)} MB ({Math.round(
                      (uploadProgress.loaded / Math.max(1, uploadProgress.total)) * 100,
                    )}%)...
                  {:else}
                    Parsing &amp; importing catalog...
                  {/if}
                {:else if busy}
                  Importing file...
                {:else if kind === 'knxproj'}
                  Drop your .knxproj file here
                {:else}
                  Drop your .knxprod / .vd* file here
                {/if}
              </strong>
              <div class="muted" style="font-size: 12px; margin-top: 2px;">
                or choose a file from your computer
              </div>
            </div>
            <input
              bind:this={fileInput}
              type="file"
              accept={kind === 'knxproj' ? '.knxproj' : '.knxprod,.vd1,.vd2,.vd3,.vd4,.vd5,.vd_'}
              hidden
              onchange={(e) => {
                const file = e.currentTarget.files?.[0];
                if (file) void handleFile(file);
                e.currentTarget.value = '';
              }}
            />
            <button
              type="button"
              class="btn btn-primary btn-sm"
              disabled={busy}
              onclick={() => fileInput?.click()}
            >
              {busy ? 'Uploading...' : kind === 'knxproj' ? 'Browse .knxproj' : 'Browse .knxprod / .vd*'}
            </button>
          </div>

          {#if error}
            <div class="banner banner-err">{error}</div>
          {/if}
        {:else}
          <div class="empty-state" style="padding: 18px 12px;">
            <span class="icon-well green" style="width: 44px; height: 44px;">
              <Icon name="check" size={20} />
            </span>
            {#if projSummary}
              <strong style="font-size: 15px; color: var(--text-primary);">
                Imported "{projSummary.name}"
              </strong>
              <span class="muted">
                Added {projSummary.devices_imported} device(s) and {projSummary.group_addresses_imported} group address(es).
              </span>
            {:else if prodSummary}
              <strong style="font-size: 15px; color: var(--text-primary);">
                Catalog Updated
              </strong>
              <span class="muted">
                Imported {prodSummary.products_imported} product(s) and {prodSummary.applications_imported} application(s).
              </span>
            {/if}
          </div>

          {#if prodSummary && prodSummary.dca_or_plugin_warnings.length > 0}
            <div class="warnings-scroll">
              {#each prodSummary.dca_or_plugin_warnings as warning (warning)}
                <div class="banner banner-warn">
                  <Icon name="shield-alert" size={14} />
                  <span>{warning}</span>
                </div>
              {/each}
            </div>
          {/if}
        {/if}
      </div>

      <footer class="modal-footer">
        <div>
          {#if step === 2}
            <button type="button" class="btn btn-secondary btn-sm" onclick={() => (step = 1)}>
              Back
            </button>
          {/if}
        </div>
        <div>
          {#if step < 3}
            <button type="button" class="btn btn-ghost btn-sm" onclick={onClose}>Cancel</button>
          {:else}
            <button type="button" class="btn btn-primary btn-sm" onclick={onClose}>Done</button>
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

  .field-wrap {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .drop-area {
    border: 1px dashed var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--bg-recessed);
    padding: 28px 20px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 12px;
    transition: border-color 0.14s ease, background-color 0.14s ease;
  }

  .drop-area.drag-over {
    border-color: var(--accent);
    background: var(--accent-dim);
  }

  .warnings-scroll {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 180px;
    overflow-y: auto;
    padding-right: 2px;
  }
</style>
