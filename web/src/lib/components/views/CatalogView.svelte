<script lang="ts">
  import {
    dcaAppIconUrl,
    deleteDcaApp,
    importCatalogFromUrl,
    importDcaApp,
    listDcaApps,
    searchOnlineCatalog,
  } from '../../api/client';
  import type {
    CatalogProduct,
    DcaAppRecord,
    KnxProdImportSummary,
    OnlineCatalogEntry,
  } from '../../api/types';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    catalogProducts: CatalogProduct[];
    onOpenImportWizard: () => void;
    onCatalogImported?: () => Promise<void> | void;
  }

  let { catalogProducts, onOpenImportWizard, onCatalogImported }: Props = $props();

  type CatalogTab = 'installed' | 'online' | 'dca';
  type OnlineSourceFilter = 'all' | 'mdt' | 'openknx';

  let activeTab = $state<CatalogTab>('installed');
  let searchQuery = $state('');
  let onlyDca = $state(false);

  // Installed .etsapp DCA state
  let dcaApps = $state<DcaAppRecord[]>([]);
  let dcaLoading = $state(false);
  let dcaLoadedOnce = $state(false);
  let dcaImporting = $state(false);
  let dcaFeedback = $state<string | null>(null);
  let dcaError = $state<string | null>(null);

  // Online catalog state
  let onlineEntries = $state<OnlineCatalogEntry[]>([]);
  let onlineWarnings = $state<string[]>([]);
  let onlineLoading = $state(false);
  let onlineLoadedOnce = $state(false);
  let onlineError = $state<string | null>(null);
  let onlineSearch = $state('');
  let onlineSource = $state<OnlineSourceFilter>('all');
  let directUrl = $state('');
  let importingUrl = $state<string | null>(null);
  let importedUrls = $state<Record<string, KnxProdImportSummary>>({});
  let importFeedback = $state<string | null>(null);
  let importError = $state<string | null>(null);

  const dcaCount = $derived(catalogProducts.filter((p) => p.has_dca_or_plugin).length);

  const filteredProducts = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    return catalogProducts.filter((prod) => {
      if (onlyDca && !prod.has_dca_or_plugin) return false;
      if (!q) return true;
      return (
        prod.order_number.toLowerCase().includes(q) ||
        prod.text.toLowerCase().includes(q) ||
        prod.manufacturer_id.toLowerCase().includes(q) ||
        (prod.application_name?.toLowerCase().includes(q) ?? false) ||
        (prod.mask_version?.toLowerCase().includes(q) ?? false)
      );
    });
  });

  const filteredOnlineEntries = $derived.by(() => {
    const q = onlineSearch.trim().toLowerCase();
    return onlineEntries.filter((entry) => {
      if (onlineSource !== 'all' && entry.source !== onlineSource) return false;
      if (!q) return true;
      return (
        entry.name.toLowerCase().includes(q) ||
        entry.manufacturer.toLowerCase().includes(q) ||
        entry.file_name.toLowerCase().includes(q) ||
        (entry.series?.toLowerCase().includes(q) ?? false) ||
        (entry.category?.toLowerCase().includes(q) ?? false) ||
        (entry.version?.toLowerCase().includes(q) ?? false)
      );
    });
  });

  async function loadOnlineCatalog(refresh = false) {
    onlineLoading = true;
    onlineError = null;
    try {
      const resp = await searchOnlineCatalog({ refresh });
      onlineEntries = resp.entries;
      onlineWarnings = resp.warnings;
      onlineLoadedOnce = true;
    } catch (err) {
      onlineError = err instanceof Error ? err.message : String(err);
    } finally {
      onlineLoading = false;
    }
  }

  function switchTab(tab: CatalogTab) {
    activeTab = tab;
    if (tab === 'online' && !onlineLoadedOnce && !onlineLoading) {
      void loadOnlineCatalog(false);
    } else if (tab === 'dca' && !dcaLoadedOnce && !dcaLoading) {
      void loadDcaApps();
    }
  }

  async function loadDcaApps() {
    dcaLoading = true;
    dcaError = null;
    try {
      dcaApps = await listDcaApps();
      dcaLoadedOnce = true;
    } catch (err) {
      dcaError = err instanceof Error ? err.message : String(err);
    } finally {
      dcaLoading = false;
    }
  }

  async function handleEtsAppFileChange(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    dcaImporting = true;
    dcaFeedback = null;
    dcaError = null;
    try {
      const saved = await importDcaApp(file);
      dcaFeedback = `Imported DCA "${saved.name}" (${saved.app_id}, ${saved.target_application_ids.length} target application(s)).`;
      await loadDcaApps();
    } catch (err) {
      dcaError = err instanceof Error ? err.message : String(err);
    } finally {
      dcaImporting = false;
      input.value = '';
    }
  }

  async function handleDeleteDcaApp(appId: string) {
    dcaError = null;
    try {
      await deleteDcaApp(appId);
      await loadDcaApps();
    } catch (err) {
      dcaError = err instanceof Error ? err.message : String(err);
    }
  }

  async function handleImportUrl(url: string, label?: string) {
    const trimmed = url.trim();
    if (!trimmed) return;
    importingUrl = trimmed;
    importFeedback = null;
    importError = null;
    try {
      const summary = await importCatalogFromUrl(trimmed);
      importedUrls = { ...importedUrls, [trimmed]: summary };
      const title = label ?? trimmed.split('/').pop() ?? 'archive';
      const warnSuffix =
        summary.dca_or_plugin_warnings.length > 0
          ? ` (${summary.dca_or_plugin_warnings.length} plugin warning)`
          : '';
      importFeedback = `Imported ${title}: ${summary.products_imported} product(s), ${summary.applications_imported} application(s)${warnSuffix}.`;
      if (trimmed === directUrl.trim()) {
        directUrl = '';
      }
      await onCatalogImported?.();
    } catch (err) {
      importError = err instanceof Error ? err.message : String(err);
    } finally {
      importingUrl = null;
    }
  }
</script>

<div class="catalog-shell">
  <div class="catalog-toolbar">
    <div class="toolbar-left">
      <span class="icon-well green"><Icon name="package" size={14} /></span>
      <strong style="font-size: 13px;">Product Catalog</strong>

      <div class="tab-group" role="tablist" aria-label="Catalog Views">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'installed'}
          class="btn btn-sm {activeTab === 'installed' ? 'btn-primary' : 'btn-ghost'}"
          onclick={() => switchTab('installed')}
        >
          Installed ({catalogProducts.length})
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'online'}
          class="btn btn-sm {activeTab === 'online' ? 'btn-primary' : 'btn-ghost'}"
          onclick={() => switchTab('online')}
        >
          <Icon name="radio" size={12} />
          Online Catalog
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'dca'}
          class="btn btn-sm {activeTab === 'dca' ? 'btn-primary' : 'btn-ghost'}"
          onclick={() => switchTab('dca')}
        >
          <Icon name="cpu" size={12} />
          DCA Apps{dcaLoadedOnce ? ` (${dcaApps.length})` : ''}
        </button>
      </div>

      {#if activeTab === 'installed'}
        <div class="search-box">
          <Icon name="search" size={13} />
          <input
            class="input input-sm"
            type="text"
            placeholder="Search order #, product, mask, manufacturer..."
            bind:value={searchQuery}
          />
        </div>
        <span class="pill mono">{filteredProducts.length} / {catalogProducts.length} products</span>
        {#if dcaCount > 0}
          <button
            type="button"
            class="btn btn-sm {onlyDca ? 'btn-primary' : 'btn-secondary'}"
            onclick={() => (onlyDca = !onlyDca)}
          >
            <Icon name="shield-alert" size={12} />
            Plugin warnings ({dcaCount})
          </button>
        {/if}
      {:else if activeTab === 'online'}
        <div class="search-box">
          <Icon name="search" size={13} />
          <input
            class="input input-sm"
            type="text"
            placeholder="Search MDT, OpenKNX, actuator, sensor..."
            bind:value={onlineSearch}
          />
        </div>
        <div class="source-pills">
          <button
            type="button"
            class="btn btn-sm {onlineSource === 'all' ? 'btn-primary' : 'btn-secondary'}"
            onclick={() => (onlineSource = 'all')}
          >
            All
          </button>
          <button
            type="button"
            class="btn btn-sm {onlineSource === 'mdt' ? 'btn-primary' : 'btn-secondary'}"
            onclick={() => (onlineSource = 'mdt')}
          >
            MDT
          </button>
          <button
            type="button"
            class="btn btn-sm {onlineSource === 'openknx' ? 'btn-primary' : 'btn-secondary'}"
            onclick={() => (onlineSource = 'openknx')}
          >
            OpenKNX
          </button>
        </div>
        <span class="pill mono">{filteredOnlineEntries.length} / {onlineEntries.length}</span>
      {:else}
        <label class="btn btn-primary btn-sm" style="cursor: pointer;">
          <Icon name="upload" size={12} />
          {dcaImporting ? 'Importing .etsapp...' : 'Import .etsapp'}
          <input
            type="file"
            accept=".etsapp"
            disabled={dcaImporting}
            onchange={handleEtsAppFileChange}
            style="display: none;"
          />
        </label>
        <span class="pill mono">{dcaApps.length} installed DCA(s)</span>
      {/if}
    </div>

    <div class="toolbar-right">
      {#if activeTab === 'online'}
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          disabled={onlineLoading}
          onclick={() => void loadOnlineCatalog(true)}
        >
          <Icon name="refresh" size={12} />
          {onlineLoading ? 'Refreshing...' : 'Refresh Index'}
        </button>
      {/if}
      <button type="button" class="btn btn-primary btn-sm" onclick={onOpenImportWizard}>
        <Icon name="upload" size={12} />
        Import File
      </button>
    </div>
  </div>

  {#if activeTab === 'installed'}
    <div class="catalog-scroll">
      {#if filteredProducts.length === 0}
        <div class="empty-state">
          <Icon name="package" size={24} />
          <span>
            {catalogProducts.length === 0
              ? 'Your product catalog is empty. Import a .knxprod file or browse the Online Catalog.'
              : 'No products match the current filter.'}
          </span>
        </div>
      {:else}
        <table class="data-table">
          <thead>
            <tr>
              <th>Product</th>
              <th>Order Number</th>
              <th>Application</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody>
            {#each filteredProducts as prod (prod.id)}
              <tr>
                <td class="prod-name">{prod.text}</td>
                <td class="mono muted">{prod.order_number}</td>
                <td>{prod.application_name ?? '—'}</td>
                <td>
                  {#if prod.has_dca_or_plugin}
                    <span
                      class="pill pill-amber"
                      title={prod.dca_plugin_reason ?? 'Manufacturer plugin detected'}
                    >
                      <Icon name="shield-alert" size={11} />
                      Requires Plugin
                    </span>
                  {:else}
                    <span class="pill pill-green">Supported</span>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
  {:else if activeTab === 'online'}
    <div class="online-bar">
      <div class="url-import">
        <Icon name="link" size={13} />
        <input
          class="input input-sm url-input"
          type="url"
          placeholder="Or paste direct .knxprod URL (https://.../device.knxprod)..."
          bind:value={directUrl}
        />
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          disabled={!directUrl.trim() || importingUrl !== null}
          onclick={() => void handleImportUrl(directUrl)}
        >
          <Icon name="download" size={12} />
          {importingUrl === directUrl.trim() ? 'Importing...' : 'Import URL'}
        </button>
      </div>
    </div>

    {#if importFeedback}
      <div class="banner banner-ok">
        <Icon name="check" size={14} />
        <span>{importFeedback}</span>
        <button type="button" class="btn btn-ghost btn-sm" onclick={() => (importFeedback = null)}>
          <Icon name="x" size={12} />
        </button>
      </div>
    {/if}

    {#if importError || onlineError}
      <div class="banner banner-err">
        <Icon name="shield-alert" size={14} />
        <span>{importError ?? onlineError}</span>
        <button
          type="button"
          class="btn btn-ghost btn-sm"
          onclick={() => {
            importError = null;
            onlineError = null;
          }}
        >
          <Icon name="x" size={12} />
        </button>
      </div>
    {/if}

    {#if onlineWarnings.length > 0}
      <div class="banner banner-warn">
        <Icon name="shield-alert" size={14} />
        <span>{onlineWarnings.join(' • ')}</span>
      </div>
    {/if}

    <div class="catalog-scroll">
      {#if onlineLoading && onlineEntries.length === 0}
        <div class="empty-state">
          <Icon name="refresh" size={24} />
          <span>Fetching public .knxprod catalogs from MDT & OpenKNX...</span>
        </div>
      {:else if filteredOnlineEntries.length === 0}
        <div class="empty-state">
          <Icon name="package" size={24} />
          <span>
            {onlineEntries.length === 0
              ? 'No online catalog entries loaded. Try Refresh Index or import by direct URL above.'
              : 'No online catalog entries match the current search.'}
          </span>
        </div>
      {:else}
        <table class="data-table">
          <thead>
            <tr>
              <th>Manufacturer</th>
              <th>Product / Series</th>
              <th>Version</th>
              <th>File</th>
              <th style="width: 120px; text-align: right;">Action</th>
            </tr>
          </thead>
          <tbody>
            {#each filteredOnlineEntries as entry (entry.id)}
              {@const imported = importedUrls[entry.download_url]}
              {@const isBusy = importingUrl === entry.download_url}
              <tr>
                <td>
                  <span class="pill">{entry.manufacturer}</span>
                </td>
                <td>
                  <div class="prod-name">{entry.name}</div>
                  {#if entry.series || entry.category}
                    <div class="micro-label">
                      {[entry.series, entry.category].filter(Boolean).join(' • ')}
                    </div>
                  {/if}
                </td>
                <td class="mono muted">
                  {[entry.version, entry.release_date].filter(Boolean).join(' · ') || '—'}
                </td>
                <td class="mono muted truncate" style="max-width: 260px;" title={entry.download_url}>
                  {entry.file_name}
                </td>
                <td style="text-align: right;">
                  {#if imported}
                    <span class="pill pill-green" title="Imported into local catalog">
                      <Icon name="check" size={11} />
                      Imported
                    </span>
                  {:else}
                    <button
                      type="button"
                      class="btn btn-secondary btn-sm"
                      disabled={importingUrl !== null}
                      onclick={() => void handleImportUrl(entry.download_url, entry.name)}
                    >
                      <Icon name="download" size={12} />
                      {isBusy ? 'Importing...' : 'Import'}
                    </button>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
  {:else}
    {#if dcaError}
      <div class="banner banner-err">
        <Icon name="shield-alert" size={14} />
        <span>{dcaError}</span>
        <button type="button" class="btn btn-ghost btn-sm" onclick={() => (dcaError = null)}>
          <Icon name="x" size={12} />
        </button>
      </div>
    {/if}
    {#if dcaFeedback}
      <div class="banner banner-ok">
        <Icon name="check" size={14} />
        <span>{dcaFeedback}</span>
        <button type="button" class="btn btn-ghost btn-sm" onclick={() => (dcaFeedback = null)}>
          <Icon name="x" size={12} />
        </button>
      </div>
    {/if}

    <div class="catalog-scroll">
      {#if dcaLoading}
        <div class="empty-state">
          <span>Loading installed DCA packages...</span>
        </div>
      {:else if dcaApps.length === 0}
        <div class="empty-state">
          <Icon name="cpu" size={24} />
          <span>No `.etsapp` DCA packages installed yet. Use <strong>Import .etsapp</strong> above.</span>
        </div>
      {:else}
        <table class="data-table">
          <thead>
            <tr>
              <th>App</th>
              <th>App ID / Assembly</th>
              <th>Target Applications</th>
              <th>Host Shims Required</th>
              <th style="text-align: right;">Actions</th>
            </tr>
          </thead>
          <tbody>
            {#each dcaApps as app (app.app_id)}
              <tr>
                <td>
                  <div style="display: flex; align-items: center; gap: 10px;">
                    {#if app.has_icon}
                      <img
                        src={dcaAppIconUrl(app.app_id)}
                        alt={app.name}
                        width="24"
                        height="24"
                        style="object-fit: contain; border-radius: 4px;"
                      />
                    {/if}
                    <div>
                      <div class="prod-name">{app.name}</div>
                      <div class="micro-label mono">
                        {Math.round(app.archive_size / 1024)} KB · {app.is_64bit_compatible ? '64-bit' : '32-bit'}
                      </div>
                    </div>
                  </div>
                </td>
                <td class="mono">
                  <div>{app.app_id}</div>
                  <div class="micro-label">{app.assembly_name}</div>
                </td>
                <td>
                  <div style="display: flex; flex-wrap: wrap; gap: 4px;">
                    {#each app.target_application_ids as target (target)}
                      <span class="pill mono">{target}</span>
                    {/each}
                  </div>
                </td>
                <td>
                  {#if app.bound_assemblies.length === 0}
                    <span class="muted">—</span>
                  {:else}
                    <div style="display: flex; flex-wrap: wrap; gap: 4px;">
                      {#each app.bound_assemblies as asm (asm)}
                        <span class="pill mono">{asm}</span>
                      {/each}
                    </div>
                  {/if}
                </td>
                <td style="text-align: right;">
                  <button
                    type="button"
                    class="btn btn-secondary btn-sm"
                    title="Remove installed .etsapp"
                    onclick={() => void handleDeleteDcaApp(app.app_id)}
                  >
                    <Icon name="trash" size={12} />
                  </button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
  {/if}
</div>

<style>
  .catalog-shell {
    height: 100%;
    display: flex;
    flex-direction: column;
  }

  .catalog-toolbar {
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

  .toolbar-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .tab-group,
  .source-pills {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1px solid var(--border-subtle);
  }

  .search-box {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
  }

  .search-box .input {
    width: 280px;
  }

  .online-bar {
    padding: 10px 20px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-canvas);
  }

  .url-import {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
  }

  .url-input {
    flex: 1;
    max-width: 560px;
  }

  .banner {
    padding: 8px 20px;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .banner span {
    flex: 1;
  }

  .banner-ok {
    background: rgba(34, 197, 94, 0.1);
    color: var(--text-primary);
  }

  .banner-err {
    background: rgba(239, 68, 68, 0.12);
    color: var(--text-primary);
  }

  .banner-warn {
    background: rgba(245, 158, 11, 0.12);
    color: var(--text-primary);
  }

  .catalog-scroll {
    flex: 1;
    overflow: auto;
  }

  .prod-name {
    font-weight: 600;
  }
</style>
