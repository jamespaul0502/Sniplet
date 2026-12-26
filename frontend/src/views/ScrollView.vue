<script lang="ts">
import type { TauriErrorLike } from '../types/sniplet';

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
    return '未找到有效的滚动重叠区域：请确认目标窗口支持垂直滚动，或重新框选去除侧边栏后的纯内容区域。';
  }

  if (code === 'not_found' || lower.includes('no active scroll') || lower.includes('no scroll result')) {
    return '当前没有可导出的滚动截图，请先点击“开始”进行采集。';
  }

  if (lower.includes('already active') || lower.includes('already running')) {
    return '滚动截图任务正在进行中，请先点击“停止”后再重新开始。';
  }

  if (
    lower.includes('invalid region') ||
    lower.includes('out of bounds') ||
    lower.includes('region too small') ||
    lower.includes('zero width') ||
    lower.includes('zero height')
  ) {
    return '截图选区无效或超出屏幕范围，请点击“框选区域”重新选择。';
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
  openScrollCaptureMode,
  startScrollCapture,
  stopScrollCapture,
} from '../lib/tauri-bridge';
import type { Rect, ScrollCaptureStatus } from '../types/sniplet';

const regX = ref(100);
const regY = ref(100);
const regW = ref(600);
const regH = ref(500);

const statusText = ref('就绪');
const errorText = ref('');
const active = ref(false);
const hasResult = ref(false);
const previewUrl = ref('');
const toastMessage = ref('');
const toastVisible = ref(false);

let pollTimer: ReturnType<typeof setInterval> | null = null;
let toastTimer: ReturnType<typeof setTimeout> | null = null;
let unlistenRegion: (() => void) | null = null;
let finalizing = false;

const statusBadgeClass = computed(() => {
  if (errorText.value) return 'scroll-status-pill error';
  if (active.value) return 'scroll-status-pill active';
  if (hasResult.value) return 'scroll-status-pill ok';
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

function readRegion(): Rect {
  return {
    x: Math.round(Number(regX.value) || 0),
    y: Math.round(Number(regY.value) || 0),
    width: Math.max(10, Math.round(Number(regW.value) || 400)),
    height: Math.max(10, Math.round(Number(regH.value) || 400)),
  };
}

function applyStatus(status: ScrollCaptureStatus | null | undefined) {
  if (!status) return;
  active.value = Boolean(status.active);
  if (status.error) {
    errorText.value = formatFriendlyScrollError(status.error);
    statusText.value = '采集异常';
  } else if (status.active) {
    errorText.value = '';
    statusText.value = `采集中 · 已捕获 ${status.frames_captured} 帧`;
  } else if (status.finished && status.stitched_width && status.stitched_height) {
    errorText.value = '';
    hasResult.value = true;
    statusText.value = `完成 · ${status.frames_captured} 帧 · ${status.stitched_width}×${status.stitched_height}`;
  } else if (status.finished) {
    errorText.value = '';
    statusText.value = `完成 · ${status.frames_captured} 帧`;
  } else {
    errorText.value = '';
    statusText.value = '就绪';
  }

  if (status.preview_data_url) {
    previewUrl.value = status.preview_data_url;
  }
}

function stopPolling() {
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
}

async function finalizeScrollCapture(fromManualStop: boolean) {
  if (finalizing || hasResult.value) return;
  finalizing = true;
  stopPolling();
  try {
    const finalized = await stopScrollCapture();
    hasResult.value = true;
    applyStatus(finalized);
  } catch (err) {
    const e = err as TauriErrorLike | undefined;
    if (e?.code === 'not_found') {
      try {
        const latest = await getScrollCaptureStatus();
        if (latest.finished && (latest.stitched_width || latest.frames_captured > 0)) {
          hasResult.value = true;
          applyStatus(latest);
          return;
        }
      } catch {
        // ignore follow-up status check failure
      }
      if (!fromManualStop) return;
    }
    errorText.value = formatFriendlyScrollError(err);
    statusText.value = '拼接失败';
    active.value = false;
  } finally {
    finalizing = false;
  }
}

async function pollStatus() {
  try {
    const status = await getScrollCaptureStatus();
    if (status.finished && !status.active && !hasResult.value && !status.error) {
      await finalizeScrollCapture(false);
      return;
    }
    applyStatus(status);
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
  pollTimer = setInterval(pollStatus, 250);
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

async function handleReselect() {
  errorText.value = '';
  try {
    await openScrollCaptureMode();
  } catch (err) {
    const msg = formatFriendlyScrollError(err);
    errorText.value = msg;
    showToast(`打开选区失败: ${msg}`);
  }
}

async function handleBegin() {
  hasResult.value = false;
  finalizing = false;
  previewUrl.value = '';
  errorText.value = '';
  try {
    await startScrollCapture(readRegion());
    applyStatus({ active: true, frames_captured: 0, finished: false });
    startPolling();
  } catch (err) {
    const msg = formatFriendlyScrollError(err);
    errorText.value = msg;
    statusText.value = '启动失败';
    showToast(msg);
  }
}

async function handleStop() {
  await finalizeScrollCapture(true);
}

async function handleCopy() {
  try {
    await exportScrollResult('copy', null, null);
    showToast('长截图已复制到剪贴板');
  } catch (err) {
    showToast(`复制失败: ${formatFriendlyScrollError(err)}`);
  }
}

async function handleSave() {
  try {
    const savedPath = await exportScrollResult('save', null, null);
    if (savedPath) {
      showToast(`已保存: ${savedPath}`);
    }
  } catch (err) {
    const e = err as TauriErrorLike | undefined;
    if (e?.code !== 'cancelled') {
      showToast(`保存失败: ${formatFriendlyScrollError(err)}`);
    }
  }
}

async function handlePin() {
  try {
    await exportScrollResult('pin', null, null);
    showToast('已创建置顶贴图');
  } catch (err) {
    showToast(`贴图失败: ${formatFriendlyScrollError(err)}`);
  }
}

async function handleClose() {
  stopPolling();
  try {
    await closeScrollHud();
  } catch (err) {
    console.error('Close scroll HUD failed:', err);
  }
}

onMounted(async () => {
  const params = new URLSearchParams(window.location.search);
  if (params.has('x')) regX.value = Number(params.get('x')) || 0;
  if (params.has('y')) regY.value = Number(params.get('y')) || 0;
  if (params.has('w')) regW.value = Number(params.get('w')) || 600;
  if (params.has('h')) regH.value = Number(params.get('h')) || 500;

  try {
    unlistenRegion = await listenEvent<Rect>('sniplet://scroll-hud-region', async (region) => {
      if (!region) return;
      regX.value = Math.round(region.x);
      regY.value = Math.round(region.y);
      regW.value = Math.max(10, Math.round(region.width));
      regH.value = Math.max(10, Math.round(region.height));

      hasResult.value = false;
      finalizing = false;
      previewUrl.value = '';
      errorText.value = '';
      statusText.value = '正在准备滚动截屏...';
      active.value = true;
      startPolling();

      try {
        const status = await getScrollCaptureStatus();
        if (status.active || status.error || status.finished) {
          applyStatus(status);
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
    if (status.active) {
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
  <div class="scroll-hud liquid-glass">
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

    <div id="scroll-region-row" class="scroll-region-inputs">
      <span class="scroll-region-label">选区</span>
      <label class="scroll-num-field">X <input id="reg-x" v-model.number="regX" type="number" :disabled="active" /></label>
      <label class="scroll-num-field">Y <input id="reg-y" v-model.number="regY" type="number" :disabled="active" /></label>
      <label class="scroll-num-field">W <input id="reg-w" v-model.number="regW" type="number" :disabled="active" /></label>
      <label class="scroll-num-field">H <input id="reg-h" v-model.number="regH" type="number" :disabled="active" /></label>
      <button
        id="btn-scroll-reselect"
        class="btn btn-sm"
        type="button"
        :disabled="active"
        @click="handleReselect"
      >
        <AppleIcon name="crop" :size="13" />
        <span>框选区域</span>
      </button>
    </div>

    <div v-if="errorText" id="scroll-error-banner" class="scroll-error-banner" role="alert">
      {{ errorText }}
    </div>

    <div id="scroll-preview-box" class="scroll-preview-box" :class="{ hidden: !previewUrl }">
      <img id="scroll-preview-img" :src="previewUrl" alt="长截图预览" />
    </div>

    <div class="scroll-hud-row scroll-actions-row">
      <div class="scroll-btn-group">
        <button
          id="btn-scroll-begin"
          class="btn btn-sm btn-primary btn-pill"
          type="button"
          :disabled="active"
          @click="handleBegin"
        >
          开始
        </button>
        <button
          id="btn-scroll-stop"
          class="btn btn-sm btn-danger btn-pill"
          type="button"
          :disabled="!active"
          @click="handleStop"
        >
          停止
        </button>
      </div>
      <div class="scroll-btn-group">
        <button
          id="btn-scroll-copy"
          class="btn btn-sm btn-success"
          type="button"
          :disabled="active || !hasResult"
          @click="handleCopy"
        >
          <AppleIcon name="copy" :size="13" />
          <span>复制</span>
        </button>
        <button
          id="btn-scroll-save"
          class="btn btn-sm"
          type="button"
          :disabled="active || !hasResult"
          @click="handleSave"
        >
          <AppleIcon name="save" :size="13" />
          <span>保存</span>
        </button>
        <button
          id="btn-scroll-pin"
          class="btn btn-sm"
          type="button"
          :disabled="active || !hasResult"
          @click="handlePin"
        >
          <AppleIcon name="pin" :size="13" />
          <span>贴图</span>
        </button>
        <button
          id="btn-scroll-close"
          class="btn btn-sm btn-ghost"
          type="button"
          title="关闭滚动控制栏"
          @click="handleClose"
        >
          <AppleIcon name="close" :size="13" />
          <span>关闭</span>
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
