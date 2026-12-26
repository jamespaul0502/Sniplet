<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import AnnotationCanvas from '../components/AnnotationCanvas.vue';
import AppleIcon from '../components/AppleIcon.vue';
import { formatSourceLabel, formatTimestamp } from '../lib/history-model';
import {
  exportHistoryAnnotated,
  getCurrentWindowHandle,
  getHistoryImageDataUrl,
  getSettings,
  listenEvent,
  listHistory,
} from '../lib/tauri-bridge';
import { parseQueryId } from './PreviewView.vue';
import type {
  AppSettings,
  BackendAnnotationOp,
  ExportFormat,
  HistoryEntry,
  TauriErrorLike,
} from '../types/sniplet';

const currentId = ref<string | null>(null);
const currentEntry = ref<HistoryEntry | null>(null);
const imageUrl = ref('');
const fallbackWidth = ref(0);
const fallbackHeight = ref(0);
const defaultExportFormat = ref<ExportFormat>('png');

const loading = ref(false);
const busy = ref(false);
const errorText = ref('');
const isWindowMaximized = ref(false);
const canvasKey = ref(0);

const toastMessage = ref('');
const toastVisible = ref(false);

let loadGen = 0;
let toastTimer: ReturnType<typeof setTimeout> | null = null;
let unlistenLoad: (() => void) | null = null;
let unlistenSettingsUpdated: (() => void) | null = null;

const displayWidth = computed(() => currentEntry.value?.width || fallbackWidth.value || 800);
const displayHeight = computed(() => currentEntry.value?.height || fallbackHeight.value || 600);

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

async function loadEntryById(id: string) {
  const gen = ++loadGen;
  currentId.value = id;
  errorText.value = '';
  imageUrl.value = '';
  loading.value = true;

  try {
    const [list, url] = await Promise.all([
      listHistory().catch(() => [] as HistoryEntry[]),
      getHistoryImageDataUrl(id),
    ]);
    if (gen !== loadGen) return;

    const matched = Array.isArray(list) ? list.find((item) => item.id === id) ?? null : null;
    currentEntry.value = matched;
    if (!matched) {
      const dims = await probeImageDimensions(url);
      if (gen !== loadGen) return;
      fallbackWidth.value = dims.width;
      fallbackHeight.value = dims.height;
    }

    imageUrl.value = url;
    canvasKey.value += 1;
  } catch (err) {
    if (gen !== loadGen) return;
    errorText.value = `加载待标注原图失败: ${formatError(err)}`;
  } finally {
    if (gen === loadGen) {
      loading.value = false;
    }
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
  if (busy.value) return;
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

// Export handlers
async function handleExport(
  action: 'copy' | 'save' | 'pin',
  ops: BackendAnnotationOp[],
  format: ExportFormat | null = null,
) {
  const id = currentId.value;
  if (!id || busy.value) return;
  busy.value = true;
  try {
    const result = await exportHistoryAnnotated(id, ops, action, null, format);
    if (action === 'copy') {
      showToast('已复制标注结果到剪贴板');
    } else if (action === 'pin') {
      showToast('已创建置顶贴图');
    } else if (action === 'save' && result) {
      showToast(`已保存: ${result}`);
    }
  } catch (err) {
    const e = err as TauriErrorLike | undefined;
    if (action === 'save' && e?.code === 'cancelled') {
      return;
    }
    const label = action === 'copy' ? '复制' : action === 'pin' ? '贴图' : '保存';
    showToast(`${label}失败: ${formatError(err)}`);
  } finally {
    busy.value = false;
  }
}

function handleCopy(ops: BackendAnnotationOp[]) {
  void handleExport('copy', ops, null);
}

function handleSave(ops: BackendAnnotationOp[], format: ExportFormat) {
  void handleExport('save', ops, format);
}

function handlePin(ops: BackendAnnotationOp[]) {
  void handleExport('pin', ops, null);
}

function onWindowKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && (loading.value || Boolean(errorText.value))) {
    e.preventDefault();
    void handleCloseWindow();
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
    unlistenLoad = await listenEvent<{ id?: string }>('sniplet://history-editor-load', async (payload) => {
      const targetId = payload?.id?.trim();
      if (!targetId) return;
      await loadEntryById(targetId);
    });
    unlistenSettingsUpdated = await listenEvent<AppSettings>('sniplet://settings-updated', (updated) => {
      applyExportFormat(updated);
    });
  } catch {
    // ignore outside Tauri
  }

  const initialId = parseQueryId(window.location.search);
  if (initialId) {
    await loadEntryById(initialId);
  } else {
    errorText.value = '缺少待编辑的历史截图编号';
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
  if (unlistenSettingsUpdated) {
    unlistenSettingsUpdated();
    unlistenSettingsUpdated = null;
  }
});
</script>

<template>
  <div class="standalone-shell">
    <header
      class="topbar standalone-topbar liquid-glass"
      data-tauri-drag-region
      @pointerdown="onTitlebarPointerDown"
    >
      <div class="topbar-row-primary" data-tauri-drag-region>
        <div class="topbar-main" data-tauri-drag-region>
          <div class="brand" data-tauri-drag-region>
            <div class="brand-mark brand-mark-sm" data-tauri-drag-region>S</div>
            <div class="standalone-meta" data-tauri-drag-region>
              <span class="standalone-title" data-tauri-drag-region>Sniplet 标注编辑</span>
              <template v-if="currentEntry">
                <span class="pill" data-tauri-drag-region>{{ formatSourceLabel(currentEntry.source) }}</span>
                <span class="standalone-meta-item" data-tauri-drag-region>
                  {{ currentEntry.width }} × {{ currentEntry.height }}
                </span>
                <span class="standalone-meta-sep" aria-hidden="true" data-tauri-drag-region>·</span>
                <span class="standalone-meta-dim" data-tauri-drag-region>
                  {{ formatTimestamp(currentEntry.created_at_ms) }}
                </span>
              </template>
            </div>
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
            title="关闭编辑器 (Esc)"
            aria-label="关闭编辑器"
            :disabled="busy"
            @click="handleCloseWindow"
          >
            <AppleIcon name="close" :size="13" />
          </button>
        </div>
      </div>
    </header>

    <main class="editor-body">
      <div v-if="loading" class="annotator-state">
        <div>正在加载高清原图...</div>
      </div>
      <div v-else-if="errorText" class="annotator-state error">
        <div>{{ errorText }}</div>
        <button v-if="currentId" class="btn btn-sm" type="button" @click="loadEntryById(currentId)">
          重试加载
        </button>
      </div>
      <AnnotationCanvas
        v-else-if="imageUrl"
        :key="canvasKey"
        :image-url="imageUrl"
        :image-width="displayWidth"
        :image-height="displayHeight"
        :default-format="defaultExportFormat"
        :busy="busy"
        @copy="handleCopy"
        @save="handleSave"
        @pin="handlePin"
        @close="handleCloseWindow"
      />
    </main>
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
