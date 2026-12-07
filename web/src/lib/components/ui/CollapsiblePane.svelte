<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';

  interface Props {
    label: string;
    width?: string;
    storageKey?: string;
    header?: Snippet;
    children: Snippet;
  }

  let { label, width = '260px', storageKey, header, children }: Props = $props();

  let collapsed = $state(false);

  $effect(() => {
    if (!storageKey) return;
    try {
      collapsed = window.localStorage.getItem(storageKey) === '1';
    } catch {
      // Ignore storage access failure
    }
  });

  function setCollapsed(next: boolean) {
    collapsed = next;
    if (!storageKey) return;
    try {
      window.localStorage.setItem(storageKey, next ? '1' : '0');
    } catch {
      // Ignore storage access failure
    }
  }
</script>

<aside class="collapsible-pane" class:collapsed aria-label={label} style:--pane-width={width}>
  {#if collapsed}
    <button
      type="button"
      class="collapsed-rail"
      onclick={() => setCollapsed(false)}
      title={`Expand ${label}`}
      aria-expanded="false"
    >
      <Icon name="chevron-right" size={14} />
      <span class="collapsed-label">{label}</span>
    </button>
  {:else}
    <div class="pane-top">
      <div class="pane-top-main">
        {#if header}
          {@render header()}
        {:else}
          <span class="micro-label truncate">{label}</span>
        {/if}
      </div>
      <button
        type="button"
        class="pane-collapse-btn"
        onclick={() => setCollapsed(true)}
        title={`Collapse ${label}`}
        aria-expanded="true"
      >
        <Icon name="chevron-left" size={14} />
      </button>
    </div>

    <div class="pane-body">
      {@render children()}
    </div>
  {/if}
</aside>

<style>
  .collapsible-pane {
    width: var(--pane-width, 260px);
    flex-shrink: 0;
    border-right: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    flex-direction: column;
    min-height: 0;
    transition: width 0.14s ease;
  }

  .collapsible-pane.collapsed {
    width: 34px;
  }

  .pane-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 10px 10px 10px 14px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
    min-height: 44px;
  }

  .pane-top-main {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex: 1;
    min-width: 0;
  }

  .pane-collapse-btn {
    width: 24px;
    height: 24px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    transition: background-color 0.12s ease, color 0.12s ease;
  }

  .pane-collapse-btn:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .pane-body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .collapsed-rail {
    width: 100%;
    height: 100%;
    border: none;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 12px 0;
    transition: background-color 0.12s ease, color 0.12s ease;
  }

  .collapsed-rail:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .collapsed-label {
    writing-mode: vertical-rl;
    transform: rotate(180deg);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
