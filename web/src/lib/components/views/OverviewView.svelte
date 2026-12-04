<script lang="ts">
  import { createProject, mergeProjects, projectExportKnxprojUrl } from '../../api/client';
  import type { ProjectSummary } from '../../api/types';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    healthError: string | null;
    configuredGateway: string | null;
    projects: ProjectSummary[];
    activeProjectId: number | null;
    onRefreshHealth: () => void;
    onProjectsUpdated: () => void;
    onSelectProject: (projectId: number) => void;
    onOpenGatewayWizard: () => void;
    onOpenImportWizard: () => void;
  }

  let {
    healthError,
    configuredGateway,
    projects,
    activeProjectId,
    onRefreshHealth,
    onProjectsUpdated,
    onSelectProject,
    onOpenGatewayWizard,
    onOpenImportWizard,
  }: Props = $props();

  const totalDevices = $derived(projects.reduce((acc, p) => acc + p.device_count, 0));
  const totalGroupAddresses = $derived(
    projects.reduce((acc, p) => acc + p.group_address_count, 0),
  );

  let showCreateProject = $state(false);
  let newProjectName = $state('');
  let createBusy = $state(false);
  let createError = $state<string | null>(null);

  let mergeMode = $state(false);
  let mergeSelectedIds = $state<Record<number, boolean>>({});
  let mergeName = $state('Merged Project');
  let deleteSourcesAfterMerge = $state(false);
  let mergeBusy = $state(false);
  let mergeError = $state<string | null>(null);
  let mergeNotice = $state<string | null>(null);

  const selectedMergeIdsList = $derived(
    projects.filter((p) => mergeSelectedIds[p.id]).map((p) => p.id),
  );

  function toggleMergeMode() {
    mergeMode = !mergeMode;
    mergeError = null;
    if (mergeMode) {
      showCreateProject = false;
      mergeSelectedIds = {};
    }
  }

  function toggleMergeSelect(projectId: number) {
    mergeSelectedIds = {
      ...mergeSelectedIds,
      [projectId]: !mergeSelectedIds[projectId],
    };
  }

  function selectAllForMerge(checked: boolean) {
    const next: Record<number, boolean> = {};
    if (checked) {
      for (const p of projects) {
        next[p.id] = true;
      }
    }
    mergeSelectedIds = next;
  }

  async function handleMergeSubmit(e: SubmitEvent) {
    e.preventDefault();
    const trimmed = mergeName.trim();
    if (!trimmed || selectedMergeIdsList.length < 2) return;
    mergeBusy = true;
    mergeError = null;
    mergeNotice = null;
    try {
      const summary = await mergeProjects(
        trimmed,
        selectedMergeIdsList,
        deleteSourcesAfterMerge,
      );
      mergeNotice = `Created "${summary.project.name}": ${summary.devices_merged} device(s) (${summary.devices_deduplicated} deduplicated), ${summary.group_addresses_merged} GA(s), ${summary.links_merged} link(s).`;
      mergeMode = false;
      mergeSelectedIds = {};
      await onProjectsUpdated();
      onSelectProject(summary.project.id);
    } catch (err) {
      mergeError = err instanceof Error ? err.message : String(err);
    } finally {
      mergeBusy = false;
    }
  }

  async function handleCreateProject(e: SubmitEvent) {
    e.preventDefault();
    const trimmed = newProjectName.trim();
    if (!trimmed) return;
    createBusy = true;
    createError = null;
    try {
      const created = await createProject(trimmed);
      newProjectName = '';
      showCreateProject = false;
      await onProjectsUpdated();
      onSelectProject(created.id);
    } catch (err) {
      createError = err instanceof Error ? err.message : String(err);
    } finally {
      createBusy = false;
    }
  }
</script>

<div class="projects-scroll">
  <header class="page-header">
    <div>
      <h1 class="page-title">Projects</h1>
      <p class="page-sub muted">
        {projects.length} project(s) · {totalDevices} device(s) · {totalGroupAddresses} group address(es)
      </p>
    </div>

    <div class="header-actions">
      {#if projects.length >= 2}
        <button
          type="button"
          class="btn {mergeMode ? 'btn-primary' : 'btn-secondary'}"
          onclick={toggleMergeMode}
        >
          <Icon name="link" size={14} />
          {mergeMode ? 'Cancel Merge' : 'Merge Projects'}
        </button>
      {/if}
      <button type="button" class="btn btn-secondary" onclick={onOpenImportWizard}>
        <Icon name="upload" size={14} />
        Import
      </button>
      <button
        type="button"
        class="btn btn-primary"
        onclick={() => {
          mergeMode = false;
          showCreateProject = !showCreateProject;
        }}
      >
        <Icon name="plus" size={14} />
        New Project
      </button>
    </div>
  </header>

  {#if healthError}
    <div class="banner banner-err">
      <span>Could not reach server: {healthError}</span>
      <button type="button" class="btn btn-secondary btn-sm" onclick={onRefreshHealth}>
        <Icon name="refresh" size={12} />
        Retry
      </button>
    </div>
  {/if}

  {#if !configuredGateway}
    <div class="setup-banner">
      <div class="setup-banner-left">
        <span class="icon-well amber">
          <Icon name="radio" size={15} />
        </span>
        <div>
          <div style="font-weight: 600;">No KNX gateway connected yet</div>
          <div class="muted" style="font-size: 12.5px;">
            Connect your KNX IP interface to monitor bus traffic and download changes to devices.
          </div>
        </div>
      </div>
      <button type="button" class="btn btn-primary btn-sm" onclick={onOpenGatewayWizard}>
        Set up Gateway
      </button>
    </div>
  {/if}

  {#if showCreateProject}
    <form class="inline-create-bar" onsubmit={handleCreateProject}>
      <input
        class="input"
        type="text"
        placeholder="Project name (e.g. Ground Floor Lighting)"
        bind:value={newProjectName}
        required
      />
      <button type="submit" class="btn btn-primary btn-sm" disabled={createBusy}>
        {createBusy ? 'Creating...' : 'Create'}
      </button>
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        onclick={() => (showCreateProject = false)}
      >
        Cancel
      </button>
    </form>
    {#if createError}
      <div class="banner banner-err">{createError}</div>
    {/if}
  {/if}

  {#if mergeMode}
    <form class="inline-create-bar merge-bar" onsubmit={handleMergeSubmit}>
      <input
        class="input input-sm"
        type="text"
        placeholder="Merged project name..."
        bind:value={mergeName}
        required
      />
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        onclick={() => selectAllForMerge(true)}
      >
        Select All ({projects.length})
      </button>
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        onclick={() => selectAllForMerge(false)}
      >
        Clear
      </button>
      <label class="merge-check">
        <input type="checkbox" bind:checked={deleteSourcesAfterMerge} />
        <span>Delete source projects</span>
      </label>
      <button
        type="submit"
        class="btn btn-primary btn-sm"
        disabled={mergeBusy || selectedMergeIdsList.length < 2 || !mergeName.trim()}
      >
        {mergeBusy ? 'Merging...' : `Merge Selected (${selectedMergeIdsList.length})`}
      </button>
    </form>
    {#if mergeError}
      <div class="banner banner-err">{mergeError}</div>
    {/if}
  {/if}

  {#if mergeNotice}
    <div class="banner banner-ok">
      <span>{mergeNotice}</span>
      <button type="button" class="btn btn-ghost btn-sm" onclick={() => (mergeNotice = null)}>
        <Icon name="x" size={12} />
      </button>
    </div>
  {/if}

  {#if projects.length === 0}
    <div class="panel empty-state" style="padding: 56px 24px;">
      <span class="icon-well cyan" style="width: 44px; height: 44px;">
        <Icon name="folder" size={20} />
      </span>
      <strong style="font-size: 15px; color: var(--text-primary);">No projects yet</strong>
      <span class="muted">Import an ETS project or create a new one to get started.</span>
      <div class="header-actions" style="margin-top: 8px;">
        <button type="button" class="btn btn-primary" onclick={onOpenImportWizard}>
          <Icon name="upload" size={14} />
          Import KNX Project
        </button>
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => (showCreateProject = true)}
        >
          New Empty Project
        </button>
      </div>
    </div>
  {:else}
    <div class="projects-grid">
      {#each projects as proj (proj.id)}
        {@const isMergeSelected = Boolean(mergeSelectedIds[proj.id])}
        <div
          class="project-card"
          class:active={mergeMode ? isMergeSelected : proj.id === activeProjectId}
        >
          <button
            type="button"
            class="project-card-body"
            onclick={() => (mergeMode ? toggleMergeSelect(proj.id) : onSelectProject(proj.id))}
          >
            <div class="project-card-top">
              <span class="project-name truncate">{proj.name}</span>
              {#if mergeMode}
                <span class="pill {isMergeSelected ? 'pill-cyan' : ''}">
                  {#if isMergeSelected}
                    <Icon name="check" size={12} />
                    Selected
                  {:else}
                    Select
                  {/if}
                </span>
              {:else}
                <Icon name="arrow-right" size={14} class="arrow-icon" />
              {/if}
            </div>

            <div class="project-meta muted">
              <span>{proj.device_count} devices</span>
              <span>·</span>
              <span>{proj.group_address_count} group addresses</span>
            </div>
          </button>

          {#if !mergeMode}
            <div class="project-card-actions">
              <a
                class="btn btn-secondary btn-xs project-export-btn"
                href={projectExportKnxprojUrl(proj.id)}
                download
                title="Export .knxproj for Home Assistant / ETS"
              >
                <Icon name="download" size={12} />
                Export .knxproj
              </a>
            </div>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .projects-scroll {
    height: 100%;
    overflow-y: auto;
    padding: 28px 32px 40px;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .page-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    flex-wrap: wrap;
  }

  .page-title {
    margin: 0;
    font-size: 22px;
    font-weight: 700;
    letter-spacing: -0.025em;
  }

  .page-sub {
    margin: 4px 0 0;
    font-size: 13px;
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .setup-banner {
    padding: 14px 18px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    box-shadow: var(--shadow-card);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    flex-wrap: wrap;
  }

  .setup-banner-left {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .inline-create-bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 14px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    box-shadow: var(--shadow-sm);
  }

  .inline-create-bar .input {
    flex: 1;
    max-width: 380px;
  }

  .projects-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(270px, 1fr));
    gap: 14px;
  }

  .project-card {
    background: var(--bg-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    box-shadow: var(--shadow-card);
    transition:
      border-color 0.14s ease,
      background-color 0.14s ease,
      transform 0.14s ease,
      box-shadow 0.14s ease;
  }

  .project-card:hover {
    background: var(--bg-hover);
    border-color: var(--border-default);
    transform: translateY(-1px);
    box-shadow: var(--shadow-elevated);
  }

  .project-card.active {
    border-color: var(--accent-border);
    background: var(--accent-dim);
  }

  .project-card-body {
    text-align: left;
    background: transparent;
    border: none;
    padding: 0;
    margin: 0;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 10px;
    cursor: pointer;
    font: inherit;
    color: inherit;
  }

  .project-card-actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    padding-top: 8px;
    border-top: 1px solid var(--border-subtle);
  }

  .project-export-btn {
    text-decoration: none;
    font-size: 12px;
    padding: 4px 10px;
  }

  .project-card-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .project-name {
    font-size: 15px;
    font-weight: 600;
    color: var(--text-primary);
  }

  :global(.arrow-icon) {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .project-meta {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
  }

  .merge-bar {
    flex-wrap: wrap;
  }

  .merge-check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--text-secondary);
    cursor: pointer;
    white-space: nowrap;
  }

  .banner {
    padding: 10px 14px;
    border-radius: var(--radius-sm);
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12.5px;
  }

  .banner-ok {
    background: rgba(34, 197, 94, 0.12);
    border: 1px solid rgba(34, 197, 94, 0.3);
  }
</style>
