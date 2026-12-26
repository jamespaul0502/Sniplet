<script lang="ts">
import type { HistoryEntry } from '../types/sniplet';

export type PreviewMode = 'preview' | 'annotate';

export const LIGHTBOX_MIN_ZOOM = 0.1;
export const LIGHTBOX_MAX_ZOOM = 8;
export const LIGHTBOX_ZOOM_STEP = 1.25;

export function normalizePreviewMode(raw: unknown): PreviewMode {
  return raw === 'annotate' ? 'annotate' : 'preview';
}

export function parseQueryId(search: string): string | null {
  const params = new URLSearchParams(search);
  const raw = params.get('id')?.trim() || '';
  return raw ? raw : null;
}

export function parsePreviewQuery(search: string): { id: string | null; mode: PreviewMode } {
  const params = new URLSearchParams(search);
  const rawId = params.get('id')?.trim() || '';
  const rawMode = params.get('mode')?.trim().toLowerCase() || '';
  return {
    id: rawId ? rawId : null,
    mode: normalizePreviewMode(rawMode),
  };
}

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

export function isEditableKeyTarget(target: EventTarget | null | undefined): boolean {
  if (!target || typeof target !== 'object') return false;
  const el = target as HTMLElement;
  const tag = typeof el.tagName === 'string' ? el.tagName.toUpperCase() : '';
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
  if (el.isContentEditable) return true;
  if (typeof el.getAttribute === 'function') {
    const ce = el.getAttribute('contenteditable');
    if (ce === '' || ce === 'true') return true;
  }
  return false;
}
</script>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import snipletIconUrl from '../assets/sniplet-icon.png';
import AnnotationCanvas from '../components/AnnotationCanvas.vue';
import AppleIcon from '../components/AppleIcon.vue';
import { formatSourceLabel, formatTimestamp } from '../lib/history-model';
import {
  copyHistoryItem,
  deleteHistoryItem,
  exportHistoryAnnotated,
  getCurrentWindowHandle,
  getHistoryImageDataUrl,
  getSettings,
  listenEvent,
  listHistory,
  pinHistoryItem,
  saveHistoryItem,
} from '../lib/tauri-bridge';
import type {
  AppSettings,
  BackendAnnotationOp,
  ExportFormat,
  TauriErrorLike,
} from '../types/sniplet';

const MAX_FULL_IMAGE_CACHE = 8;

const mode = ref<PreviewMode>('preview');
const entries = ref<HistoryEntry[]>([]);
const currentId = ref<string | null>(null);
const imageMap = reactive<Record<string, string>>({});
const imageOrder: string[] = [];

const loading = ref(false);
const errorText = ref('');
const isWindowMaximized = ref(false);

// Annotate mode state
const defaultExportFormat = ref<ExportFormat>('png');
const annotatorBusy = ref(false);
const canvasKey = ref(0);
const fallbackWidth = ref(0);
const fallbackHeight = ref(0);

// Zoom & Pan state (shared seamlessly across preview & annotate modes)
const zoomMode = ref<'fit' | 'custom'>('fit');
const zoomScale = ref(1);
const panX = ref(0);
const panY = ref(0);
const isPanning = ref(false);
const imgRef = ref<HTMLImageElement | null>(null);
const annotateBodyRef = ref<HTMLElement | null>(null);
const annotCanvasRef = ref<InstanceType<typeof AnnotationCanvas> | null>(null);

const toastMessage = ref('');
const toastVisible = ref(false);

let loadGen = 0;
let panStartX = 0;
let panStartY = 0;
let panOriginX = 0;
let panOriginY = 0;
let toastTimer: ReturnType<typeof setTimeout> | null = null;
let unlistenLoad: (() => void) | null = null;
let unlistenHistoryUpdated: (() => void) | null = null;
let unlistenSettingsUpdated: (() => void) | null = null;

const currentEntry = computed<HistoryEntry | null>(() => {
  if (!currentId.value) return null;
  return entries.value.find((item) => item.id === currentId.value) ?? null;
});

const currentIndex = computed(() => {
  if (!currentId.value) return -1;
  return entries.value.findIndex((item) => item.id === currentId.value);
});

const hasPrev = computed(() => currentIndex.value > 0);
const hasNext = computed(
  () => currentIndex.value >= 0 && currentIndex.value < entries.value.length - 1,
);

const imageSrc = computed(() => {
  if (!currentId.value) return '';
  return imageMap[currentId.value] || '';
});

const displayWidth = computed(() => currentEntry.value?.width || fallbackWidth.value || 800);
const displayHeight = computed(() => currentEntry.value?.height || fallbackHeight.value || 600);

const zoomLabel = computed(() => {
  if (zoomMode.value === 'fit') return '适应';
  return `${Math.round(zoomScale.value * 100)}%`;
});

const imageStyle = computed(() => {
  if (zoomMode.value === 'fit') {
    return {};
  }
  const entry = currentEntry.value;
  const img = imgRef.value;
  const baseW = entry?.width || img?.naturalWidth || 0;
  const baseH = entry?.height || img?.naturalHeight || 0;
  return {
    width: baseW > 0 ? `${Math.max(1, Math.round(baseW * zoomScale.value))}px` : undefined,
    height: baseH > 0 ? `${Math.max(1, Math.round(baseH * zoomScale.value))}px` : undefined,
    maxWidth: 'none',
    maxHeight: 'none',
    flexShrink: '0',
    transform: `translate3d(${panX.value}px, ${panY.value}px, 0)`,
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
  }, 2400);
}

function applyExportFormat(settings: AppSettings | null | undefined) {
  if (!settings) return;
  if (
    settings.default_export_format === 'png' ||
    settings.default_export_format === 'jpeg' ||
    settings.default_export_format === 'bmp'
  ) {
    defaultExportFormat.value = settings.default_export_format;
  }
}

async function probeImageDimensions(dataUrl: string): Promise<{ width: number; height: number }> {
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => resolve({ width: img.naturalWidth, height: img.naturalHeight });
    img.onerror = () => resolve({ width: 0, height: 0 });
    img.src = dataUrl;
  });
}

function cacheImage(id: string, url: string) {
  imageMap[id] = url;
  const idx = imageOrder.indexOf(id);
  if (idx >= 0) imageOrder.splice(idx, 1);
  imageOrder.push(id);
  while (imageOrder.length > MAX_FULL_IMAGE_CACHE) {
    const oldest = imageOrder.shift();
    if (oldest && oldest !== currentId.value) {
      delete imageMap[oldest];
    }
  }
}

function resetTransform() {
  zoomMode.value = 'fit';
  zoomScale.value = 1;
  panX.value = 0;
  panY.value = 0;
  isPanning.value = false;
}

function getEffectiveCurrentZoom(): number {
  if (zoomMode.value === 'custom') {
    return zoomScale.value;
  }
  if (mode.value === 'annotate') {
    const canvasZoom = annotCanvasRef.value?.getEffectiveZoom?.();
    if (typeof canvasZoom === 'number' && Number.isFinite(canvasZoom) && canvasZoom > 0) {
      return clampLightboxZoom(canvasZoom);
    }
    const body = annotateBodyRef.value;
    if (body && displayWidth.value > 0 && displayHeight.value > 0) {
      const availW = Math.max(64, body.clientWidth - 32);
      const availH = Math.max(64, body.clientHeight - 120);
      const fitRatio = Math.min(availW / displayWidth.value, availH / displayHeight.value, 1);
      return clampLightboxZoom(fitRatio);
    }
    return 1;
  }
  const img = imgRef.value;
  const baseW = currentEntry.value?.width || img?.naturalWidth || 0;
  if (img && baseW > 0) {
    const renderedWidth = img.getBoundingClientRect().width;
    if (renderedWidth > 0) {
      return clampLightboxZoom(renderedWidth / baseW);
    }
  }
  return 1;
}

function zoom(direction: 'in' | 'out') {
  const base = getEffectiveCurrentZoom();
  const nextScale = stepLightboxZoom(base, direction);
  const prevPanX = zoomMode.value === 'custom' ? panX.value : 0;
  const prevPanY = zoomMode.value === 'custom' ? panY.value : 0;
  const ratio = base > 0 ? nextScale / base : 1;
  zoomMode.value = 'custom';
  zoomScale.value = nextScale;
  panX.value = Math.round(prevPanX * ratio * 100) / 100;
  panY.value = Math.round(prevPanY * ratio * 100) / 100;
}

function setActualSize() {
  zoomMode.value = 'custom';
  zoomScale.value = 1;
  panX.value = 0;
  panY.value = 0;
}

function setFit() {
  resetTransform();
}

function toggleFitOrActual() {
  if (zoomMode.value === 'fit') {
    setActualSize();
  } else {
    setFit();
  }
}

function switchMode(next: PreviewMode) {
  if (annotatorBusy.value || mode.value === next) return;
  isPanning.value = false;
  mode.value = next;
  if (next === 'annotate') {
    canvasKey.value += 1;
  }
}

function exitAnnotateMode() {
  if (annotatorBusy.value) return;
  isPanning.value = false;
  mode.value = 'preview';
}

async function refreshEntriesList() {
  try {
    const list = await listHistory();
    entries.value = Array.isArray(list) ? list : [];
  } catch (err) {
    console.error('Preview failed to list history:', err);
  }
}

async function loadImageById(id: string) {
  currentId.value = id;
  errorText.value = '';
  resetTransform();

  if (imageMap[id]) {
    loading.value = false;
    if (mode.value === 'annotate') {
      canvasKey.value += 1;
    }
    return;
  }

  const gen = ++loadGen;
  loading.value = true;
  try {
    const url = await getHistoryImageDataUrl(id);
    if (gen !== loadGen || currentId.value !== id) return;
    cacheImage(id, url);
    if (!currentEntry.value) {
      const dims = await probeImageDimensions(url);
      if (gen === loadGen && currentId.value === id) {
        fallbackWidth.value = dims.width;
        fallbackHeight.value = dims.height;
      }
    }
    if (mode.value === 'annotate') {
      canvasKey.value += 1;
    }
  } catch (err) {
    if (gen === loadGen && currentId.value === id) {
      errorText.value = `加载图片失败: ${formatError(err)}`;
    }
  } finally {
    if (gen === loadGen) {
      loading.value = false;
    }
  }
}

function navigate(delta: -1 | 1) {
  const nextId = resolveAdjacentPreviewId(entries.value, currentId.value, delta);
  if (nextId) {
    void loadImageById(nextId);
  }
}

// Window Controls
function isInteractiveTarget(target: EventTarget | null): boolean {
  if (!target || typeof (target as Element).closest !== 'function') return false;
  return Boolean(
    (target as Element).closest(
      'button, input, select, textarea, a, label, [role="button"], .no-drag',
    ),
  );
}

async function syncMaximizedState() {
  const win = getCurrentWindowHandle();
  if (!win?.isMaximized) return;
  try {
    isWindowMaximized.value = Boolean(await win.isMaximized());
  } catch {
    // ignore outside Tauri
  }
}

async function handleMinimize() {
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
    await syncMaximizedState();
  } catch (err) {
    showToast(`切换窗口大小失败: ${formatError(err)}`);
  }
}

async function handleCloseWindow() {
  if (annotatorBusy.value) return;
  const win = getCurrentWindowHandle();
  if (win?.close) {
    try {
      await win.close();
      return;
    } catch {
      // fallback
    }
  }
  window.close();
}

async function onTitlebarPointerDown(e: PointerEvent) {
  if (e.button !== 0 || isInteractiveTarget(e.target)) return;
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
      // ignore
    }
  }
}

// Preview Mode Quick Actions
async function handleCopy() {
  if (!currentId.value) return;
  try {
    await copyHistoryItem(currentId.value);
    showToast('已复制到剪贴板');
  } catch (err) {
    showToast(`复制失败: ${formatError(err)}`);
  }
}

async function handleSave() {
  if (!currentId.value) return;
  try {
    const saved = await saveHistoryItem(currentId.value, null, null);
    if (saved) {
      showToast(`已保存: ${saved}`);
    }
  } catch (err) {
    const e = err as TauriErrorLike | undefined;
    if (e?.code !== 'cancelled') {
      showToast(`保存失败: ${formatError(err)}`);
    }
  }
}

async function handlePin() {
  if (!currentId.value) return;
  try {
    await pinHistoryItem(currentId.value);
    showToast('已创建置顶贴图');
  } catch (err) {
    showToast(`贴图失败: ${formatError(err)}`);
  }
}

async function handleDelete() {
  const id = currentId.value;
  if (!id) return;
  const nextId = resolvePreviewIdAfterDelete(entries.value, id);
  try {
    await deleteHistoryItem(id);
    delete imageMap[id];
    entries.value = entries.value.filter((item) => item.id !== id);
    if (nextId) {
      await loadImageById(nextId);
      showToast('已删除记录');
    } else {
      await handleCloseWindow();
    }
  } catch (err) {
    showToast(`删除失败: ${formatError(err)}`);
  }
}

// Annotate Mode Export Handlers
async function handleAnnotatorExport(
  action: 'copy' | 'save' | 'pin',
  ops: BackendAnnotationOp[],
  format: ExportFormat | null = null,
) {
  const id = currentId.value;
  if (!id || annotatorBusy.value) return;
  annotatorBusy.value = true;
  try {
    const result = await exportHistoryAnnotated(id, ops, action, null, format);
    if (action === 'copy') {
      showToast('已复制标注结果到剪贴板');
    } else if (action === 'pin') {
      showToast('已创建置顶贴图');
    } else if (action === 'save') {
      if (!result) return;
      showToast(`已保存: ${result}`);
    }
    await refreshEntriesList();
  } catch (err) {
    const e = err as TauriErrorLike | undefined;
    if (action === 'save' && e?.code === 'cancelled') {
      return;
    }
    const label = action === 'copy' ? '复制' : action === 'pin' ? '贴图' : '保存';
    showToast(`${label}失败: ${formatError(err)}`);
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

// Stage Interactions (Preview Mode)
function onStageWheel(e: WheelEvent) {
  if (mode.value !== 'preview' || !imageSrc.value) return;
  e.preventDefault();
  if (e.deltaY < 0) {
    zoom('in');
  } else if (e.deltaY > 0) {
    zoom('out');
  }
}

function onImagePointerDown(e: PointerEvent) {
  if (e.button !== 0 || zoomMode.value !== 'custom') return;
  e.preventDefault();
  isPanning.value = true;
  panStartX = e.clientX;
  panStartY = e.clientY;
  panOriginX = panX.value;
  panOriginY = panY.value;
  (e.currentTarget as HTMLElement | null)?.setPointerCapture?.(e.pointerId);
}

function onImagePointerMove(e: PointerEvent) {
  if (!isPanning.value) return;
  panX.value = panOriginX + (e.clientX - panStartX);
  panY.value = panOriginY + (e.clientY - panStartY);
}

function onImagePointerUp(e: PointerEvent) {
  if (!isPanning.value) return;
  isPanning.value = false;
  (e.currentTarget as HTMLElement | null)?.releasePointerCapture?.(e.pointerId);
}

function onWindowKeydown(e: KeyboardEvent) {
  const activeEditable =
    isEditableKeyTarget(typeof document !== 'undefined' ? document.activeElement : null) ||
    isEditableKeyTarget(e.target);

  if (!activeEditable && !e.altKey) {
    if (e.key === '+' || e.key === '=') {
      e.preventDefault();
      zoom('in');
      return;
    }
    if (e.key === '-' || e.key === '_') {
      e.preventDefault();
      zoom('out');
      return;
    }
    if (e.key === '0') {
      e.preventDefault();
      setFit();
      return;
    }
    if (!e.ctrlKey && !e.metaKey && e.key === '1') {
      e.preventDefault();
      setActualSize();
      return;
    }
  }

  if (mode.value === 'annotate') {
    // AnnotationCanvas handles Esc when mounted; handle Esc if still loading or errored
    if (e.key === 'Escape' && (loading.value || Boolean(errorText.value))) {
      e.preventDefault();
      exitAnnotateMode();
    }
    return;
  }

  if (e.key === 'Escape') {
    e.preventDefault();
    void handleCloseWindow();
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault();
    navigate(-1);
  } else if (e.key === 'ArrowRight') {
    e.preventDefault();
    navigate(1);
  }
}

function onWindowResize() {
  void syncMaximizedState();
}

onMounted(async () => {
  window.addEventListener('keydown', onWindowKeydown);
  window.addEventListener('resize', onWindowResize);
  void syncMaximizedState();

  try {
    const settings = await getSettings();
    applyExportFormat(settings);
  } catch {
    // ignore outside Tauri
  }

  try {
    unlistenLoad = await listenEvent<{ id?: string; mode?: string }>(
      'sniplet://history-preview-load',
      async (payload) => {
        const targetId = payload?.id?.trim();
        const prevMode = mode.value;
        const nextMode = payload?.mode ? normalizePreviewMode(payload.mode) : mode.value;
        await refreshEntriesList();
        mode.value = nextMode;
        if (targetId && (targetId !== currentId.value || !imageMap[targetId])) {
          await loadImageById(targetId);
        } else if (nextMode === 'annotate' && prevMode !== 'annotate') {
          canvasKey.value += 1;
        }
      },
    );
    unlistenHistoryUpdated = await listenEvent<void>('sniplet://history-updated', async () => {
      const prevList = entries.value.slice();
      await refreshEntriesList();
      if (currentId.value && !entries.value.some((item) => item.id === currentId.value)) {
        const fallback =
          resolvePreviewIdAfterDelete(prevList, currentId.value) ?? entries.value[0]?.id ?? null;
        if (fallback) {
          await loadImageById(fallback);
        } else {
          await handleCloseWindow();
        }
      }
    });
    unlistenSettingsUpdated = await listenEvent<AppSettings>(
      'sniplet://settings-updated',
      (updated) => {
        applyExportFormat(updated);
      },
    );
  } catch {
    // ignore outside Tauri
  }

  const parsed = parsePreviewQuery(window.location.search);
  mode.value = parsed.mode;

  await refreshEntriesList();
  const initialId = parsed.id ?? entries.value[0]?.id ?? null;
  if (initialId) {
    await loadImageById(initialId);
  } else {
    errorText.value = '暂无可预览的历史截图';
  }
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown);
  window.removeEventListener('resize', onWindowResize);
  if (toastTimer) clearTimeout(toastTimer);
  if (unlistenLoad) {
    unlistenLoad();
    unlistenLoad = null;
  }
  if (unlistenHistoryUpdated) {
    unlistenHistoryUpdated();
    unlistenHistoryUpdated = null;
  }
  if (unlistenSettingsUpdated) {
    unlistenSettingsUpdated();
    unlistenSettingsUpdated = null;
  }
});
</script>

<template>
  <div class="standalone-shell preview-shell">
    <header
      class="topbar standalone-topbar liquid-glass"
      data-tauri-drag-region
      @pointerdown="onTitlebarPointerDown"
    >
      <div class="topbar-row-primary" data-tauri-drag-region>
        <div class="topbar-main" data-tauri-drag-region>
          <div class="brand" data-tauri-drag-region>
            <div class="brand-mark brand-mark-sm" data-tauri-drag-region>
              <img
                class="brand-mark-img"
                :src="snipletIconUrl"
                alt="Sniplet"
                draggable="false"
                data-tauri-drag-region
              />
            </div>
            <div class="standalone-meta" data-tauri-drag-region>
              <div
                id="preview-mode-switch"
                class="segmented-control no-drag"
                role="tablist"
                aria-label="预览与标注模式切换"
              >
                <button
                  id="btn-mode-preview"
                  class="segment-btn"
                  :class="{ active: mode === 'preview' }"
                  role="tab"
                  :aria-selected="mode === 'preview'"
                  type="button"
                  :disabled="annotatorBusy"
                  @click="switchMode('preview')"
                >
                  <AppleIcon name="eye" :size="13" />
                  <span>预览</span>
                </button>
                <button
                  id="btn-mode-annotate"
                  class="segment-btn"
                  :class="{ active: mode === 'annotate' }"
                  role="tab"
                  :aria-selected="mode === 'annotate'"
                  type="button"
                  :disabled="annotatorBusy || !currentId"
                  @click="switchMode('annotate')"
                >
                  <AppleIcon name="brush" :size="13" />
                  <span>标注</span>
                </button>
              </div>

              <template v-if="currentEntry">
                <span class="pill" data-tauri-drag-region>{{ formatSourceLabel(currentEntry.source) }}</span>
                <span class="standalone-meta-item" data-tauri-drag-region>
                  {{ currentEntry.width }} × {{ currentEntry.height }}
                </span>
                <span class="standalone-meta-sep" aria-hidden="true" data-tauri-drag-region>·</span>
                <span class="standalone-meta-dim" data-tauri-drag-region>
                  {{ formatTimestamp(currentEntry.created_at_ms) }}
                </span>
                <span v-if="currentIndex >= 0" class="lightbox-meta-counter" data-tauri-drag-region>
                  {{ currentIndex + 1 }} / {{ entries.length }}
                </span>
              </template>
            </div>
          </div>

          <div class="action-bar no-drag">
            <div class="preview-zoom-group">
              <button
                id="btn-preview-zoom-out"
                class="btn btn-sm btn-icon btn-ghost"
                type="button"
                title="缩小 (-)"
                aria-label="缩小"
                @click="zoom('out')"
              >
                <AppleIcon name="zoom-out" :size="15" />
              </button>
              <span id="preview-zoom-label" class="lightbox-zoom-readout">{{ zoomLabel }}</span>
              <button
                id="btn-preview-zoom-in"
                class="btn btn-sm btn-icon btn-ghost"
                type="button"
                title="放大 (+)"
                aria-label="放大"
                @click="zoom('in')"
              >
                <AppleIcon name="zoom-in" :size="15" />
              </button>
              <button
                id="btn-preview-zoom-actual"
                class="btn btn-sm btn-ghost"
                :class="{ active: zoomMode === 'custom' && zoomScale === 1 }"
                type="button"
                title="原始尺寸 (1)"
                @click="setActualSize"
              >
                1:1
              </button>
              <button
                id="btn-preview-zoom-fit"
                class="btn btn-sm btn-ghost"
                :class="{ active: zoomMode === 'fit' }"
                type="button"
                title="适应窗口 (0)"
                @click="setFit"
              >
                <AppleIcon name="fit" :size="14" />
                <span>适应</span>
              </button>
            </div>

            <template v-if="mode === 'preview'">
              <span class="topbar-divider" aria-hidden="true" />

              <button
                id="btn-preview-copy"
                class="btn btn-sm btn-primary btn-pill"
                type="button"
                :disabled="!currentId"
                @click="handleCopy"
              >
                <AppleIcon name="copy" :size="14" />
                <span>复制</span>
              </button>
              <button
                id="btn-preview-save"
                class="btn btn-sm"
                type="button"
                :disabled="!currentId"
                @click="handleSave"
              >
                <AppleIcon name="save" :size="14" />
                <span>保存</span>
              </button>
              <button
                id="btn-preview-pin"
                class="btn btn-sm"
                type="button"
                :disabled="!currentId"
                @click="handlePin"
              >
                <AppleIcon name="pin" :size="14" />
                <span>贴图</span>
              </button>
              <button
                id="btn-preview-delete"
                class="btn btn-sm btn-icon btn-danger"
                type="button"
                title="删除记录"
                aria-label="删除"
                :disabled="!currentId"
                @click="handleDelete"
              >
                <AppleIcon name="trash" :size="14" />
              </button>
            </template>
          </div>
        </div>

        <div class="window-controls no-drag" role="group" aria-label="窗口控制">
          <button
            id="btn-win-minimize"
            class="win-ctrl-btn"
            type="button"
            title="最小化"
            aria-label="最小化"
            @click="handleMinimize"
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
            id="btn-win-close"
            class="win-ctrl-btn win-ctrl-close"
            type="button"
            title="关闭窗口"
            aria-label="关闭窗口"
            :disabled="annotatorBusy"
            @click="handleCloseWindow"
          >
            <AppleIcon name="close" :size="13" />
          </button>
        </div>
      </div>
    </header>

    <!-- Preview Mode -->
    <template v-if="mode === 'preview'">
      <main
        class="preview-stage"
        :class="{ 'is-zoomed': zoomMode === 'custom', 'is-panning': isPanning }"
        @wheel="onStageWheel"
      >
        <button
          v-if="hasPrev"
          id="btn-preview-prev"
          class="lightbox-nav-btn liquid-glass-elevated prev"
          type="button"
          title="上一张 (←)"
          aria-label="上一张"
          @click="navigate(-1)"
        >
          <AppleIcon name="chevron-left" :size="20" />
        </button>

        <div v-if="loading && !imageSrc" class="annotator-state">
          <div>正在加载高清原图...</div>
        </div>
        <div v-else-if="errorText" class="annotator-state error">
          <div>{{ errorText }}</div>
          <button v-if="currentId" class="btn btn-sm" type="button" @click="loadImageById(currentId)">
            重试加载
          </button>
        </div>
        <img
          v-else-if="imageSrc"
          ref="imgRef"
          id="preview-image"
          class="lightbox-image"
          :class="{ 'is-fit': zoomMode === 'fit' }"
          :style="imageStyle"
          :src="imageSrc"
          :alt="currentEntry ? `预览 ${currentEntry.width}×${currentEntry.height}` : '截图预览'"
          draggable="false"
          @dblclick="toggleFitOrActual"
          @pointerdown="onImagePointerDown"
          @pointermove="onImagePointerMove"
          @pointerup="onImagePointerUp"
          @pointercancel="onImagePointerUp"
        />

        <button
          v-if="hasNext"
          id="btn-preview-next"
          class="lightbox-nav-btn liquid-glass-elevated next"
          type="button"
          title="下一张 (→)"
          aria-label="下一张"
          @click="navigate(1)"
        >
          <AppleIcon name="chevron-right" :size="20" />
        </button>
      </main>

      <footer class="preview-statusbar">
        <span>滚轮缩放 · 双击切换 1:1 / 适应 · 拖拽边缘自由调整窗口大小 · ← / → 切换 · Esc 关闭</span>
      </footer>
    </template>

    <!-- Annotate Mode -->
    <template v-else>
      <main ref="annotateBodyRef" class="preview-annotate-body">
        <div v-if="loading && !imageSrc" class="annotator-state">
          <div>正在加载高清原图...</div>
        </div>
        <div v-else-if="errorText" class="annotator-state error">
          <div>{{ errorText }}</div>
          <button v-if="currentId" class="btn btn-sm" type="button" @click="loadImageById(currentId)">
            重试加载
          </button>
        </div>
        <AnnotationCanvas
          v-else-if="imageSrc"
          ref="annotCanvasRef"
          :key="`${currentId}-${canvasKey}`"
          :image-url="imageSrc"
          :image-width="displayWidth"
          :image-height="displayHeight"
          :default-format="defaultExportFormat"
          :busy="annotatorBusy"
          :zoom-mode="zoomMode"
          :zoom-scale="zoomScale"
          :pan-x="panX"
          :pan-y="panY"
          close-label="返回预览"
          @update:zoom-mode="zoomMode = $event"
          @update:zoom-scale="zoomScale = $event"
          @update:pan-x="panX = $event"
          @update:pan-y="panY = $event"
          @copy="handleAnnotatorCopy"
          @save="handleAnnotatorSave"
          @pin="handleAnnotatorPin"
          @close="exitAnnotateMode"
        />
      </main>

      <footer class="preview-statusbar">
        <span>滚轮缩放 · 点击「抓手」或按住空格/中键拖动图片 · + / - / 1 / 0 快捷缩放 · Esc 返回预览</span>
      </footer>
    </template>
  </div>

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
