<script lang="ts">
import type { Point } from '../types/sniplet';

export const ANNOT_MIN_ZOOM = 0.1;
export const ANNOT_MAX_ZOOM = 8;
export const ANNOT_ZOOM_STEP = 1.25;

export function clampCanvasZoom(scale: number): number {
  if (!Number.isFinite(scale) || scale <= 0) return 1;
  const clamped = Math.min(ANNOT_MAX_ZOOM, Math.max(ANNOT_MIN_ZOOM, scale));
  return Math.round(clamped * 100) / 100;
}

export function stepCanvasZoom(
  current: number,
  direction: 'in' | 'out',
  factor = ANNOT_ZOOM_STEP,
): number {
  const safeCurrent = Number.isFinite(current) && current > 0 ? current : 1;
  const next = direction === 'in' ? safeCurrent * factor : safeCurrent / factor;
  return clampCanvasZoom(next);
}

export function computeCanvasDisplayDimensions(params: {
  naturalWidth: number;
  naturalHeight: number;
  fitWidth: number;
  fitHeight: number;
  zoomMode: 'fit' | 'custom';
  zoomScale: number;
}): { width: number; height: number } {
  const natW = Math.max(1, params.naturalWidth);
  const natH = Math.max(1, params.naturalHeight);
  if (params.zoomMode === 'custom') {
    const scale = clampCanvasZoom(params.zoomScale);
    return {
      width: Math.max(1, Math.round(natW * scale)),
      height: Math.max(1, Math.round(natH * scale)),
    };
  }
  return {
    width: Math.max(1, Math.round(params.fitWidth > 0 ? params.fitWidth : natW)),
    height: Math.max(1, Math.round(params.fitHeight > 0 ? params.fitHeight : natH)),
  };
}

export function computeAnchoredZoomPan(params: {
  oldScale: number;
  newScale: number;
  oldPanX: number;
  oldPanY: number;
  cursorX: number;
  cursorY: number;
  stageCenterX: number;
  stageCenterY: number;
}): { panX: number; panY: number } {
  const safeOld = Number.isFinite(params.oldScale) && params.oldScale > 0 ? params.oldScale : 1;
  const safeNew = Number.isFinite(params.newScale) && params.newScale > 0 ? params.newScale : safeOld;
  const ratio = safeNew / safeOld;
  const offsetX = params.cursorX - params.stageCenterX;
  const offsetY = params.cursorY - params.stageCenterY;
  return {
    panX: Math.round((params.oldPanX * ratio + offsetX * (1 - ratio)) * 100) / 100 || 0,
    panY: Math.round((params.oldPanY * ratio + offsetY * (1 - ratio)) * 100) / 100 || 0,
  };
}

export function mapClientToCanvasPoint(
  clientX: number,
  clientY: number,
  canvasRect: { left: number; top: number; width: number; height: number },
  canvasWidth: number,
  canvasHeight: number,
): Point {
  if (canvasRect.width <= 0 || canvasRect.height <= 0) return { x: 0, y: 0 };
  const px = Math.round((clientX - canvasRect.left) * (canvasWidth / canvasRect.width));
  const py = Math.round((clientY - canvasRect.top) * (canvasHeight / canvasRect.height));
  return {
    x: Math.max(0, Math.min(canvasWidth, px)),
    y: Math.max(0, Math.min(canvasHeight, py)),
  };
}

export function isTextInputElement(el: EventTarget | null | undefined): boolean {
  if (!el || typeof el !== 'object') return false;
  const node = el as HTMLElement;
  const tag = typeof node.tagName === 'string' ? node.tagName.toUpperCase() : '';
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
  if (node.isContentEditable) return true;
  if (typeof node.getAttribute === 'function') {
    const ce = node.getAttribute('contenteditable');
    if (ce === '' || ce === 'true') return true;
  }
  return false;
}
</script>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import AnnotationToolbars from './AnnotationToolbars.vue';
import {
  AnnotationState,
  drawOpSelectionOverlay,
  getHandleCursor,
  getMaskBrushTipExtents,
  hexToRgba,
  hitTestHandle,
  hitTestOp,
  isEditableShape,
  normalizeRect,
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
    zoomMode?: 'fit' | 'custom';
    zoomScale?: number;
    panX?: number;
    panY?: number;
  }>(),
  {
    defaultFormat: 'png',
    busy: false,
    closeLabel: '关闭',
    zoomMode: 'fit',
    zoomScale: 1,
    panX: 0,
    panY: 0,
  },
);

const emit = defineEmits<{
  (e: 'copy', ops: BackendAnnotationOp[]): void;
  (e: 'save', ops: BackendAnnotationOp[], format: ExportFormat): void;
  (e: 'pin', ops: BackendAnnotationOp[]): void;
  (e: 'close'): void;
  (e: 'update:zoomMode', value: 'fit' | 'custom'): void;
  (e: 'update:zoomScale', value: number): void;
  (e: 'update:panX', value: number): void;
  (e: 'update:panY', value: number): void;
}>();

const stageRef = ref<HTMLDivElement | null>(null);
const canvasRef = ref<HTMLCanvasElement | null>(null);
const textInputRef = ref<HTMLInputElement | null>(null);

const annotationState = new AnnotationState();

// Default to Rectangle tool with contextual sub-bar open
const activeTool = ref<ToolKind | null>('rect');
const subbarOpen = ref(true);
const toolSettings = ref<PerToolSettings>(loadToolSettings());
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

// Zoom & Pan state (controlled via props + emits, with internal fallback)
const localZoomMode = ref<'fit' | 'custom'>(props.zoomMode);
const localZoomScale = ref<number>(clampCanvasZoom(props.zoomScale));
const localPanX = ref<number>(Number.isFinite(props.panX) ? props.panX : 0);
const localPanY = ref<number>(Number.isFinite(props.panY) ? props.panY : 0);
const panMode = ref(false);
const spacePressed = ref(false);
const isPanningCanvas = ref(false);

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
let activeInlineTextColor = toolSettings.value.text.color;
let activeInlineTextCanvasFs = toolSettings.value.text.fontSize;
let isTransformingOp = false;
let transformHandle: TransformHandle | null = null;
let transformOriginalOp: AnnotationOp | null = null;
let transformPreviewOp: AnnotationOp | null = null;
let panPointerId: number | null = null;
let panStartClientX = 0;
let panStartClientY = 0;
let panOriginX = 0;
let panOriginY = 0;
let rafRenderId = 0;
let resizeObserver: ResizeObserver | null = null;

const hasSelection = computed(() => selectedOpIndex.value >= 0);

const isPanActive = computed(() => panMode.value || spacePressed.value);

const effectiveCursor = computed(() => {
  if (isPanningCanvas.value) return 'grabbing';
  if (isPanActive.value) return 'grab';
  return canvasCursor.value;
});

const canvasStyle = computed(() => {
  const dims = computeCanvasDisplayDimensions({
    naturalWidth: naturalWidth.value,
    naturalHeight: naturalHeight.value,
    fitWidth: displayWidth.value,
    fitHeight: displayHeight.value,
    zoomMode: localZoomMode.value,
    zoomScale: localZoomScale.value,
  });
  const style: Record<string, string> = {
    cursor: effectiveCursor.value,
  };
  if (dims.width > 0 && dims.height > 0) {
    style.width = `${dims.width}px`;
    style.height = `${dims.height}px`;
  }
  if (localZoomMode.value === 'custom') {
    style.maxWidth = 'none';
    style.maxHeight = 'none';
    style.flexShrink = '0';
    style.transform = `translate3d(${localPanX.value}px, ${localPanY.value}px, 0)`;
  } else {
    style.transform = 'translate3d(0, 0, 0)';
  }
  return style;
});

function clamp(val: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, val));
}

function setZoomTransform(next: {
  zoomMode: 'fit' | 'custom';
  zoomScale: number;
  panX: number;
  panY: number;
}) {
  const clampedScale = clampCanvasZoom(next.zoomScale);
  const nextPanX = next.zoomMode === 'fit' ? 0 : Math.round(next.panX * 100) / 100 || 0;
  const nextPanY = next.zoomMode === 'fit' ? 0 : Math.round(next.panY * 100) / 100 || 0;
  localZoomMode.value = next.zoomMode;
  localZoomScale.value = clampedScale;
  localPanX.value = nextPanX;
  localPanY.value = nextPanY;
  emit('update:zoomMode', next.zoomMode);
  emit('update:zoomScale', clampedScale);
  emit('update:panX', nextPanX);
  emit('update:panY', nextPanY);
}

function getFitScale(): number {
  const natW = Math.max(1, naturalWidth.value);
  const canvas = canvasRef.value;
  if (canvas) {
    const rect = canvas.getBoundingClientRect();
    if (rect.width > 0) {
      return clampCanvasZoom(rect.width / natW);
    }
  }
  if (displayWidth.value > 0) {
    return clampCanvasZoom(displayWidth.value / natW);
  }
  return 1;
}

function getEffectiveZoom(): number {
  if (localZoomMode.value === 'custom') {
    return localZoomScale.value;
  }
  return getFitScale();
}

function getCanvasToCssScale(): number {
  const canvas = canvasRef.value;
  if (!canvas) return 1;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0) return 1;
  return canvas.width / rect.width;
}

function getHandleRadius(): number {
  return Math.max(2, Math.round(7 * getCanvasToCssScale()));
}

function clientToCanvasPoint(clientX: number, clientY: number): Point {
  const canvas = canvasRef.value;
  if (!canvas) return { x: 0, y: 0 };
  return mapClientToCanvasPoint(
    clientX,
    clientY,
    canvas.getBoundingClientRect(),
    canvas.width,
    canvas.height,
  );
}

function updateCanvasFitSize() {
  const stage = stageRef.value;
  if (!stage) return;
  const padX = 32;
  const padY = 32;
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
  if (index >= 0 && index < ops.length && isEditableShape(ops[index])) {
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
  if (panMode.value) {
    panMode.value = false;
    activeTool.value = kind;
    subbarOpen.value = true;
    return;
  }
  if (activeTool.value === kind) {
    subbarOpen.value = !subbarOpen.value;
  } else {
    activeTool.value = kind;
    subbarOpen.value = true;
  }
}

function onTogglePan() {
  commitInlineText(true);
  resetDragState();
  panMode.value = !panMode.value;
  if (panMode.value) {
    subbarOpen.value = false;
  } else if (activeTool.value !== null) {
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
  patchToolSettings('rect', { ...patch, filled: false });
  applySelectedOpUpdate((op) => {
    if (op.kind !== 'rect') return null;
    return {
      ...op,
      color: patch.color !== undefined ? hexToRgba(patch.color) : op.color,
      stroke_width: patch.strokeWidth !== undefined ? patch.strokeWidth : op.stroke_width,
      filled: false,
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
    activeInlineTextColor = toolSettings.value.text.color;
    activeInlineTextCanvasFs = toolSettings.value.text.fontSize;
    updateInlineTextPosition();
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
}

function onUpdateBlur(patch: Partial<PerToolSettings['blur']>) {
  patchToolSettings('blur', patch);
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
  return Math.max(12, Math.round(canvasFontSize / Math.max(0.125, scale)));
}

function updateInlineTextPosition() {
  if (!textInputVisible.value || !pendingTextPos) return;
  const canvas = canvasRef.value;
  const stage = stageRef.value;
  if (!canvas || !stage) return;
  const canvasRect = canvas.getBoundingClientRect();
  const stageRect = stage.getBoundingClientRect();
  const cx =
    canvasRect.left -
    stageRect.left +
    pendingTextPos.x * (canvasRect.width / Math.max(1, canvas.width));
  const cy =
    canvasRect.top -
    stageRect.top +
    pendingTextPos.y * (canvasRect.height / Math.max(1, canvas.height));
  textInputStyle.value = {
    left: `${clamp(cx, 8, Math.max(8, stageRect.width - 180))}px`,
    top: `${clamp(cy, 8, Math.max(8, stageRect.height - 40))}px`,
    color: activeInlineTextColor,
    fontSize: `${computeInlineCssFontSize(activeInlineTextCanvasFs)}px`,
  };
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
  spacePressed.value = false;
  pendingTextPos = pt;
  editingTextOpIndex = editIndex;
  activeInlineTextColor = colorCss;
  activeInlineTextCanvasFs = canvasFs;
  textInputValue.value = initialText;
  textInputVisible.value = true;
  updateInlineTextPosition();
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
  const { rx, ry } = getMaskBrushTipExtents(op.shape, op.brush_size);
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
  op.x = Math.round(minX - rx);
  op.y = Math.round(minY - ry);
  op.width = Math.max(1, Math.round(maxX - minX + rx * 2));
  op.height = Math.max(1, Math.round(maxY - minY + ry * 2));
}

function onStageWheel(e: WheelEvent) {
  if (!imageLoaded.value || e.deltaY === 0) return;
  e.preventDefault();
  const direction: 'in' | 'out' = e.deltaY < 0 ? 'in' : 'out';
  const oldScale = getEffectiveZoom();
  const newScale = stepCanvasZoom(oldScale, direction);
  const oldPanX = localZoomMode.value === 'custom' ? localPanX.value : 0;
  const oldPanY = localZoomMode.value === 'custom' ? localPanY.value : 0;

  let nextPanX = oldPanX;
  let nextPanY = oldPanY;
  const stage = stageRef.value;
  if (stage) {
    const stageRect = stage.getBoundingClientRect();
    if (stageRect.width > 0 && stageRect.height > 0) {
      const anchored = computeAnchoredZoomPan({
        oldScale,
        newScale,
        oldPanX,
        oldPanY,
        cursorX: e.clientX,
        cursorY: e.clientY,
        stageCenterX: stageRect.left + stageRect.width / 2,
        stageCenterY: stageRect.top + stageRect.height / 2,
      });
      nextPanX = anchored.panX;
      nextPanY = anchored.panY;
    }
  }

  setZoomTransform({
    zoomMode: 'custom',
    zoomScale: newScale,
    panX: nextPanX,
    panY: nextPanY,
  });
}

function onStageMouseDown(e: MouseEvent) {
  // Prevent browser middle-click autoscroll indicator
  if (e.button === 1) {
    e.preventDefault();
  }
}

function startCanvasPan(e: PointerEvent) {
  const currentScale = getEffectiveZoom();
  if (localZoomMode.value !== 'custom') {
    setZoomTransform({
      zoomMode: 'custom',
      zoomScale: currentScale,
      panX: 0,
      panY: 0,
    });
  }
  isPanningCanvas.value = true;
  panPointerId = e.pointerId;
  panStartClientX = e.clientX;
  panStartClientY = e.clientY;
  panOriginX = localPanX.value;
  panOriginY = localPanY.value;
  stageRef.value?.setPointerCapture?.(e.pointerId);
}

function endCanvasPan(pointerId?: number) {
  if (!isPanningCanvas.value) return;
  if (pointerId !== undefined && panPointerId !== null && pointerId !== panPointerId) return;
  const capturedId = panPointerId;
  isPanningCanvas.value = false;
  panPointerId = null;
  if (capturedId !== null) {
    try {
      stageRef.value?.releasePointerCapture?.(capturedId);
    } catch {
      // ignore if capture was already released
    }
  }
}

function onStagePointerDown(e: PointerEvent) {
  if (!imageLoaded.value || props.busy || isDrawingOp || isTransformingOp) return;
  const isMiddleDrag = e.button === 1;
  const isPanDrag = e.button === 0 && isPanActive.value;
  if (!isMiddleDrag && !isPanDrag) return;
  e.preventDefault();
  startCanvasPan(e);
}

function onStagePointerMove(e: PointerEvent) {
  if (!isPanningCanvas.value) return;
  if (panPointerId !== null && e.pointerId !== panPointerId) return;
  const nextPanX = panOriginX + (e.clientX - panStartClientX);
  const nextPanY = panOriginY + (e.clientY - panStartClientY);
  setZoomTransform({
    zoomMode: 'custom',
    zoomScale: localZoomScale.value,
    panX: nextPanX,
    panY: nextPanY,
  });
}

function onStagePointerUp(e: PointerEvent) {
  endCanvasPan(e.pointerId);
}

function onStagePointerCancel(e: PointerEvent) {
  endCanvasPan(e.pointerId);
}

function onPointerDown(e: PointerEvent) {
  const canvas = canvasRef.value;
  if (isPanActive.value || isPanningCanvas.value) return;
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
      draftOp = {
        kind: 'mosaic',
        x: pt.x,
        y: pt.y,
        width: 0,
        height: 0,
        shape: cfg.mosaic.shape,
        block_size: cfg.mosaic.blockSize,
        points: [[pt.x, pt.y]],
        brush_size: cfg.mosaic.brushSize,
      };
      syncMaskBrushBbox(draftOp);
      break;
    case 'blur':
      draftOp = {
        kind: 'blur',
        x: pt.x,
        y: pt.y,
        width: 0,
        height: 0,
        shape: cfg.blur.shape,
        radius: cfg.blur.radius,
        points: [[pt.x, pt.y]],
        brush_size: cfg.blur.brushSize,
      };
      syncMaskBrushBbox(draftOp);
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
  if (!imageLoaded.value || isPanningCanvas.value) return;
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
      if (!draftOp.points) {
        draftOp.points = [[dragStart.x, dragStart.y]];
      }
      appendStrokePoint(draftOp.points, pt, 2);
      syncMaskBrushBbox(draftOp);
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
  if (e.button !== 0 || isPanningCanvas.value) return;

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
      if (isEditableShape(draftOp)) {
        setSelectedOp(count - 1);
      } else {
        setSelectedOp(-1);
      }
      syncUndoRedo();
    }
    draftOp = null;
    renderScene();
  }
}

function onCanvasDblClick(e: MouseEvent) {
  if (!imageLoaded.value || props.busy || isPanActive.value || isPanningCanvas.value) return;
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
  if (e.code === 'Space' || e.key === ' ') {
    if (
      textInputVisible.value ||
      isTextInputElement(typeof document !== 'undefined' ? document.activeElement : null) ||
      isTextInputElement(e.target)
    ) {
      return;
    }
    e.preventDefault();
    spacePressed.value = true;
    return;
  }
  if (textInputVisible.value) return;
  if (
    !e.ctrlKey &&
    !e.metaKey &&
    !e.altKey &&
    e.key.toLowerCase() === 'h' &&
    !isTextInputElement(typeof document !== 'undefined' ? document.activeElement : null) &&
    !isTextInputElement(e.target)
  ) {
    e.preventDefault();
    onTogglePan();
    return;
  }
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

function onWindowKeyup(e: KeyboardEvent) {
  if (e.code === 'Space' || e.key === ' ') {
    if (spacePressed.value) {
      e.preventDefault();
      spacePressed.value = false;
    }
  }
}

function onWindowBlur() {
  spacePressed.value = false;
  endCanvasPan();
  resetDragState();
}

function loadImage(url: string) {
  const gen = ++loadGeneration;
  imageLoaded.value = false;
  resetDragState();
  textInputVisible.value = false;
  editingTextOpIndex = -1;
  selectedOpIndex.value = -1;
  panMode.value = false;
  activeTool.value = 'rect';
  subbarOpen.value = true;
  canvasCursor.value = 'crosshair';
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

watch(
  () => props.zoomMode,
  (v) => {
    localZoomMode.value = v;
    if (v === 'fit') {
      localPanX.value = 0;
      localPanY.value = 0;
    }
  },
);

watch(
  () => props.zoomScale,
  (v) => {
    localZoomScale.value = clampCanvasZoom(v);
  },
);

watch(
  () => props.panX,
  (v) => {
    localPanX.value = Number.isFinite(v) ? v : 0;
  },
);

watch(
  () => props.panY,
  (v) => {
    localPanY.value = Number.isFinite(v) ? v : 0;
  },
);

watch([localZoomMode, localZoomScale, localPanX, localPanY], () => {
  nextTick(() => {
    updateInlineTextPosition();
    if (imageLoaded.value) {
      scheduleRender();
    }
  });
});

defineExpose({
  getEffectiveZoom,
  getFitScale,
  clientToCanvasPoint,
  getOpsCount: () => annotationState.getOps().length,
  isSpacePressed: () => spacePressed.value,
  isPanMode: () => panMode.value,
  setPanMode: (enabled: boolean) => {
    panMode.value = enabled;
    if (enabled) subbarOpen.value = false;
  },
  isPanning: () => isPanningCanvas.value,
});

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown);
  window.addEventListener('keyup', onWindowKeyup);
  window.addEventListener('blur', onWindowBlur);
  if (stageRef.value && typeof ResizeObserver !== 'undefined') {
    resizeObserver = new ResizeObserver(() => {
      updateCanvasFitSize();
      updateInlineTextPosition();
      scheduleRender();
    });
    resizeObserver.observe(stageRef.value);
  }
  loadImage(props.imageUrl);
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown);
  window.removeEventListener('keyup', onWindowKeyup);
  window.removeEventListener('blur', onWindowBlur);
  endCanvasPan();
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
    <div
      ref="stageRef"
      class="annot-canvas-stage"
      :class="{
        'is-custom-zoom': localZoomMode === 'custom',
        'is-space-pan': isPanActive && !isPanningCanvas,
        'is-panning': isPanningCanvas,
      }"
      @wheel="onStageWheel"
      @mousedown="onStageMouseDown"
      @pointerdown="onStagePointerDown"
      @pointermove="onStagePointerMove"
      @pointerup="onStagePointerUp"
      @pointercancel="onStagePointerCancel"
    >
      <div v-if="!imageLoaded" class="annot-canvas-loading">正在加载高清原图...</div>
      <canvas
        v-show="imageLoaded"
        ref="canvasRef"
        class="annot-canvas-el"
        :class="{ 'is-custom-zoom': localZoomMode === 'custom' }"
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
        :show-pan-tool="true"
        :pan-mode="panMode"
        :close-label="closeLabel"
        :show-close-text="true"
        @tool-click="onToolClick"
        @toggle-pan="onTogglePan"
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

.annot-canvas-stage.is-space-pan {
  cursor: grab;
}

.annot-canvas-stage.is-panning {
  cursor: grabbing;
  user-select: none;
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
  will-change: transform;
}

.annot-canvas-el.is-custom-zoom {
  max-width: none;
  max-height: none;
  flex-shrink: 0;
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
