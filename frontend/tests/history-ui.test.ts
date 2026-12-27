import { ref } from 'vue';
import { afterEach, describe, expect, it, vi } from 'vitest';
import historyViewSource from '../src/views/HistoryView.vue?raw';
import {
  HistoryBoardModel,
  MAX_HISTORY_ITEMS,
  capToMax50,
  createSelectionState,
  filterEntries,
  formatBatchCopyToast,
  formatBatchDeleteToast,
  formatSourceLabel,
  formatTimestamp,
  getOrderedSelectedIds,
  isSelectionModeActive,
  pruneSelection,
  toggleSelectAll,
  toggleSelectionItem,
} from '../src/lib/history-model';
import { copyHistoryItems, deleteHistoryItems } from '../src/lib/tauri-bridge';
import {
  formatHotkeyStatusSummary,
  formatThemeModeLabel,
  formatUnifiedStatusPill,
  getThemeModeIcon,
  isInteractiveTitlebarTarget,
  useHistoryBatchSelection,
} from '../src/views/HistoryView.vue';
import {
  LIGHTBOX_MAX_ZOOM,
  LIGHTBOX_MIN_ZOOM,
  clampLightboxZoom,
  normalizePreviewMode,
  parsePreviewQuery,
  parseQueryId,
  resolveAdjacentPreviewId,
  resolvePreviewIdAfterDelete,
  stepLightboxZoom,
} from '../src/views/PreviewView.vue';
import type { HistoryEntry } from '../src/types/sniplet';

function makeEntries(total: number): HistoryEntry[] {
  const sources = ['region', 'window', 'fullscreen', 'scroll'];
  const list: HistoryEntry[] = [];
  for (let i = total; i >= 1; i--) {
    list.push({
      id: `entry-${i}`,
      created_at_ms: 1_700_000_000_000 + i * 1000,
      width: 320 + i,
      height: 240 + i,
      source: sources[(i - 1) % sources.length],
      file_path: `C:\\Users\\Test\\AppData\\Local\\Sniplet\\history\\entry-${i}.png`,
    });
  }
  return list;
}

const historyViewTemplate =
  historyViewSource.match(/<template>([\s\S]*?)<\/template>/)?.[1] ?? '';

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('history-model', () => {
  it('HistoryBoardModel enforces 50-item cap on 55 input entries', () => {
    expect(MAX_HISTORY_ITEMS).toBe(50);

    const entries55 = makeEntries(55);
    expect(capToMax50(entries55).length).toBe(50);
    expect(capToMax50(null)).toEqual([]);

    const model = new HistoryBoardModel(entries55);
    expect(model.count()).toBe(50);
    expect(model.filteredEntries()[0].id).toBe('entry-55');
    expect(model.filteredEntries()[49].id).toBe('entry-6');
  });

  it('HistoryBoardModel supports source helpers, single delete, and batch delete', () => {
    const model = new HistoryBoardModel(makeEntries(20));
    expect(model.count()).toBe(20);

    const regions = model.filterBySource('region');
    expect(regions.length).toBeGreaterThan(0);
    expect(regions.every((e) => e.source === 'region')).toBe(true);

    const scrolls = model.filterBySource('scroll');
    expect(scrolls.length).toBeGreaterThan(0);
    expect(scrolls.every((e) => e.source === 'scroll')).toBe(true);

    const all = model.filterBySource('all');
    expect(all.length).toBe(20);
    expect(filterEntries(makeEntries(55), 'window').every((e) => e.source === 'window')).toBe(true);

    model.removeById('entry-18');
    expect(model.count()).toBe(19);
    expect(model.filteredEntries().some((e) => e.id === 'entry-18')).toBe(false);

    model.removeByIds(['entry-20', 'entry-19']);
    expect(model.count()).toBe(17);
    expect(model.filteredEntries().some((e) => e.id === 'entry-20' || e.id === 'entry-19')).toBe(false);
  });

  it('formatSourceLabel and formatTimestamp format UI metadata cleanly', () => {
    expect(formatSourceLabel('region')).toBe('区域');
    expect(formatSourceLabel('window')).toBe('窗口');
    expect(formatSourceLabel('fullscreen')).toBe('全屏');
    expect(formatSourceLabel('scroll')).toBe('滚动');
    expect(formatSourceLabel('custom')).toBe('custom');

    const formatted = formatTimestamp(1_700_000_000_000);
    expect(formatted).toMatch(/^\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
    expect(formatTimestamp(0)).toBe('');
  });

  it('selection helpers support toggle, Shift range selection, select-all, ordering, and pruning', () => {
    const entries = makeEntries(5); // entry-5, entry-4, entry-3, entry-2, entry-1
    let state = createSelectionState();
    expect(isSelectionModeActive(state)).toBe(false);

    // Click checkbox on entry-4 enters multi-select mode and sets anchor
    state = toggleSelectionItem(state, entries, 'entry-4', false);
    expect(isSelectionModeActive(state)).toBe(true);
    expect(getOrderedSelectedIds(entries, state.selectedIds)).toEqual(['entry-4']);
    expect(state.anchorId).toBe('entry-4');

    // Shift + Click on entry-2 selects range entry-4..entry-2 in display order
    state = toggleSelectionItem(state, entries, 'entry-2', true);
    expect(getOrderedSelectedIds(entries, state.selectedIds)).toEqual([
      'entry-4',
      'entry-3',
      'entry-2',
    ]);

    // Reverse Shift + Click on entry-5 extends range to entry-5
    state = toggleSelectionItem(state, entries, 'entry-5', true);
    expect(getOrderedSelectedIds(entries, state.selectedIds)).toEqual([
      'entry-5',
      'entry-4',
      'entry-3',
      'entry-2',
    ]);

    // Select all then deselect all
    state = toggleSelectAll(state, entries);
    expect(state.selectedIds.size).toBe(5);
    state = toggleSelectAll(state, entries);
    expect(state.selectedIds.size).toBe(0);
    expect(isSelectionModeActive(state)).toBe(true);

    // Prune stale IDs after history refresh
    state = toggleSelectionItem(state, entries, 'entry-5', false);
    state = toggleSelectionItem(state, entries, 'entry-1', false);
    const refreshed = entries.filter((item) => item.id !== 'entry-1');
    state = pruneSelection(state, refreshed);
    expect(getOrderedSelectedIds(refreshed, state.selectedIds)).toEqual(['entry-5']);
    expect(state.anchorId).toBeNull();

    // Toast formatting
    expect(formatBatchCopyToast(1)).toBe('已复制到剪贴板');
    expect(formatBatchCopyToast(3)).toBe('已复制 3 张截图，可直接粘贴到微信或文件夹');
    expect(formatBatchDeleteToast(2)).toBe('已删除 2 张截图');
  });
});

describe('HistoryView template cleanup & batch UI structure', () => {
  it('removes #history-filters, #btn-capture-region, and .history-source-badge', () => {
    expect(historyViewTemplate).not.toContain('id="history-filters"');
    expect(historyViewTemplate).not.toContain('id="btn-capture-region"');
    expect(historyViewTemplate).not.toContain('history-source-badge');
    expect(historyViewTemplate).not.toContain('或点击上方「截图」');
    expect(historyViewTemplate).toContain('开始截图，完成复制、保存或贴图后将自动收录于此。');
  });

  it('renders the unified Sniplet app icon inside .brand-mark instead of plain letter S', () => {
    expect(historyViewSource).toContain("import snipletIconUrl from '../assets/sniplet-icon.png'");
    expect(historyViewTemplate).not.toMatch(/<div[^>]*class="brand-mark"[^>]*>\s*S\s*<\/div>/);
    const brandMarkBlock = historyViewTemplate.match(
      /<div[^>]*class="brand-mark"[^>]*>([\s\S]*?)<\/div>/,
    )?.[0];
    expect(brandMarkBlock).toBeDefined();
    expect(brandMarkBlock).toContain('data-tauri-drag-region');
    expect(brandMarkBlock).toContain('<img');
    expect(brandMarkBlock).toContain('class="brand-mark-img"');
    expect(brandMarkBlock).toContain(':src="snipletIconUrl"');
    expect(brandMarkBlock).toContain('alt="Sniplet"');
    expect(brandMarkBlock).toContain('draggable="false"');
  });

  it('includes batch selection entry points, action bar, and confirmation modal', () => {
    expect(historyViewTemplate).toContain('id="btn-batch-select"');
    expect(historyViewTemplate).toContain('id="batch-action-bar"');
    expect(historyViewTemplate).toContain('id="btn-batch-select-all"');
    expect(historyViewTemplate).toContain('id="btn-batch-copy"');
    expect(historyViewTemplate).toContain('id="btn-batch-delete"');
    expect(historyViewTemplate).toContain('id="btn-batch-cancel"');
    expect(historyViewTemplate).toContain('class="card-select-checkbox"');
    expect(historyViewTemplate).toContain('id="batch-delete-modal"');
    expect(historyViewTemplate).toContain('role="dialog"');
    expect(historyViewTemplate).toContain('aria-modal="true"');
  });

  it('merges hide-window toggle and compact status pills into the single primary topbar row with in-place batch switch', () => {
    expect(historyViewTemplate).not.toContain('class="subbar');
    expect(historyViewTemplate).not.toContain('id="tray-status-pill"');
    expect(historyViewTemplate).not.toContain('id="hotkey-status-pill"');
    expect(historyViewTemplate).toContain('id="topbar-status-strip"');
    expect(historyViewTemplate).toContain('id="toggle-hide-main-label"');
    expect(historyViewTemplate).toContain('id="history-count-pill"');
    expect(historyViewTemplate).toContain('id="system-status-pill"');
    expect(historyViewTemplate).toContain('class="topbar-drag-spacer"');

    // Batch action bar and status strip live in the same contextual topbar slot via v-if / v-else
    const contextSlot = historyViewTemplate.match(
      /<div class="topbar-context-slot"[\s\S]*?<div class="topbar-drag-spacer"/,
    )?.[0];
    expect(contextSlot).toBeDefined();
    expect(contextSlot).toContain('v-if="isMultiSelectMode"');
    expect(contextSlot).toContain('id="batch-action-bar"');
    expect(contextSlot).toContain('v-else');
    expect(contextSlot).toContain('id="topbar-status-strip"');
  });
});

describe('HistoryView batch selection controller & Tauri IPC bridge', () => {
  function setupMockTauri(invokeImpl: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>) {
    const invoke = vi.fn(invokeImpl);
    vi.stubGlobal('window', {
      __TAURI__: {
        core: { invoke },
      },
    });
    return invoke;
  }

  it('hover checkbox click enters multi-select mode and selects item without requiring toggle button', () => {
    const entries = ref(makeEntries(4));
    const settingsOpen = ref(false);
    const toasts: string[] = [];

    const controller = useHistoryBatchSelection({
      entries,
      settingsOpen,
      copyItems: async (ids) => ids.length,
      deleteItems: async (ids) => ids.length,
      onToast: (m) => toasts.push(m),
    });

    expect(controller.isMultiSelectMode.value).toBe(false);
    controller.toggleCardSelection('entry-3', false);
    expect(controller.isMultiSelectMode.value).toBe(true);
    expect(controller.isSelected('entry-3')).toBe(true);
    expect(controller.selectedCount.value).toBe(1);
    expect(controller.orderedSelectedIds.value).toEqual(['entry-3']);
  });

  it('supports #btn-batch-select toggle, select-all / deselect-all, Shift range selection, and Esc exit', () => {
    const entries = ref(makeEntries(5)); // entry-5..entry-1
    const settingsOpen = ref(false);
    const controller = useHistoryBatchSelection({
      entries,
      settingsOpen,
      copyItems: async (ids) => ids.length,
      deleteItems: async (ids) => ids.length,
      onToast: () => {},
    });

    // Toggle on via #btn-batch-select
    controller.toggleSelectionMode();
    expect(controller.isMultiSelectMode.value).toBe(true);
    expect(controller.selectedCount.value).toBe(0);

    // Select all -> Deselect all
    controller.toggleAllSelection();
    expect(controller.isAllSelected.value).toBe(true);
    expect(controller.selectedCount.value).toBe(5);

    controller.toggleAllSelection();
    expect(controller.isAllSelected.value).toBe(false);
    expect(controller.selectedCount.value).toBe(0);

    // Shift range selection: click entry-4 then Shift+click entry-2
    controller.toggleCardSelection('entry-4', false);
    controller.toggleCardSelection('entry-2', true);
    expect(controller.orderedSelectedIds.value).toEqual(['entry-4', 'entry-3', 'entry-2']);

    // Esc is ignored while SettingsPanel is open
    settingsOpen.value = true;
    expect(controller.handleEscapeKey()).toBe(false);
    expect(controller.isMultiSelectMode.value).toBe(true);
    settingsOpen.value = false;

    // Esc exits multi-select mode and clears selection when modal & settings are closed
    expect(controller.handleEscapeKey()).toBe(true);
    expect(controller.isMultiSelectMode.value).toBe(false);
    expect(controller.selectedCount.value).toBe(0);
  });

  it('batch copy invokes copy_history_items with selected IDs in display order and shows proper toast', async () => {
    const invoke = setupMockTauri(async (cmd, args) => {
      if (cmd === 'copy_history_items') {
        const ids = (args?.ids as string[]) ?? [];
        return ids.length;
      }
      return null;
    });

    const entries = ref(makeEntries(4)); // entry-4, entry-3, entry-2, entry-1
    const settingsOpen = ref(false);
    const toasts: string[] = [];

    const controller = useHistoryBatchSelection({
      entries,
      settingsOpen,
      copyItems: copyHistoryItems,
      deleteItems: deleteHistoryItems,
      onToast: (m) => toasts.push(m),
    });

    // Select out of display order (entry-1 then entry-4)
    controller.toggleCardSelection('entry-1', false);
    controller.toggleCardSelection('entry-4', false);
    expect(controller.orderedSelectedIds.value).toEqual(['entry-4', 'entry-1']);

    await controller.handleBatchCopy();
    expect(invoke).toHaveBeenCalledWith('copy_history_items', {
      ids: ['entry-4', 'entry-1'],
    });
    expect(toasts.at(-1)).toBe('已复制 2 张截图，可直接粘贴到微信或文件夹');
    // Selection stays active so user can delete right after copying
    expect(controller.isMultiSelectMode.value).toBe(true);
    expect(controller.selectedCount.value).toBe(2);

    // Single-item batch copy shows concise clipboard toast
    controller.toggleCardSelection('entry-4', false);
    await controller.handleBatchCopy();
    expect(invoke).toHaveBeenLastCalledWith('copy_history_items', {
      ids: ['entry-1'],
    });
    expect(toasts.at(-1)).toBe('已复制到剪贴板');
  });

  it('batch delete opens confirmation modal, cancel preserves items, confirm invokes delete_history_items and updates list', async () => {
    const invoke = setupMockTauri(async (cmd, args) => {
      if (cmd === 'delete_history_items') {
        const ids = (args?.ids as string[]) ?? [];
        return ids.length;
      }
      return null;
    });

    const entries = ref(makeEntries(4)); // entry-4, entry-3, entry-2, entry-1
    const settingsOpen = ref(false);
    const deletedThumbIds: string[] = [];
    const toasts: string[] = [];

    const controller = useHistoryBatchSelection({
      entries,
      settingsOpen,
      copyItems: copyHistoryItems,
      deleteItems: deleteHistoryItems,
      onDeletedIds: (ids) => deletedThumbIds.push(...ids),
      onToast: (m) => toasts.push(m),
    });

    controller.toggleCardSelection('entry-3', false);
    controller.toggleCardSelection('entry-2', false);

    // Open confirmation modal
    controller.openBatchDeleteModal();
    expect(controller.batchDeleteModalOpen.value).toBe(true);

    // Esc closes modal first without clearing selection or deleting items
    expect(controller.handleEscapeKey()).toBe(true);
    expect(controller.batchDeleteModalOpen.value).toBe(false);
    expect(controller.isMultiSelectMode.value).toBe(true);
    expect(controller.selectedCount.value).toBe(2);
    expect(entries.value.length).toBe(4);
    expect(invoke).not.toHaveBeenCalled();

    // Open modal again and cancel explicitly
    controller.openBatchDeleteModal();
    controller.closeBatchDeleteModal();
    expect(controller.batchDeleteModalOpen.value).toBe(false);
    expect(entries.value.length).toBe(4);

    // Open modal and confirm delete
    controller.openBatchDeleteModal();
    await controller.confirmBatchDelete();

    expect(invoke).toHaveBeenCalledWith('delete_history_items', {
      ids: ['entry-3', 'entry-2'],
    });
    expect(entries.value.map((e) => e.id)).toEqual(['entry-4', 'entry-1']);
    expect(deletedThumbIds).toEqual(['entry-3', 'entry-2']);
    expect(controller.batchDeleteModalOpen.value).toBe(false);
    expect(controller.isMultiSelectMode.value).toBe(false);
    expect(controller.selectedCount.value).toBe(0);
    expect(toasts.at(-1)).toBe('已删除 2 张截图');
  });

  it('prunes selected IDs when history refreshes and exits when list becomes empty', () => {
    const entries = ref(makeEntries(3)); // entry-3, entry-2, entry-1
    const settingsOpen = ref(false);

    const controller = useHistoryBatchSelection({
      entries,
      settingsOpen,
      copyItems: async (ids) => ids.length,
      deleteItems: async (ids) => ids.length,
      onToast: () => {},
    });

    controller.toggleCardSelection('entry-3', false);
    controller.toggleCardSelection('entry-1', false);

    // Refresh drops entry-1
    entries.value = entries.value.filter((item) => item.id !== 'entry-1');
    controller.pruneByEntries(entries.value);
    expect(controller.orderedSelectedIds.value).toEqual(['entry-3']);

    // Refresh empties list -> exits multi-select mode
    entries.value = [];
    controller.pruneByEntries(entries.value);
    expect(controller.isMultiSelectMode.value).toBe(false);
    expect(controller.selectedCount.value).toBe(0);
  });
});

describe('unified preview & annotate window, theme & titlebar helpers', () => {
  it('clampLightboxZoom and stepLightboxZoom clamp within valid zoom bounds', () => {
    expect(clampLightboxZoom(1)).toBe(1);
    expect(clampLightboxZoom(0.01)).toBe(LIGHTBOX_MIN_ZOOM);
    expect(clampLightboxZoom(99)).toBe(LIGHTBOX_MAX_ZOOM);
    expect(clampLightboxZoom(Number.NaN)).toBe(1);

    expect(stepLightboxZoom(1, 'in')).toBe(1.25);
    expect(stepLightboxZoom(1, 'out')).toBe(0.8);
    expect(stepLightboxZoom(LIGHTBOX_MAX_ZOOM, 'in')).toBe(LIGHTBOX_MAX_ZOOM);
    expect(stepLightboxZoom(LIGHTBOX_MIN_ZOOM, 'out')).toBe(LIGHTBOX_MIN_ZOOM);
  });

  it('resolveAdjacentPreviewId navigates prev/next and stops at boundaries', () => {
    const list = makeEntries(3);
    expect(resolveAdjacentPreviewId(list, 'entry-3', -1)).toBeNull();
    expect(resolveAdjacentPreviewId(list, 'entry-3', 1)).toBe('entry-2');
    expect(resolveAdjacentPreviewId(list, 'entry-2', -1)).toBe('entry-3');
    expect(resolveAdjacentPreviewId(list, 'entry-2', 1)).toBe('entry-1');
    expect(resolveAdjacentPreviewId(list, 'entry-1', 1)).toBeNull();
    expect(resolveAdjacentPreviewId(list, 'missing', 1)).toBeNull();
    expect(resolveAdjacentPreviewId([], 'entry-1', 1)).toBeNull();
  });

  it('resolvePreviewIdAfterDelete advances to neighbor or closes when empty', () => {
    const list = makeEntries(3);
    expect(resolvePreviewIdAfterDelete(list, 'entry-3')).toBe('entry-2');
    expect(resolvePreviewIdAfterDelete(list, 'entry-2')).toBe('entry-1');
    expect(resolvePreviewIdAfterDelete(list, 'entry-1')).toBe('entry-2');
    expect(resolvePreviewIdAfterDelete(makeEntries(1), 'entry-1')).toBeNull();
    expect(resolvePreviewIdAfterDelete(list, 'missing')).toBeNull();
  });

  it('parseQueryId, normalizePreviewMode, and parsePreviewQuery parse URL params safely', () => {
    expect(parseQueryId('?id=abc-123')).toBe('abc-123');
    expect(parseQueryId('?foo=1&id=%20hist-42%20')).toBe('hist-42');
    expect(parseQueryId('?id=')).toBeNull();
    expect(parseQueryId('')).toBeNull();

    expect(normalizePreviewMode('annotate')).toBe('annotate');
    expect(normalizePreviewMode('preview')).toBe('preview');
    expect(normalizePreviewMode('unknown')).toBe('preview');
    expect(normalizePreviewMode(undefined)).toBe('preview');

    expect(parsePreviewQuery('?id=hist-1&mode=annotate')).toEqual({
      id: 'hist-1',
      mode: 'annotate',
    });
    expect(parsePreviewQuery('?id=hist-2&mode=ANNOTATE')).toEqual({
      id: 'hist-2',
      mode: 'annotate',
    });
    expect(parsePreviewQuery('?id=hist-3')).toEqual({
      id: 'hist-3',
      mode: 'preview',
    });
    expect(parsePreviewQuery('')).toEqual({
      id: null,
      mode: 'preview',
    });
  });

  it('isInteractiveTitlebarTarget distinguishes interactive elements from drag regions', () => {
    const buttonLike = {
      closest: (selector: string) => (selector.includes('button') ? {} : null),
    } as unknown as EventTarget;
    const headerDivLike = {
      closest: () => null,
    } as unknown as EventTarget;

    expect(isInteractiveTitlebarTarget(buttonLike)).toBe(true);
    expect(isInteractiveTitlebarTarget(headerDivLike)).toBe(false);
    expect(isInteractiveTitlebarTarget(null)).toBe(false);
  });

  it('formatThemeModeLabel and getThemeModeIcon map all ThemeMode values', () => {
    expect(formatThemeModeLabel('system')).toBe('跟随系统');
    expect(formatThemeModeLabel('light')).toBe('浅色');
    expect(formatThemeModeLabel('dark')).toBe('深色');

    expect(getThemeModeIcon('system')).toBe('monitor');
    expect(getThemeModeIcon('light')).toBe('sun');
    expect(getThemeModeIcon('dark')).toBe('moon');
  });

  it('formatHotkeyStatusSummary clearly distinguishes capture and history shortcuts', () => {
    expect(formatHotkeyStatusSummary('F1', 'F2', true, false)).toBe('F1 截图 · F2 历史');
    expect(formatHotkeyStatusSummary('F1', '', true, false)).toBe('F1 截图');
    expect(formatHotkeyStatusSummary('', 'F2', true, false)).toBe('F2 历史');
    expect(formatHotkeyStatusSummary('', '', true, false)).toBe('快捷键未绑定');
    expect(formatHotkeyStatusSummary('F1', 'F2', false, false)).toBe('F1 截图 · F2 历史 未注册');
    expect(formatHotkeyStatusSummary('F1', 'F2', true, true)).toBe('F1 截图 · F2 历史 (备选)');
  });

  it('formatUnifiedStatusPill combines tray and hotkey status cleanly with full tooltip details', () => {
    expect(formatUnifiedStatusPill(null, 'F1', 'F2')).toEqual({
      text: '状态检测中',
      title: '正在检测托盘与快捷键状态',
      tone: 'neutral',
    });

    expect(
      formatUnifiedStatusPill({ tray_created: true, hotkey_registered: true, hotkey_error: null }, 'F1', 'F2'),
    ).toEqual({
      text: 'F1 截图 · F2 历史',
      title: '托盘已就绪 · F1 截图 · F2 历史',
      tone: 'ok',
    });

    expect(
      formatUnifiedStatusPill({ tray_created: true, hotkey_registered: false, hotkey_error: null }, '', ''),
    ).toEqual({
      text: '托盘已就绪',
      title: '托盘已就绪 · 快捷键未绑定',
      tone: 'ok',
    });

    expect(
      formatUnifiedStatusPill(
        { tray_created: true, hotkey_registered: false, hotkey_error: '热键被占用' },
        'F1',
        'F2',
      ),
    ).toEqual({
      text: 'F1 截图 · F2 历史 未注册',
      title: '托盘已就绪 · F1 截图 · F2 历史 未注册 · 详情：热键被占用',
      tone: 'warn',
    });

    expect(
      formatUnifiedStatusPill({ tray_created: false, hotkey_registered: true, hotkey_error: null }, 'F1', 'F2'),
    ).toEqual({
      text: '托盘未就绪 · F1 截图 · F2 历史',
      title: '托盘未就绪 · F1 截图 · F2 历史',
      tone: 'warn',
    });
  });
});
