<script lang="ts">
import type { IconName, ThemeMode } from '../types/sniplet';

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
</script>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import AppleIcon from '../components/AppleIcon.vue';
import SettingsPanel from '../components/SettingsPanel.vue';
import { formatSourceLabel, formatTimestamp } from '../lib/history-model';
import { createDefaultSettings, normalizeThemeMode } from '../lib/settings-model';
import { applyThemeMode, nextThemeMode, useTheme } from '../lib/theme';
import {
  copyHistoryItem,
  deleteHistoryItem,
  exitApp,
  getCurrentWindowHandle,
  getHistoryThumbnailDataUrl,
  getLifecycleState,
  getSettings,
  listenEvent,
  listHistory,
  openHistoryEditorWindow,
  openHistoryPreviewWindow,
  openScrollCaptureMode,
  pinHistoryItem,
  saveHistoryItem,
  triggerFullscreenCapture,
  triggerRegionCapture,
  updateSettings,
} from '../lib/tauri-bridge';
import type {
  AppSettings,
  HistoryEntry,
  HistorySource,
  LifecycleStatus,
  TauriErrorLike,
  UpdateSettingsResponse,
} from '../types/sniplet';

const FILTER_TABS: Array<{ source: HistorySource; label: string }> = [
  { source: 'all', label: '全部' },
  { source: 'region', label: '区域' },
  { source: 'window', label: '窗口' },
  { source: 'fullscreen', label: '全屏' },
  { source: 'scroll', label: '滚动' },
];

const { themeMode } = useTheme();

const entries = ref<HistoryEntry[]>([]);
const activeSource = ref<HistorySource>('all');
const thumbMap = reactive<Record<string, string>>({});

const lifecycle = ref<LifecycleStatus | null>(null);
const settingsOpen = ref(false);
const currentSettings = ref<AppSettings | null>(null);
const activeRegionShortcut = ref('F1');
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

const filteredEntries = computed(() => {
  if (!activeSource.value || activeSource.value === 'all') {
    return entries.value;
  }
  return entries.value.filter((item) => item.source === activeSource.value);
});

const totalCount = computed(() => entries.value.length);

const shortcutDisplayText = computed(() => activeRegionShortcut.value || '未绑定');

const currentThemeIcon = computed(() => getThemeModeIcon(themeMode.value));
const currentThemeLabel = computed(() => formatThemeModeLabel(themeMode.value));

const trayStatusText = computed(() => {
  if (!lifecycle.value) return '托盘检测中';
  return lifecycle.value.tray_created ? '托盘已就绪' : '托盘未就绪';
});

const trayStatusClass = computed(() => {
  if (!lifecycle.value) return 'pill';
  return `pill ${lifecycle.value.tray_created ? 'ok' : 'warn'}`;
});

const hotkeyStatusText = computed(() => {
  if (!lifecycle.value) return '快捷键检测中';
  const shortcut = activeRegionShortcut.value;
  if (!shortcut) {
    return '快捷键未绑定';
  }
  if (lifecycle.value.hotkey_registered) {
    return lifecycle.value.hotkey_error ? '备选快捷键已注册' : `${shortcut} 已就绪`;
  }
  return `${shortcut} 未注册`;
});

const hotkeyStatusClass = computed(() => {
  if (!lifecycle.value) return 'pill';
  if (!activeRegionShortcut.value) return 'pill';
  return `pill ${lifecycle.value.hotkey_registered ? 'ok' : 'warn'}`;
});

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

async function refreshLifecycle() {
  try {
    lifecycle.value = await getLifecycleState();
  } catch {
    // Running outside Tauri host
  }
}

async function handleRegionCapture() {
  try {
    await triggerRegionCapture();
  } catch (err) {
    showToast(`截图失败: ${formatError(err)}`);
  }
}

async function handleFullscreenCapture() {
  try {
    await triggerFullscreenCapture();
  } catch (err) {
    showToast(`全屏截图失败: ${formatError(err)}`);
  }
}

async function handleScrollCapture() {
  try {
    await openScrollCaptureMode();
  } catch (err) {
    showToast(`启动滚动截图失败: ${formatError(err)}`);
  }
}

async function handleExit() {
  try {
    await exitApp();
  } catch (err) {
    showToast(`退出失败: ${formatError(err)}`);
  }
}

async function handleOpenPreview(id: string) {
  try {
    await openHistoryPreviewWindow(id);
  } catch (err) {
    showToast(`打开预览窗口失败: ${formatError(err)}`);
  }
}

async function handleOpenEditor(id: string) {
  try {
    await openHistoryEditorWindow(id);
  } catch (err) {
    showToast(`打开标注编辑器失败: ${formatError(err)}`);
  }
}

async function handleCopyItem(id: string) {
  try {
    await copyHistoryItem(id);
    showToast('已复制到剪贴板');
  } catch (err) {
    showToast(`复制失败: ${formatError(err)}`);
  }
}

async function handleSaveItem(id: string) {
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
  try {
    await pinHistoryItem(id);
    showToast('已创建置顶贴图');
  } catch (err) {
    showToast(`贴图失败: ${formatError(err)}`);
  }
}

async function handleDeleteItem(id: string) {
  try {
    await deleteHistoryItem(id);
    delete thumbMap[id];
    entries.value = entries.value.filter((item) => item.id !== id);
    showToast('已删除记录');
  } catch (err) {
    showToast(`删除失败: ${formatError(err)}`);
  }
}

onMounted(async () => {
  window.addEventListener('focus', onWindowFocus);
  window.addEventListener('resize', onWindowResize);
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
            <div class="brand-mark" data-tauri-drag-region>S</div>
            <div class="brand-text" data-tauri-drag-region>
              <div class="brand-title" data-tauri-drag-region>Sniplet</div>
              <div class="brand-sub" data-tauri-drag-region>
                {{ shortcutDisplayText }} · 历史图库
              </div>
            </div>
          </div>

          <div
            id="history-filters"
            class="segmented-control no-drag"
            role="tablist"
            aria-label="截图来源筛选"
          >
            <button
              v-for="tab in FILTER_TABS"
              :key="tab.source"
              class="filter-tab"
              :class="{ active: activeSource === tab.source }"
              :data-source="tab.source"
              role="tab"
              :aria-selected="activeSource === tab.source"
              type="button"
              @click="activeSource = tab.source"
            >
              {{ tab.label }}
            </button>
          </div>

          <div class="action-bar no-drag">
            <button
              id="btn-capture-region"
              class="btn btn-primary btn-pill"
              type="button"
              :title="`区域或窗口截图 (${shortcutDisplayText})`"
              @click="handleRegionCapture"
            >
              <AppleIcon name="crop" :size="15" />
              <span>区域截图</span>
            </button>
            <button
              id="btn-capture-fullscreen"
              class="btn"
              type="button"
              title="截取当前屏幕"
              @click="handleFullscreenCapture"
            >
              <AppleIcon name="fullscreen" :size="15" />
              <span>全屏</span>
            </button>
            <button
              id="btn-capture-scroll"
              class="btn"
              type="button"
              title="滚动长截图"
              @click="handleScrollCapture"
            >
              <AppleIcon name="scroll" :size="15" />
              <span>滚动</span>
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

      <div class="subbar no-drag">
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
          <AppleIcon :name="hideMainOnCapture ? 'eye-off' : 'eye'" :size="13" />
          <span class="quick-toggle-text">截图时隐藏本窗口</span>
        </label>

        <div class="subbar-right">
          <div class="status-pills">
            <span id="history-count-pill" class="pill">{{ totalCount }} / {{ historyMaxItems }}</span>
            <span id="tray-status-pill" :class="trayStatusClass">
              <span class="pill-dot" aria-hidden="true" />
              {{ trayStatusText }}
            </span>
            <span id="hotkey-status-pill" :class="hotkeyStatusClass">
              <span class="pill-dot" aria-hidden="true" />
              {{ hotkeyStatusText }}
            </span>
          </div>
        </div>
      </div>
    </header>

    <main class="history-grid-wrap">
      <div id="history-grid" class="history-grid">
        <article
          v-for="entry in filteredEntries"
          :key="entry.id"
          class="history-card"
          :data-id="entry.id"
        >
          <div
            class="history-thumb-box"
            role="button"
            tabindex="0"
            :title="`点击在独立窗口预览原图 (${entry.width} × ${entry.height})`"
            @click="handleOpenPreview(entry.id)"
            @keydown.enter="handleOpenPreview(entry.id)"
            @keydown.space.prevent="handleOpenPreview(entry.id)"
          >
            <span class="history-source-badge liquid-glass">
              {{ formatSourceLabel(entry.source) }}
            </span>
            <img
              class="history-thumb"
              :src="thumbMap[entry.id] || ''"
              :alt="`截图 ${entry.width}x${entry.height}`"
            />
            <span class="history-thumb-hover-tag liquid-glass" aria-hidden="true">
              <AppleIcon name="zoom-in" :size="12" />
              独立预览
            </span>
          </div>
          <div class="history-meta">
            <span>{{ entry.width }} × {{ entry.height }}</span>
            <span>{{ formatTimestamp(entry.created_at_ms) }}</span>
          </div>
          <div class="history-actions">
            <div class="history-actions-primary">
              <button
                type="button"
                class="card-action-btn primary"
                title="复制到剪贴板"
                @click="handleCopyItem(entry.id)"
              >
                <AppleIcon name="copy" :size="13" />
                <span>复制</span>
              </button>
              <button
                type="button"
                class="card-action-btn"
                title="在独立窗口中标注"
                @click="handleOpenEditor(entry.id)"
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
                @click="handleSaveItem(entry.id)"
              >
                <AppleIcon name="save" :size="14" />
              </button>
              <button
                type="button"
                class="card-action-btn icon-only"
                title="置顶贴图"
                aria-label="贴图"
                @click="handlePinItem(entry.id)"
              >
                <AppleIcon name="pin" :size="14" />
              </button>
              <button
                type="button"
                class="card-action-btn icon-only danger"
                title="删除记录"
                aria-label="删除"
                @click="handleDeleteItem(entry.id)"
              >
                <AppleIcon name="trash" :size="14" />
              </button>
            </div>
          </div>
        </article>
      </div>

      <div id="history-empty" class="empty-state" :class="{ hidden: filteredEntries.length > 0 }">
        <div class="empty-state-icon" aria-hidden="true">
          <AppleIcon name="crop" :size="24" />
        </div>
        <div class="empty-state-title">暂无截图记录</div>
        <div class="brand-sub">
          按 {{ shortcutDisplayText }} 或点击上方「区域截图」开始，完成复制、保存或贴图后将自动收录于此。
        </div>
      </div>
    </main>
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
