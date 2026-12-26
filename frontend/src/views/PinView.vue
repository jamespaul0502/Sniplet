<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import {
  closePinWindow,
  copyPinImage,
  getCurrentWindowHandle,
  getPinData,
  resizePinWindow,
  savePinImage,
} from '../lib/tauri-bridge';
import type { TauriErrorLike } from '../types/sniplet';

const pinId = new URLSearchParams(window.location.search).get('id');
const imageSrc = ref('');
const opacityPercent = ref(100);
let aspectRatio = 1;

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

async function onWheel(e: WheelEvent) {
  if (!pinId) return;
  e.preventDefault();
  const scale = e.deltaY < 0 ? 1.1 : 0.9;
  const dpr = window.devicePixelRatio || 1;
  const curW = Math.round(window.innerWidth * dpr);
  const curH = Math.round(window.innerHeight * dpr);
  const nextW = Math.max(80, Math.min(2800, Math.round(curW * scale)));
  const nextH = Math.max(60, Math.round(nextW / (aspectRatio || curW / Math.max(1, curH))));
  try {
    await resizePinWindow(pinId, nextW, nextH);
  } catch (err) {
    console.error('Wheel resize failed:', err);
  }
}

async function handleCopy(e: MouseEvent) {
  e.stopPropagation();
  if (!pinId) return;
  try {
    await copyPinImage(pinId);
  } catch (err) {
    console.error('Copy pin failed:', err);
  }
}

async function handleSave(e: MouseEvent) {
  e.stopPropagation();
  if (!pinId) return;
  try {
    await savePinImage(pinId, null, 'png');
  } catch (err) {
    const te = err as TauriErrorLike | undefined;
    if (te?.code !== 'cancelled') {
      console.error('Save pin failed:', err);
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
    <div id="pin-toolbar" class="pin-toolbar">
      <input
        id="pin-opacity"
        v-model.number="opacityPercent"
        class="pin-opacity-range"
        type="range"
        min="30"
        max="100"
        title="透明度"
      />
      <button id="pin-copy" class="btn btn-sm" type="button" @click="handleCopy">复制</button>
      <button id="pin-save" class="btn btn-sm" type="button" @click="handleSave">保存</button>
      <button
        id="pin-close"
        class="btn btn-sm btn-danger"
        type="button"
        title="关闭贴图 (Esc)"
        @click="onCloseClick"
      >
        ×
      </button>
    </div>
    <div
      id="pin-resize-handle"
      class="pin-resize-handle"
      title="拖拽缩放"
      @pointerdown="onResizePointerDown"
    />
  </div>
</template>
