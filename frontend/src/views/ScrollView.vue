<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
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
import type { Rect, ScrollCaptureStatus, TauriErrorLike } from '../types/sniplet';

const regX = ref(100);
const regY = ref(100);
const regW = ref(600);
const regH = ref(500);

const statusText = ref('就绪');
const active = ref(false);
const hasResult = ref(false);
const previewUrl = ref('');
const toastMessage = ref('');
const toastVisible = ref(false);

let pollTimer: ReturnType<typeof setInterval> | null = null;
let toastTimer: ReturnType<typeof setTimeout> | null = null;
let unlistenRegion: (() => void) | null = null;
let finalizing = false;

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
    statusText.value = `错误: ${status.error}`;
  } else if (status.active) {
    statusText.value = `采集中 · 已捕获 ${status.frames_captured} 帧`;
  } else if (status.finished && status.stitched_width && status.stitched_height) {
    hasResult.value = true;
    statusText.value = `完成 · ${status.frames_captured} 帧 · ${status.stitched_width}×${status.stitched_height}`;
  } else if (status.finished) {
    statusText.value = `完成 · ${status.frames_captured} 帧`;
  } else {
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
    statusText.value = `拼接失败: ${formatError(err)}`;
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
    stopPolling();
  }
}

function startPolling() {
  stopPolling();
  pollTimer = setInterval(pollStatus, 250);
}

async function onDragTitlePointerDown(e: PointerEvent) {
  if (e.button !== 0) return;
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
  try {
    await openScrollCaptureMode();
  } catch (err) {
    showToast(`打开选区失败: ${formatError(err)}`);
  }
}

async function handleBegin() {
  hasResult.value = false;
  finalizing = false;
  previewUrl.value = '';
  try {
    await startScrollCapture(readRegion());
    applyStatus({ active: true, frames_captured: 0, finished: false });
    startPolling();
  } catch (err) {
    showToast(`启动失败: ${formatError(err)}`);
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
    showToast(`复制失败: ${formatError(err)}`);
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
      showToast(`保存失败: ${formatError(err)}`);
    }
  }
}

async function handlePin() {
  try {
    await exportScrollResult('pin', null, null);
    showToast('已创建置顶贴图');
  } catch (err) {
    showToast(`贴图失败: ${formatError(err)}`);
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
  <div class="scroll-hud">
    <div class="scroll-hud-row">
      <div id="scroll-drag-title" class="scroll-hud-title" @pointerdown="onDragTitlePointerDown">
        滚动长截图控制栏
      </div>
      <div id="scroll-status-text" class="scroll-meta">{{ statusText }}</div>
    </div>

    <div id="scroll-region-row" class="scroll-region-inputs">
      <span>区域:</span>
      <label>X <input id="reg-x" v-model.number="regX" type="number" /></label>
      <label>Y <input id="reg-y" v-model.number="regY" type="number" /></label>
      <label>W <input id="reg-w" v-model.number="regW" type="number" /></label>
      <label>H <input id="reg-h" v-model.number="regH" type="number" /></label>
      <button
        id="btn-scroll-reselect"
        class="btn btn-sm"
        type="button"
        :disabled="active"
        @click="handleReselect"
      >
        框选区域
      </button>
    </div>

    <div id="scroll-preview-box" class="scroll-preview-box" :class="{ hidden: !previewUrl }">
      <img id="scroll-preview-img" :src="previewUrl" alt="长截图预览" />
    </div>

    <div class="scroll-hud-row">
      <div style="display:flex;gap:6px;flex-wrap:wrap;">
        <button
          id="btn-scroll-begin"
          class="btn btn-sm btn-primary"
          type="button"
          :disabled="active"
          @click="handleBegin"
        >
          开始
        </button>
        <button
          id="btn-scroll-stop"
          class="btn btn-sm btn-danger"
          type="button"
          :disabled="!active"
          @click="handleStop"
        >
          停止
        </button>
      </div>
      <div style="display:flex;gap:6px;flex-wrap:wrap;">
        <button
          id="btn-scroll-copy"
          class="btn btn-sm btn-success"
          type="button"
          :disabled="active || !hasResult"
          @click="handleCopy"
        >
          复制
        </button>
        <button
          id="btn-scroll-save"
          class="btn btn-sm"
          type="button"
          :disabled="active || !hasResult"
          @click="handleSave"
        >
          保存
        </button>
        <button
          id="btn-scroll-pin"
          class="btn btn-sm"
          type="button"
          :disabled="active || !hasResult"
          @click="handlePin"
        >
          贴图
        </button>
        <button id="btn-scroll-close" class="btn btn-sm" type="button" @click="handleClose">
          关闭
        </button>
      </div>
    </div>
  </div>
  <div id="toast" class="toast" :class="{ visible: toastVisible }" role="status" aria-live="polite">
    {{ toastMessage }}
  </div>
</template>
