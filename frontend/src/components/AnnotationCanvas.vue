<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import AppleIcon from './AppleIcon.vue';
import {
  AnnotationState,
  drawOpSelectionOverlay,
  getHandleCursor,
  hexToRgba,
  hitTestHandle,
  hitTestOp,
  normalizeRect,
  renderAnnotations,
  transformOp,
  type TransformHandle,
} from '../lib/annotation-state';
import type {
  AnnotationOp,
  BackendAnnotationOp,
  EditorTool,
  ExportFormat,
  IconName,
  Point,
} from '../types/sniplet';

const props = withDefaults(
  defineProps<{
    imageUrl: string;
    imageWidth: number;
    imageHeight: number;
    defaultFormat?: ExportFormat;
    busy?: boolean;
  }>(),
  {
    defaultFormat: 'png',
    busy: false,
  },
);

const emit = defineEmits<{
  (e: 'copy', ops: BackendAnnotationOp[]): void;
  (e: 'save', ops: BackendAnnotationOp[], format: ExportFormat): void;
  (e: 'pin', ops: BackendAnnotationOp[]): void;
  (e: 'close'): void;
}>();

const TOOLS: Array<{ kind: EditorTool; icon: IconName; label: string }> = [
  { kind: 'select', icon: 'select', label: '选择与调整' },
  { kind: 'rect', icon: 'rect', label: '矩形' },
  { kind: 'arrow', icon: 'arrow', label: '箭头' },
  { kind: 'brush', icon: 'brush', label: '画笔' },
  { kind: 'text', icon: 'text', label: '文字' },
  { kind: 'mosaic', icon: 'mosaic', label: '马赛克' },
  { kind: 'blur', icon: 'blur', label: '模糊' },
];

const COLORS: Array<{ hex: string; label: string }> = [
  { hex: '#ef4444', label: '红色' },
  { hex: '#f59e0b', label: '橙色' },
  { hex: '#eab308', label: '黄色' },
  { hex: '#22c55e', label: '绿色' },
  { hex: '#3b82f6', label: '蓝色' },
  { hex: '#ffffff', label: '白色' },
];

const stageRef = ref<HTMLDivElement | null>(null);
const canvasRef = ref<HTMLCanvasElement | null>(null);
const textInputRef = ref<HTMLInputElement | null>(null);

const annotationState = new AnnotationState();

const activeTool = ref<EditorTool>('rect');
const activeColorHex = ref('#ef4444');
const strokeWidth = ref(4);
const exportFormat = ref<ExportFormat>(props.defaultFormat);
const canUndo = ref(false);
const canRedo = ref(false);
const selectedOpIndex = ref(-1);
const canvasCursor = ref('crosshair');

const naturalWidth = ref(Math.max(1, props.imageWidth || 1));
const naturalHeight = ref(Math.max(1, props.imageHeight || 1));
const displayWidth = ref(0);
const displayHeight = ref(0);
const imageLoaded = ref(false);

const textInputVisible = ref(false);
const textInputValue = ref('');
const textInputStyle = ref<Record<string, string>>({});

let baseImage: HTMLImageElement | null = null;
let loadGeneration = 0;
let isDrawingOp = false;
let draftOp: AnnotationOp | null = null;
let dragStart: Point | null = null;
let pendingTextPos: Point | null = null;
let isTransformingOp = false;
let transformHandle: TransformHandle | null = null;
let transformOriginalOp: AnnotationOp | null = null;
let transformPreviewOp: AnnotationOp | null = null;
let rafRenderId = 0;
let resizeObserver: ResizeObserver | null = null;

const hasSelection = computed(() => selectedOpIndex.value >= 0);

const canvasStyle = computed(() => {
  const style: Record<string, string> = {
    cursor: canvasCursor.value,
  };
  if (displayWidth.value > 0 && displayHeight.value > 0) {
    style.width = `${displayWidth.value}px`;
    style.height = `${displayHeight.value}px`;
  }
  return style;
});

function clamp(val: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, val));
}

function getCanvasToCssScale(): number {
  const canvas = canvasRef.value;
  if (!canvas) return 1;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0) return 1;
  return canvas.width / rect.width;
}

function getHandleRadius(): number {
  return Math.max(6, Math.round(7 * getCanvasToCssScale()));
}

function clientToCanvasPoint(clientX: number, clientY: number): Point {
  const canvas = canvasRef.value;
  if (!canvas) return { x: 0, y: 0 };
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return { x: 0, y: 0 };
  const px = Math.round((clientX - rect.left) * (canvas.width / rect.width));
  const py = Math.round((clientY - rect.top) * (canvas.height / rect.height));
  return {
    x: clamp(px, 0, canvas.width),
    y: clamp(py, 0, canvas.height),
  };
}

function updateCanvasFitSize() {
  const stage = stageRef.value;
  if (!stage) return;
  const padX = 24;
  const padY = 24;
  const availW = Math.max(64, stage.clientWidth - padX);
  const availH = Math.max(64, stage.clientHeight - padY);
  const imgW = Math.max(1, naturalWidth.value);
  const imgH = Math.max(1, naturalHeight.value);
  const scale = Math.min(availW / imgW, availH / imgH, 1);
  displayWidth.value = Math.max(1, Math.round(imgW * scale));
  displayHeight.value = Math.max(1, Math.round(imgH * scale));
}

function syncUndoRedo() {
  canUndo.value = annotationState.canUndo();
  canRedo.value = annotationState.canRedo();
  if (selectedOpIndex.value >= annotationState.count()) {
    selectedOpIndex.value = -1;
  }
}

function getEffectiveOps(): AnnotationOp[] {
  const ops = annotationState.getOps();
  if (
    isTransformingOp &&
    transformPreviewOp &&
    selectedOpIndex.value >= 0 &&
    selectedOpIndex.value < ops.length
  ) {
    ops[selectedOpIndex.value] = transformPreviewOp;
  }
  if (draftOp) {
    ops.push(draftOp);
  }
  return ops;
}

function renderScene() {
  const canvas = canvasRef.value;
  const ctx = canvas?.getContext('2d');
  if (!canvas || !baseImage || !ctx) return;

  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(baseImage, 0, 0);

  const ops = getEffectiveOps();
  if (ops.length > 0) {
    renderAnnotations(ctx, null, ops, { clear: false });
  }

  if (selectedOpIndex.value >= 0 && selectedOpIndex.value < ops.length) {
    const selected = ops[selectedOpIndex.value];
    if (selected) {
      drawOpSelectionOverlay(ctx, selected, getHandleRadius());
    }
  }
}

function scheduleRender() {
  if (rafRenderId !== 0) return;
  rafRenderId = requestAnimationFrame(() => {
    rafRenderId = 0;
    renderScene();
  });
}

function openInlineTextEditor(pt: Point) {
  const canvas = canvasRef.value;
  const stage = stageRef.value;
  if (!canvas || !stage) return;
  pendingTextPos = pt;
  const canvasRect = canvas.getBoundingClientRect();
  const stageRect = stage.getBoundingClientRect();
  const cx = canvasRect.left - stageRect.left + pt.x * (canvasRect.width / Math.max(1, canvas.width));
  const cy = canvasRect.top - stageRect.top + pt.y * (canvasRect.height / Math.max(1, canvas.height));
  textInputValue.value = '';
  textInputStyle.value = {
    left: `${clamp(cx, 8, Math.max(8, stageRect.width - 180))}px`,
    top: `${clamp(cy, 8, Math.max(8, stageRect.height - 40))}px`,
    color: activeColorHex.value,
  };
  textInputVisible.value = true;
  nextTick(() => {
    textInputRef.value?.focus();
  });
}

function commitInlineText(save: boolean) {
  if (!textInputVisible.value) return;
  const txt = textInputValue.value.trim();
  textInputVisible.value = false;
  if (save && txt && pendingTextPos) {
    const scale = Math.max(1, getCanvasToCssScale());
    const count = annotationState.push({
      kind: 'text',
      x: pendingTextPos.x,
      y: pendingTextPos.y,
      text: txt,
      color: hexToRgba(activeColorHex.value),
      font_size: Math.max(16, Math.round(strokeWidth.value * 5 * Math.min(2, scale))),
    });
    selectedOpIndex.value = count - 1;
    syncUndoRedo();
    renderScene();
  }
  pendingTextPos = null;
}

function findTopmostOpAt(pt: Point, tolerance: number): number {
  const ops = annotationState.getOps();
  for (let i = ops.length - 1; i >= 0; i--) {
    if (hitTestOp(ops[i], pt, tolerance)) {
      return i;
    }
  }
  return -1;
}

function onPointerDown(e: PointerEvent) {
  const canvas = canvasRef.value;
  if (e.button !== 0 || !canvas || !imageLoaded.value || props.busy) return;
  commitInlineText(true);
  const pt = clientToCanvasPoint(e.clientX, e.clientY);
  const handleRadius = getHandleRadius();
  const ops = annotationState.getOps();

  // 1. Check handles on currently selected annotation first
  if (selectedOpIndex.value >= 0 && selectedOpIndex.value < ops.length) {
    const selOp = ops[selectedOpIndex.value];
    const hitH = hitTestHandle(selOp, pt, handleRadius);
    if (hitH && (activeTool.value === 'select' || hitH !== 'move')) {
      isTransformingOp = true;
      transformHandle = hitH;
      transformOriginalOp = selOp;
      transformPreviewOp = selOp;
      dragStart = pt;
      canvas.setPointerCapture(e.pointerId);
      canvasCursor.value = hitH === 'rotate' ? 'grabbing' : getHandleCursor(hitH);
      renderScene();
      return;
    }
  }

  // 2. Select tool: hit-test any existing annotation
  if (activeTool.value === 'select') {
    const hitIdx = findTopmostOpAt(pt, handleRadius);
    selectedOpIndex.value = hitIdx;
    if (hitIdx >= 0) {
      const targetOp = ops[hitIdx];
      isTransformingOp = true;
      transformHandle = 'move';
      transformOriginalOp = targetOp;
      transformPreviewOp = targetOp;
      dragStart = pt;
      canvas.setPointerCapture(e.pointerId);
      canvasCursor.value = 'move';
    }
    renderScene();
    return;
  }

  // 3. Drawing tools
  selectedOpIndex.value = -1;

  if (activeTool.value === 'text') {
    openInlineTextEditor(pt);
    renderScene();
    return;
  }

  isDrawingOp = true;
  dragStart = pt;
  canvas.setPointerCapture(e.pointerId);
  const rgba = hexToRgba(activeColorHex.value);
  const sw = strokeWidth.value;

  switch (activeTool.value) {
    case 'rect':
      draftOp = {
        kind: 'rect',
        x: pt.x,
        y: pt.y,
        width: 0,
        height: 0,
        color: rgba,
        stroke_width: sw,
        filled: false,
      };
      break;
    case 'arrow':
      draftOp = {
        kind: 'arrow',
        x1: pt.x,
        y1: pt.y,
        x2: pt.x,
        y2: pt.y,
        color: rgba,
        stroke_width: sw,
      };
      break;
    case 'brush':
      draftOp = {
        kind: 'brush',
        points: [[pt.x, pt.y]],
        color: rgba,
        stroke_width: sw,
      };
      break;
    case 'mosaic':
      draftOp = {
        kind: 'mosaic',
        x: pt.x,
        y: pt.y,
        width: 0,
        height: 0,
        block_size: Math.max(8, sw * 3),
      };
      break;
    case 'blur':
      draftOp = {
        kind: 'blur',
        x: pt.x,
        y: pt.y,
        width: 0,
        height: 0,
        radius: Math.max(4, sw * 2),
      };
      break;
  }
  renderScene();
}

function updateHoverCursor(pt: Point) {
  const handleRadius = getHandleRadius();
  const ops = annotationState.getOps();
  if (selectedOpIndex.value >= 0 && selectedOpIndex.value < ops.length) {
    const h = hitTestHandle(ops[selectedOpIndex.value], pt, handleRadius);
    if (h && (activeTool.value === 'select' || h !== 'move')) {
      canvasCursor.value = getHandleCursor(h);
      return;
    }
  }
  if (activeTool.value === 'select') {
    const hitIdx = findTopmostOpAt(pt, handleRadius);
    canvasCursor.value = hitIdx >= 0 ? 'move' : 'default';
    return;
  }
  canvasCursor.value = activeTool.value === 'text' ? 'text' : 'crosshair';
}

function onPointerMove(e: PointerEvent) {
  if (!imageLoaded.value) return;
  const pt = clientToCanvasPoint(e.clientX, e.clientY);

  if (isTransformingOp && transformOriginalOp && transformHandle && dragStart) {
    transformPreviewOp = transformOp(transformOriginalOp, transformHandle, dragStart, pt);
    scheduleRender();
    return;
  }

  if (isDrawingOp && draftOp && dragStart) {
    if (draftOp.kind === 'rect' || draftOp.kind === 'mosaic' || draftOp.kind === 'blur') {
      const r = normalizeRect(dragStart.x, dragStart.y, pt.x, pt.y);
      draftOp.x = r.x;
      draftOp.y = r.y;
      draftOp.width = r.width;
      draftOp.height = r.height;
    } else if (draftOp.kind === 'arrow') {
      draftOp.x2 = pt.x;
      draftOp.y2 = pt.y;
    } else if (draftOp.kind === 'brush') {
      draftOp.points.push([pt.x, pt.y]);
    }
    scheduleRender();
    return;
  }

  updateHoverCursor(pt);
}

function resetDragState() {
  if (!isDrawingOp && !isTransformingOp) return;
  isDrawingOp = false;
  draftOp = null;
  isTransformingOp = false;
  transformHandle = null;
  transformOriginalOp = null;
  transformPreviewOp = null;
  dragStart = null;
  scheduleRender();
}

function onPointerUp(e: PointerEvent) {
  if (e.button !== 0) return;

  if (isTransformingOp && transformOriginalOp && transformHandle && dragStart) {
    const pt = clientToCanvasPoint(e.clientX, e.clientY);
    const movedEnough = Math.hypot(pt.x - dragStart.x, pt.y - dragStart.y) >= 1;
    if (movedEnough && selectedOpIndex.value >= 0) {
      const updated = transformOp(transformOriginalOp, transformHandle, dragStart, pt);
      annotationState.replaceAt(selectedOpIndex.value, updated);
      syncUndoRedo();
    }
    isTransformingOp = false;
    transformHandle = null;
    transformOriginalOp = null;
    transformPreviewOp = null;
    dragStart = null;
    updateHoverCursor(pt);
    renderScene();
    return;
  }

  if (isDrawingOp && draftOp) {
    isDrawingOp = false;
    dragStart = null;
    const valid =
      draftOp.kind === 'brush'
        ? draftOp.points.length >= 1
        : draftOp.kind === 'arrow'
          ? Math.hypot(draftOp.x2 - draftOp.x1, draftOp.y2 - draftOp.y1) >= 4
          : draftOp.kind === 'text'
            ? draftOp.text.length > 0
            : draftOp.width >= 3 && draftOp.height >= 3;
    if (valid) {
      const count = annotationState.push(draftOp);
      if (
        draftOp.kind === 'rect' ||
        draftOp.kind === 'arrow' ||
        draftOp.kind === 'brush' ||
        draftOp.kind === 'text'
      ) {
        selectedOpIndex.value = count - 1;
      }
      syncUndoRedo();
    } else {
      const pt = clientToCanvasPoint(e.clientX, e.clientY);
      const hitIdx = findTopmostOpAt(pt, getHandleRadius());
      if (hitIdx >= 0) {
        selectedOpIndex.value = hitIdx;
      }
    }
    draftOp = null;
    renderScene();
  }
}

function handleUndo() {
  commitInlineText(true);
  annotationState.undo();
  syncUndoRedo();
  renderScene();
}

function handleRedo() {
  commitInlineText(true);
  annotationState.redo();
  syncUndoRedo();
  renderScene();
}

function handleDeleteSelected() {
  if (selectedOpIndex.value < 0) return;
  annotationState.removeAt(selectedOpIndex.value);
  selectedOpIndex.value = -1;
  syncUndoRedo();
  renderScene();
}

function currentBackendOps(): BackendAnnotationOp[] {
  commitInlineText(true);
  return annotationState.toBackendOps({ x: 0, y: 0 });
}

function handleCopy() {
  if (props.busy) return;
  emit('copy', currentBackendOps());
}

function handleSave() {
  if (props.busy) return;
  emit('save', currentBackendOps(), exportFormat.value);
}

function handlePin() {
  if (props.busy) return;
  emit('pin', currentBackendOps());
}

function handleClose() {
  if (props.busy) return;
  commitInlineText(false);
  emit('close');
}

function onTextInputKeydown(e: KeyboardEvent) {
  if (e.key === 'Enter') {
    e.preventDefault();
    commitInlineText(true);
  } else if (e.key === 'Escape') {
    e.preventDefault();
    commitInlineText(false);
  }
}

function onWindowKeydown(e: KeyboardEvent) {
  if (textInputVisible.value) return;
  if (e.key === 'Escape') {
    e.preventDefault();
    handleClose();
    return;
  }
  if ((e.key === 'Delete' || e.key === 'Backspace') && selectedOpIndex.value >= 0) {
    const tag = (e.target as HTMLElement | null)?.tagName;
    if (tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT') {
      e.preventDefault();
      handleDeleteSelected();
      return;
    }
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') {
    e.preventDefault();
    if (e.shiftKey) {
      handleRedo();
    } else {
      handleUndo();
    }
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') {
    e.preventDefault();
    handleRedo();
    return;
  }
  if (e.key === 'Enter') {
    const tag = (e.target as HTMLElement | null)?.tagName;
    if (tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT' && tag !== 'BUTTON') {
      e.preventDefault();
      handleCopy();
    }
  }
}

function loadImage(url: string) {
  const gen = ++loadGeneration;
  imageLoaded.value = false;
  resetDragState();
  textInputVisible.value = false;
  selectedOpIndex.value = -1;
  annotationState.clear();
  syncUndoRedo();

  if (baseImage) {
    baseImage.onload = null;
    baseImage.onerror = null;
    baseImage.src = '';
    baseImage = null;
  }
  if (!url) return;

  const img = new Image();
  img.onload = () => {
    if (gen !== loadGeneration) return;
    baseImage = img;
    naturalWidth.value = Math.max(1, img.naturalWidth || props.imageWidth || 1);
    naturalHeight.value = Math.max(1, img.naturalHeight || props.imageHeight || 1);
    const canvas = canvasRef.value;
    if (canvas) {
      canvas.width = naturalWidth.value;
      canvas.height = naturalHeight.value;
    }
    imageLoaded.value = true;
    updateCanvasFitSize();
    renderScene();
  };
  img.src = url;
}

watch(
  () => props.imageUrl,
  (url) => {
    loadImage(url);
  },
);

watch(
  () => props.defaultFormat,
  (fmt) => {
    if (fmt === 'png' || fmt === 'jpeg' || fmt === 'bmp') {
      exportFormat.value = fmt;
    }
  },
);

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown);
  window.addEventListener('blur', resetDragState);
  if (stageRef.value && typeof ResizeObserver !== 'undefined') {
    resizeObserver = new ResizeObserver(() => {
      updateCanvasFitSize();
      scheduleRender();
    });
    resizeObserver.observe(stageRef.value);
  }
  loadImage(props.imageUrl);
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown);
  window.removeEventListener('blur', resetDragState);
  if (resizeObserver) {
    resizeObserver.disconnect();
    resizeObserver = null;
  }
  if (rafRenderId !== 0) {
    cancelAnimationFrame(rafRenderId);
    rafRenderId = 0;
  }
  if (baseImage) {
    baseImage.onload = null;
    baseImage.onerror = null;
    baseImage.src = '';
    baseImage = null;
  }
  annotationState.clear();
});
</script>

<template>
  <div class="annot-canvas-shell">
    <div ref="stageRef" class="annot-canvas-stage">
      <div v-if="!imageLoaded" class="annot-canvas-loading">正在加载高清原图...</div>
      <canvas
        v-show="imageLoaded"
        ref="canvasRef"
        class="annot-canvas-el"
        :style="canvasStyle"
        @pointerdown="onPointerDown"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @pointercancel="resetDragState"
      />
      <input
        ref="textInputRef"
        v-model="textInputValue"
        class="text-input-float annot-text-input"
        :class="{ hidden: !textInputVisible }"
        :style="textInputStyle"
        type="text"
        placeholder="输入文字后按 Enter"
        @keydown="onTextInputKeydown"
      />
    </div>

    <div class="annot-canvas-toolbar-wrap">
      <div class="annot-canvas-toolbar liquid-glass" role="toolbar" aria-label="历史标注工具栏">
        <div class="annot-group">
          <button
            v-for="tool in TOOLS"
            :key="tool.kind"
            class="btn btn-sm btn-icon"
            :class="{ active: activeTool === tool.kind }"
            :data-tool="tool.kind"
            type="button"
            :disabled="busy"
            :title="tool.label"
            :aria-label="tool.label"
            @click="activeTool = tool.kind"
          >
            <AppleIcon :name="tool.icon" :size="15" />
          </button>
        </div>

        <span class="toolbar-sep" />
        <div class="annot-swatches">
          <button
            v-for="c in COLORS"
            :key="c.hex"
            class="color-swatch"
            :class="{ active: activeColorHex === c.hex }"
            :data-color="c.hex"
            :style="{ background: c.hex }"
            type="button"
            :disabled="busy"
            :title="c.label"
            :aria-label="c.label"
            @click="activeColorHex = c.hex"
          />
        </div>

        <select
          v-model.number="strokeWidth"
          class="toolbar-select"
          aria-label="线宽"
          title="线宽"
          :disabled="busy"
        >
          <option :value="2">细</option>
          <option :value="4">中</option>
          <option :value="8">粗</option>
        </select>

        <span class="toolbar-sep" />
        <div class="annot-group">
          <button
            class="btn btn-sm btn-icon"
            type="button"
            title="撤销 (Ctrl+Z)"
            aria-label="撤销"
            :disabled="busy || !canUndo"
            @click="handleUndo"
          >
            <AppleIcon name="undo" :size="15" />
          </button>
          <button
            class="btn btn-sm btn-icon"
            type="button"
            title="重做 (Ctrl+Y)"
            aria-label="重做"
            :disabled="busy || !canRedo"
            @click="handleRedo"
          >
            <AppleIcon name="redo" :size="15" />
          </button>
          <button
            v-if="hasSelection"
            class="btn btn-sm btn-icon btn-danger"
            type="button"
            :disabled="busy"
            title="删除选中标注 (Delete)"
            aria-label="删除选中标注"
            @click="handleDeleteSelected"
          >
            <AppleIcon name="trash" :size="15" />
          </button>
        </div>

        <span class="toolbar-sep" />
        <select
          v-model="exportFormat"
          class="toolbar-select"
          aria-label="保存格式"
          title="保存格式"
          :disabled="busy"
        >
          <option value="png">PNG</option>
          <option value="jpeg">JPEG</option>
          <option value="bmp">BMP</option>
        </select>

        <div class="annot-group">
          <button
            class="btn btn-sm"
            type="button"
            title="置顶贴图"
            :disabled="busy || !imageLoaded"
            @click="handlePin"
          >
            <AppleIcon name="pin" :size="14" />
            <span>贴图</span>
          </button>
          <button
            class="btn btn-sm"
            type="button"
            title="保存图片"
            :disabled="busy || !imageLoaded"
            @click="handleSave"
          >
            <AppleIcon name="save" :size="14" />
            <span>保存</span>
          </button>
          <button
            class="btn btn-sm btn-primary"
            type="button"
            title="复制到剪贴板 (Enter)"
            :disabled="busy || !imageLoaded"
            @click="handleCopy"
          >
            <AppleIcon name="copy" :size="14" />
            <span>复制</span>
          </button>
          <button
            class="btn btn-sm btn-icon btn-danger"
            type="button"
            title="关闭 (Esc)"
            aria-label="关闭"
            :disabled="busy"
            @click="handleClose"
          >
            <AppleIcon name="close" :size="15" />
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.annot-canvas-shell {
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 100%;
  min-height: 0;
  background: var(--color-canvas, #f5f5f7);
  overflow: hidden;
}

.annot-canvas-stage {
  position: relative;
  flex: 1;
  min-height: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
  overflow: hidden;
}

.annot-canvas-loading {
  color: var(--color-ink-secondary, #6e6e73);
  font-size: 13px;
}

.annot-canvas-el {
  display: block;
  max-width: 100%;
  max-height: 100%;
  border-radius: 10px;
  border: 1px solid var(--color-border-strong, rgba(0, 0, 0, 0.14));
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.18);
  touch-action: none;
}

.annot-text-input {
  position: absolute;
}

.annot-canvas-toolbar-wrap {
  flex-shrink: 0;
  display: flex;
  justify-content: center;
  padding: 0 16px 14px;
}

.annot-canvas-toolbar {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-wrap: wrap;
  gap: 6px;
  padding: 6px 10px;
  border-radius: 14px;
  box-shadow: 0 10px 28px rgba(0, 0, 0, 0.16);
}

.annot-group {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.annot-swatches {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 2px;
}

.annot-canvas-toolbar .btn {
  border-radius: 9px;
}

.annot-canvas-toolbar .btn-icon {
  width: 30px;
  height: 28px;
  padding: 0;
}

.annot-canvas-toolbar .btn:active:not(:disabled) {
  transform: scale(0.97);
}

.hidden {
  display: none !important;
}
</style>
