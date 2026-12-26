<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import AppleIcon from '../components/AppleIcon.vue';
import {
  closePinWindow,
  copyPinImage,
  getCurrentWindowHandle,
  getPinData,
  resizePinWindow,
  savePinImage,
} from '../lib/tauri-bridge';
import type { TauriErrorLike } from '../types/sniplet';

const queryParams = new URLSearchParams(window.location.search);
const pinId = queryParams.get('id');
const rawOpacity = Number(queryParams.get('opacity'));
const imageSrc = ref('');
const opacityPercent = ref(
  Number.isFinite(rawOpacity) && rawOpacity >= 30 && rawOpacity <= 100
    ? Math.round(rawOpacity)
    : 100,
);
const toastMessage = ref('');
const toastVisible = ref(false);
let aspectRatio = 1;
let toastTimer: ReturnType<typeof setTimeout> | null = null;
let resizeInFlight = false;
let pendingResize: { width: number; height: number } | null = null;
let latestTargetWidth = 0;
let latestTargetHeight = 0;

function showToast(msg: string) {
  toastMessage.value = msg;
  toastVisible.value = true;
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toastVisible.value = false;
  }, 1800);
}

function formatError(err: unknown): string {
  const te = err as TauriErrorLike | undefined;
  return te?.message || String(err);
}

const imageOpacity = computed(() => Math.max(0.3, Math.min(1, opacityPercent.value / 100)));

function onImageLoad(e: Event) {
  const img = e.target as HTMLImageElement | null;
  if (img && img.naturalWidth > 0 && img.naturalHeight > 0) {
    aspectRatio = img.naturalWidth / img.naturalHeight;
  }
}

async function onImagePointerDown(e: PointerEvent) {
  if (e.button !== 0) return;
  try {
    const win = getCurrentWindowHandle();
    if (win && typeof win.startDragging === 'function') {
      await win.startDragging();
    }
  } catch (err) {
    console.error('Pin drag failed:', err);
  }
}

async function onResizePointerDown(e: PointerEvent) {
  if (e.button !== 0) return;
  e.stopPropagation();
  try {
    const win = getCurrentWindowHandle();
    if (win && typeof win.startResizeDragging === 'function') {
      await win.startResizeDragging('SouthEast');
    }
  } catch (err) {
    console.error('Pin resize drag failed:', err);
  }
}

async function flushResizeQueue() {
  if (resizeInFlight || !pinId) return;
  resizeInFlight = true;
  try {
    while (pendingResize) {
      const next = pendingResize;
      pendingResize = null;
      await resizePinWindow(pinId, next.width, next.height);
    }
  } catch (err) {
    console.error('Wheel resize failed:', err);
  } finally {
    resizeInFlight = false;
  }
}

function onWheel(e: WheelEvent) {
  if (!pinId) return;
  e.preventDefault();
  const scale = e.deltaY < 0 ? 1.1 : 0.9;
  const dpr = window.devicePixelRatio || 1;
  const baseW =
    pendingResize?.width ??
    (resizeInFlight && latestTargetWidth > 0
      ? latestTargetWidth
      : Math.round(window.innerWidth * dpr));
  const baseH =
    pendingResize?.height ??
    (resizeInFlight && latestTargetHeight > 0
      ? latestTargetHeight
      : Math.round(window.innerHeight * dpr));
  const nextW = Math.max(80, Math.min(2800, Math.round(baseW * scale)));
  const ratio = aspectRatio > 0 ? aspectRatio : baseW / Math.max(1, baseH);
  const nextH = Math.max(60, Math.round(nextW / ratio));
  latestTargetWidth = nextW;
  latestTargetHeight = nextH;
  pendingResize = { width: nextW, height: nextH };
  void flushResizeQueue();
}

async function handleCopy(e: MouseEvent) {
  e.stopPropagation();
  if (!pinId) return;
  try {
    await copyPinImage(pinId);
    showToast('已复制贴图');
  } catch (err) {
    showToast(`复制失败: ${formatError(err)}`);
  }
}

async function handleSave(e: MouseEvent) {
  e.stopPropagation();
  if (!pinId) return;
  try {
    const saved = await savePinImage(pinId, null, null);
    if (saved) {
      showToast('已保存贴图');
    }
  } catch (err) {
    const te = err as TauriErrorLike | undefined;
    if (te?.code !== 'cancelled') {
      showToast(`保存失败: ${formatError(err)}`);
    }
  }
}

async function handleClose() {
  if (!pinId) return;
  try {
    await closePinWindow(pinId);
  } catch (err) {
    console.error('Close pin failed:', err);
  }
}

function onCloseClick(e: MouseEvent) {
  e.stopPropagation();
  handleClose();
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    e.preventDefault();
    handleClose();
  }
}

onMounted(async () => {
  window.addEventListener('wheel', onWheel, { passive: false });
  window.addEventListener('keydown', onKeydown);
  if (!pinId) {
    console.error('Missing pin id in query string');
    return;
  }
  try {
    imageSrc.value = await getPinData(pinId);
  } catch (err) {
    console.error('Pin init failed:', err);
  }
});

onBeforeUnmount(() => {
  window.removeEventListener('wheel', onWheel);
  window.removeEventListener('keydown', onKeydown);
  if (toastTimer) clearTimeout(toastTimer);
});
</script>

<template>
  <div id="pin-container" class="pin-container">
    <img
      id="pin-image"
      class="pin-image"
      :src="imageSrc"
      :style="{ opacity: imageOpacity }"
      alt="置顶贴图"
      @load="onImageLoad"
      @pointerdown="onImagePointerDown"
      @dblclick="handleClose"
    />
    <div id="pin-toolbar" class="pin-toolbar liquid-glass">
      <input
        id="pin-opacity"
        v-model.number="opacityPercent"
        class="pin-opacity-range"
        type="range"
        min="30"
        max="100"
        :title="`不透明度 ${opacityPercent}%`"
        aria-label="不透明度"
      />
      <button
        id="pin-copy"
        class="btn btn-sm btn-icon pin-action-btn"
        type="button"
        title="复制贴图"
        aria-label="复制贴图"
        @click="handleCopy"
      >
        <AppleIcon name="copy" :size="14" />
      </button>
      <button
        id="pin-save"
        class="btn btn-sm btn-icon pin-action-btn"
        type="button"
        title="保存贴图"
        aria-label="保存贴图"
        @click="handleSave"
      >
        <AppleIcon name="save" :size="14" />
      </button>
      <button
        id="pin-close"
        class="btn btn-sm btn-icon btn-danger pin-action-btn"
        type="button"
        title="关闭贴图 (Esc)"
        aria-label="关闭贴图"
        @click="onCloseClick"
      >
        <AppleIcon name="close" :size="14" />
      </button>
    </div>
    <div
      id="pin-resize-handle"
      class="pin-resize-handle"
      title="拖拽缩放"
      @pointerdown="onResizePointerDown"
    />
    <div id="pin-toast" class="pin-toast liquid-glass" :class="{ visible: toastVisible }" role="status">
      {{ toastMessage }}
    </div>
  </div>
</template>

<style scoped>
.pin-container {
  border: 1px solid var(--color-border-strong, rgba(255, 255, 255, 0.18));
  background: transparent;
}

.pin-toolbar {
  top: 8px;
  right: 8px;
  gap: 5px;
  padding: 5px 8px;
  border-radius: 9999px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.22);
  transition: opacity 0.16s cubic-bezier(0.22, 1, 0.36, 1), transform 0.16s cubic-bezier(0.22, 1, 0.36, 1);
  transform: translateY(-2px);
}

.pin-container:hover .pin-toolbar {
  opacity: 1;
  transform: translateY(0);
}

.pin-opacity-range {
  width: 68px;
  height: 4px;
  accent-color: var(--color-apple-blue, #0066cc);
  cursor: pointer;
}

.pin-action-btn {
  width: 26px;
  height: 26px;
  min-width: 26px;
  padding: 0;
  border-radius: 9999px;
}

.pin-action-btn:active:not(:disabled) {
  transform: scale(0.97);
}

.pin-resize-handle {
  width: 14px;
  height: 14px;
  opacity: 0;
  transition: opacity 0.16s ease;
  background: linear-gradient(135deg, transparent 55%, var(--color-apple-blue, #0066cc) 55%);
}

.pin-container:hover .pin-resize-handle {
  opacity: 0.72;
}

.pin-toast {
  border-radius: 9999px;
  padding: 5px 12px;
  font-size: 12px;
}

@media (prefers-reduced-motion: reduce) {
  .pin-toolbar,
  .pin-resize-handle {
    transition: opacity 160ms ease !important;
    transform: none !important;
  }
}
</style>
