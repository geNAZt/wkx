<script lang="ts">
  import type { DeviceRecord, GroupAddressRecord, ProjectSummary } from '../../api/types';
  import type { DrawerTab, ViewId } from '../../types/ui';
  import Icon, { type IconName } from './Icon.svelte';

  interface Props {
    open: boolean;
    onClose: () => void;
    projects: ProjectSummary[];
    devices: DeviceRecord[];
    groupAddresses: GroupAddressRecord[];
    onSelectProject: (id: number) => void;
    onSelectDevice: (device: DeviceRecord) => void;
    onSelectGroupAddress: (ga: GroupAddressRecord) => void;
    onNavigate: (view: ViewId) => void;
    onToggleDrawer: (tab: DrawerTab) => void;
  }

  interface PaletteItem {
    id: string;
    category: string;
    title: string;
    subtitle: string;
    badge?: string;
    icon: IconName;
    action: () => void;
  }

  let {
    open,
    onClose,
    projects,
    devices,
    groupAddresses,
    onSelectProject,
    onSelectDevice,
    onSelectGroupAddress,
    onNavigate,
    onToggleDrawer,
  }: Props = $props();

  let query = $state('');
  let activeIndex = $state(0);
  let inputEl = $state<HTMLInputElement | null>(null);

  $effect(() => {
    if (open) {
      query = '';
      activeIndex = 0;
      queueMicrotask(() => inputEl?.focus());
    }
  });

  const allItems = $derived.by((): PaletteItem[] => {
    const items: PaletteItem[] = [
      {
        id: 'view-overview',
        category: 'Views',
        title: 'Projects',
        subtitle: 'Browse and manage your KNX projects',
        icon: 'grid',
        action: () => onNavigate('overview'),
      },
      {
        id: 'view-topology',
        category: 'Views',
        title: 'Devices',
        subtitle: 'Rooms, device settings & group links',
        icon: 'cpu',
        action: () => onNavigate('topology'),
      },
      {
        id: 'view-gas',
        category: 'Views',
        title: 'Group Addresses',
        subtitle: 'Lighting & switching group directory',
        icon: 'network',
        action: () => onNavigate('gas'),
      },
      {
        id: 'view-catalog',
        category: 'Views',
        title: 'Catalog',
        subtitle: 'Imported hardware products',
        icon: 'package',
        action: () => onNavigate('catalog'),
      },
      {
        id: 'drawer-monitor',
        category: 'Console',
        title: 'Toggle Bus Monitor',
        subtitle: 'Live KNX bus traffic',
        icon: 'activity',
        action: () => onToggleDrawer('monitor'),
      },
      {
        id: 'drawer-jobs',
        category: 'Console',
        title: 'Toggle Activity',
        subtitle: 'Recent device downloads & updates',
        icon: 'terminal',
        action: () => onToggleDrawer('jobs'),
      },
    ];

    for (const proj of projects) {
      items.push({
        id: `proj-${proj.id}`,
        category: 'Projects',
        title: proj.name,
        subtitle: `${proj.device_count} devices · ${proj.group_address_count} GAs`,
        badge: proj.knx_project_id ?? `#${proj.id}`,
        icon: 'folder',
        action: () => onSelectProject(proj.id),
      });
    }

    for (const dev of devices) {
      items.push({
        id: `dev-${dev.id}`,
        category: 'Devices',
        title: dev.name || dev.product_ref_id || dev.id,
        subtitle: dev.product_ref_id ?? dev.application_program_id ?? 'Device instance',
        badge: dev.individual_address,
        icon: 'cpu',
        action: () => onSelectDevice(dev),
      });
    }

    for (const ga of groupAddresses) {
      items.push({
        id: `ga-${ga.id}`,
        category: 'Group Addresses',
        title: ga.name,
        subtitle: ga.datapoint_type ?? 'No DPT assigned',
        badge: ga.address,
        icon: 'network',
        action: () => onSelectGroupAddress(ga),
      });
    }

    return items;
  });

  const filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) {
      return allItems.slice(0, 18);
    }
    return allItems
      .filter((item) => {
        return (
          item.title.toLowerCase().includes(q) ||
          item.subtitle.toLowerCase().includes(q) ||
          (item.badge?.toLowerCase().includes(q) ?? false) ||
          item.category.toLowerCase().includes(q)
        );
      })
      .slice(0, 24);
  });

  $effect(() => {
    if (activeIndex >= filtered.length) {
      activeIndex = Math.max(0, filtered.length - 1);
    }
  });

  function runItem(item: PaletteItem) {
    item.action();
    onClose();
  }

  function handleKeydown(e: KeyboardEvent) {
    if (!open) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      onClose();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (filtered.length > 0) {
        activeIndex = (activeIndex + 1) % filtered.length;
      }
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (filtered.length > 0) {
        activeIndex = (activeIndex - 1 + filtered.length) % filtered.length;
      }
    } else if (e.key === 'Enter') {
      const selected = filtered[activeIndex];
      if (selected) {
        e.preventDefault();
        runItem(selected);
      }
    }
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="palette-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label="Command palette"
    tabindex="-1"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
    onkeydown={handleKeydown}
  >
    <div class="palette-box">
      <div class="palette-input-row">
        <Icon name="search" size={16} class="palette-search-icon" />
        <input
          bind:this={inputEl}
          class="palette-input"
          type="text"
          placeholder="Jump to device (e.g. 1.1.21), Group Address (2/7/0), project, or view..."
          bind:value={query}
        />
        <span class="kbd">ESC</span>
      </div>

      <div class="palette-results">
        {#if filtered.length === 0}
          <div class="empty-state" style="padding: 28px 16px;">
            <span class="mono">No matching projects, devices, or group addresses.</span>
          </div>
        {:else}
          {#each filtered as item, idx (item.id)}
            <button
              type="button"
              class="palette-item"
              class:selected={idx === activeIndex}
              onmouseenter={() => (activeIndex = idx)}
              onclick={() => runItem(item)}
            >
              <span class="palette-item-left">
                <span class="palette-cat">{item.category}</span>
                <Icon name={item.icon} size={15} />
                <span class="palette-title">{item.title}</span>
                <span class="palette-sub truncate">{item.subtitle}</span>
              </span>
              {#if item.badge}
                <span class="pill mono">{item.badge}</span>
              {/if}
            </button>
          {/each}
        {/if}
      </div>

      <div class="palette-footer">
        <span><span class="kbd">↑↓</span> Navigate</span>
        <span><span class="kbd">↵</span> Open</span>
        <span><span class="kbd">⌘K</span> Toggle</span>
      </div>
    </div>
  </div>
{/if}

<style>
  .palette-backdrop {
    position: fixed;
    inset: 0;
    z-index: var(--z-modal);
    background: var(--bg-overlay);
    backdrop-filter: blur(4px);
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding-top: 12vh;
  }

  .palette-box {
    width: min(680px, calc(100vw - 32px));
    background: var(--bg-panel);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .palette-input-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 15px 18px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
  }

  :global(.palette-search-icon) {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .palette-input {
    flex: 1;
    border: none;
    background: transparent;
    color: var(--text-primary);
    font-size: 14px;
    outline: none;
  }

  .palette-results {
    max-height: 380px;
    overflow-y: auto;
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .palette-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    padding: 9px 12px;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    text-align: left;
    cursor: pointer;
    transition: background-color 0.12s ease;
  }

  .palette-item.selected,
  .palette-item:hover {
    background: var(--bg-hover);
  }

  .palette-item.selected {
    background: var(--accent-dim);
  }

  .palette-item-left {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex: 1;
  }

  .palette-cat {
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-muted);
    width: 88px;
    flex-shrink: 0;
  }

  .palette-title {
    font-weight: 600;
    color: var(--text-primary);
    white-space: nowrap;
  }

  .palette-sub {
    color: var(--text-secondary);
    font-size: 12px;
  }

  .palette-footer {
    display: flex;
    gap: 14px;
    padding: 7px 14px;
    border-top: 1px solid var(--border-subtle);
    background: var(--bg-recessed);
    font-size: 11px;
    color: var(--text-muted);
  }
</style>
