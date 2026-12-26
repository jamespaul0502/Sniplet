<script lang="ts">
import type { HistoryEntry } from '../types/sniplet';

export const LIGHTBOX_MIN_ZOOM = 0.1;
export const LIGHTBOX_MAX_ZOOM = 8;
export const LIGHTBOX_ZOOM_STEP = 1.25;

export function clampLightboxZoom(scale: number): number {
  if (!Number.isFinite(scale) || scale <= 0) return 1;
  const clamped = Math.min(LIGHTBOX_MAX_ZOOM, Math.max(LIGHTBOX_MIN_ZOOM, scale));
  return Math.round(clamped * 100) / 100;
}

export function stepLightboxZoom(
  current: number,
  direction: 'in' | 'out',
  factor = LIGHTBOX_ZOOM_STEP,
): number {
  const safeCurrent = Number.isFinite(current) && current > 0 ? current : 1;
  const next = direction === 'in' ? safeCurrent * factor : safeCurrent / factor;
  return clampLightboxZoom(next);
}

export function resolveAdjacentPreviewId(
  entries: readonly HistoryEntry[],
  currentId: string | null,
  delta: -1 | 1,
): string | null {
  if (!currentId || entries.length === 0) return null;
  const idx = entries.findIndex((item) => item.id === currentId);
  if (idx < 0) return null;
  const nextIdx = idx + delta;
  if (nextIdx < 0 || nextIdx >= entries.length) return null;
  return entries[nextIdx].id;
}

export function resolvePreviewIdAfterDelete(
  entries: readonly HistoryEntry[],
  deletedId: string,
): string | null {
  const idx = entries.findIndex((item) => item.id === deletedId);
  if (idx < 0 || entries.length <= 1) return null;
  if (idx + 1 < entries.length) {
    return entries[idx + 1].id;
  }
  return entries[idx - 1].id;
}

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
</script>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import AnnotationCanvas from '../components/AnnotationCanvas.vue';
import SettingsPanel from '../components/SettingsPanel.vue';
import { formatSourceLabel, formatTimestamp } from '../lib/history-model';
import { createDefaultSettings } from '../lib/settings-model';
import {
  copyHistoryItem,
  deleteHistoryItem,
  exitApp,
  exportHistoryAnnotated,
  getCurrentWindowHandle,
  getHistoryImageDataUrl,
  getHistoryThumbnailDataUrl,
  getLifecycleState,
  getSettings,
  listenEvent,
  listHistory,
  openScrollCaptureMode,
  pinHistoryItem,
  saveHistoryItem,
  triggerFullscreenCapture,
  triggerRegionCapture,
  updateSettings,
} from '../lib/tauri-bridge';
import type {
  AppSettings,
  BackendAnnotationOp,
  ExportFormat,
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

const MAX_FULL_IMAGE_CACHE = 6;

const entries = ref<HistoryEntry[]>([]);
const activeSource = ref<HistorySource>('all');
const thumbMap = reactive<Record<string, string>>({});
const fullImageMap = reactive<Record<string, string>>({});
const fullImageOrder: string[] = [];

const lifecycle = ref<LifecycleStatus | null>(null);
const settingsOpen = ref(false);
const currentSettings = ref<AppSettings | null>(null);
const activeRegionShortcut = ref('F1');
const historyMaxItems = ref(50);
const hideMainOnCapture = ref(true);
const defaultExportFormat = ref<ExportFormat>('png');
const updatingHideMain = ref(false);
const isWindowMaximized = ref(false);

const toastMessage = ref('');
const toastVisible = ref(false);
let toastTimer: ReturnType<typeof setTimeout> | null = null;
let isRefreshing = false;
let lastRefreshAt = 0;
let thumbGeneration = 0;
let unlistenOpenSettings: (() => void) | null = null;
let unlistenSettingsUpdated: (() => void) | null = null;

// Lightbox preview state
const previewId = ref<string | null>(null);
const previewLoading = ref(false);
const previewZoomMode = ref<'fit' | 'custom'>('fit');
const previewZoom = ref(1);
const previewPanX = ref(0);
const previewPanY = ref(0);
const previewIsPanning = ref(false);
const previewImgRef = ref<HTMLImageElement | null>(null);
let previewLoadGen = 0;
let panStartX = 0;
let panStartY = 0;
let panOriginX = 0;
let panOriginY = 0;
let panMoved = false;

// In-window modal annotator state
const annotatingEntry = ref<HistoryEntry | null>(null);
const annotatorImageUrl = ref('');
const annotatorLoading = ref(false);
const annotatorBusy = ref(false);
const annotatorError = ref('');
let annotatorLoadGen = 0;

const filteredEntries = computed(() => {
  if (!activeSource.value || activeSource.value === 'all') {
    return entries.value;
  }
  return entries.value.filter((item) => item.source === activeSource.value);
});

const totalCount = computed(() => entries.value.length);

const shortcutDisplayText = computed(() => activeRegionShortcut.value || '未绑定');

const trayStatusText = computed(() => {
  if (!lifecycle.value) return '托盘检测中...';
  return lifecycle.value.tray_created ? '系统托盘已就绪' : '托盘未就绪';
});

const trayStatusClass = computed(() => {
  if (!lifecycle.value) return 'pill';
  return `pill ${lifecycle.value.tray_created ? 'ok' : 'warn'}`;
});

const hotkeyStatusText = computed(() => {
  if (!lifecycle.value) return '快捷键检测中...';
  const shortcut = activeRegionShortcut.value;
  if (!shortcut) {
    return '快捷键未绑定';
  }
  if (lifecycle.value.hotkey_registered) {
    return lifecycle.value.hotkey_error
      ? '快捷键(备选)已注册'
      : `快捷键 ${shortcut} 已注册`;
  }
  return `快捷键 ${shortcut} 未注册`;
});

const hotkeyStatusClass = computed(() => {
  if (!lifecycle.value) return 'pill';
  if (!activeRegionShortcut.value) return 'pill';
  return `pill ${lifecycle.value.hotkey_registered ? 'ok' : 'warn'}`;
});

// Lightbox computed properties
const previewEntry = computed<HistoryEntry | null>(() => {
  if (!previewId.value) return null;
  return (
    filteredEntries.value.find((item) => item.id === previewId.value) ??
    entries.value.find((item) => item.id === previewId.value) ??
    null
  );
});

const previewIndex = computed(() => {
  if (!previewId.value) return -1;
  return filteredEntries.value.findIndex((item) => item.id === previewId.value);
});

const hasPrevPreview = computed(() => previewIndex.value > 0);
const hasNextPreview = computed(
  () => previewIndex.value >= 0 && previewIndex.value < filteredEntries.value.length - 1,
);

const previewImageSrc = computed(() => {
  if (!previewId.value) return '';
  return fullImageMap[previewId.value] || thumbMap[previewId.value] || '';
});

const previewIsFullResLoaded = computed(() => {
  if (!previewId.value) return false;
  return Boolean(fullImageMap[previewId.value]);
});

const previewZoomLabel = computed(() => {
  if (previewZoomMode.value === 'fit') return '适应';
  return `${Math.round(previewZoom.value * 100)}%`;
});

const previewImageStyle = computed(() => {
  if (previewZoomMode.value === 'fit') {
    return {};
  }
  const entry = previewEntry.value;
  const widthPx = entry ? Math.max(1, Math.round(entry.width * previewZoom.value)) : undefined;
  const heightPx = entry ? Math.max(1, Math.round(entry.height * previewZoom.value)) : undefined;
  return {
    width: widthPx ? `${widthPx}px` : undefined,
    height: heightPx ? `${heightPx}px` : undefined,
    maxWidth: 'none',
    maxHeight: 'none',
    transform: `translate3d(${previewPanX.value}px, ${previewPanY.value}px, 0)`,
  };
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

function cacheFullImage(id: string, url: string) {
  fullImageMap[id] = url;
  const existingIdx = fullImageOrder.indexOf(id);
  if (existingIdx >= 0) {
    fullImageOrder.splice(existingIdx, 1);
  }
  fullImageOrder.push(id);
  while (fullImageOrder.length > MAX_FULL_IMAGE_CACHE) {
    const oldest = fullImageOrder.shift();
    if (oldest && oldest !== previewId.value && oldest !== annotatingEntry.value?.id) {
      delete fullImageMap[oldest];
    }
  }
}

function evictCachedImage(id: string) {
  delete thumbMap[id];
  delete fullImageMap[id];
  const idx = fullImageOrder.indexOf(id);
  if (idx >= 0) {
    fullImageOrder.splice(idx, 1);
  }
}

async function loadThumbnails(list: HistoryEntry[]) {
  const gen = ++thumbGeneration;
  const activeIds = new Set(list.map((e) => e.id));
  for (const cachedId of Object.keys(thumbMap)) {
    if (!activeIds.has(cachedId)) {
      delete thumbMap[cachedId];
    }
  }
  for (const cachedId of Object.keys(fullImageMap)) {
    if (!activeIds.has(cachedId)) {
      delete fullImageMap[cachedId];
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
  if (
    settings.default_export_format === 'png' ||
    settings.default_export_format === 'jpeg' ||
    settings.default_export_format === 'bmp'
  ) {
    defaultExportFormat.value = settings.default_export_format;
  }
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
  const nextPreview =
    previewId.value === id ? resolvePreviewIdAfterDelete(filteredEntries.value, id) : previewId.value;
  try {
    await deleteHistoryItem(id);
    evictCachedImage(id);
    entries.value = entries.value.filter((item) => item.id !== id);
    if (previewId.value === id) {
      if (nextPreview) {
        void openPreview(nextPreview);
      } else {
        closePreview();
      }
    }
    showToast('已删除记录');
  } catch (err) {
    showToast(`删除失败: ${formatError(err)}`);
  }
}

// ---------- Lightbox Preview ----------
function resetPreviewTransform() {
  previewZoomMode.value = 'fit';
  previewZoom.value = 1;
  previewPanX.value = 0;
  previewPanY.value = 0;
  previewIsPanning.value = false;
}

function getEffectiveCurrentZoom(): number {
  if (previewZoomMode.value === 'custom') {
    return previewZoom.value;
  }
  const img = previewImgRef.value;
  const entry = previewEntry.value;
  if (img && entry && entry.width > 0) {
    const renderedWidth = img.getBoundingClientRect().width;
    if (renderedWidth > 0) {
      return clampLightboxZoom(renderedWidth / entry.width);
    }
  }
  return 1;
}

function zoomPreview(direction: 'in' | 'out') {
  const base = getEffectiveCurrentZoom();
  previewZoomMode.value = 'custom';
  previewZoom.value = stepLightboxZoom(base, direction);
}

function setPreviewActualSize() {
  previewZoomMode.value = 'custom';
  previewZoom.value = 1;
  previewPanX.value = 0;
  previewPanY.value = 0;
}

function setPreviewFit() {
  resetPreviewTransform();
}

function togglePreviewFitOrActual() {
  if (previewZoomMode.value === 'fit') {
    setPreviewActualSize();
  } else {
    setPreviewFit();
  }
}

async function openPreview(id: string) {
  previewId.value = id;
  resetPreviewTransform();

  if (fullImageMap[id]) {
    previewLoading.value = false;
    return;
  }

  const gen = ++previewLoadGen;
  previewLoading.value = true;
  try {
    const fullUrl = await getHistoryImageDataUrl(id);
    if (gen === previewLoadGen && previewId.value === id) {
      cacheFullImage(id, fullUrl);
    }
  } catch (err) {
    if (gen === previewLoadGen && previewId.value === id) {
      showToast(`加载原图失败: ${formatError(err)}`);
    }
  } finally {
    if (gen === previewLoadGen) {
      previewLoading.value = false;
    }
  }
}

function closePreview() {
  previewLoadGen++;
  previewId.value = null;
  previewLoading.value = false;
  resetPreviewTransform();
}

function navigatePreview(delta: -1 | 1) {
  const nextId = resolveAdjacentPreviewId(filteredEntries.value, previewId.value, delta);
  if (nextId) {
    void openPreview(nextId);
  }
}

function onLightboxWheel(e: WheelEvent) {
  if (!previewEntry.value) return;
  e.preventDefault();
  if (e.deltaY < 0) {
    zoomPreview('in');
  } else if (e.deltaY > 0) {
    zoomPreview('out');
  }
}

function onLightboxImagePointerDown(e: PointerEvent) {
  if (e.button !== 0 || previewZoomMode.value !== 'custom') return;
  e.preventDefault();
  previewIsPanning.value = true;
  panMoved = false;
  panStartX = e.clientX;
  panStartY = e.clientY;
  panOriginX = previewPanX.value;
  panOriginY = previewPanY.value;
  (e.currentTarget as HTMLElement | null)?.setPointerCapture?.(e.pointerId);
}

function onLightboxImagePointerMove(e: PointerEvent) {
  if (!previewIsPanning.value) return;
  const dx = e.clientX - panStartX;
  const dy = e.clientY - panStartY;
  if (Math.abs(dx) > 3 || Math.abs(dy) > 3) {
    panMoved = true;
  }
  previewPanX.value = panOriginX + dx;
  previewPanY.value = panOriginY + dy;
}

function onLightboxImagePointerUp(e: PointerEvent) {
  if (!previewIsPanning.value) return;
  previewIsPanning.value = false;
  (e.currentTarget as HTMLElement | null)?.releasePointerCapture?.(e.pointerId);
}

function onLightboxStageClick(e: MouseEvent) {
  if (panMoved) {
    panMoved = false;
    return;
  }
  if (e.target === e.currentTarget) {
    closePreview();
  }
}

// ---------- In-Window Modal Annotator ----------
async function openAnnotator(entry: HistoryEntry) {
  if (previewId.value) {
    closePreview();
  }
  annotatingEntry.value = entry;
  annotatorError.value = '';
  annotatorBusy.value = false;

  if (fullImageMap[entry.id]) {
    annotatorImageUrl.value = fullImageMap[entry.id];
    annotatorLoading.value = false;
    return;
  }

  const gen = ++annotatorLoadGen;
  annotatorImageUrl.value = '';
  annotatorLoading.value = true;
  try {
    const fullUrl = await getHistoryImageDataUrl(entry.id);
    if (gen === annotatorLoadGen && annotatingEntry.value?.id === entry.id) {
      cacheFullImage(entry.id, fullUrl);
      annotatorImageUrl.value = fullUrl;
    }
  } catch (err) {
    if (gen === annotatorLoadGen && annotatingEntry.value?.id === entry.id) {
      const msg = formatError(err);
      annotatorError.value = `加载待标注原图失败: ${msg}`;
      showToast(`打开标注失败: ${msg}`);
    }
  } finally {
    if (gen === annotatorLoadGen) {
      annotatorLoading.value = false;
    }
  }
}

function closeAnnotator(force = false) {
  if (annotatorBusy.value && !force) return;
  annotatorLoadGen++;
  annotatingEntry.value = null;
  annotatorImageUrl.value = '';
  annotatorLoading.value = false;
  annotatorBusy.value = false;
  annotatorError.value = '';
}

async function handleAnnotatorExport(
  action: 'copy' | 'save' | 'pin',
  ops: BackendAnnotationOp[],
  format: ExportFormat | null = null,
) {
  const entry = annotatingEntry.value;
  if (!entry || annotatorBusy.value) return;
  annotatorBusy.value = true;
  try {
    const result = await exportHistoryAnnotated(entry.id, ops, action, null, format);
    if (action === 'copy') {
      showToast('已复制标注结果到剪贴板');
    } else if (action === 'pin') {
      showToast('已创建置顶贴图');
    } else if (action === 'save') {
      if (!result) {
        // User cancelled save dialog without throwing
        return;
      }
      showToast(`已保存: ${result}`);
    }
    closeAnnotator(true);
    void refreshHistory(true);
  } catch (err) {
    const e = err as TauriErrorLike | undefined;
    if (action === 'save' && e?.code === 'cancelled') {
      return;
    }
    const label = action === 'copy' ? '复制' : action === 'pin' ? '贴图' : '保存';
    showToast(`${label}标注结果失败: ${formatError(err)}`);
  } finally {
    annotatorBusy.value = false;
  }
}

function handleAnnotatorCopy(ops: BackendAnnotationOp[]) {
  void handleAnnotatorExport('copy', ops, null);
}

function handleAnnotatorSave(ops: BackendAnnotationOp[], format: ExportFormat) {
  void handleAnnotatorExport('save', ops, format);
}

function handleAnnotatorPin(ops: BackendAnnotationOp[]) {
  void handleAnnotatorExport('pin', ops, null);
}

// ---------- Global Keyboard Navigation ----------
function onWindowKeydown(e: KeyboardEvent) {
  if (annotatingEntry.value) {
    // AnnotationCanvas handles Esc when mounted; handle Esc while loading or errored
    if (e.key === 'Escape' && (annotatorLoading.value || Boolean(annotatorError.value))) {
      e.preventDefault();
      closeAnnotator();
    }
    return;
  }

  if (settingsOpen.value) {
    return;
  }

  if (!previewEntry.value) {
    return;
  }

  if (e.key === 'Escape') {
    e.preventDefault();
    closePreview();
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault();
    navigatePreview(-1);
  } else if (e.key === 'ArrowRight') {
    e.preventDefault();
    navigatePreview(1);
  } else if (e.key === '+' || e.key === '=') {
    e.preventDefault();
    zoomPreview('in');
  } else if (e.key === '-') {
    e.preventDefault();
    zoomPreview('out');
  } else if (e.key === '0') {
    e.preventDefault();
    setPreviewFit();
  } else if (e.key === '1') {
    e.preventDefault();
    setPreviewActualSize();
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
});
</script>

<template>
  <div class="app-shell">
    <header class="topbar" data-tauri-drag-region @pointerdown="onTitlebarPointerDown">
      <div class="topbar-main" data-tauri-drag-region>
        <div class="brand" data-tauri-drag-region>
          <div class="brand-mark" data-tauri-drag-region>S</div>
          <div class="brand-text" data-tauri-drag-region>
            <div class="brand-title" data-tauri-drag-region>Sniplet 截图</div>
            <div class="brand-sub" data-tauri-drag-region>
              快捷键 {{ shortcutDisplayText }} · 托盘常驻 · 最多保留 {{ historyMaxItems }} 条历史
            </div>
          </div>
        </div>

        <div class="action-bar no-drag">
          <button id="btn-capture-region" class="btn btn-primary" type="button" @click="handleRegionCapture">
            区域 / 窗口截图
          </button>
          <button id="btn-capture-fullscreen" class="btn" type="button" @click="handleFullscreenCapture">
            全屏截图
          </button>
          <button id="btn-capture-scroll" class="btn" type="button" @click="handleScrollCapture">
            滚动长截图
          </button>
          <button id="btn-refresh-history" class="btn" type="button" @click="refreshHistory(true)">
            刷新
          </button>
          <button id="btn-open-settings" class="btn" type="button" @click="settingsOpen = true">
            设置
          </button>
          <button id="btn-exit-app" class="btn btn-danger" type="button" @click="handleExit">
            退出应用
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
          <svg viewBox="0 0 12 12" width="11" height="11" aria-hidden="true">
            <line x1="2" y1="6" x2="10" y2="6" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" />
          </svg>
        </button>
        <button
          id="btn-win-maximize"
          class="win-ctrl-btn"
          type="button"
          :title="isWindowMaximized ? '还原窗口' : '最大化'"
          :aria-label="isWindowMaximized ? '还原窗口' : '最大化'"
          @click="handleToggleMaximize"
        >
          <svg v-if="!isWindowMaximized" viewBox="0 0 12 12" width="11" height="11" aria-hidden="true">
            <rect x="2.2" y="2.2" width="7.6" height="7.6" rx="1" fill="none" stroke="currentColor" stroke-width="1.3" />
          </svg>
          <svg v-else viewBox="0 0 12 12" width="11" height="11" aria-hidden="true">
            <rect x="2" y="3.8" width="6.2" height="6.2" rx="0.9" fill="none" stroke="currentColor" stroke-width="1.25" />
            <path d="M4.2 3.8V2.6a.8.8 0 0 1 .8-.8h4.4a.8.8 0 0 1 .8.8V7a.8.8 0 0 1-.8.8H8.2" fill="none" stroke="currentColor" stroke-width="1.25" />
          </svg>
        </button>
        <button
          id="btn-win-hide"
          class="win-ctrl-btn win-ctrl-close"
          type="button"
          title="隐藏到托盘（继续后台运行）"
          aria-label="隐藏到托盘"
          @click="handleHideToTray"
        >
          <svg viewBox="0 0 12 12" width="11" height="11" aria-hidden="true">
            <path d="M2.5 2.5L9.5 9.5M9.5 2.5L2.5 9.5" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" />
          </svg>
        </button>
      </div>
    </header>

    <div class="subbar">
      <div id="history-filters" class="filter-tabs" role="tablist" aria-label="截图来源筛选">
        <button
          v-for="tab in FILTER_TABS"
          :key="tab.source"
          class="filter-tab"
          :class="{ active: activeSource === tab.source }"
          :data-source="tab.source"
          type="button"
          @click="activeSource = tab.source"
        >
          {{ tab.label }}
        </button>
      </div>

      <div class="subbar-right">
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
          <span class="quick-toggle-text">截图时隐藏本窗口</span>
        </label>

        <div class="status-pills">
          <span id="history-count-pill" class="pill">{{ totalCount }} / {{ historyMaxItems }}</span>
          <span id="tray-status-pill" :class="trayStatusClass">{{ trayStatusText }}</span>
          <span id="hotkey-status-pill" :class="hotkeyStatusClass">{{ hotkeyStatusText }}</span>
        </div>
      </div>
    </div>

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
            :title="`点击预览原图 (${entry.width} × ${entry.height})`"
            @click="openPreview(entry.id)"
            @keydown.enter="openPreview(entry.id)"
            @keydown.space.prevent="openPreview(entry.id)"
          >
            <span class="history-source-badge">{{ formatSourceLabel(entry.source) }}</span>
            <img
              class="history-thumb"
              :src="thumbMap[entry.id] || ''"
              :alt="`截图 ${entry.width}x${entry.height}`"
            />
            <span class="history-thumb-hover-tag" aria-hidden="true">预览大图</span>
          </div>
          <div class="history-meta">
            <span>{{ entry.width }} × {{ entry.height }}</span>
            <span>{{ formatTimestamp(entry.created_at_ms) }}</span>
          </div>
          <div class="history-actions">
            <button type="button" class="btn btn-sm btn-success" @click="handleCopyItem(entry.id)">
              复制
            </button>
            <button type="button" class="btn btn-sm" @click="handleSaveItem(entry.id)">
              保存
            </button>
            <button type="button" class="btn btn-sm" @click="openAnnotator(entry)">
              标注
            </button>
            <button type="button" class="btn btn-sm" @click="handlePinItem(entry.id)">
              贴图
            </button>
            <button type="button" class="btn btn-sm btn-danger" @click="handleDeleteItem(entry.id)">
              删除
            </button>
          </div>
        </article>
      </div>

      <div id="history-empty" class="empty-state" :class="{ hidden: filteredEntries.length > 0 }">
        <div>暂无截图记录</div>
        <div class="brand-sub">按 {{ shortcutDisplayText }} 或点击上方按钮开始截图，完成复制、保存或贴图后将自动保存至此。</div>
      </div>
    </main>
  </div>

  <!-- Full-size Image Preview Lightbox -->
  <div
    v-if="previewEntry"
    id="history-lightbox"
    class="lightbox-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label="原图预览"
  >
    <header class="lightbox-header">
      <div class="lightbox-meta">
        <span class="pill">{{ formatSourceLabel(previewEntry.source) }}</span>
        <span class="lightbox-meta-item">{{ previewEntry.width }} × {{ previewEntry.height }}</span>
        <span class="lightbox-meta-item">{{ formatTimestamp(previewEntry.created_at_ms) }}</span>
        <span v-if="previewIndex >= 0" class="lightbox-meta-counter">
          {{ previewIndex + 1 }} / {{ filteredEntries.length }}
        </span>
        <span v-if="previewLoading && !previewIsFullResLoaded" class="lightbox-loading-pill">
          正在加载原图...
        </span>
      </div>

      <div class="lightbox-zoom-controls">
        <button
          id="btn-lightbox-zoom-out"
          class="btn btn-sm btn-icon"
          type="button"
          title="缩小 (-)"
          @click="zoomPreview('out')"
        >
          −
        </button>
        <span id="lightbox-zoom-label" class="lightbox-zoom-readout">{{ previewZoomLabel }}</span>
        <button
          id="btn-lightbox-zoom-in"
          class="btn btn-sm btn-icon"
          type="button"
          title="放大 (+)"
          @click="zoomPreview('in')"
        >
          +
        </button>
        <button
          id="btn-lightbox-zoom-actual"
          class="btn btn-sm"
          :class="{ active: previewZoomMode === 'custom' && previewZoom === 1 }"
          type="button"
          title="原始尺寸 (1)"
          @click="setPreviewActualSize"
        >
          1:1
        </button>
        <button
          id="btn-lightbox-zoom-fit"
          class="btn btn-sm"
          :class="{ active: previewZoomMode === 'fit' }"
          type="button"
          title="适应窗口 (0)"
          @click="setPreviewFit"
        >
          适应
        </button>
        <span class="toolbar-sep" />
        <button
          id="btn-lightbox-close"
          class="btn btn-sm"
          type="button"
          title="关闭 (Esc)"
          @click="closePreview"
        >
          关闭
        </button>
      </div>
    </header>

    <div
      class="lightbox-stage"
      :class="{ 'is-zoomed': previewZoomMode === 'custom', 'is-panning': previewIsPanning }"
      @click="onLightboxStageClick"
      @wheel="onLightboxWheel"
    >
      <button
        v-if="hasPrevPreview"
        id="btn-lightbox-prev"
        class="lightbox-nav-btn prev"
        type="button"
        title="上一张 (←)"
        aria-label="上一张"
        @click.stop="navigatePreview(-1)"
      >
        ‹
      </button>

      <img
        ref="previewImgRef"
        id="lightbox-image"
        class="lightbox-image"
        :class="{ 'is-fit': previewZoomMode === 'fit' }"
        :style="previewImageStyle"
        :src="previewImageSrc"
        :alt="`预览 ${previewEntry.width}×${previewEntry.height}`"
        draggable="false"
        @click.stop
        @dblclick.stop="togglePreviewFitOrActual"
        @pointerdown="onLightboxImagePointerDown"
        @pointermove="onLightboxImagePointerMove"
        @pointerup="onLightboxImagePointerUp"
        @pointercancel="onLightboxImagePointerUp"
      />

      <button
        v-if="hasNextPreview"
        id="btn-lightbox-next"
        class="lightbox-nav-btn next"
        type="button"
        title="下一张 (→)"
        aria-label="下一张"
        @click.stop="navigatePreview(1)"
      >
        ›
      </button>
    </div>

    <footer class="lightbox-footer">
      <div class="lightbox-actions">
        <button
          id="btn-lightbox-copy"
          type="button"
          class="btn btn-sm btn-success"
          @click="handleCopyItem(previewEntry.id)"
        >
          复制
        </button>
        <button
          id="btn-lightbox-save"
          type="button"
          class="btn btn-sm"
          @click="handleSaveItem(previewEntry.id)"
        >
          保存
        </button>
        <button
          id="btn-lightbox-annotate"
          type="button"
          class="btn btn-sm btn-primary"
          @click="openAnnotator(previewEntry)"
        >
          标注
        </button>
        <button
          id="btn-lightbox-pin"
          type="button"
          class="btn btn-sm"
          @click="handlePinItem(previewEntry.id)"
        >
          贴图
        </button>
        <button
          id="btn-lightbox-delete"
          type="button"
          class="btn btn-sm btn-danger"
          @click="handleDeleteItem(previewEntry.id)"
        >
          删除
        </button>
      </div>
      <div class="lightbox-shortcut-hint">
        滚轮缩放 · 双击切换 1:1 / 适应 · ← / → 切换 · Esc 关闭
      </div>
    </footer>
  </div>

  <!-- In-Window History Modal Annotator -->
  <div
    v-if="annotatingEntry"
    id="history-annotator-backdrop"
    class="annotator-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label="历史图片标注"
  >
    <div class="annotator-modal">
      <header class="annotator-header">
        <div class="annotator-header-info">
          <span class="annotator-title">图片标注</span>
          <span class="pill">{{ formatSourceLabel(annotatingEntry.source) }}</span>
          <span class="annotator-meta">
            {{ annotatingEntry.width }} × {{ annotatingEntry.height }} ·
            {{ formatTimestamp(annotatingEntry.created_at_ms) }}
          </span>
        </div>
        <button
          id="btn-annotator-close"
          class="btn btn-sm"
          type="button"
          :disabled="annotatorBusy"
          @click="closeAnnotator()"
        >
          关闭
        </button>
      </header>

      <div class="annotator-body">
        <div v-if="annotatorLoading" class="annotator-state">
          <div>正在加载高清原图...</div>
        </div>
        <div v-else-if="annotatorError" class="annotator-state error">
          <div>{{ annotatorError }}</div>
          <button class="btn btn-sm" type="button" @click="openAnnotator(annotatingEntry)">
            重试加载
          </button>
        </div>
        <AnnotationCanvas
          v-else-if="annotatorImageUrl"
          :image-url="annotatorImageUrl"
          :image-width="annotatingEntry.width"
          :image-height="annotatingEntry.height"
          :default-format="defaultExportFormat"
          :busy="annotatorBusy"
          @copy="handleAnnotatorCopy"
          @save="handleAnnotatorSave"
          @pin="handleAnnotatorPin"
          @close="closeAnnotator()"
        />
      </div>
    </div>
  </div>

  <SettingsPanel
    :open="settingsOpen"
    @close="settingsOpen = false"
    @saved="onSettingsSaved"
  />

  <div id="toast" class="toast" :class="{ visible: toastVisible }" role="status" aria-live="polite">
    {{ toastMessage }}
  </div>
</template>
