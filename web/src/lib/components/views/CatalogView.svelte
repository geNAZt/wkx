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
    DeviceRecord,
    KnxProdImportSummary,
    OnlineCatalogEntry,
    ProjectTopology,
  } from '../../api/types';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    catalogProducts: CatalogProduct[];
    topology?: ProjectTopology | null;
    onOpenImportWizard: () => void;
    onCatalogImported?: () => Promise<void> | void;
  }

  let { catalogProducts, topology = null, onOpenImportWizard, onCatalogImported }: Props = $props();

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
  let onlyProjectDevices = $state(true);
  let directUrl = $state('');
  let importingUrl = $state<string | null>(null);
  let importedUrls = $state<Record<string, KnxProdImportSummary>>({});
  let importFeedback = $state<string | null>(null);
  let importError = $state<string | null>(null);

  const projectDevices = $derived(topology?.devices ?? []);

  const catalogProductById = $derived.by(() => {
    const map: Record<string, CatalogProduct> = {};
    for (const prod of catalogProducts) {
      map[prod.id] = prod;
    }
    return map;
  });

  const DEVICE_MATCH_STOPWORDS = new Set([
    'the',
    'and',
    'for',
    'with',
    'from',
    'knx',
    'ets',
    'std',
    'flush',
    'mounted',
    'fold',
    'ch',
    'device',
    'sensor',
    'actuator',
    'channel',
  ]);

  interface DeviceFamilyRef {
    prefix: string;
    revision: string | null;
  }

  interface DeviceMatchProfile {
    fullCodes: string[];
    families: DeviceFamilyRef[];
    keywords: string[];
  }

  function decodeEtsEscapedId(value: string): string {
    return value.replace(/\.([0-9A-Fa-f]{2})/g, (_, hex: string) =>
      String.fromCharCode(parseInt(hex, 16)),
    );
  }

  const UNIT_SPEC_TOKEN_RE =
    /^\d+(?:fold|ch|su|vac|vdc|v|a|ma|w|kw|hz|mm|cm|db|lux|ip\d*)$/i;
  const ORDER_TOKEN_RE = /^[a-z]{2,5}-[a-z0-9]+(?:\.\d{1,2})?$/i;

  function collectRawDeviceStrings(
    dev: DeviceRecord,
    prodMap: Record<string, CatalogProduct>,
  ): { codeInputs: string[]; textInputs: string[] } {
    const codeInputs: string[] = [];
    const textInputs: string[] = [];

    if (dev.name) {
      codeInputs.push(dev.name);
      textInputs.push(dev.name);
    }
    if (dev.description) {
      codeInputs.push(dev.description);
      textInputs.push(dev.description);
    }
    if (dev.product_ref_id) {
      const prod = prodMap[dev.product_ref_id];
      if (prod) {
        if (prod.order_number) codeInputs.push(prod.order_number);
        if (prod.text) {
          codeInputs.push(prod.text);
          textInputs.push(prod.text);
        }
      }
      // ETS product_ref_id encodes the order number as _P-<escaped_code>
      const pIdx = dev.product_ref_id.indexOf('_P-');
      if (pIdx !== -1) {
        const afterP = dev.product_ref_id.slice(pIdx + 3);
        codeInputs.push(decodeEtsEscapedId(afterP));
      } else if (!/^M-[0-9A-Fa-f]{4}_/i.test(dev.product_ref_id)) {
        codeInputs.push(dev.product_ref_id);
      }
    }

    return { codeInputs, textInputs };
  }

  function buildDeviceMatchProfile(
    dev: DeviceRecord,
    prodMap: Record<string, CatalogProduct>,
  ): DeviceMatchProfile {
    const { codeInputs, textInputs } = collectRawDeviceStrings(dev, prodMap);
    const fullCodes = new Set<string>();
    const familyMap = new Map<string, DeviceFamilyRef>();
    const keywords = new Set<string>();

    for (const input of codeInputs) {
      for (const piece of input.split(/[\s,;()[\]{}_/]+/)) {
        const trimmed = piece.trim();
        if (!trimmed) continue;

        const famMatch = /^([a-z]{2,5})-([a-z0-9]+)(?:\.(\d{1,2}))?$/i.exec(trimmed);
        if (famMatch) {
          const prefix = famMatch[1].toLowerCase();
          const revision = famMatch[3] ? famMatch[3].padStart(2, '0') : null;
          const key = `${prefix}:${revision ?? ''}`;
          if (!familyMap.has(key)) {
            familyMap.set(key, { prefix, revision });
          }
        }

        const candidates = [trimmed, trimmed.replace(/[.-]\d{1,2}$/, '')];
        for (const cand of candidates) {
          const norm = cand.toLowerCase().replace(/[^a-z0-9]/g, '');
          if (
            norm.length >= 4 &&
            /[a-z]/.test(norm) &&
            /\d/.test(norm) &&
            !UNIT_SPEC_TOKEN_RE.test(norm)
          ) {
            fullCodes.add(norm);
          }
        }
      }
    }

    const familyPrefixes = new Set(Array.from(familyMap.values()).map((f) => f.prefix));
    for (const input of textInputs) {
      for (const piece of input.split(/[\s,;()[\]{}_/]+/)) {
        const trimmed = piece.trim();
        if (!trimmed || ORDER_TOKEN_RE.test(trimmed)) continue;
        for (const word of trimmed.toLowerCase().split(/[^a-z0-9]+/)) {
          if (word.length < 3 || !/^[a-z]+$/.test(word)) continue;
          if (DEVICE_MATCH_STOPWORDS.has(word) || familyPrefixes.has(word)) continue;
          keywords.add(word);
        }
      }
    }

    return {
      fullCodes: Array.from(fullCodes),
      families: Array.from(familyMap.values()),
      keywords: Array.from(keywords),
    };
  }

  function extractBoundedWildcardRegexes(fields: string[]): RegExp[] {
    const regexes: RegExp[] = [];
    for (const field of fields) {
      const matches = field.matchAll(/([a-z]{2,5}-[a-z0-9.-]*)/gi);
      for (const m of matches) {
        const token = m[1].toLowerCase().replace(/[-.]/g, '');
        if (!token.includes('x')) continue;
        const xCount = (token.match(/x/g) ?? []).length;
        const nonXCount = token.length - xCount;
        // Skip catch-all templates like "scn-xxxxxx-01" with too many wildcards.
        if (xCount > 4 || nonXCount < 3) continue;
        const patternSrc = token.replace(/x/g, '[a-z0-9]');
        regexes.push(new RegExp(`^${patternSrc}$`));
      }
    }
    return regexes;
  }

  function keywordsOverlap(a: string, b: string): boolean {
    if (a === b) return true;
    // Match 5-char stems for longer words (handles typos like "controler" vs "controller").
    return a.length >= 5 && b.length >= 5 && a.slice(0, 5) === b.slice(0, 5);
  }

  function entryMatchesProfile(
    entry: OnlineCatalogEntry,
    profile: DeviceMatchProfile,
  ): boolean {
    if (profile.fullCodes.length === 0 && profile.families.length === 0) {
      return false;
    }

    const fields = [
      entry.name,
      entry.file_name,
      entry.series ?? '',
      entry.category ?? '',
    ];
    const compactFields = fields.map((f) => f.toLowerCase().replace(/[^a-z0-9]/g, ''));

    // Tier A: exact order-code match or bounded wildcard order-code pattern match.
    for (const code of profile.fullCodes) {
      if (compactFields.some((cf) => cf.includes(code))) {
        return true;
      }
    }

    const wildcardRegexes = extractBoundedWildcardRegexes([
      entry.name,
      entry.file_name,
      entry.series ?? '',
    ]);
    for (const re of wildcardRegexes) {
      if (profile.fullCodes.some((code) => re.test(code))) {
        return true;
      }
    }

    // Tier B: family prefix + series/revision + product keyword match.
    if (profile.families.length === 0 || profile.keywords.length === 0) {
      return false;
    }

    const entrySegments = `${entry.name} ${entry.file_name}`
      .toLowerCase()
      .split(/[^a-z0-9]+/)
      .filter(Boolean);
    const entryWordSet = new Set(entrySegments);
    const entryAlphaWords = `${entry.name} ${entry.file_name} ${entry.category ?? ''}`
      .toLowerCase()
      .split(/[^a-z0-9]+/)
      .filter((w) => w.length >= 3 && /^[a-z]+$/.test(w) && !DEVICE_MATCH_STOPWORDS.has(w));
    const entrySeriesDigits = (entry.series ?? '').replace(/[^0-9]/g, '');

    for (const { prefix, revision } of profile.families) {
      if (!entryWordSet.has(prefix)) continue;

      if (revision !== null) {
        const revStripped = revision.replace(/^0+/, '');
        if (entrySeriesDigits.length > 0) {
          const seriesStripped = entrySeriesDigits.replace(/^0+/, '');
          if (entrySeriesDigits !== revision && seriesStripped !== revStripped) {
            continue;
          }
        } else {
          const twoDigitSegments = entrySegments.filter((s) => /^\d{2}$/.test(s));
          if (twoDigitSegments.length > 0 && !twoDigitSegments.includes(revision)) {
            continue;
          }
        }
      }

      const requiredKeywordMatches = Math.min(2, profile.keywords.length);
      let matchedKeywordCount = 0;
      for (const kw of profile.keywords) {
        if (entryAlphaWords.some((ew) => keywordsOverlap(kw, ew))) {
          matchedKeywordCount++;
          if (matchedKeywordCount >= requiredKeywordMatches) {
            return true;
          }
        }
      }
    }

    return false;
  }

  const projectMatchesByEntryId = $derived.by(() => {
    const result: Record<string, DeviceRecord[]> = {};
    if (projectDevices.length === 0 || onlineEntries.length === 0) return result;

    const deviceProfiles = projectDevices.map((dev) => ({
      dev,
      profile: buildDeviceMatchProfile(dev, catalogProductById),
    }));

    for (const entry of onlineEntries) {
      const matched: DeviceRecord[] = [];
      for (const { dev, profile } of deviceProfiles) {
        if (entryMatchesProfile(entry, profile)) {
          matched.push(dev);
        }
      }
      if (matched.length > 0) {
        result[entry.id] = matched;
      }
    }
    return result;
  });

  const projectMatchedCount = $derived(Object.keys(projectMatchesByEntryId).length);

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
    const filterByProject = onlyProjectDevices && projectDevices.length > 0;
    const matches = onlineEntries.filter((entry) => {
      if (onlineSource !== 'all' && entry.source !== onlineSource) return false;
      if (filterByProject && (projectMatchesByEntryId[entry.id]?.length ?? 0) === 0) {
        return false;
      }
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
    if (projectDevices.length === 0) return matches;
    return [...matches].sort((a, b) => {
      const countA = projectMatchesByEntryId[a.id]?.length ?? 0;
      const countB = projectMatchesByEntryId[b.id]?.length ?? 0;
      return countB - countA;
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
        {#if projectDevices.length > 0}
          <button
            type="button"
            class="btn btn-sm {onlyProjectDevices ? 'btn-primary' : 'btn-secondary'}"
            onclick={() => (onlyProjectDevices = !onlyProjectDevices)}
            title="Filter online catalog to .knxprod files matching devices in the active project"
          >
            <Icon name="cpu" size={12} />
            Project Devices ({projectMatchedCount})
          </button>
        {/if}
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
            {#if onlineEntries.length === 0}
              No online catalog entries loaded. Try Refresh Index or import by direct URL above.
            {:else if onlyProjectDevices && projectDevices.length > 0 && !onlineSearch.trim()}
              No online catalog entries matched the {projectDevices.length} device(s) in this project.
            {:else}
              No online catalog entries match the current search.
            {/if}
          </span>
          {#if onlyProjectDevices && projectDevices.length > 0 && onlineEntries.length > 0}
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              onclick={() => (onlyProjectDevices = false)}
            >
              Show All Online Entries ({onlineEntries.length})
            </button>
          {/if}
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
              {@const matchedDevices = projectMatchesByEntryId[entry.id] ?? []}
              <tr>
                <td>
                  <span class="pill">{entry.manufacturer}</span>
                </td>
                <td>
                  <div class="prod-name-row">
                    <span class="prod-name">{entry.name}</span>
                    {#if matchedDevices.length > 0}
                      <span
                        class="pill pill-cyan"
                        title={matchedDevices
                          .map((d) => `${d.individual_address} ${d.name}`)
                          .join(', ')}
                      >
                        <Icon name="cpu" size={11} />
                        {matchedDevices.length === 1
                          ? `Matches ${matchedDevices[0].individual_address}`
                          : `Matches ${matchedDevices.length} devices`}
                      </span>
                    {/if}
                  </div>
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

  .prod-name-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .prod-name {
    font-weight: 600;
  }
</style>
