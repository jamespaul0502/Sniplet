<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import {
  copyHistoryItem,
  deleteHistoryItem,
  exitApp,
  getHistoryImageDataUrl,
  getLifecycleState,
  listHistory,
  openHistoryForAnnotation,
  openScrollCaptureMode,
  pinHistoryItem,
  saveHistoryItem,
  triggerFullscreenCapture,
  triggerRegionCapture,
} from '../lib/tauri-bridge';
import {
  HistoryBoardModel,
  MAX_HISTORY_ITEMS,
  formatSourceLabel,
  formatTimestamp,
} from '../lib/history-model';
import type { HistoryEntry, HistorySource, LifecycleStatus, TauriErrorLike } from '../types/sniplet';

const FILTER_TABS: Array<{ source: HistorySource; label: string }> = [
  { source: 'all', label: '全部' },
  { source: 'region', label: '区域' },
  { source: 'window', label: '窗口' },
  { source: 'fullscreen', label: '全屏' },
  { source: 'scroll', label: '滚动' },
];

const model = new HistoryBoardModel();
const entries = ref<HistoryEntry[]>([]);
const activeSource = ref<HistorySource>('all');
const thumbMap = reactive<Record<string, string>>({});
const lifecycle = ref<LifecycleStatus | null>(null);
const toastMessage = ref('');
const toastVisible = ref(false);
let toastTimer: ReturnType<typeof setTimeout> | null = null;

const filteredEntries = computed(() => {
  model.setEntries(entries.value);
  model.filterBySource(activeSource.value);
  return model.filteredEntries();
});

const totalCount = computed(() => entries.value.length);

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
  if (lifecycle.value.hotkey_registered) {
    return lifecycle.value.hotkey_error
      ? '快捷键(备选)已注册'
      : '快捷键 Ctrl+Shift+A 已注册';
  }
  return '快捷键未注册';
});

const hotkeyStatusClass = computed(() => {
  if (!lifecycle.value) return 'pill';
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

function loadThumbnails(list: HistoryEntry[]) {
  const activeIds = new Set(list.map((e) => e.id));
  for (const cachedId of Object.keys(thumbMap)) {
    if (!activeIds.has(cachedId)) {
      delete thumbMap[cachedId];
    }
  }
  for (const entry of list) {
    if (!thumbMap[entry.id]) {
      getHistoryImageDataUrl(entry.id)
        .then((url) => {
          thumbMap[entry.id] = url;
        })
        .catch(() => {});
    }
  }
}

async function refreshHistory() {
  try {
    const list = await listHistory();
    entries.value = model.setEntries(list);
    loadThumbnails(entries.value);
  } catch (err) {
    showToast(`加载历史失败: ${formatError(err)}`);
  }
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
    const savedPath = await saveHistoryItem(id, null, 'png');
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

async function handleAnnotateItem(id: string) {
  try {
    await openHistoryForAnnotation(id);
  } catch (err) {
    showToast(`打开标注失败: ${formatError(err)}`);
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
    entries.value = model.removeById(id);
    showToast('已删除记录');
  } catch (err) {
    showToast(`删除失败: ${formatError(err)}`);
  }
}

onMounted(() => {
  window.addEventListener('focus', refreshHistory);
  refreshLifecycle();
  refreshHistory();
});

onBeforeUnmount(() => {
  window.removeEventListener('focus', refreshHistory);
  if (toastTimer) clearTimeout(toastTimer);
});
</script>

<template>
  <div class="app-shell">
    <header class="topbar">
      <div class="brand">
        <div class="brand-mark">S</div>
        <div>
          <div class="brand-title">Sniplet 截图</div>
          <div class="brand-sub">快捷键 Ctrl+Shift+A · 托盘常驻 · 最多保留 {{ MAX_HISTORY_ITEMS }} 条历史</div>
        </div>
      </div>
      <div class="action-bar">
        <button id="btn-capture-region" class="btn btn-primary" type="button" @click="handleRegionCapture">
          区域 / 窗口截图
        </button>
        <button id="btn-capture-fullscreen" class="btn" type="button" @click="handleFullscreenCapture">
          全屏截图
        </button>
        <button id="btn-capture-scroll" class="btn" type="button" @click="handleScrollCapture">
          滚动长截图
        </button>
        <button id="btn-refresh-history" class="btn" type="button" @click="refreshHistory">
          刷新
        </button>
        <button id="btn-exit-app" class="btn btn-danger" type="button" @click="handleExit">
          退出应用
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
      <div class="status-pills">
        <span id="history-count-pill" class="pill">{{ totalCount }} / {{ MAX_HISTORY_ITEMS }}</span>
        <span id="tray-status-pill" :class="trayStatusClass">{{ trayStatusText }}</span>
        <span id="hotkey-status-pill" :class="hotkeyStatusClass">{{ hotkeyStatusText }}</span>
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
          <div class="history-thumb-box">
            <span class="history-source-badge">{{ formatSourceLabel(entry.source) }}</span>
            <img
              class="history-thumb"
              :src="thumbMap[entry.id] || ''"
              :alt="`截图 ${entry.width}x${entry.height}`"
            />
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
            <button type="button" class="btn btn-sm" @click="handleAnnotateItem(entry.id)">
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
        <div class="brand-sub">按 Ctrl+Shift+A 或点击上方按钮开始截图，完成复制、保存或贴图后将自动保存至此。</div>
      </div>
    </main>
  </div>

  <div id="toast" class="toast" :class="{ visible: toastVisible }" role="status" aria-live="polite">
    {{ toastMessage }}
  </div>
</template>
