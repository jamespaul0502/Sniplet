<script lang="ts">
import { computed, ref, type Ref } from 'vue';
import {
  createSelectionState,
  formatBatchCopyToast,
  formatBatchDeleteToast,
  getOrderedSelectedIds,
  isSelectionModeActive,
  pruneSelection,
  toggleSelectAll,
  toggleSelectionItem,
  type HistorySelectionState,
} from '../lib/history-model';
import type { HistoryEntry, IconName, TauriErrorLike, ThemeMode } from '../types/sniplet';

export function isInteractiveTitlebarTarget(target: EventTarget | null): boolean {
  if (!target || typeof (target as Element).closest !== 'function') {
    return false;
  }
  return Boolean(
    (target as Element).closest(
      'button, input, select, textarea, a, label, [role="button"], .no-drag',
    ),
  );
}

export function formatThemeModeLabel(mode: ThemeMode): string {
  switch (mode) {
    case 'light':
      return '浅色';
    case 'dark':
      return '深色';
    default:
      return '跟随系统';
  }
}

export function getThemeModeIcon(mode: ThemeMode): IconName {
  switch (mode) {
    case 'light':
      return 'sun';
    case 'dark':
      return 'moon';
    default:
      return 'monitor';
  }
}

export function formatHotkeyStatusSummary(
  regionShortcut: string,
  historyShortcut: string,
  registered: boolean,
  hasFallbackError = false,
): string {
  const region = regionShortcut.trim();
  const history = historyShortcut.trim();
  if (!region && !history) {
    return '快捷键未绑定';
  }
  const parts: string[] = [];
  if (region) parts.push(`${region} 截图`);
  if (history) parts.push(`${history} 历史`);
  const combined = parts.join(' · ');
  if (registered) {
    return hasFallbackError ? `${combined} (备选)` : combined;
  }
  return `${combined} 未注册`;
}

export interface UnifiedStatusPillModel {
  text: string;
  title: string;
  tone: 'neutral' | 'ok' | 'warn';
}

export function formatUnifiedStatusPill(
  lifecycle: { tray_created: boolean; hotkey_registered: boolean; hotkey_error?: string | null } | null,
  regionShortcut: string,
  historyShortcut: string,
): UnifiedStatusPillModel {
  if (!lifecycle) {
    return {
      text: '状态检测中',
      title: '正在检测托盘与快捷键状态',
      tone: 'neutral',
    };
  }

  const trayOk = lifecycle.tray_created;
  const trayLabel = trayOk ? '托盘已就绪' : '托盘未就绪';
  const hasAnyShortcut = Boolean(regionShortcut.trim() || historyShortcut.trim());
  const hotkeySummary = formatHotkeyStatusSummary(
    regionShortcut,
    historyShortcut,
    lifecycle.hotkey_registered,
    Boolean(lifecycle.hotkey_error),
  );

  const titleParts = [trayLabel, hotkeySummary];
  if (lifecycle.hotkey_error) {
    titleParts.push(`详情：${lifecycle.hotkey_error}`);
  }
  const title = titleParts.join(' · ');

  if (!trayOk) {
    return {
      text: hasAnyShortcut ? `${trayLabel} · ${hotkeySummary}` : trayLabel,
      title,
      tone: 'warn',
    };
  }

  if (!hasAnyShortcut) {
    return {
      text: trayLabel,
      title,
      tone: 'ok',
    };
  }

  return {
    text: hotkeySummary,
    title,
    tone: lifecycle.hotkey_registered ? 'ok' : 'warn',
  };
}

export interface HistoryBatchControllerOptions {
  entries: Ref<HistoryEntry[]>;
  settingsOpen: Ref<boolean>;
  copyItems: (ids: string[]) => Promise<number>;
  deleteItems: (ids: string[]) => Promise<number>;
  onDeletedIds?: (ids: string[]) => void;
  onToast: (message: string) => void;
  formatError?: (err: unknown) => string;
}

export function useHistoryBatchSelection(options: HistoryBatchControllerOptions) {
  const selectionState = ref<HistorySelectionState>(createSelectionState());
  const batchDeleteModalOpen = ref(false);
  const batchBusy = ref(false);

  const fmtError =
    options.formatError ??
    ((err: unknown) => {
      const e = err as TauriErrorLike | undefined;
      return e?.message || String(err);
    });

  const isMultiSelectMode = computed(() => isSelectionModeActive(selectionState.value));
  const selectedCount = computed(() => selectionState.value.selectedIds.size);
  const orderedSelectedIds = computed(() =>
    getOrderedSelectedIds(options.entries.value, selectionState.value.selectedIds),
  );
  const isAllSelected = computed(
    () =>
      options.entries.value.length > 0 && selectedCount.value === options.entries.value.length,
  );

  function isSelected(id: string): boolean {
    return selectionState.value.selectedIds.has(id);
  }

  function enterSelectionMode() {
    if (options.entries.value.length === 0 || batchBusy.value) return;
    selectionState.value = {
      ...selectionState.value,
      active: true,
    };
  }

  function exitSelectionMode() {
    if (batchBusy.value) return;
    batchDeleteModalOpen.value = false;
    selectionState.value = createSelectionState();
  }

  function toggleSelectionMode() {
    if (isMultiSelectMode.value) {
      exitSelectionMode();
    } else {
      enterSelectionMode();
    }
  }

  function toggleCardSelection(id: string, shiftKey = false) {
    if (batchBusy.value) return;
    selectionState.value = toggleSelectionItem(
      selectionState.value,
      options.entries.value,
      id,
      shiftKey,
    );
  }

  function toggleAllSelection() {
    if (batchBusy.value) return;
    selectionState.value = toggleSelectAll(selectionState.value, options.entries.value);
  }

  function pruneByEntries(nextEntries: readonly HistoryEntry[]) {
    selectionState.value = pruneSelection(selectionState.value, nextEntries);
    if (selectionState.value.selectedIds.size === 0) {
      batchDeleteModalOpen.value = false;
    }
  }

  function openBatchDeleteModal() {
    if (batchBusy.value || selectedCount.value === 0) return;
    batchDeleteModalOpen.value = true;
  }

  function closeBatchDeleteModal() {
    if (batchBusy.value) return;
    batchDeleteModalOpen.value = false;
  }

  function handleEscapeKey(): boolean {
    if (options.settingsOpen.value) return false;
    if (batchDeleteModalOpen.value) {
      closeBatchDeleteModal();
      return true;
    }
    if (isMultiSelectMode.value) {
      exitSelectionMode();
      return true;
    }
    return false;
  }

  async function handleBatchCopy() {
    const ids = orderedSelectedIds.value;
    if (ids.length === 0 || batchBusy.value) return;
    batchBusy.value = true;
    try {
      const copied = await options.copyItems(ids);
      const count = typeof copied === 'number' && copied > 0 ? copied : ids.length;
      options.onToast(formatBatchCopyToast(count));
    } catch (err) {
      options.onToast(`批量复制失败: ${fmtError(err)}`);
    } finally {
      batchBusy.value = false;
    }
  }

  async function confirmBatchDelete() {
    const ids = orderedSelectedIds.value;
    if (ids.length === 0 || batchBusy.value) return;
    batchBusy.value = true;
    try {
      const deleted = await options.deleteItems(ids);
      const deletedSet = new Set(ids);
      options.entries.value = options.entries.value.filter((item) => !deletedSet.has(item.id));
      options.onDeletedIds?.(ids);
      batchDeleteModalOpen.value = false;
      selectionState.value = createSelectionState();
      const count = typeof deleted === 'number' && deleted > 0 ? deleted : ids.length;
      options.onToast(formatBatchDeleteToast(count));
    } catch (err) {
      options.onToast(`批量删除失败: ${fmtError(err)}`);
    } finally {
      batchBusy.value = false;
    }
  }

  return {
    selectionState,
    batchDeleteModalOpen,
    batchBusy,
    isMultiSelectMode,
    selectedCount,
    orderedSelectedIds,
    isAllSelected,
    isSelected,
    enterSelectionMode,
    exitSelectionMode,
    toggleSelectionMode,
    toggleCardSelection,
    toggleAllSelection,
    pruneByEntries,
    openBatchDeleteModal,
    closeBatchDeleteModal,
    handleEscapeKey,
    handleBatchCopy,
    confirmBatchDelete,
  };
}
</script>

<script setup lang="ts">
import { onBeforeUnmount, onMounted, reactive } from 'vue';
import AppleIcon from '../components/AppleIcon.vue';
import SettingsPanel from '../components/SettingsPanel.vue';
import snipletIconUrl from '../assets/sniplet-icon.png';
import { formatTimestamp } from '../lib/history-model';
import { createDefaultSettings, normalizeThemeMode } from '../lib/settings-model';
import { applyThemeMode, nextThemeMode, useTheme } from '../lib/theme';
import {
  copyHistoryItem,
  copyHistoryItems,
  deleteHistoryItem,
  deleteHistoryItems,
  exitApp,
  getCurrentWindowHandle,
  getHistoryThumbnailDataUrl,
  getLifecycleState,
  getSettings,
  listenEvent,
  listHistory,
  openHistoryPreviewWindow,
  pinHistoryItem,
  saveHistoryItem,
  updateSettings,
} from '../lib/tauri-bridge';
import type {
  AppSettings,
  LifecycleStatus,
  UpdateSettingsResponse,
} from '../types/sniplet';

const { themeMode } = useTheme();

const entries = ref<HistoryEntry[]>([]);
const thumbMap = reactive<Record<string, string>>({});

const lifecycle = ref<LifecycleStatus | null>(null);
const settingsOpen = ref(false);
const currentSettings = ref<AppSettings | null>(null);
const activeRegionShortcut = ref('F1');
const activeHistoryShortcut = ref('F2');
const historyMaxItems = ref(50);
const hideMainOnCapture = ref(true);
const updatingHideMain = ref(false);
const updatingTheme = ref(false);
const isWindowMaximized = ref(false);

const toastMessage = ref('');
const toastVisible = ref(false);
let toastTimer: ReturnType<typeof setTimeout> | null = null;
let isRefreshing = false;
let lastRefreshAt = 0;
let thumbGeneration = 0;
let unlistenOpenSettings: (() => void) | null = null;
let unlistenSettingsUpdated: (() => void) | null = null;
let unlistenHistoryUpdated: (() => void) | null = null;

function formatError(err: unknown): string {
  const e = err as TauriErrorLike | undefined;
  return e?.message || String(err);
}

function showToast(msg: string) {
  toastMessage.value = msg;
  toastVisible.value = true;
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toastVisible.value = false;
  }, 2200);
}

const {
  batchDeleteModalOpen,
  batchBusy,
  isMultiSelectMode,
  selectedCount,
  isAllSelected,
  isSelected,
  exitSelectionMode,
  toggleSelectionMode,
  toggleCardSelection,
  toggleAllSelection,
  pruneByEntries,
  openBatchDeleteModal,
  closeBatchDeleteModal,
  handleEscapeKey,
  handleBatchCopy,
  confirmBatchDelete,
} = useHistoryBatchSelection({
  entries,
  settingsOpen,
  copyItems: copyHistoryItems,
  deleteItems: deleteHistoryItems,
  onDeletedIds: (ids) => {
    for (const id of ids) {
      delete thumbMap[id];
    }
  },
  onToast: showToast,
  formatError,
});

const totalCount = computed(() => entries.value.length);

const shortcutDisplayText = computed(() => activeRegionShortcut.value || '未绑定');

const currentThemeIcon = computed(() => getThemeModeIcon(themeMode.value));
const currentThemeLabel = computed(() => formatThemeModeLabel(themeMode.value));

const unifiedStatusPill = computed(() =>
  formatUnifiedStatusPill(
    lifecycle.value,
    activeRegionShortcut.value,
    activeHistoryShortcut.value,
  ),
);

const unifiedStatusClass = computed(() => {
  const tone = unifiedStatusPill.value.tone;
  return tone === 'neutral' ? 'pill status-pill-compact' : `pill status-pill-compact ${tone}`;
});

async function loadThumbnails(list: HistoryEntry[]) {
  const gen = ++thumbGeneration;
  const activeIds = new Set(list.map((e) => e.id));
  for (const cachedId of Object.keys(thumbMap)) {
    if (!activeIds.has(cachedId)) {
      delete thumbMap[cachedId];
    }
  }

  const queue = list.filter((entry) => !thumbMap[entry.id]);
  if (queue.length === 0) return;

  const concurrency = Math.min(4, queue.length);
  let cursor = 0;

  async function worker() {
    while (cursor < queue.length) {
      if (gen !== thumbGeneration) return;
      const idx = cursor++;
      const entry = queue[idx];
      if (!entry) return;
      try {
        const url = await getHistoryThumbnailDataUrl(entry.id, 480, 320);
        if (gen === thumbGeneration) {
          thumbMap[entry.id] = url;
        }
      } catch {
        // Ignore single thumbnail load failure
      }
    }
  }

  await Promise.all(Array.from({ length: concurrency }, () => worker()));
}

async function refreshHistory(force = false) {
  const now = Date.now();
  if (isRefreshing) return;
  if (!force && now - lastRefreshAt < 500) return;
  isRefreshing = true;
  try {
    const list = await listHistory();
    lastRefreshAt = Date.now();
    entries.value = Array.isArray(list) ? list : [];
    pruneByEntries(entries.value);
    void loadThumbnails(entries.value);
  } catch (err) {
    showToast(`加载历史失败: ${formatError(err)}`);
  } finally {
    isRefreshing = false;
  }
}

function cloneSettings(s: AppSettings): AppSettings {
  return {
    ...s,
    shortcuts: { ...s.shortcuts },
  };
}

function applySettingsSnapshot(settings: AppSettings) {
  currentSettings.value = cloneSettings(settings);
  activeRegionShortcut.value = settings.shortcuts?.capture_region?.trim() || '';
  activeHistoryShortcut.value = settings.shortcuts?.open_history?.trim() || '';
  hideMainOnCapture.value = Boolean(settings.hide_main_on_capture);
  applyThemeMode(normalizeThemeMode(settings.theme));
  if (typeof settings.history_max_items === 'number' && settings.history_max_items >= 10) {
    historyMaxItems.value = settings.history_max_items;
  }
}

async function refreshSettings() {
  try {
    const settings = await getSettings();
    applySettingsSnapshot(settings);
  } catch {
    // Running outside Tauri host
  }
}

function onSettingsSaved(resp: UpdateSettingsResponse) {
  applySettingsSnapshot(resp.settings);
  void refreshLifecycle();
  void refreshHistory(true);
}

async function handleToggleHideMain(e: Event) {
  if (updatingHideMain.value) return;
  const input = e.target as HTMLInputElement;
  const nextValue = Boolean(input.checked);
  const previousValue = hideMainOnCapture.value;

  hideMainOnCapture.value = nextValue;
  updatingHideMain.value = true;
  try {
    let base = currentSettings.value;
    if (!base) {
      try {
        base = await getSettings();
      } catch {
        base = createDefaultSettings();
      }
    }
    const updated: AppSettings = {
      ...cloneSettings(base),
      hide_main_on_capture: nextValue,
    };
    const resp = await updateSettings(updated);
    applySettingsSnapshot(resp.settings);
    showToast(nextValue ? '截图时将自动隐藏主窗口' : '截图时将保持主窗口显示');
  } catch (err) {
    hideMainOnCapture.value = previousValue;
    showToast(`更新设置失败: ${formatError(err)}`);
  } finally {
    updatingHideMain.value = false;
  }
}

async function handleCycleTheme() {
  if (updatingTheme.value) return;
  const previousMode = themeMode.value;
  const nextMode = nextThemeMode(previousMode);

  applyThemeMode(nextMode);
  updatingTheme.value = true;
  try {
    let base = currentSettings.value;
    if (!base) {
      try {
        base = await getSettings();
      } catch {
        base = createDefaultSettings();
      }
    }
    const updated: AppSettings = {
      ...cloneSettings(base),
      theme: nextMode,
    };
    const resp = await updateSettings(updated);
    applySettingsSnapshot(resp.settings);
    showToast(`外观已切换为「${formatThemeModeLabel(nextMode)}」`);
  } catch (err) {
    applyThemeMode(previousMode);
    showToast(`切换主题失败: ${formatError(err)}`);
  } finally {
    updatingTheme.value = false;
  }
}

// Custom frameless titlebar window controls
async function syncWindowMaximizedState() {
  const win = getCurrentWindowHandle();
  if (!win?.isMaximized) return;
  try {
    isWindowMaximized.value = Boolean(await win.isMaximized());
  } catch {
    // ignore outside Tauri
  }
}

async function handleMinimizeWindow() {
  const win = getCurrentWindowHandle();
  if (!win?.minimize) return;
  try {
    await win.minimize();
  } catch (err) {
    showToast(`最小化失败: ${formatError(err)}`);
  }
}

async function handleToggleMaximize() {
  const win = getCurrentWindowHandle();
  if (!win?.toggleMaximize) return;
  try {
    await win.toggleMaximize();
    await syncWindowMaximizedState();
  } catch (err) {
    showToast(`窗口切换失败: ${formatError(err)}`);
  }
}

async function handleHideToTray() {
  const win = getCurrentWindowHandle();
  if (!win?.hide) return;
  try {
    await win.hide();
  } catch (err) {
    showToast(`隐藏到托盘失败: ${formatError(err)}`);
  }
}

async function onTitlebarPointerDown(e: PointerEvent) {
  if (e.button !== 0) return;
  if (isInteractiveTitlebarTarget(e.target)) return;

  e.preventDefault();
  if (e.detail >= 2) {
    await handleToggleMaximize();
    return;
  }

  const win = getCurrentWindowHandle();
  if (win?.startDragging) {
    try {
      await win.startDragging();
    } catch {
      // ignore drag errors
    }
  }
}

function onWindowFocus() {
  void refreshHistory(false);
  void syncWindowMaximizedState();
}

function onWindowResize() {
  void syncWindowMaximizedState();
}

function onWindowKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    if (handleEscapeKey()) {
      e.preventDefault();
    }
  }
}

async function refreshLifecycle() {
  try {
    lifecycle.value = await getLifecycleState();
  } catch {
    // Running outside Tauri host
  }
}

async function handleExit() {
  try {
    await exitApp();
  } catch (err) {
    showToast(`退出失败: ${formatError(err)}`);
  }
}

function handleCardCheckboxClick(id: string, e: MouseEvent) {
  if (e.shiftKey) {
    e.preventDefault();
  }
  toggleCardSelection(id, e.shiftKey);
}

function handleCardClick(id: string, e: MouseEvent) {
  if (!isMultiSelectMode.value) return;
  if (e.shiftKey) {
    e.preventDefault();
  }
  toggleCardSelection(id, e.shiftKey);
}

function handleThumbClick(id: string) {
  if (isMultiSelectMode.value) return;
  void handleOpenPreview(id);
}

function handleThumbKeyActivate(id: string, e: KeyboardEvent) {
  if (isMultiSelectMode.value) {
    toggleCardSelection(id, e.shiftKey);
    return;
  }
  void handleOpenPreview(id);
}

async function handleOpenPreview(id: string) {
  try {
    await openHistoryPreviewWindow(id, 'preview');
  } catch (err) {
    showToast(`打开预览窗口失败: ${formatError(err)}`);
  }
}

async function handleOpenEditor(id: string) {
  if (isMultiSelectMode.value) return;
  try {
    await openHistoryPreviewWindow(id, 'annotate');
  } catch (err) {
    showToast(`打开标注编辑器失败: ${formatError(err)}`);
  }
}

async function handleCopyItem(id: string) {
  if (isMultiSelectMode.value) return;
  try {
    await copyHistoryItem(id);
    showToast('已复制到剪贴板');
  } catch (err) {
    showToast(`复制失败: ${formatError(err)}`);
  }
}

async function handleSaveItem(id: string) {
  if (isMultiSelectMode.value) return;
  try {
    const savedPath = await saveHistoryItem(id, null, null);
    if (savedPath) {
      showToast(`已保存: ${savedPath}`);
    }
  } catch (err) {
    const e = err as TauriErrorLike | undefined;
    if (e?.code !== 'cancelled') {
      showToast(`保存失败: ${formatError(err)}`);
    }
  }
}

async function handlePinItem(id: string) {
  if (isMultiSelectMode.value) return;
  try {
    await pinHistoryItem(id);
    showToast('已创建置顶贴图');
  } catch (err) {
    showToast(`贴图失败: ${formatError(err)}`);
  }
}

async function handleDeleteItem(id: string) {
  if (isMultiSelectMode.value) return;
  try {
    await deleteHistoryItem(id);
    delete thumbMap[id];
    entries.value = entries.value.filter((item) => item.id !== id);
    pruneByEntries(entries.value);
    showToast('已删除记录');
  } catch (err) {
    showToast(`删除失败: ${formatError(err)}`);
  }
}

onMounted(async () => {
  window.addEventListener('focus', onWindowFocus);
  window.addEventListener('resize', onWindowResize);
  window.addEventListener('keydown', onWindowKeydown);
  try {
    unlistenOpenSettings = await listenEvent<void>('sniplet://open-settings', () => {
      settingsOpen.value = true;
    });
    unlistenSettingsUpdated = await listenEvent<AppSettings>('sniplet://settings-updated', (updated) => {
      if (updated) {
        applySettingsSnapshot(updated);
      }
      void refreshLifecycle();
      void refreshHistory(true);
    });
    unlistenHistoryUpdated = await listenEvent<void>('sniplet://history-updated', () => {
      void refreshHistory(true);
    });
  } catch {
    // Running outside Tauri host
  }
  void syncWindowMaximizedState();
  void refreshSettings();
  void refreshLifecycle();
  void refreshHistory(true);
});

onBeforeUnmount(() => {
  window.removeEventListener('focus', onWindowFocus);
  window.removeEventListener('resize', onWindowResize);
  window.removeEventListener('keydown', onWindowKeydown);
  if (toastTimer) clearTimeout(toastTimer);
  if (unlistenOpenSettings) {
    unlistenOpenSettings();
    unlistenOpenSettings = null;
  }
  if (unlistenSettingsUpdated) {
    unlistenSettingsUpdated();
    unlistenSettingsUpdated = null;
  }
  if (unlistenHistoryUpdated) {
    unlistenHistoryUpdated();
    unlistenHistoryUpdated = null;
  }
});
</script>

<template>
  <div class="app-shell">
    <header class="topbar liquid-glass" data-tauri-drag-region @pointerdown="onTitlebarPointerDown">
      <div class="topbar-row-primary" data-tauri-drag-region>
        <div class="topbar-main" data-tauri-drag-region>
          <div class="brand" data-tauri-drag-region>
            <div class="brand-mark" data-tauri-drag-region>
              <img
                class="brand-mark-img"
                :src="snipletIconUrl"
                alt="Sniplet"
                draggable="false"
                data-tauri-drag-region
              />
            </div>
            <div class="brand-title" data-tauri-drag-region>Sniplet</div>
          </div>

          <span class="topbar-divider topbar-brand-divider" aria-hidden="true" data-tauri-drag-region />

          <div class="topbar-context-slot" data-tauri-drag-region>
            <div
              v-if="isMultiSelectMode"
              id="batch-action-bar"
              class="batch-action-bar no-drag"
              role="toolbar"
              aria-label="批量操作栏"
            >
              <button
                id="btn-batch-select-all"
                class="btn btn-sm btn-ghost batch-bar-btn"
                type="button"
                :disabled="batchBusy || entries.length === 0"
                @click="toggleAllSelection"
              >
                {{ isAllSelected ? '取消全选' : '全选' }}
              </button>
              <span id="batch-selected-count" class="batch-count-label">
                已选 {{ selectedCount }} 项
              </span>
              <button
                id="btn-batch-copy"
                class="btn btn-sm btn-primary btn-pill"
                type="button"
                title="批量复制选中截图"
                :disabled="selectedCount === 0 || batchBusy"
                @click="handleBatchCopy"
              >
                <AppleIcon name="copy" :size="13" />
                <span class="batch-btn-label">批量复制</span>
              </button>
              <button
                id="btn-batch-delete"
                class="btn btn-sm btn-danger btn-pill"
                type="button"
                title="批量删除选中截图"
                :disabled="selectedCount === 0 || batchBusy"
                @click="openBatchDeleteModal"
              >
                <AppleIcon name="trash" :size="13" />
                <span class="batch-btn-label">批量删除</span>
              </button>
              <button
                id="btn-batch-cancel"
                class="btn btn-sm btn-ghost batch-bar-btn"
                type="button"
                :disabled="batchBusy"
                @click="exitSelectionMode"
              >
                完成
              </button>
            </div>

            <div
              v-else
              id="topbar-status-strip"
              class="topbar-status-strip no-drag"
              aria-label="截图开关与状态"
            >
              <label
                id="toggle-hide-main-label"
                class="quick-toggle-pill"
                :class="{ active: hideMainOnCapture, busy: updatingHideMain }"
                title="开启后，触发截图时自动隐藏主窗口；关闭则保留主窗口在画面中"
              >
                <input
                  id="toggle-hide-main-on-capture"
                  type="checkbox"
                  class="quick-toggle-input"
                  :checked="hideMainOnCapture"
                  :disabled="updatingHideMain"
                  @change="handleToggleHideMain"
                />
                <span class="quick-toggle-track" aria-hidden="true">
                  <span class="quick-toggle-thumb" />
                </span>
                <AppleIcon class="quick-toggle-icon" :name="hideMainOnCapture ? 'eye-off' : 'eye'" :size="13" />
                <span class="quick-toggle-text">截图时隐藏本窗口</span>
              </label>

              <div class="status-pills">
                <span
                  id="history-count-pill"
                  class="pill history-count-pill"
                  :title="`历史截图数量：${totalCount} / ${historyMaxItems}`"
                >
                  {{ totalCount }} / {{ historyMaxItems }}
                </span>
                <span
                  id="system-status-pill"
                  :class="unifiedStatusClass"
                  role="status"
                  :title="unifiedStatusPill.title"
                  :aria-label="unifiedStatusPill.title"
                >
                  <span class="pill-dot" aria-hidden="true" />
                  <span class="status-pill-text">{{ unifiedStatusPill.text }}</span>
                </span>
              </div>
            </div>
          </div>

          <div class="topbar-drag-spacer" data-tauri-drag-region aria-hidden="true" />

          <div class="action-bar no-drag">
            <button
              id="btn-batch-select"
              class="btn btn-sm btn-pill batch-toggle-btn"
              :class="{ active: isMultiSelectMode }"
              type="button"
              :disabled="entries.length === 0 || batchBusy"
              :aria-pressed="isMultiSelectMode"
              title="切换批量选择模式"
              @click="toggleSelectionMode"
            >
              <AppleIcon name="check" :size="13" />
              <span class="batch-toggle-label">批量选择</span>
            </button>

            <span class="topbar-divider" aria-hidden="true" />

            <button
              id="btn-theme-cycle"
              class="btn btn-icon btn-ghost"
              type="button"
              :disabled="updatingTheme"
              :title="`外观主题：${currentThemeLabel}（点击切换）`"
              :aria-label="`切换外观主题，当前为${currentThemeLabel}`"
              @click="handleCycleTheme"
            >
              <AppleIcon :name="currentThemeIcon" :size="16" />
            </button>
            <button
              id="btn-refresh-history"
              class="btn btn-icon btn-ghost"
              type="button"
              title="刷新历史记录"
              aria-label="刷新历史记录"
              @click="refreshHistory(true)"
            >
              <AppleIcon name="refresh" :size="16" />
            </button>
            <button
              id="btn-open-settings"
              class="btn btn-icon btn-ghost"
              type="button"
              title="偏好设置"
              aria-label="偏好设置"
              @click="settingsOpen = true"
            >
              <AppleIcon name="settings" :size="16" />
            </button>
            <button
              id="btn-exit-app"
              class="btn btn-icon btn-ghost"
              type="button"
              title="彻底退出 Sniplet"
              aria-label="退出应用"
              @click="handleExit"
            >
              <AppleIcon name="power" :size="15" />
            </button>
          </div>
        </div>

        <div class="window-controls no-drag" role="group" aria-label="窗口控制">
          <button
            id="btn-win-minimize"
            class="win-ctrl-btn"
            type="button"
            title="最小化"
            aria-label="最小化"
            @click="handleMinimizeWindow"
          >
            <AppleIcon name="minimize" :size="13" />
          </button>
          <button
            id="btn-win-maximize"
            class="win-ctrl-btn"
            type="button"
            :title="isWindowMaximized ? '还原窗口' : '最大化'"
            :aria-label="isWindowMaximized ? '还原窗口' : '最大化'"
            @click="handleToggleMaximize"
          >
            <AppleIcon :name="isWindowMaximized ? 'restore' : 'maximize'" :size="13" />
          </button>
          <button
            id="btn-win-hide"
            class="win-ctrl-btn win-ctrl-close"
            type="button"
            title="隐藏到托盘（继续后台运行）"
            aria-label="隐藏到托盘"
            @click="handleHideToTray"
          >
            <AppleIcon name="close" :size="13" />
          </button>
        </div>
      </div>
    </header>

    <main class="history-grid-wrap">
      <div id="history-grid" class="history-grid" :class="{ 'is-selecting': isMultiSelectMode }">
        <article
          v-for="entry in entries"
          :key="entry.id"
          class="history-card"
          :class="{
            'is-selected': isSelected(entry.id),
            'is-selecting': isMultiSelectMode,
          }"
          :data-id="entry.id"
          @click="handleCardClick(entry.id, $event)"
        >
          <div
            class="history-thumb-box"
            role="button"
            tabindex="0"
            :title="
              isMultiSelectMode
                ? isSelected(entry.id)
                  ? '点击取消选中（支持 Shift 区间选择）'
                  : '点击选中（支持 Shift 区间选择）'
                : `点击在独立窗口预览原图 (${entry.width} × ${entry.height})`
            "
            @click="handleThumbClick(entry.id)"
            @keydown.enter="handleThumbKeyActivate(entry.id, $event)"
            @keydown.space.prevent="handleThumbKeyActivate(entry.id, $event)"
          >
            <button
              type="button"
              class="card-select-checkbox"
              :class="{ checked: isSelected(entry.id) }"
              role="checkbox"
              :aria-checked="isSelected(entry.id)"
              :aria-label="isSelected(entry.id) ? '取消选择该截图' : '选择该截图'"
              :title="isSelected(entry.id) ? '取消选择' : '选择（Shift 可多选）'"
              @click.stop="handleCardCheckboxClick(entry.id, $event)"
            >
              <AppleIcon v-if="isSelected(entry.id)" name="check" :size="12" :stroke-width="2.5" />
            </button>
            <img
              class="history-thumb"
              :src="thumbMap[entry.id] || ''"
              :alt="`截图 ${entry.width}x${entry.height}`"
            />
            <span
              v-if="!isMultiSelectMode"
              class="history-thumb-hover-tag liquid-glass"
              aria-hidden="true"
            >
              <AppleIcon name="zoom-in" :size="12" />
              独立预览
            </span>
          </div>
          <div class="history-meta">
            <span>{{ entry.width }} × {{ entry.height }}</span>
            <span>{{ formatTimestamp(entry.created_at_ms) }}</span>
          </div>
          <div class="history-actions" :class="{ 'is-dimmed': isMultiSelectMode }">
            <div class="history-actions-primary">
              <button
                type="button"
                class="card-action-btn primary"
                title="复制到剪贴板"
                :disabled="isMultiSelectMode"
                @click.stop="handleCopyItem(entry.id)"
              >
                <AppleIcon name="copy" :size="13" />
                <span>复制</span>
              </button>
              <button
                type="button"
                class="card-action-btn"
                title="在独立窗口中标注"
                :disabled="isMultiSelectMode"
                @click.stop="handleOpenEditor(entry.id)"
              >
                <AppleIcon name="brush" :size="13" />
                <span>标注</span>
              </button>
            </div>
            <div class="history-actions-secondary">
              <button
                type="button"
                class="card-action-btn icon-only"
                title="保存到文件"
                aria-label="保存"
                :disabled="isMultiSelectMode"
                @click.stop="handleSaveItem(entry.id)"
              >
                <AppleIcon name="save" :size="14" />
              </button>
              <button
                type="button"
                class="card-action-btn icon-only"
                title="置顶贴图"
                aria-label="贴图"
                :disabled="isMultiSelectMode"
                @click.stop="handlePinItem(entry.id)"
              >
                <AppleIcon name="pin" :size="14" />
              </button>
              <button
                type="button"
                class="card-action-btn icon-only danger"
                title="删除记录"
                aria-label="删除"
                :disabled="isMultiSelectMode"
                @click.stop="handleDeleteItem(entry.id)"
              >
                <AppleIcon name="trash" :size="14" />
              </button>
            </div>
          </div>
        </article>
      </div>

      <div id="history-empty" class="empty-state" :class="{ hidden: entries.length > 0 }">
        <div class="empty-state-icon" aria-hidden="true">
          <AppleIcon name="crop" :size="24" />
        </div>
        <div class="empty-state-title">暂无截图记录</div>
        <div class="brand-sub">
          按 {{ shortcutDisplayText }} 开始截图，完成复制、保存或贴图后将自动收录于此。
        </div>
      </div>
    </main>
  </div>

  <div
    v-if="batchDeleteModalOpen"
    class="batch-modal-backdrop"
    @click.self="closeBatchDeleteModal"
  >
    <div
      id="batch-delete-modal"
      class="batch-modal liquid-glass-elevated"
      role="dialog"
      aria-modal="true"
      aria-labelledby="batch-delete-modal-title"
    >
      <div class="batch-modal-icon" aria-hidden="true">
        <AppleIcon name="trash" :size="22" />
      </div>
      <h2 id="batch-delete-modal-title" class="batch-modal-title">
        确认删除选中的 {{ selectedCount }} 张截图？
      </h2>
      <p class="batch-modal-subtitle">
        删除后将从历史记录和本地缓存中永久移除，无法恢复。
      </p>
      <div class="batch-modal-actions">
        <button
          id="btn-batch-delete-cancel"
          type="button"
          class="btn batch-modal-btn"
          :disabled="batchBusy"
          @click="closeBatchDeleteModal"
        >
          取消
        </button>
        <button
          id="btn-batch-delete-confirm"
          type="button"
          class="btn batch-modal-btn batch-modal-btn-danger"
          :disabled="batchBusy"
          @click="confirmBatchDelete"
        >
          删除 {{ selectedCount }} 张
        </button>
      </div>
    </div>
  </div>

  <SettingsPanel
    :open="settingsOpen"
    @close="settingsOpen = false"
    @saved="onSettingsSaved"
  />

  <div
    id="toast"
    class="toast liquid-glass-elevated"
    :class="{ visible: toastVisible }"
    role="status"
    aria-live="polite"
  >
    {{ toastMessage }}
  </div>
</template>

<style scoped>
/* ---------- Batch Action Bar in Topbar ---------- */
.batch-action-bar {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 2px 5px;
  border-radius: var(--radius-pill);
  background: var(--segment-bg);
  border: 1px solid var(--color-border);
  max-width: 100%;
  flex-wrap: nowrap;
  white-space: nowrap;
  animation: batch-bar-in 160ms var(--ease-apple);
}

@keyframes batch-bar-in {
  from {
    opacity: 0;
    transform: translateY(-2px) scale(0.985);
  }
  to {
    opacity: 1;
    transform: translateY(0) scale(1);
  }
}

@media (prefers-reduced-motion: reduce) {
  .batch-action-bar {
    animation: none;
  }
}

.batch-bar-btn {
  border-radius: var(--radius-pill);
  color: var(--color-ink-primary);
}

.batch-count-label {
  padding: 0 6px;
  font-size: 12px;
  font-weight: 600;
  color: var(--color-ink-primary);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.batch-toggle-btn {
  height: 30px;
  padding: 0 11px;
  font-size: 12px;
}

:global(.dark) .batch-toggle-btn.active,
:global([data-theme='dark']) .batch-toggle-btn.active {
  background: #2c2c2e;
  border-color: rgba(255, 255, 255, 0.24);
  color: #ffffff;
}

:global(.dark) .batch-toggle-btn.active:hover:not(:disabled),
:global([data-theme='dark']) .batch-toggle-btn.active:hover:not(:disabled) {
  background: #3a3a3c;
  border-color: rgba(255, 255, 255, 0.34);
  color: #ffffff;
}

/* ---------- Card Multi-Select Checkbox & Selected Highlight ---------- */
.card-select-checkbox {
  position: absolute;
  top: 8px;
  left: 8px;
  z-index: 3;
  width: 24px;
  height: 24px;
  padding: 0;
  border-radius: 50%;
  border: 1.5px solid var(--color-border-strong);
  background: var(--glass-bg-elevated);
  backdrop-filter: blur(12px) saturate(160%);
  -webkit-backdrop-filter: blur(12px) saturate(160%);
  color: #ffffff;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  opacity: 0;
  transform: scale(0.9);
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.14);
  transition:
    opacity var(--duration-ui) var(--ease-apple),
    transform var(--duration-ui) var(--ease-apple),
    background-color var(--duration-ui) var(--ease-apple),
    border-color var(--duration-ui) var(--ease-apple),
    box-shadow var(--duration-ui) var(--ease-apple);
}

.history-card:hover .card-select-checkbox,
.card-select-checkbox:focus-visible,
.history-card.is-selected .card-select-checkbox,
.history-grid.is-selecting .card-select-checkbox {
  opacity: 1;
  transform: scale(1);
}

.card-select-checkbox:hover {
  border-color: var(--color-apple-blue);
  transform: scale(1.06);
}

.card-select-checkbox:active {
  transform: scale(0.94);
}

.card-select-checkbox:focus-visible {
  outline: 2px solid var(--color-apple-blue);
  outline-offset: 2px;
}

.card-select-checkbox.checked {
  background: var(--color-apple-blue);
  border-color: var(--color-apple-blue);
  box-shadow: 0 2px 8px rgba(0, 102, 204, 0.35);
}

.history-card.is-selecting {
  cursor: pointer;
}

.history-card.is-selecting .history-thumb-box {
  cursor: pointer;
}

.history-card.is-selected {
  border-color: var(--color-apple-blue);
  box-shadow: 0 0 0 2px var(--color-apple-blue);
  background: var(--color-surface);
  background-image: linear-gradient(var(--color-apple-blue-soft), var(--color-apple-blue-soft));
}

.history-card.is-selected:hover {
  border-color: var(--color-apple-blue);
}

.history-card.is-selected .history-thumb-box::after {
  content: '';
  position: absolute;
  inset: 0;
  background: var(--color-apple-blue-soft);
  opacity: 0.45;
  pointer-events: none;
}

.history-actions.is-dimmed {
  opacity: 0.42;
  pointer-events: none;
  transition: opacity var(--duration-ui) var(--ease-apple);
}

.history-actions.is-dimmed .card-action-btn:disabled {
  cursor: pointer;
}

/* ---------- Batch Delete Confirmation Modal (Apple Liquid Glass) ---------- */
.batch-modal-backdrop {
  position: fixed;
  inset: 0;
  z-index: 9200;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;
  background: var(--scrim-bg);
  backdrop-filter: blur(6px);
  -webkit-backdrop-filter: blur(6px);
  animation: batch-backdrop-in 160ms var(--ease-apple);
}

@keyframes batch-backdrop-in {
  from {
    opacity: 0;
  }
  to {
    opacity: 1;
  }
}

.batch-modal {
  width: min(360px, calc(100vw - 40px));
  padding: 24px 22px 20px;
  border-radius: var(--radius-modal);
  box-shadow: var(--shadow-modal);
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  animation: batch-modal-in 200ms var(--ease-apple);
}

@keyframes batch-modal-in {
  from {
    opacity: 0;
    transform: scale(0.95) translateY(6px);
  }
  to {
    opacity: 1;
    transform: scale(1) translateY(0);
  }
}

.batch-modal-icon {
  width: 48px;
  height: 48px;
  border-radius: 14px;
  background: var(--color-danger-soft);
  color: var(--color-danger);
  display: grid;
  place-items: center;
  margin-bottom: 14px;
}

.batch-modal-title {
  margin: 0 0 8px;
  font-family: var(--font-display);
  font-size: 16px;
  font-weight: 600;
  line-height: 1.35;
  letter-spacing: -0.015em;
  color: var(--color-ink-primary);
}

.batch-modal-subtitle {
  margin: 0 0 20px;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--color-ink-secondary);
}

.batch-modal-actions {
  width: 100%;
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

.batch-modal-btn {
  height: 36px;
  border-radius: var(--radius-control);
  font-size: 13px;
  font-weight: 500;
}

.batch-modal-btn-danger {
  background: var(--color-danger);
  border-color: transparent;
  color: #ffffff;
}

.batch-modal-btn-danger:hover:not(:disabled) {
  background: var(--color-danger);
  border-color: transparent;
  filter: brightness(1.08);
  color: #ffffff;
}
</style>
