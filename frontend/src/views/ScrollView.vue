<script lang="ts">
import type { ScrollCaptureStatus, TauriErrorLike } from '../types/sniplet';

export function shouldAutoHandoffScroll(
  status: ScrollCaptureStatus | null | undefined,
  handoffTriggered: boolean,
  isFinalizing: boolean,
): boolean {
  if (!status || handoffTriggered || isFinalizing) return false;
  return Boolean(status.finished && !status.active && !status.error);
}

export function formatFriendlyScrollError(err: unknown): string {
  const e = err as TauriErrorLike | undefined;
  const code = (e?.code || '').toLowerCase();
  const raw = (typeof err === 'string' ? err : e?.message || String(err || '')).trim();
  const lower = raw.toLowerCase();

  if (code === 'cancelled' || lower.includes('cancelled') || lower.includes('canceled')) {
    return '已取消操作';
  }

  if (
    lower.includes('failed to find confident overlap') ||
    lower.includes('no overlap') ||
    lower.includes('scroll stitch failed')
  ) {
    return '未找到有效的滚动重叠区域：请确认目标窗口支持垂直滚动，或重新框选纯内容区域。';
  }

  if (code === 'not_found' || lower.includes('no active scroll') || lower.includes('no scroll result')) {
    return '当前没有可导出的滚动截图。';
  }

  if (lower.includes('already active') || lower.includes('already running')) {
    return '滚动截图任务正在进行中。';
  }

  if (
    lower.includes('invalid region') ||
    lower.includes('out of bounds') ||
    lower.includes('region too small') ||
    lower.includes('zero width') ||
    lower.includes('zero height')
  ) {
    return '截图选区无效或超出屏幕范围。';
  }

  if (lower.includes('no frames') || lower.includes('empty frame')) {
    return '未能捕获到有效画面，请确认目标窗口未被遮挡后重试。';
  }

  if (lower.includes('permission') || lower.includes('access is denied')) {
    return '没有目标目录的写入权限，请检查保存路径设置。';
  }

  if (!raw) {
    return '滚动截图发生未知错误，请重试。';
  }

  const cleaned = raw.replace(/^(错误|拼接失败|启动失败)\s*[:：]\s*/u, '');
  if (/[\u4e00-\u9fa5]/.test(cleaned)) {
    return cleaned;
  }

  return `滚动截图失败：${cleaned}`;
}
</script>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import AppleIcon from '../components/AppleIcon.vue';
import {
  closeScrollHud,
  exportScrollResult,
  getCurrentWindowHandle,
  getScrollCaptureStatus,
  listenEvent,
  stopScrollCapture,
} from '../lib/tauri-bridge';
import type { Rect } from '../types/sniplet';

const statusText = ref('正在准备滚动长截图...');
const errorText = ref('');
const active = ref(false);
const framesCaptured = ref(0);
const previewUrl = ref('');
const finalizing = ref(false);
const handoffTriggered = ref(false);
const toastMessage = ref('');
const toastVisible = ref(false);

let pollTimer: ReturnType<typeof setInterval> | null = null;
let toastTimer: ReturnType<typeof setTimeout> | null = null;
let unlistenRegion: (() => void) | null = null;

const statusBadgeClass = computed(() => {
  if (errorText.value) return 'scroll-status-pill error';
  if (finalizing.value) return 'scroll-status-pill ok';
  if (active.value) return 'scroll-status-pill active';
  return 'scroll-status-pill';
});

function showToast(msg: string) {
  toastMessage.value = msg;
  toastVisible.value = true;
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toastVisible.value = false;
  }, 2400);
}

function stopPolling() {
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
}

function applyStatus(status: ScrollCaptureStatus | null | undefined) {
  if (!status) return;
  active.value = Boolean(status.active);
  framesCaptured.value = Math.max(0, Number(status.frames_captured) || 0);

  if (status.preview_data_url) {
    previewUrl.value = status.preview_data_url;
  }

  if (status.error) {
    errorText.value = formatFriendlyScrollError(status.error);
    statusText.value = '采集异常';
    active.value = false;
  } else if (status.active) {
    errorText.value = '';
    statusText.value = `正在滚动长截图 · 已捕获 ${framesCaptured.value} 帧`;
  } else if (status.finished) {
    errorText.value = '';
    statusText.value = `已完成 · ${framesCaptured.value} 帧，正在打开标注...`;
  } else {
    errorText.value = '';
    statusText.value = '就绪';
  }
}

async function triggerHandoffToAnnotate(fromManualStop: boolean) {
  if (handoffTriggered.value || finalizing.value) return;
  finalizing.value = true;
  stopPolling();
  errorText.value = '';
  statusText.value = '正在拼接并打开标注...';

  try {
    let finalized: ScrollCaptureStatus | null = null;
    try {
      finalized = await stopScrollCapture();
    } catch (err) {
      const e = err as TauriErrorLike | undefined;
      if (e?.code === 'not_found') {
        const latest = await getScrollCaptureStatus().catch(() => null);
        if (latest && latest.finished && !latest.error && (latest.stitched_width || latest.frames_captured > 0)) {
          finalized = latest;
        } else if (!fromManualStop) {
          return;
        } else {
          throw err;
        }
      } else {
        throw err;
      }
    }

    if (finalized) {
      applyStatus(finalized);
      if (finalized.error) {
        return;
      }
    }

    handoffTriggered.value = true;
    statusText.value = '正在打开标注窗口...';
    await exportScrollResult('annotate', null, null);
  } catch (err) {
    handoffTriggered.value = false;
    active.value = false;
    errorText.value = formatFriendlyScrollError(err);
    statusText.value = '拼接失败';
    showToast(errorText.value);
  } finally {
    finalizing.value = false;
  }
}

async function pollStatus() {
  if (handoffTriggered.value || finalizing.value) {
    stopPolling();
    return;
  }

  try {
    const status = await getScrollCaptureStatus();
    applyStatus(status);

    if (shouldAutoHandoffScroll(status, handoffTriggered.value, finalizing.value)) {
      await triggerHandoffToAnnotate(false);
      return;
    }

    if (!status.active) {
      stopPolling();
    }
  } catch (err) {
    console.error('Poll scroll status failed:', err);
    errorText.value = formatFriendlyScrollError(err);
    statusText.value = '状态同步失败';
    active.value = false;
    stopPolling();
  }
}

function startPolling() {
  stopPolling();
  pollTimer = setInterval(pollStatus, 220);
}

async function onDragTitlePointerDown(e: PointerEvent) {
  if (e.button !== 0) return;
  const target = e.target as Element | null;
  if (target?.closest('button, input, label, .no-drag')) return;
  e.preventDefault();
  const win = getCurrentWindowHandle();
  if (win?.startDragging) {
    try {
      await win.startDragging();
    } catch {
      // ignore
    }
  }
}

async function handleStopAndAnnotate() {
  await triggerHandoffToAnnotate(true);
}

async function handleCancelOrClose() {
  handoffTriggered.value = true;
  stopPolling();
  try {
    await closeScrollHud();
  } catch (err) {
    console.error('Close scroll HUD failed:', err);
  }
}

onMounted(async () => {
  try {
    unlistenRegion = await listenEvent<Rect>('sniplet://scroll-hud-region', async () => {
      handoffTriggered.value = false;
      finalizing.value = false;
      previewUrl.value = '';
      errorText.value = '';
      framesCaptured.value = 0;
      active.value = true;
      statusText.value = '正在滚动长截图 · 已捕获 0 帧';
      startPolling();

      try {
        const status = await getScrollCaptureStatus();
        applyStatus(status);
        if (shouldAutoHandoffScroll(status, handoffTriggered.value, finalizing.value)) {
          await triggerHandoffToAnnotate(false);
        }
      } catch (err) {
        console.error('Scroll HUD status refresh failed:', err);
      }
    });
  } catch {
    // ignore outside Tauri
  }

  try {
    const status = await getScrollCaptureStatus();
    applyStatus(status);
    if (shouldAutoHandoffScroll(status, handoffTriggered.value, finalizing.value)) {
      await triggerHandoffToAnnotate(false);
    } else if (status.active) {
      startPolling();
    }
  } catch (err) {
    console.error('Scroll HUD init failed:', err);
  }
});

onBeforeUnmount(() => {
  stopPolling();
  if (toastTimer) clearTimeout(toastTimer);
  if (unlistenRegion) {
    unlistenRegion();
    unlistenRegion = null;
  }
});
</script>

<template>
  <div class="scroll-hud scroll-hud-compact liquid-glass">
    <div
      class="scroll-hud-row scroll-hud-header"
      data-tauri-drag-region
      @pointerdown="onDragTitlePointerDown"
    >
      <div class="scroll-hud-title-wrap" data-tauri-drag-region>
        <AppleIcon name="scroll" :size="15" />
        <div id="scroll-drag-title" class="scroll-hud-title" data-tauri-drag-region>
          滚动长截图
        </div>
      </div>
      <div id="scroll-status-text" :class="statusBadgeClass">{{ statusText }}</div>
    </div>

    <div v-if="errorText" id="scroll-error-banner" class="scroll-error-banner" role="alert">
      {{ errorText }}
    </div>

    <div id="scroll-preview-box" class="scroll-preview-box" :class="{ hidden: !previewUrl }">
      <img id="scroll-preview-img" :src="previewUrl" alt="长截图实时预览" />
    </div>

    <div class="scroll-hud-row scroll-actions-row">
      <div class="scroll-hint-text">
        {{ active ? '滚动到底部将自动完成并进入标注' : finalizing ? '正在合成长图...' : '可关闭控制栏' }}
      </div>
      <div class="scroll-btn-group">
        <button
          v-if="active || finalizing"
          id="btn-scroll-stop"
          class="btn btn-sm btn-primary btn-pill"
          type="button"
          :disabled="finalizing"
          @click="handleStopAndAnnotate"
        >
          <AppleIcon name="check" :size="13" />
          <span>{{ finalizing ? '正在拼接...' : '结束并标注' }}</span>
        </button>
        <button
          id="btn-scroll-close"
          class="btn btn-sm btn-ghost btn-pill"
          type="button"
          :disabled="finalizing"
          @click="handleCancelOrClose"
        >
          <AppleIcon name="close" :size="13" />
          <span>{{ active ? '取消' : '关闭' }}</span>
        </button>
      </div>
    </div>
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
