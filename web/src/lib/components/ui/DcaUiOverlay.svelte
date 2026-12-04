<script lang="ts">
  import { createDcaSession, dcaAppIconUrl, wsUrl } from '../../api/client';
  import type {
    DcaDialogRequest,
    DcaFileDialogRequest,
    DcaModalWindow,
    DcaSessionInfo,
    DcaUiNode,
    DeviceDcaInfo,
  } from '../../api/types';
  import Icon from './Icon.svelte';

  interface Props {
    deviceId: string;
    dcaInfo: DeviceDcaInfo;
    standalone?: boolean;
    initialAppId?: string | null;
    deviceLabel?: string | null;
    onBinaryDataChanged?: () => void;
  }

  let {
    deviceId,
    dcaInfo,
    standalone = false,
    initialAppId = null,
    deviceLabel = null,
    onBinaryDataChanged = undefined,
  }: Props = $props();

  let selectedAppId = $state<string>('');
  let session = $state<DcaSessionInfo | null>(null);
  let creatingSession = $state(false);
  let wsConnected = $state(false);
  let hostConnected = $state(false);
  let uiTree = $state.raw<DcaUiNode | null>(null);
  let sessionError = $state<string | null>(null);
  let toast = $state<{ message: string; level: 'info' | 'warn' | 'error' } | null>(null);
  let activeDialog = $state<DcaDialogRequest | null>(null);
  let activeModalWindow = $state.raw<DcaModalWindow | null>(null);
  let activeFileDialog = $state<DcaFileDialogRequest | null>(null);
  let saveFileName = $state<string>('');
  let selectedUploadFile = $state<File | null>(null);
  let selectedFolderFiles = $state<File[]>([]);
  let fileDialogBusy = $state(false);
  let fileDialogError = $state<string | null>(null);
  let localTabIdxByNode = $state<Record<string, number>>({});
  let gridFilterByNode = $state<Record<string, string>>({});
  let socket: WebSocket | null = null;

  const selectedApp = $derived(
    dcaInfo.matching_apps.find((a) => a.app_id === selectedAppId) ??
      dcaInfo.matching_apps[0] ??
      null,
  );

  const hostWsUrl = $derived.by(() => {
    if (!session || typeof window === 'undefined') return '';
    return wsUrl(`/api/v1/dca/ws/host/${encodeURIComponent(session.session_id)}`);
  });

  const sidecarLaunchCmd = $derived.by(() => {
    if (typeof window === 'undefined') return '';
    return `dotnet run --project dca-host/Wkx.DcaHost -- --server ${window.location.origin}`;
  });

  $effect(() => {
    const preferred =
      initialAppId && dcaInfo.matching_apps.some((a) => a.app_id === initialAppId)
        ? initialAppId
        : (dcaInfo.matching_apps[0]?.app_id ?? '');
    if (!selectedAppId || !dcaInfo.matching_apps.some((a) => a.app_id === selectedAppId)) {
      selectedAppId = preferred;
    }
  });

  $effect(() => {
    const devId = deviceId;
    const appId = selectedApp?.app_id ?? '';
    cleanupSocket();
    session = null;
    uiTree = null;
    hostConnected = false;
    sessionError = null;
    if (!devId || !appId) return;

    let cancelled = false;
    void (async () => {
      creatingSession = true;
      try {
        const created = await createDcaSession(devId, appId);
        if (cancelled) return;
        session = created;
        hostConnected = created.host_connected;
        connectBrowserWs(created.session_id);
      } catch (err) {
        if (!cancelled) {
          sessionError = err instanceof Error ? err.message : String(err);
        }
      } finally {
        if (!cancelled) creatingSession = false;
      }
    })();

    return () => {
      cancelled = true;
      cleanupSocket();
    };
  });

  function cleanupSocket() {
    if (socket) {
      socket.close();
      socket = null;
    }
    wsConnected = false;
  }

  function connectBrowserWs(sessionId: string) {
    cleanupSocket();
    const ws = new WebSocket(wsUrl(`/api/v1/dca/ws/browser/${encodeURIComponent(sessionId)}`));
    socket = ws;

    ws.onopen = () => {
      if (socket === ws) wsConnected = true;
    };
    ws.onclose = () => {
      if (socket === ws) {
        wsConnected = false;
        hostConnected = false;
        activeDialog = null;
        activeModalWindow = null;
        activeFileDialog = null;
      }
    };
    ws.onmessage = (ev) => {
      if (typeof ev.data !== 'string') return;
      try {
        const msg = JSON.parse(ev.data) as {
          type?: string;
          connected?: boolean;
          root?: DcaUiNode | null;
          message?: string;
          level?: 'info' | 'warn' | 'error';
          dialog_id?: string;
          title?: string;
          buttons?: string[];
          icon?: 'info' | 'question' | 'warning' | 'error';
          window_id?: string;
          mode?: 'open' | 'save' | 'folder';
          filter?: string;
          default_ext?: string;
          suggested_filename?: string;
          filename?: string;
          content_base64?: string;
          mime_type?: string;
        };
        if (msg.type === 'host_status') {
          hostConnected = Boolean(msg.connected);
        } else if (msg.type === 'ui_tree' && msg.root) {
          uiTree = msg.root;
          syncTabIndicesFromTree(msg.root);
        } else if (msg.type === 'toast' && msg.message) {
          toast = {
            message: msg.message,
            level: msg.level === 'warn' || msg.level === 'error' ? msg.level : 'info',
          };
        } else if (msg.type === 'dialog' && msg.dialog_id && msg.message) {
          activeDialog = {
            dialog_id: msg.dialog_id,
            title: msg.title || 'DCA Confirmation',
            message: msg.message,
            buttons: msg.buttons?.length ? msg.buttons : ['OK'],
            icon: msg.icon ?? 'question',
          };
        } else if (msg.type === 'dialog_close') {
          if (!msg.dialog_id || activeDialog?.dialog_id === msg.dialog_id) {
            activeDialog = null;
          }
        } else if (msg.type === 'modal_window' && msg.window_id) {
          activeModalWindow = {
            window_id: msg.window_id,
            title: msg.title || 'DCA Window',
            root: msg.root ?? null,
          };
        } else if (msg.type === 'modal_window_close') {
          if (!msg.window_id || activeModalWindow?.window_id === msg.window_id) {
            activeModalWindow = null;
          }
        } else if (
          msg.type === 'file_dialog' &&
          msg.dialog_id &&
          (msg.mode === 'open' || msg.mode === 'save' || msg.mode === 'folder')
        ) {
          activeFileDialog = {
            dialog_id: msg.dialog_id,
            mode: msg.mode,
            title:
              msg.title ||
              (msg.mode === 'open' ? 'Open File' : msg.mode === 'folder' ? 'Select Folder' : 'Save File'),
            filter: msg.filter ?? '',
            default_ext: msg.default_ext ?? '',
            suggested_filename: msg.suggested_filename ?? '',
          };
          saveFileName = msg.suggested_filename ?? '';
          selectedUploadFile = null;
          selectedFolderFiles = [];
          fileDialogBusy = false;
          fileDialogError = null;
        } else if (msg.type === 'file_dialog_close') {
          if (!msg.dialog_id || activeFileDialog?.dialog_id === msg.dialog_id) {
            activeFileDialog = null;
          }
        } else if (msg.type === 'file_download' && msg.filename && msg.content_base64) {
          triggerBrowserDownload(msg.filename, msg.content_base64, msg.mime_type);
        } else if (msg.type === 'binary_data_changed') {
          onBinaryDataChanged?.();
        }
      } catch {
        // Ignore malformed bridge frames
      }
    };
  }

  function syncTabIndicesFromTree(rootNode: DcaUiNode) {
    const next: Record<string, number> = {};
    const walk = (n: DcaUiNode) => {
      if (n.kind === 'tabs' && typeof n.selected_index === 'number') {
        next[n.id] = n.selected_index;
      }
      for (const child of n.children ?? []) {
        walk(child);
      }
    };
    walk(rootNode);
    localTabIdxByNode = next;
  }

  function requestResync() {
    if (!socket || socket.readyState !== WebSocket.OPEN) return;
    socket.send(JSON.stringify({ type: 'resync' }));
  }

  function sendUiEvent(nodeId: string, event: string, value?: string | boolean | number) {
    if (!socket || socket.readyState !== WebSocket.OPEN) return;
    socket.send(
      JSON.stringify({
        type: 'event',
        node_id: nodeId,
        event,
        value: value ?? null,
      }),
    );
  }

  function sendDialogResponse(dialogId: string, result: string) {
    if (socket && socket.readyState === WebSocket.OPEN) {
      socket.send(
        JSON.stringify({
          type: 'dialog_response',
          dialog_id: dialogId,
          result,
        }),
      );
    }
    if (activeDialog?.dialog_id === dialogId) {
      activeDialog = null;
    }
  }

  function sendModalWindowAction(windowId: string, action: 'close' | 'cancel') {
    if (socket && socket.readyState === WebSocket.OPEN) {
      socket.send(
        JSON.stringify({
          type: 'modal_window_action',
          window_id: windowId,
          action,
        }),
      );
    }
    if (activeModalWindow?.window_id === windowId) {
      activeModalWindow = null;
    }
  }

  function parseWpfFilterToAccept(filter: string, defaultExt: string): string {
    const exts: string[] = [];
    const parts = filter.split('|');
    for (let i = 1; i < parts.length; i += 2) {
      for (const rawTok of parts[i].split(';')) {
        const tok = rawTok.trim();
        if (!tok || tok === '*.*' || tok === '*') continue;
        if (tok.startsWith('*.')) {
          exts.push(`.${tok.slice(2)}`);
        } else if (tok.startsWith('.')) {
          exts.push(tok);
        }
      }
    }
    if (exts.length > 0) return exts.join(',');
    const cleanDefault = defaultExt.trim().replace(/^\./, '');
    return cleanDefault ? `.${cleanDefault}` : '';
  }

  function bytesToBase64(bytes: Uint8Array): string {
    const chunkSize = 0x8000;
    const chunks: string[] = [];
    for (let i = 0; i < bytes.length; i += chunkSize) {
      const slice = bytes.subarray(i, i + chunkSize);
      chunks.push(String.fromCharCode(...slice));
    }
    return btoa(chunks.join(''));
  }

  function triggerBrowserDownload(
    filename: string,
    contentBase64: string,
    mimeType = 'application/octet-stream',
  ) {
    const bin = atob(contentBase64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) {
      bytes[i] = bin.charCodeAt(i);
    }
    const blob = new Blob([bytes], { type: mimeType });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = filename;
    document.body.appendChild(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
  }

  function cancelFileDialog(dialogId: string) {
    if (socket && socket.readyState === WebSocket.OPEN) {
      socket.send(
        JSON.stringify({
          type: 'file_dialog_response',
          dialog_id: dialogId,
          result: 'cancel',
        }),
      );
    }
    if (activeFileDialog?.dialog_id === dialogId) {
      activeFileDialog = null;
      fileDialogBusy = false;
      fileDialogError = null;
    }
  }

  async function confirmFileDialog() {
    const dlg = activeFileDialog;
    if (!dlg || fileDialogBusy) return;
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      fileDialogError = 'WebSocket bridge is disconnected.';
      return;
    }

    if (dlg.mode === 'save') {
      const trimmed = saveFileName.trim();
      if (!trimmed) {
        fileDialogError = 'Please enter a file name.';
        return;
      }
      socket.send(
        JSON.stringify({
          type: 'file_dialog_response',
          dialog_id: dlg.dialog_id,
          result: 'ok',
          filename: trimmed,
        }),
      );
      activeFileDialog = null;
      return;
    }

    if (dlg.mode === 'folder') {
      fileDialogBusy = true;
      fileDialogError = null;
      try {
        const files: Array<{ filename: string; content_base64: string }> = [];
        for (const f of selectedFolderFiles) {
          const buf = await f.arrayBuffer();
          const relName = (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name;
          files.push({
            filename: relName,
            content_base64: bytesToBase64(new Uint8Array(buf)),
          });
        }
        socket.send(
          JSON.stringify({
            type: 'file_dialog_response',
            dialog_id: dlg.dialog_id,
            result: 'ok',
            files,
          }),
        );
        activeFileDialog = null;
      } catch (err) {
        fileDialogError = err instanceof Error ? err.message : String(err);
      } finally {
        fileDialogBusy = false;
      }
      return;
    }

    if (!selectedUploadFile) {
      fileDialogError = 'Please choose a file to import.';
      return;
    }
    fileDialogBusy = true;
    fileDialogError = null;
    try {
      const buf = await selectedUploadFile.arrayBuffer();
      const contentBase64 = bytesToBase64(new Uint8Array(buf));
      socket.send(
        JSON.stringify({
          type: 'file_dialog_response',
          dialog_id: dlg.dialog_id,
          result: 'ok',
          filename: selectedUploadFile.name,
          content_base64: contentBase64,
        }),
      );
      activeFileDialog = null;
    } catch (err) {
      fileDialogError = err instanceof Error ? err.message : String(err);
    } finally {
      fileDialogBusy = false;
    }
  }

  interface PackedGridCell {
    key: string;
    cssRow: number;
    cssCol: number;
    rowSpan: number;
    colSpan: number;
    items: DcaUiNode[];
  }

  function packExplicitGridCells(children: DcaUiNode[], rawCols: number): PackedGridCell[] {
    const totalCols = Math.max(1, rawCols);
    const visible = children.filter((c) => c.visible !== false);
    if (visible.length === 0) return [];

    // Group items per logical row that occupy identical (row, col, rowSpan, colSpan) cells
    const byLogicalRow = new Map<number, PackedGridCell[]>();
    const cellLookupByRow = new Map<number, Map<string, PackedGridCell>>();

    for (const child of visible) {
      const r = Math.max(0, child.grid_row ?? 0);
      const c = Math.max(0, Math.min(totalCols - 1, child.grid_col ?? 0));
      const rs = Math.max(1, child.grid_row_span ?? 1);
      const cs = Math.max(1, Math.min(totalCols - c, child.grid_col_span ?? 1));
      const cellKey = `${c}:${rs}:${cs}`;

      let rowCells = byLogicalRow.get(r);
      let lookup = cellLookupByRow.get(r);
      if (!rowCells || !lookup) {
        rowCells = [];
        lookup = new Map<string, PackedGridCell>();
        byLogicalRow.set(r, rowCells);
        cellLookupByRow.set(r, lookup);
      }

      const existing = lookup.get(cellKey);
      if (existing) {
        existing.items.push(child);
      } else {
        const created: PackedGridCell = {
          key: child.id,
          cssRow: 1,
          cssCol: c + 1,
          rowSpan: rs,
          colSpan: cs,
          items: [child],
        };
        lookup.set(cellKey, created);
        rowCells.push(created);
      }
    }

    const occupied = new Map<number, Set<number>>();
    const isRangeFree = (startRow: number, rowSpan: number, startCol: number, colSpan: number): boolean => {
      for (let rr = startRow; rr < startRow + rowSpan; rr++) {
        const rowOcc = occupied.get(rr);
        if (!rowOcc) continue;
        for (let cc = startCol; cc < startCol + colSpan; cc++) {
          if (rowOcc.has(cc)) return false;
        }
      }
      return true;
    };
    const markOccupied = (startRow: number, rowSpan: number, startCol: number, colSpan: number) => {
      for (let rr = startRow; rr < startRow + rowSpan; rr++) {
        let rowOcc = occupied.get(rr);
        if (!rowOcc) {
          rowOcc = new Set<number>();
          occupied.set(rr, rowOcc);
        }
        for (let cc = startCol; cc < startCol + colSpan; cc++) {
          rowOcc.add(cc);
        }
      }
    };

    const sortedRows = [...byLogicalRow.keys()].sort((a, b) => a - b);
    const packed: PackedGridCell[] = [];
    let subRowBase = 0;

    for (const r of sortedRows) {
      const cells = byLogicalRow.get(r) ?? [];
      let rowMaxEnd = subRowBase;
      for (const cell of cells) {
        let targetRow = subRowBase;
        const startCol = cell.cssCol - 1;
        while (!isRangeFree(targetRow, cell.rowSpan, startCol, cell.colSpan)) {
          targetRow++;
        }
        markOccupied(targetRow, cell.rowSpan, startCol, cell.colSpan);
        cell.cssRow = targetRow + 1;
        packed.push(cell);
        // Only single-row items push the next logical row down; multi-row spans extend naturally
        const effectiveEnd = cell.rowSpan === 1 ? targetRow + 1 : subRowBase + 1;
        if (effectiveEnd > rowMaxEnd) {
          rowMaxEnd = effectiveEnd;
        }
      }
      subRowBase = rowMaxEnd;
    }

    return packed;
  }
</script>

{#snippet renderNode(node: DcaUiNode)}
  {#if node.visible !== false}
    {#if node.kind === 'panel'}
      <div class="dca-stack">
        {#each node.children ?? [] as child (child.id)}
          {@render renderNode(child)}
        {/each}
      </div>
    {:else if node.kind === 'stack'}
      <div class={node.orientation === 'horizontal' ? 'dca-stack dca-stack-horizontal' : 'dca-stack'}>
        {#each node.children ?? [] as child (child.id)}
          {@render renderNode(child)}
        {/each}
      </div>
    {:else if node.kind === 'grid'}
      {#if node.layout_mode === 'canvas'}
        <div class="dca-canvas-scroll">
          <div
            class="dca-canvas-stage"
            style:width={`${Math.max(480, node.canvas_width ?? 640)}px`}
            style:height={`${Math.max(240, node.canvas_height ?? 360)}px`}
          >
            {#each node.children ?? [] as child (child.id)}
              {#if child.visible !== false}
                {#if child.x != null && child.y != null}
                  <div
                    class="dca-abs-item"
                    style:left={`${child.x}px`}
                    style:top={`${child.y}px`}
                    style:width={child.width != null && child.width > 0 ? `${child.width}px` : undefined}
                    style:min-height={child.height != null && child.height > 0 ? `${child.height}px` : undefined}
                  >
                    {@render renderNode(child)}
                  </div>
                {:else}
                  {@render renderNode(child)}
                {/if}
              {/if}
            {/each}
          </div>
        </div>
      {:else if node.layout_mode === 'grid' && node.grid_columns}
        {@const packedCells = packExplicitGridCells(node.children ?? [], node.grid_columns)}
        <div class="dca-explicit-grid-scroll">
          <div
            class="dca-explicit-grid"
            style:grid-template-columns={`repeat(${node.grid_columns}, minmax(96px, 1fr))`}
          >
            {#each packedCells as cell (cell.key)}
              <div
                class="dca-grid-cell"
                style:grid-row={`${cell.cssRow} / span ${cell.rowSpan}`}
                style:grid-column={`${cell.cssCol} / span ${cell.colSpan}`}
              >
                {#each cell.items as item (item.id)}
                  {@render renderNode(item)}
                {/each}
              </div>
            {/each}
          </div>
        </div>
      {:else}
        <div class="dca-grid">
          {#each node.children ?? [] as child (child.id)}
            {@render renderNode(child)}
          {/each}
        </div>
      {/if}
    {:else if node.kind === 'toolbar'}
      <div class="dca-toolbar" role="toolbar" title={node.tooltip ?? undefined}>
        {#each node.children ?? [] as child (child.id)}
          {@render renderNode(child)}
        {/each}
      </div>
    {:else if node.kind === 'expander'}
      <details
        class="dca-expander"
        open={node.collapsed !== true}
        ontoggle={(e) => {
          const nextCollapsed = !e.currentTarget.open;
          if (Boolean(node.collapsed) !== nextCollapsed) {
            sendUiEvent(node.id, 'toggle', nextCollapsed);
          }
        }}
      >
        <summary class="dca-expander-summary">{node.text || 'Details'}</summary>
        <div class="dca-expander-body">
          {#each node.children ?? [] as child (child.id)}
            {@render renderNode(child)}
          {/each}
        </div>
      </details>
    {:else if node.kind === 'group'}
      <fieldset class="dca-group">
        {#if node.text}
          <legend>{node.text}</legend>
        {/if}
        <div class="dca-stack">
          {#each node.children ?? [] as child (child.id)}
            {@render renderNode(child)}
          {/each}
        </div>
      </fieldset>
    {:else if node.kind === 'tabs'}
      {@const tabChildren = node.children ?? []}
      {@const activeIdx = localTabIdxByNode[node.id] ?? node.selected_index ?? 0}
      {@const clampedIdx = Math.max(0, Math.min(activeIdx, Math.max(0, tabChildren.length - 1)))}
      <div class="dca-tabs">
        {#if !node.hide_tab_bar}
          <div class="dca-tab-bar" role="tablist">
            {#each tabChildren as tab, idx (tab.id)}
              <button
                type="button"
                role="tab"
                aria-selected={idx === clampedIdx}
                class="btn btn-sm {idx === clampedIdx ? 'btn-primary' : 'btn-ghost'}"
                onclick={() => {
                  localTabIdxByNode = { ...localTabIdxByNode, [node.id]: idx };
                  sendUiEvent(node.id, 'tab_change', idx);
                }}
              >
                {tab.text || `Tab ${idx + 1}`}
              </button>
            {/each}
          </div>
        {/if}
        {#if tabChildren[clampedIdx]}
          <div class="dca-tab-panel">
            {@render renderNode(tabChildren[clampedIdx])}
          </div>
        {/if}
      </div>
    {:else if node.kind === 'label'}
      <div class="dca-label" title={node.tooltip ?? undefined}>{node.text ?? node.value ?? ''}</div>
    {:else if node.kind === 'badge'}
      <span
        class="pill {node.value === 'ok' ? 'pill-green' : node.value === 'warn' ? 'pill-amber' : ''}"
        title={node.tooltip ?? undefined}
      >
        {node.text ?? ''}
      </span>
    {:else if node.kind === 'divider'}
      <hr class="dca-divider" />
    {:else if node.kind === 'image'}
      {#if node.image_src}
        <img
          class="dca-image"
          src={node.image_src}
          alt={node.text || 'DCA image'}
          title={node.tooltip ?? node.text ?? undefined}
          style:width={node.width != null && node.width > 0 ? `${node.width}px` : undefined}
          style:height={node.height != null && node.height > 0 ? `${node.height}px` : undefined}
        />
      {:else if node.text}
        <div class="dca-image-placeholder muted" title={node.tooltip ?? undefined}>{node.text}</div>
      {/if}
    {:else if node.kind === 'button'}
      <button
        type="button"
        class="btn btn-primary btn-sm"
        disabled={node.enabled === false}
        title={node.tooltip ?? undefined}
        onclick={() => sendUiEvent(node.id, 'click')}
      >
        {node.text || 'Action'}
      </button>
    {:else if node.kind === 'textbox'}
      <label class="dca-field" title={node.tooltip ?? undefined}>
        {#if node.text}<span>{node.text}</span>{/if}
        <input
          class="input input-sm"
          type="text"
          disabled={node.enabled === false}
          value={node.value ?? ''}
          onchange={(e) => sendUiEvent(node.id, 'change', e.currentTarget.value)}
        />
      </label>
    {:else if node.kind === 'checkbox'}
      <label class="dca-check" title={node.tooltip ?? undefined}>
        <input
          type="checkbox"
          disabled={node.enabled === false}
          checked={Boolean(node.checked)}
          onchange={(e) => sendUiEvent(node.id, 'change', e.currentTarget.checked)}
        />
        <span>{node.text ?? ''}</span>
      </label>
    {:else if node.kind === 'combobox'}
      <label class="dca-field" title={node.tooltip ?? undefined}>
        {#if node.text}<span>{node.text}</span>{/if}
        <select
          class="select select-sm"
          disabled={node.enabled === false}
          value={node.value ?? ''}
          onchange={(e) => sendUiEvent(node.id, 'change', e.currentTarget.value)}
        >
          {#each node.options ?? [] as opt, optIdx (optIdx)}
            <option value={opt}>{opt}</option>
          {/each}
        </select>
      </label>
    {:else if node.kind === 'slider'}
      {@const sMin = node.min ?? 0}
      {@const sMax = node.max ?? 100}
      {@const sStep = node.step ?? 1}
      {@const sVal = node.numeric_value ?? sMin}
      <label class="dca-field" title={node.tooltip ?? undefined}>
        <span class="dca-slider-head">
          <span>{node.text ?? 'Value'}</span>
          <span class="mono muted">{sVal}</span>
        </span>
        <input
          class="dca-slider"
          type="range"
          min={sMin}
          max={sMax}
          step={sStep}
          disabled={node.enabled === false}
          value={sVal}
          onchange={(e) => sendUiEvent(node.id, 'change', Number(e.currentTarget.value))}
        />
      </label>
    {:else if node.kind === 'progressbar'}
      <div class="dca-progress-wrap">
        {#if node.text}<span class="micro-label">{node.text}</span>{/if}
        {#if node.indeterminate}
          <progress class="dca-progress"></progress>
        {:else}
          <progress class="dca-progress" max="100" value={node.progress ?? 0}></progress>
        {/if}
      </div>
    {:else if node.kind === 'datagrid'}
      {@const allRows = node.rows ?? []}
      {@const filterText = (gridFilterByNode[node.id] ?? '').trim().toLowerCase()}
      {@const filteredRows = allRows
        .map((row, idx) => ({ row, idx }))
        .filter(({ row }) =>
          filterText.length === 0
            ? true
            : row.some((cell) => cell.toLowerCase().includes(filterText)),
        )}
      <div class="dca-datagrid">
        {#if allRows.length > 5}
          <div class="dca-datagrid-filter">
            <input
              class="input input-sm"
              type="search"
              placeholder="Filter rows..."
              value={gridFilterByNode[node.id] ?? ''}
              oninput={(e) => {
                gridFilterByNode = { ...gridFilterByNode, [node.id]: e.currentTarget.value };
              }}
            />
          </div>
        {/if}
        <div class="dca-table-wrap">
          <table class="data-table">
            {#if node.columns && node.columns.length > 0}
              <thead>
                <tr>
                  {#each node.columns as col, colIdx (colIdx)}
                    <th>{col}</th>
                  {/each}
                </tr>
              </thead>
            {/if}
            <tbody>
              {#if filteredRows.length === 0}
                <tr>
                  <td colspan={Math.max(1, node.columns?.length ?? 1)} class="muted dca-empty-cell">
                    {allRows.length === 0 ? 'No rows yet' : 'No matching rows'}
                  </td>
                </tr>
              {:else}
                {#each filteredRows as entry (entry.idx)}
                  <tr
                    class:selected-row={node.selected_index === entry.idx}
                    onclick={() => sendUiEvent(node.id, 'row_select', entry.idx)}
                  >
                    {#each entry.row as cell, cIdx (cIdx)}
                      <td>{cell}</td>
                    {/each}
                  </tr>
                {/each}
              {/if}
            </tbody>
          </table>
        </div>
      </div>
    {/if}
  {/if}
{/snippet}

<div class={standalone ? 'dca-overlay dca-standalone' : 'dca-overlay'}>
  <header class="dca-head">
    <div class="dca-head-left">
      {#if selectedApp?.has_icon}
        <img
          src={dcaAppIconUrl(selectedApp.app_id)}
          alt={selectedApp.name}
          class="dca-app-icon"
        />
      {:else}
        <span class="icon-well cyan"><Icon name="cpu" size={14} /></span>
      {/if}
      <div>
        <div class="dca-title-row">
          <strong>{selectedApp?.name ?? 'Device Configuration App'}</strong>
          {#if standalone && (deviceLabel || deviceId)}
            <span class="pill">{deviceLabel || deviceId}</span>
          {/if}
          {#if selectedApp}
            <span class="pill mono">{selectedApp.app_id}</span>
            <span class="pill mono muted">{selectedApp.assembly_name}</span>
          {/if}
        </div>
        <div class="micro-label">
          Session:
          <span class="mono">{session?.session_id ?? (creatingSession ? 'creating...' : '—')}</span>
          · Bridge WS:
          <span class="mono">{wsConnected ? 'connected' : 'disconnected'}</span>
          · .NET Host:
          <span class="pill {hostConnected ? 'pill-green' : 'pill-amber'}">
            {hostConnected ? 'Connected' : 'Waiting for sidecar'}
          </span>
        </div>
      </div>
    </div>

    <div class="dca-head-actions">
      {#if dcaInfo.matching_apps.length > 1}
        <select class="select select-sm" bind:value={selectedAppId}>
          {#each dcaInfo.matching_apps as app (app.app_id)}
            <option value={app.app_id}>{app.name} ({app.app_id})</option>
          {/each}
        </select>
      {/if}
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        disabled={!wsConnected || !hostConnected}
        title="Request fresh UI tree snapshot from .NET DCA Host"
        onclick={requestResync}
      >
        <Icon name="refresh" size={13} />
        Re-sync
      </button>
    </div>
  </header>

  {#if sessionError}
    <div class="banner banner-err">{sessionError}</div>
  {/if}
  {#if toast}
    <div
      class="banner dca-toast {toast.level === 'error'
        ? 'banner-err'
        : toast.level === 'warn'
          ? 'banner-warn'
          : 'banner-ok'}"
    >
      <span>{toast.message}</span>
      <button type="button" class="btn btn-ghost btn-sm" onclick={() => (toast = null)}>
        Dismiss
      </button>
    </div>
  {/if}

  <div class="dca-body">
    {#if hostConnected && uiTree}
      <div class="dca-canvas">
        {@render renderNode(uiTree)}
      </div>
    {:else if hostConnected}
      <div class="dca-waiting">
        <Icon name="activity" size={22} />
        <strong>.NET DCA Host Connected</strong>
        <p class="muted">Waiting for initial UI tree from {selectedApp?.assembly_name}...</p>
      </div>
    {:else}
      <div class="dca-waiting">
        <Icon name="package" size={24} />
        <strong>Waiting for .NET DCA Host Sidecar</strong>
        <p class="muted">
          Archive <span class="mono">{selectedApp?.assembly_name}</span> is registered and ready.
          Start your `.NET` DCA host (`wkx-dca-host`) against session
          <span class="mono">{session?.session_id ?? '—'}</span>:
        </p>
        {#if sidecarLaunchCmd}
          <code class="dca-cmd mono">{sidecarLaunchCmd}</code>
        {/if}
        {#if hostWsUrl}
          <code class="dca-cmd mono">{hostWsUrl}</code>
        {/if}
        {#if selectedApp && selectedApp.bound_assemblies.length > 0}
          <div class="micro-label" style="margin-top: 6px;">
            Required host shims: {selectedApp.bound_assemblies.join(', ')}
          </div>
        {/if}
      </div>
    {/if}

    {#if dcaInfo.binary_data.length > 0}
      <section class="panel" style="margin-top: 14px;">
        <div class="panel-header">
          <h4 class="panel-title">Stored DCA Binary Data ({dcaInfo.binary_data.length})</h4>
        </div>
        <table class="data-table">
          <thead>
            <tr>
              <th>Name</th>
              <th>Size</th>
              <th>Updated</th>
            </tr>
          </thead>
          <tbody>
            {#each dcaInfo.binary_data as item (item.name)}
              <tr>
                <td class="mono">{item.name}</td>
                <td class="mono">{item.size} B</td>
                <td class="mono muted">{item.updated_at}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </section>
    {/if}
  </div>
  {#if activeModalWindow}
    <div class="dca-modal-backdrop" role="dialog" aria-modal="true" aria-label={activeModalWindow.title}>
      <div class="dca-modal-card">
        <header class="dca-modal-header">
          <div class="dca-modal-title-row">
            <Icon name="activity" size={16} />
            <strong>{activeModalWindow.title}</strong>
          </div>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => activeModalWindow && sendModalWindowAction(activeModalWindow.window_id, 'close')}
          >
            Close
          </button>
        </header>
        <div class="dca-modal-body">
          {#if activeModalWindow.root}
            {@render renderNode(activeModalWindow.root)}
          {:else}
            <p class="muted" style="margin: 0;">Working on DALI operation...</p>
          {/if}
        </div>
        <footer class="dca-modal-actions">
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            onclick={() => activeModalWindow && sendModalWindowAction(activeModalWindow.window_id, 'cancel')}
          >
            Cancel
          </button>
        </footer>
      </div>
    </div>
  {/if}

  {#if activeDialog}
    <div class="dca-modal-backdrop" role="alertdialog" aria-modal="true" aria-label={activeDialog.title}>
      <div class="dca-modal-card dca-dialog-card">
        <header class="dca-modal-header">
          <div class="dca-modal-title-row">
            <Icon
              name={activeDialog.icon === 'error' || activeDialog.icon === 'warning'
                ? 'shield-alert'
                : 'activity'}
              size={16}
            />
            <strong>{activeDialog.title}</strong>
          </div>
        </header>
        <div class="dca-modal-body dca-dialog-message">{activeDialog.message}</div>
        <footer class="dca-modal-actions">
          {#each activeDialog.buttons as btnLabel (btnLabel)}
            <button
              type="button"
              class="btn btn-sm {btnLabel === 'Yes' || btnLabel === 'OK' ? 'btn-primary' : 'btn-secondary'}"
              onclick={() => activeDialog && sendDialogResponse(activeDialog.dialog_id, btnLabel)}
            >
              {btnLabel}
            </button>
          {/each}
        </footer>
      </div>
    </div>
  {/if}

  {#if activeFileDialog}
    <div class="dca-modal-backdrop" role="dialog" aria-modal="true" aria-label={activeFileDialog.title}>
      <div class="dca-modal-card dca-dialog-card">
        <header class="dca-modal-header">
          <div class="dca-modal-title-row">
            <Icon name="package" size={16} />
            <strong>{activeFileDialog.title}</strong>
          </div>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            onclick={() => activeFileDialog && cancelFileDialog(activeFileDialog.dialog_id)}
          >
            Close
          </button>
        </header>
        <div class="dca-modal-body">
          {#if activeFileDialog.mode === 'save'}
            <label class="field-label" for="dca-save-filename">Export file name</label>
            <input
              id="dca-save-filename"
              class="input"
              type="text"
              bind:value={saveFileName}
              placeholder={activeFileDialog.suggested_filename || 'export.bin'}
            />
            {#if activeFileDialog.filter || activeFileDialog.default_ext}
              <div class="micro-label muted">
                {#if activeFileDialog.default_ext}
                  Default extension: <span class="mono">.{activeFileDialog.default_ext}</span>
                {/if}
                {#if activeFileDialog.filter}
                  · Filter: <span class="mono">{activeFileDialog.filter}</span>
                {/if}
              </div>
            {/if}
          {:else if activeFileDialog.mode === 'folder'}
            <label class="field-label" for="dca-open-folder">Select folder</label>
            <input
              id="dca-open-folder"
              class="input"
              type="file"
              multiple
              {...({ webkitdirectory: true, directory: true } as Record<string, unknown>)}
              onchange={(e) => {
                selectedFolderFiles = Array.from(e.currentTarget.files ?? []);
                fileDialogError = null;
              }}
            />
            {#if selectedFolderFiles.length > 0}
              <div class="micro-label muted">
                Selected folder with <span class="mono">{selectedFolderFiles.length}</span> file(s).
              </div>
            {:else}
              <div class="micro-label muted">
                Choose a local directory to upload its files, or confirm to use a clean sandbox folder.
              </div>
            {/if}
          {:else}
            <label class="field-label" for="dca-open-file">Select file to import</label>
            <input
              id="dca-open-file"
              class="input"
              type="file"
              accept={parseWpfFilterToAccept(activeFileDialog.filter, activeFileDialog.default_ext)}
              onchange={(e) => {
                selectedUploadFile = e.currentTarget.files?.[0] ?? null;
                fileDialogError = null;
              }}
            />
            {#if selectedUploadFile}
              <div class="micro-label muted">
                Selected: <span class="mono">{selectedUploadFile.name}</span> ({selectedUploadFile.size} B)
              </div>
            {:else if activeFileDialog.filter}
              <div class="micro-label muted">
                Filter: <span class="mono">{activeFileDialog.filter}</span>
              </div>
            {/if}
          {/if}
          {#if fileDialogError}
            <div class="banner banner-err">{fileDialogError}</div>
          {/if}
        </div>
        <footer class="dca-modal-actions">
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            disabled={fileDialogBusy}
            onclick={() => activeFileDialog && cancelFileDialog(activeFileDialog.dialog_id)}
          >
            Cancel
          </button>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={fileDialogBusy ||
              (activeFileDialog.mode === 'open' && !selectedUploadFile) ||
              (activeFileDialog.mode === 'save' && !saveFileName.trim())}
            onclick={() => void confirmFileDialog()}
          >
            {fileDialogBusy
              ? 'Uploading...'
              : activeFileDialog.mode === 'open'
                ? 'Open'
                : activeFileDialog.mode === 'folder'
                  ? 'Select Folder'
                  : 'Save'}
          </button>
        </footer>
      </div>
    </div>
  {/if}
</div>

<style>
  .dca-overlay {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
  }

  .dca-standalone {
    min-height: 100vh;
    height: 100vh;
    border: none;
    border-radius: 0;
  }

  .dca-head {
    padding: 12px 24px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-panel);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .dca-head-left {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .dca-app-icon {
    width: 32px;
    height: 32px;
    border-radius: var(--radius-sm);
    object-fit: contain;
    background: var(--bg-canvas);
    border: 1px solid var(--border-subtle);
    padding: 2px;
  }

  .dca-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .dca-body {
    flex: 1;
    overflow: auto;
    padding: 18px 24px;
  }

  .dca-waiting {
    border: 1px dashed var(--border-subtle);
    border-radius: var(--radius-md);
    background: var(--bg-panel);
    padding: 28px 24px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 8px;
  }

  .dca-cmd {
    padding: 6px 12px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1px solid var(--border-subtle);
    font-size: 12px;
    user-select: all;
  }

  .dca-canvas {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .dca-stack {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .dca-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 12px;
  }

  .dca-canvas-scroll,
  .dca-explicit-grid-scroll {
    overflow-x: auto;
    padding-bottom: 4px;
  }

  .dca-canvas-stage {
    position: relative;
    min-width: 100%;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-panel);
  }

  .dca-abs-item {
    position: absolute;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .dca-explicit-grid {
    display: grid;
    gap: 10px 12px;
    align-items: start;
  }

  .dca-grid-cell {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .dca-group {
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 12px 14px;
    background: var(--bg-panel);
  }

  .dca-group legend {
    padding: 0 6px;
    font-size: 12px;
    font-weight: 600;
  }

  .dca-tabs {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .dca-tab-bar {
    display: flex;
    gap: 4px;
    border-bottom: 1px solid var(--border-subtle);
    padding-bottom: 6px;
    flex-wrap: wrap;
  }

  .dca-tab-panel {
    padding-top: 4px;
  }

  .dca-label {
    font-size: 13px;
  }

  .dca-divider {
    border: none;
    border-top: 1px solid var(--border-subtle);
    margin: 4px 0;
  }

  .dca-image {
    display: inline-block;
    max-width: 100%;
    max-height: 160px;
    object-fit: contain;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
  }

  .dca-image-placeholder {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 36px;
    min-height: 36px;
    padding: 4px 8px;
    font-size: 11px;
    border: 1px dashed var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
  }

  .dca-field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
  }

  .dca-check {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    cursor: pointer;
  }

  .dca-progress-wrap {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .dca-progress {
    width: 100%;
    height: 8px;
  }

  .dca-table-wrap {
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    overflow: auto;
  }

  .selected-row {
    background: rgba(56, 189, 248, 0.12);
  }

  .dca-head-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .dca-toast {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .dca-stack-horizontal {
    flex-direction: row;
    flex-wrap: wrap;
    align-items: center;
  }

  .dca-toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-panel);
  }

  .dca-expander {
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background: var(--bg-panel);
  }

  .dca-expander-summary {
    cursor: pointer;
    padding: 8px 12px;
    font-size: 13px;
    font-weight: 600;
    user-select: none;
  }

  .dca-expander-body {
    padding: 8px 12px 12px;
    border-top: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .dca-slider-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }

  .dca-slider {
    width: 100%;
  }

  .dca-datagrid {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .dca-datagrid-filter {
    max-width: 260px;
  }

  .dca-empty-cell {
    text-align: center;
    padding: 12px;
    font-style: italic;
  }

  .dca-modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgba(15, 23, 42, 0.58);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
  }

  .dca-modal-card {
    width: min(560px, 100%);
    max-height: 85vh;
    overflow: auto;
    background: var(--bg-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    box-shadow: 0 18px 48px rgba(0, 0, 0, 0.35);
    display: flex;
    flex-direction: column;
  }

  .dca-dialog-card {
    width: min(460px, 100%);
  }

  .dca-modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 16px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .dca-modal-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .dca-modal-body {
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .dca-dialog-message {
    white-space: pre-wrap;
    line-height: 1.45;
  }

  .dca-modal-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 10px 16px 14px;
    border-top: 1px solid var(--border-subtle);
  }
</style>
