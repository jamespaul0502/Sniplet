<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import AnnotationToolbars from './AnnotationToolbars.vue';
import {
  AnnotationState,
  drawOpSelectionOverlay,
  getHandleCursor,
  getMaskShape,
  hexToRgba,
  hitTestHandle,
  hitTestOp,
  isEditableShape,
  normalizeRect,
  normalizeSquareRect,
  renderAnnotations,
  rgbaToCss,
  transformOp,
  type TransformHandle,
} from '../lib/annotation-state';
import {
  loadToolSettings,
  saveToolSettings,
  type PerToolSettings,
} from '../lib/tool-settings';
import type {
  AnnotationOp,
  BackendAnnotationOp,
  ExportFormat,
  Point,
  ToolKind,
} from '../types/sniplet';

const props = withDefaults(
  defineProps<{
    imageUrl: string;
    imageWidth: number;
    imageHeight: number;
    defaultFormat?: ExportFormat;
    busy?: boolean;
    closeLabel?: string;
  }>(),
  {
    defaultFormat: 'png',
    busy: false,
    closeLabel: '关闭',
  },
);

const emit = defineEmits<{
  (e: 'copy', ops: BackendAnnotationOp[]): void;
  (e: 'save', ops: BackendAnnotationOp[], format: ExportFormat): void;
  (e: 'pin', ops: BackendAnnotationOp[]): void;
  (e: 'close'): void;
}>();

const stageRef = ref<HTMLDivElement | null>(null);
const canvasRef = ref<HTMLCanvasElement | null>(null);
const textInputRef = ref<HTMLInputElement | null>(null);

const annotationState = new AnnotationState();

// Restrained default: start with clean single-row primary dock (subbar closed until a tool is clicked)
const activeTool = ref<ToolKind | null>(null);
const subbarOpen = ref(false);
const toolSettings = ref<PerToolSettings>(loadToolSettings());
const exportFormat = ref<ExportFormat>(props.defaultFormat);
const canUndo = ref(false);
const canRedo = ref(false);
const selectedOpIndex = ref(-1);
const canvasCursor = ref('default');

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
let editingTextOpIndex = -1;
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

function setSelectedOp(index: number) {
  const ops = annotationState.getOps();
  if (index >= 0 && index < ops.length) {
    selectedOpIndex.value = index;
    const op = ops[index];
    if (subbarOpen.value) {
      activeTool.value = op.kind;
    }
    if (op.kind === 'text') {
      toolSettings.value = {
        ...toolSettings.value,
        text: { ...toolSettings.value.text, fontSize: Math.max(10, Math.round(op.font_size ?? 24)) },
      };
    } else if (op.kind === 'mosaic') {
      toolSettings.value = {
        ...toolSettings.value,
        mosaic: {
          ...toolSettings.value.mosaic,
          shape: getMaskShape(op),
          blockSize: Math.max(4, Math.min(32, Math.round(op.block_size ?? 12))),
        },
      };
    } else if (op.kind === 'blur') {
      toolSettings.value = {
        ...toolSettings.value,
        blur: {
          ...toolSettings.value.blur,
          shape: getMaskShape(op),
          radius: Math.max(2, Math.min(24, Math.round(op.radius ?? 8))),
        },
      };
    }
  } else {
    selectedOpIndex.value = -1;
  }
}

function syncUndoRedo() {
  canUndo.value = annotationState.canUndo();
  canRedo.value = annotationState.canRedo();
  const ops = annotationState.getOps();
  if (selectedOpIndex.value >= ops.length || selectedOpIndex.value < 0) {
    selectedOpIndex.value = -1;
  }
}

function onToolClick(kind: ToolKind) {
  if (activeTool.value === kind) {
    subbarOpen.value = !subbarOpen.value;
  } else {
    activeTool.value = kind;
    subbarOpen.value = true;
  }
}

function patchToolSettings<K extends keyof PerToolSettings>(
  key: K,
  patch: Partial<PerToolSettings[K]>,
) {
  toolSettings.value = {
    ...toolSettings.value,
    [key]: { ...toolSettings.value[key], ...patch },
  };
  saveToolSettings(toolSettings.value);
}

function applySelectedOpUpdate(updater: (op: AnnotationOp) => AnnotationOp | null) {
  if (selectedOpIndex.value < 0) return;
  const ops = annotationState.getOps();
  const curr = ops[selectedOpIndex.value];
  if (!curr) return;
  const next = updater(curr);
  if (!next) return;
  annotationState.replaceAt(selectedOpIndex.value, next);
  syncUndoRedo();
  renderScene();
}

function onUpdateRect(patch: Partial<PerToolSettings['rect']>) {
  patchToolSettings('rect', patch);
  applySelectedOpUpdate((op) => {
    if (op.kind !== 'rect') return null;
    return {
      ...op,
      color: patch.color !== undefined ? hexToRgba(patch.color) : op.color,
      stroke_width: patch.strokeWidth !== undefined ? patch.strokeWidth : op.stroke_width,
      filled: patch.filled !== undefined ? patch.filled : op.filled,
    };
  });
}

function onUpdateArrow(patch: Partial<PerToolSettings['arrow']>) {
  patchToolSettings('arrow', patch);
  applySelectedOpUpdate((op) => {
    if (op.kind !== 'arrow') return null;
    return {
      ...op,
      color: patch.color !== undefined ? hexToRgba(patch.color) : op.color,
      stroke_width: patch.strokeWidth !== undefined ? patch.strokeWidth : op.stroke_width,
    };
  });
}

function onUpdateBrush(patch: Partial<PerToolSettings['brush']>) {
  patchToolSettings('brush', patch);
  applySelectedOpUpdate((op) => {
    if (op.kind !== 'brush') return null;
    return {
      ...op,
      color: patch.color !== undefined ? hexToRgba(patch.color) : op.color,
      stroke_width: patch.strokeWidth !== undefined ? patch.strokeWidth : op.stroke_width,
    };
  });
}

function onUpdateText(patch: Partial<PerToolSettings['text']>) {
  patchToolSettings('text', patch);
  if (textInputVisible.value) {
    textInputStyle.value = {
      ...textInputStyle.value,
      color: toolSettings.value.text.color,
      fontSize: `${computeInlineCssFontSize(toolSettings.value.text.fontSize)}px`,
    };
  }
  applySelectedOpUpdate((op) => {
    if (op.kind !== 'text') return null;
    return {
      ...op,
      color: patch.color !== undefined ? hexToRgba(patch.color) : op.color,
      font_size: patch.fontSize !== undefined ? patch.fontSize : op.font_size,
    };
  });
}

function onUpdateMosaic(patch: Partial<PerToolSettings['mosaic']>) {
  patchToolSettings('mosaic', patch);
  applySelectedOpUpdate((op) => {
    if (op.kind !== 'mosaic') return null;
    const nextOp = { ...op };
    if (patch.blockSize !== undefined) {
      nextOp.block_size = patch.blockSize;
    }
    if (patch.brushSize !== undefined && getMaskShape(op) === 'brush') {
      nextOp.brush_size = patch.brushSize;
    }
    if (patch.shape !== undefined && patch.shape !== 'brush' && getMaskShape(op) !== 'brush') {
      nextOp.shape = patch.shape;
      if (patch.shape === 'circle') {
        const side = Math.max(nextOp.width, nextOp.height);
        nextOp.width = side;
        nextOp.height = side;
      }
    }
    return nextOp;
  });
}

function onUpdateBlur(patch: Partial<PerToolSettings['blur']>) {
  patchToolSettings('blur', patch);
  applySelectedOpUpdate((op) => {
    if (op.kind !== 'blur') return null;
    const nextOp = { ...op };
    if (patch.radius !== undefined) {
      nextOp.radius = patch.radius;
    }
    if (patch.brushSize !== undefined && getMaskShape(op) === 'brush') {
      nextOp.brush_size = patch.brushSize;
    }
    if (patch.shape !== undefined && patch.shape !== 'brush' && getMaskShape(op) !== 'brush') {
      nextOp.shape = patch.shape;
      if (patch.shape === 'circle') {
        const side = Math.max(nextOp.width, nextOp.height);
        nextOp.width = side;
        nextOp.height = side;
      }
    }
    return nextOp;
  });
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

function computeInlineCssFontSize(canvasFontSize: number): number {
  const scale = getCanvasToCssScale();
  return Math.max(12, Math.round(canvasFontSize / Math.max(0.25, scale)));
}

function openInlineTextEditor(
  pt: Point,
  initialText = '',
  editIndex = -1,
  colorCss = toolSettings.value.text.color,
  canvasFs = toolSettings.value.text.fontSize,
) {
  const canvas = canvasRef.value;
  const stage = stageRef.value;
  if (!canvas || !stage) return;
  pendingTextPos = pt;
  editingTextOpIndex = editIndex;
  const canvasRect = canvas.getBoundingClientRect();
  const stageRect = stage.getBoundingClientRect();
  const cx = canvasRect.left - stageRect.left + pt.x * (canvasRect.width / Math.max(1, canvas.width));
  const cy = canvasRect.top - stageRect.top + pt.y * (canvasRect.height / Math.max(1, canvas.height));
  textInputValue.value = initialText;
  textInputStyle.value = {
    left: `${clamp(cx, 8, Math.max(8, stageRect.width - 180))}px`,
    top: `${clamp(cy, 8, Math.max(8, stageRect.height - 40))}px`,
    color: colorCss,
    fontSize: `${computeInlineCssFontSize(canvasFs)}px`,
  };
  textInputVisible.value = true;
  nextTick(() => {
    textInputRef.value?.focus();
    if (initialText) {
      textInputRef.value?.select();
    }
  });
}

function commitInlineText(save: boolean) {
  if (!textInputVisible.value) return;
  const txt = textInputValue.value.trim();
  const editIdx = editingTextOpIndex;
  textInputVisible.value = false;
  editingTextOpIndex = -1;

  if (save && txt && pendingTextPos) {
    const fs = Math.max(10, Math.round(toolSettings.value.text.fontSize));
    if (editIdx >= 0) {
      const ops = annotationState.getOps();
      const orig = ops[editIdx];
      if (orig && orig.kind === 'text') {
        annotationState.replaceAt(editIdx, {
          ...orig,
          text: txt,
          font_size: fs,
        });
        setSelectedOp(editIdx);
        syncUndoRedo();
        renderScene();
      }
    } else {
      const count = annotationState.push({
        kind: 'text',
        x: pendingTextPos.x,
        y: pendingTextPos.y,
        text: txt,
        color: hexToRgba(toolSettings.value.text.color),
        font_size: fs,
      });
      setSelectedOp(count - 1);
      syncUndoRedo();
      renderScene();
    }
  }
  pendingTextPos = null;
}

function findTopmostEditableOpAt(pt: Point, tolerance: number): number {
  const ops = annotationState.getOps();
  for (let i = ops.length - 1; i >= 0; i--) {
    if (isEditableShape(ops[i]) && hitTestOp(ops[i], pt, tolerance)) {
      return i;
    }
  }
  return -1;
}

function appendStrokePoint(points: Array<[number, number]>, pt: Point, minDist = 2) {
  const last = points[points.length - 1];
  if (!last || Math.hypot(pt.x - last[0], pt.y - last[1]) >= minDist) {
    points.push([pt.x, pt.y]);
  }
}

function syncMaskBrushBbox(op: Extract<AnnotationOp, { kind: 'mosaic' | 'blur' }>) {
  const pts = op.points;
  if (!pts || pts.length === 0) return;
  const r = Math.max(4, (op.brush_size ?? 26) / 2);
  let minX = pts[0][0];
  let minY = pts[0][1];
  let maxX = pts[0][0];
  let maxY = pts[0][1];
  for (let i = 1; i < pts.length; i++) {
    if (pts[i][0] < minX) minX = pts[i][0];
    if (pts[i][1] < minY) minY = pts[i][1];
    if (pts[i][0] > maxX) maxX = pts[i][0];
    if (pts[i][1] > maxY) maxY = pts[i][1];
  }
  op.x = Math.round(minX - r);
  op.y = Math.round(minY - r);
  op.width = Math.max(1, Math.round(maxX - minX + r * 2));
  op.height = Math.max(1, Math.round(maxY - minY + r * 2));
}

function onPointerDown(e: PointerEvent) {
  const canvas = canvasRef.value;
  if (e.button !== 0 || !canvas || !imageLoaded.value || props.busy) return;
  commitInlineText(true);
  const pt = clientToCanvasPoint(e.clientX, e.clientY);
  const handleRadius = getHandleRadius();
  const ops = annotationState.getOps();

  // 1. Currently selected annotation: ANY handle OR body ('move') works immediately in ANY tool!
  if (selectedOpIndex.value >= 0 && selectedOpIndex.value < ops.length) {
    const selOp = ops[selectedOpIndex.value];
    const hitH = hitTestHandle(selOp, pt, handleRadius);
    if (hitH) {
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

  // 2. Direct hit on ANY existing annotation (all 6 kinds!) -> select & immediately drag-move!
  const hitIdx = findTopmostEditableOpAt(pt, handleRadius);
  if (hitIdx >= 0) {
    setSelectedOp(hitIdx);
    const targetOp = ops[hitIdx];
    isTransformingOp = true;
    transformHandle = 'move';
    transformOriginalOp = targetOp;
    transformPreviewOp = targetOp;
    dragStart = pt;
    canvas.setPointerCapture(e.pointerId);
    canvasCursor.value = 'move';
    renderScene();
    return;
  }

  // 3. Empty area: deselect; if no tool selected yet, do nothing
  setSelectedOp(-1);
  if (activeTool.value === null) {
    renderScene();
    return;
  }

  if (activeTool.value === 'text') {
    openInlineTextEditor(pt);
    renderScene();
    return;
  }

  isDrawingOp = true;
  dragStart = pt;
  canvas.setPointerCapture(e.pointerId);
  const cfg = toolSettings.value;

  switch (activeTool.value) {
    case 'rect':
      draftOp = {
        kind: 'rect',
        x: pt.x,
        y: pt.y,
        width: 0,
        height: 0,
        color: hexToRgba(cfg.rect.color),
        stroke_width: cfg.rect.strokeWidth,
        filled: cfg.rect.filled,
      };
      break;
    case 'arrow':
      draftOp = {
        kind: 'arrow',
        x1: pt.x,
        y1: pt.y,
        x2: pt.x,
        y2: pt.y,
        color: hexToRgba(cfg.arrow.color),
        stroke_width: cfg.arrow.strokeWidth,
      };
      break;
    case 'brush':
      draftOp = {
        kind: 'brush',
        points: [[pt.x, pt.y]],
        color: hexToRgba(cfg.brush.color),
        stroke_width: cfg.brush.strokeWidth,
      };
      break;
    case 'mosaic':
      draftOp =
        cfg.mosaic.shape === 'brush'
          ? {
              kind: 'mosaic',
              x: pt.x,
              y: pt.y,
              width: 0,
              height: 0,
              shape: 'brush',
              block_size: cfg.mosaic.blockSize,
              points: [[pt.x, pt.y]],
              brush_size: cfg.mosaic.brushSize,
            }
          : {
              kind: 'mosaic',
              x: pt.x,
              y: pt.y,
              width: 0,
              height: 0,
              shape: cfg.mosaic.shape,
              block_size: cfg.mosaic.blockSize,
            };
      break;
    case 'blur':
      draftOp =
        cfg.blur.shape === 'brush'
          ? {
              kind: 'blur',
              x: pt.x,
              y: pt.y,
              width: 0,
              height: 0,
              shape: 'brush',
              radius: cfg.blur.radius,
              points: [[pt.x, pt.y]],
              brush_size: cfg.blur.brushSize,
            }
          : {
              kind: 'blur',
              x: pt.x,
              y: pt.y,
              width: 0,
              height: 0,
              shape: cfg.blur.shape,
              radius: cfg.blur.radius,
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
    if (h) {
      canvasCursor.value = getHandleCursor(h);
      return;
    }
  }
  const hitIdx = findTopmostEditableOpAt(pt, handleRadius);
  if (hitIdx >= 0) {
    canvasCursor.value = 'move';
    return;
  }
  if (activeTool.value === null) {
    canvasCursor.value = 'default';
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
    if (draftOp.kind === 'rect') {
      const r = normalizeRect(dragStart.x, dragStart.y, pt.x, pt.y);
      draftOp.x = r.x;
      draftOp.y = r.y;
      draftOp.width = r.width;
      draftOp.height = r.height;
    } else if (draftOp.kind === 'mosaic' || draftOp.kind === 'blur') {
      if (draftOp.points) {
        appendStrokePoint(draftOp.points, pt, 2);
        syncMaskBrushBbox(draftOp);
      } else {
        const r =
          draftOp.shape === 'circle'
            ? normalizeSquareRect(dragStart.x, dragStart.y, pt.x, pt.y)
            : normalizeRect(dragStart.x, dragStart.y, pt.x, pt.y);
        draftOp.x = r.x;
        draftOp.y = r.y;
        draftOp.width = r.width;
        draftOp.height = r.height;
      }
    } else if (draftOp.kind === 'arrow') {
      draftOp.x2 = pt.x;
      draftOp.y2 = pt.y;
    } else if (draftOp.kind === 'brush') {
      appendStrokePoint(draftOp.points, pt, 1.5);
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
    if ((draftOp.kind === 'mosaic' || draftOp.kind === 'blur') && draftOp.points) {
      syncMaskBrushBbox(draftOp);
    }
    const valid =
      draftOp.kind === 'brush'
        ? draftOp.points.length >= 1
        : draftOp.kind === 'arrow'
          ? Math.hypot(draftOp.x2 - draftOp.x1, draftOp.y2 - draftOp.y1) >= 4
          : draftOp.kind === 'text'
            ? draftOp.text.length > 0
            : (draftOp.kind === 'mosaic' || draftOp.kind === 'blur') && draftOp.points
              ? draftOp.points.length >= 1
              : draftOp.width >= 3 && draftOp.height >= 3;
    if (valid) {
      const count = annotationState.push(draftOp);
      setSelectedOp(count - 1);
      syncUndoRedo();
    }
    draftOp = null;
    renderScene();
  }
}

function onCanvasDblClick(e: MouseEvent) {
  if (!imageLoaded.value || props.busy) return;
  const pt = clientToCanvasPoint(e.clientX, e.clientY);
  const ops = annotationState.getOps();
  for (let i = ops.length - 1; i >= 0; i--) {
    const op = ops[i];
    if (op.kind === 'text' && hitTestOp(op, pt, getHandleRadius())) {
      setSelectedOp(i);
      const fs = Math.max(10, Math.round(op.font_size ?? 24));
      toolSettings.value = {
        ...toolSettings.value,
        text: { ...toolSettings.value.text, fontSize: fs },
      };
      openInlineTextEditor({ x: op.x, y: op.y }, op.text, i, rgbaToCss(hexToRgba(op.color)), fs);
      return;
    }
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
  setSelectedOp(-1);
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
  editingTextOpIndex = -1;
  selectedOpIndex.value = -1;
  activeTool.value = null;
  subbarOpen.value = false;
  toolSettings.value = loadToolSettings();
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
        @dblclick="onCanvasDblClick"
      />
      <input
        ref="textInputRef"
        v-model="textInputValue"
        class="text-input-float liquid-glass annot-text-input"
        :class="{ hidden: !textInputVisible }"
        :style="textInputStyle"
        type="text"
        placeholder="输入文字后按 Enter"
        @keydown="onTextInputKeydown"
      />
    </div>

    <div class="annot-canvas-toolbar-wrap">
      <AnnotationToolbars
        :active-tool="activeTool"
        :subbar-open="subbarOpen"
        subbar-placement="above"
        :tool-settings="toolSettings"
        :export-format="exportFormat"
        :can-undo="canUndo"
        :can-redo="canRedo"
        :has-selection="hasSelection"
        :busy="busy"
        :export-disabled="!imageLoaded"
        :close-label="closeLabel"
        :show-close-text="true"
        @tool-click="onToolClick"
        @update-rect="onUpdateRect"
        @update-arrow="onUpdateArrow"
        @update-brush="onUpdateBrush"
        @update-text="onUpdateText"
        @update-mosaic="onUpdateMosaic"
        @update-blur="onUpdateBlur"
        @update:export-format="exportFormat = $event"
        @undo="handleUndo"
        @redo="handleRedo"
        @delete-selected="handleDeleteSelected"
        @pin="handlePin"
        @save="handleSave"
        @copy="handleCopy"
        @close="handleClose"
      />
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

.hidden {
  display: none !important;
}
</style>
