<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue';
import AppleIcon from '../components/AppleIcon.vue';
import {
  copyAnnotatedToClipboard,
  getActiveCaptureSession,
  getSettings,
  hideOverlay,
  listenEvent,
  pinAnnotatedImage,
  saveImageDialogOrPath,
  showOverlayReady,
  startCaptureSession,
  startScrollCapture,
} from '../lib/tauri-bridge';
import {
  AnnotationState,
  computeToolbarPosition,
  drawOpSelectionOverlay,
  getHandleCursor,
  getRectHandlePositions,
  hexToRgba,
  hitTestHandle,
  hitTestOp,
  hitTestRectHandle,
  normalizeRect,
  renderAnnotations,
  resizeRectByHandle,
  resolveMonitorClientBounds,
  rgbaToCss,
  transformOp,
  type RectResizeHandle,
  type TransformHandle,
} from '../lib/annotation-state';
import type {
  AnnotationOp,
  AppSettings,
  CaptureSessionPayload,
  EditorTool,
  ExportFormat,
  IconName,
  MaskShape,
  Point,
  Rect,
  TauriErrorLike,
} from '../types/sniplet';

const TOOLS: Array<{ kind: EditorTool; icon: IconName; label: string }> = [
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

const FONT_SIZES = [14, 18, 24, 32, 48, 64] as const;
const MASK_BRUSH_SIZES = [
  { size: 14, label: '细 (14px)' },
  { size: 24, label: '中 (24px)' },
  { size: 36, label: '粗 (36px)' },
  { size: 52, label: '特粗 (52px)' },
] as const;

type OverlayPhase = 'select' | 'annotate' | 'scroll_ready';

const canvasRef = ref<HTMLCanvasElement | null>(null);
const toolbarRef = ref<HTMLDivElement | null>(null);
const scrollBarRef = ref<HTMLDivElement | null>(null);
const textInputRef = ref<HTMLInputElement | null>(null);

const annotationState = new AnnotationState();

const isHistoryAnnotate = ref(false);
const isScrollMode = ref(false);
const phase = ref<OverlayPhase>('select');
const activeTool = ref<EditorTool>('rect');
const activeColorHex = ref('#ef4444');
const strokeWidth = ref(4);
const fontSize = ref(24);
const maskShape = ref<MaskShape>('rect');
const maskBrushSize = ref(24);
const exportFormat = ref<ExportFormat>('png');
const canUndo = ref(false);
const canRedo = ref(false);
const selectedOpIndex = ref(-1);
const selectedOpKind = ref<AnnotationOp['kind'] | null>(null);
const canvasCursor = ref('crosshair');

const selectionInfoVisible = ref(false);
const selectionInfoText = ref('');
const selectionInfoStyle = ref<Record<string, string>>({});
const toolbarVisible = ref(false);
const toolbarStyle = ref<Record<string, string>>({});
const scrollBarVisible = ref(false);
const scrollBarStyle = ref<Record<string, string>>({});

const textInputVisible = ref(false);
const textInputValue = ref('');
const textInputStyle = ref<Record<string, string>>({});

const hasSelectedOp = computed(() => selectedOpIndex.value >= 0);
const isMaskTool = computed(() => activeTool.value === 'mosaic' || activeTool.value === 'blur');
const showFontSizeControl = computed(
  () => activeTool.value === 'text' || selectedOpKind.value === 'text',
);
const fontSizeOptions = computed(() => {
  const set = new Set<number>(FONT_SIZES);
  if (Number.isFinite(fontSize.value) && fontSize.value >= 10) {
    set.add(Math.round(fontSize.value));
  }
  return Array.from(set).sort((a, b) => a - b);
});

let initGeneration = 0;
let payload: CaptureSessionPayload | null = null;
let baseImage: HTMLImageElement | null = null;
let selection: Rect | null = null;
let hoverWindowRect: Rect | null = null;
let dragStart: Point | null = null;
let isSelectingDrag = false;
let isDrawingOp = false;
let draftOp: AnnotationOp | null = null;
let pendingTextPos: Point | null = null;
let editingTextOpIndex = -1;

// Selection box 8-handle resize / move state
let selectionTransformHandle: RectResizeHandle | 'move' | null = null;
let selectionTransformOrigin: Rect | null = null;

// Annotation op move / resize / rotate state
let isTransformingOp = false;
let opTransformHandle: TransformHandle | null = null;
let opTransformOriginal: AnnotationOp | null = null;
let opTransformPreview: AnnotationOp | null = null;

let busy = false;
let rafRenderId = 0;
let unlistenSessionReady: (() => void) | null = null;
let unlistenSettingsUpdated: (() => void) | null = null;

function clamp(val: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, val));
}

function isEditableShape(op: AnnotationOp): boolean {
  return op.kind === 'rect' || op.kind === 'arrow' || op.kind === 'brush' || op.kind === 'text';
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

function canvasRectToClientRect(r: Rect) {
  const canvas = canvasRef.value;
  if (!canvas) return { left: 0, top: 0, width: 0, height: 0 };
  const rect = canvas.getBoundingClientRect();
  const sx = rect.width / Math.max(1, canvas.width);
  const sy = rect.height / Math.max(1, canvas.height);
  return {
    left: rect.left + r.x * sx,
    top: rect.top + r.y * sy,
    width: r.width * sx,
    height: r.height * sy,
  };
}

function clampRectToCanvas(r: Rect): Rect {
  const canvas = canvasRef.value;
  if (!canvas) return r;
  const x0 = clamp(Math.round(r.x), 0, canvas.width);
  const y0 = clamp(Math.round(r.y), 0, canvas.height);
  const x1 = clamp(Math.round(r.x + r.width), 0, canvas.width);
  const y1 = clamp(Math.round(r.y + r.height), 0, canvas.height);
  return {
    x: x0,
    y: y0,
    width: Math.max(0, x1 - x0),
    height: Math.max(0, y1 - y0),
  };
}

function findWindowAtCanvasPoint(pt: Point): Rect | null {
  if (!payload?.windows?.length) return null;
  const vb = payload.virtual_bounds;
  for (const win of payload.windows) {
    const local = clampRectToCanvas({
      x: win.rect.x - vb.x,
      y: win.rect.y - vb.y,
      width: win.rect.width,
      height: win.rect.height,
    });
    if (
      local.width > 4 &&
      local.height > 4 &&
      pt.x >= local.x &&
      pt.x <= local.x + local.width &&
      pt.y >= local.y &&
      pt.y <= local.y + local.height
    ) {
      return local;
    }
  }
  return null;
}

function setSelectedOp(index: number) {
  const ops = annotationState.getOps();
  if (index >= 0 && index < ops.length) {
    selectedOpIndex.value = index;
    const op = ops[index];
    selectedOpKind.value = op.kind;
    if (op.kind === 'text') {
      fontSize.value = Math.max(10, Math.round(op.font_size ?? 24));
    }
  } else {
    selectedOpIndex.value = -1;
    selectedOpKind.value = null;
  }
}

function syncUndoRedo() {
  canUndo.value = annotationState.canUndo();
  canRedo.value = annotationState.canRedo();
  const ops = annotationState.getOps();
  if (selectedOpIndex.value >= ops.length || selectedOpIndex.value < 0) {
    selectedOpIndex.value = -1;
    selectedOpKind.value = null;
  } else {
    const op = ops[selectedOpIndex.value];
    selectedOpKind.value = op.kind;
    if (op.kind === 'text') {
      fontSize.value = Math.max(10, Math.round(op.font_size ?? 24));
    }
  }
}

function getSafeMonitorClientBounds() {
  const canvas = canvasRef.value;
  if (!canvas || !payload || !selection) {
    return {
      left: 0,
      top: 0,
      width: Math.max(1, window.innerWidth),
      height: Math.max(1, window.innerHeight),
    };
  }
  const cRect = canvas.getBoundingClientRect();
  return resolveMonitorClientBounds(
    selection,
    payload.virtual_bounds,
    canvas.width,
    canvas.height,
    {
      left: cRect.left,
      top: cRect.top,
      width: cRect.width,
      height: cRect.height,
    },
    payload.monitors,
    payload.cursor_monitor_index,
    window.innerWidth,
    window.innerHeight,
  );
}

function positionFloatingElements() {
  if (!selection || selection.width < 2 || selection.height < 2) {
    selectionInfoVisible.value = false;
    toolbarVisible.value = false;
    scrollBarVisible.value = false;
    return;
  }

  const clientSel = canvasRectToClientRect(selection);
  const safeBounds = getSafeMonitorClientBounds();
  const safeRight = safeBounds.left + safeBounds.width;
  const safeBottom = safeBounds.top + safeBounds.height;

  selectionInfoText.value = `${selection.width} × ${selection.height}`;
  selectionInfoVisible.value = true;
  const tagTop =
    clientSel.top - 26 >= safeBounds.top + 6 ? clientSel.top - 26 : clientSel.top + 6;
  selectionInfoStyle.value = {
    left: `${Math.round(clamp(clientSel.left, safeBounds.left + 6, Math.max(safeBounds.left + 6, safeRight - 110)))}px`,
    top: `${Math.round(clamp(tagTop, safeBounds.top + 6, Math.max(safeBounds.top + 6, safeBottom - 30)))}px`,
  };

  if (phase.value === 'annotate') {
    scrollBarVisible.value = false;
    toolbarVisible.value = true;
    nextTick(() => {
      const tbRect = toolbarRef.value?.getBoundingClientRect();
      if (!tbRect) return;
      const pos = computeToolbarPosition(
        clientSel,
        { width: tbRect.width, height: tbRect.height },
        safeBounds,
        'right',
        8,
      );
      toolbarStyle.value = {
        left: `${pos.left}px`,
        top: `${pos.top}px`,
      };
    });
  } else if (phase.value === 'scroll_ready') {
    toolbarVisible.value = false;
    scrollBarVisible.value = true;
    nextTick(() => {
      const sbRect = scrollBarRef.value?.getBoundingClientRect();
      if (!sbRect) return;
      const pos = computeToolbarPosition(
        clientSel,
        { width: sbRect.width, height: sbRect.height },
        safeBounds,
        'center',
        8,
      );
      scrollBarStyle.value = {
        left: `${pos.left}px`,
        top: `${pos.top}px`,
      };
    });
  } else {
    toolbarVisible.value = false;
    scrollBarVisible.value = false;
  }
}

function getEffectiveOps(): AnnotationOp[] {
  const ops = annotationState.getOps();
  if (
    isTransformingOp &&
    opTransformPreview &&
    selectedOpIndex.value >= 0 &&
    selectedOpIndex.value < ops.length
  ) {
    ops[selectedOpIndex.value] = opTransformPreview;
  }
  if (draftOp) {
    ops.push(draftOp);
  }
  return ops;
}

function drawSelectionResizeHandles(ctx: CanvasRenderingContext2D, rect: Rect) {
  const handles = getRectHandlePositions(rect);
  const scale = getCanvasToCssScale();
  const size = Math.max(8, Math.round(9 * scale));
  const half = size / 2;
  const lineW = Math.max(1.5, Math.round(1.5 * scale));

  ctx.save();
  for (const pos of Object.values(handles)) {
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(pos.x - half, pos.y - half, size, size);
    ctx.strokeStyle = '#0066cc';
    ctx.lineWidth = lineW;
    ctx.strokeRect(pos.x - half, pos.y - half, size, size);
  }
  ctx.restore();
}

function renderScene() {
  const canvas = canvasRef.value;
  const ctx = canvas?.getContext('2d');
  if (!canvas || !baseImage || !ctx) return;

  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(baseImage, 0, 0);

  const activeRect = selection || hoverWindowRect;

  if (!isHistoryAnnotate.value) {
    ctx.save();
    ctx.fillStyle = 'rgba(0, 0, 0, 0.48)';
    if (activeRect && activeRect.width > 0 && activeRect.height > 0) {
      ctx.beginPath();
      ctx.rect(0, 0, canvas.width, canvas.height);
      ctx.rect(activeRect.x, activeRect.y, activeRect.width, activeRect.height);
      ctx.fill('evenodd');
    } else {
      ctx.fillRect(0, 0, canvas.width, canvas.height);
    }
    ctx.restore();
  }

  const ops = getEffectiveOps();
  if (selection && selection.width > 0 && selection.height > 0 && ops.length > 0) {
    ctx.save();
    ctx.beginPath();
    ctx.rect(selection.x, selection.y, selection.width, selection.height);
    ctx.clip();
    renderAnnotations(ctx, null, ops, { clear: false });
    ctx.restore();
  }

  if (activeRect && activeRect.width > 0 && activeRect.height > 0 && !isHistoryAnnotate.value) {
    ctx.save();
    ctx.strokeStyle = selection ? '#3b82f6' : '#38bdf8';
    ctx.lineWidth = Math.max(2, Math.round(2 * getCanvasToCssScale()));
    if (!selection) {
      ctx.setLineDash([8, 4]);
    }
    ctx.strokeRect(activeRect.x, activeRect.y, activeRect.width, activeRect.height);
    ctx.restore();

    if (
      selection &&
      (phase.value === 'annotate' || phase.value === 'scroll_ready') &&
      !isSelectingDrag
    ) {
      drawSelectionResizeHandles(ctx, selection);
    }
  }

  // Draw active annotation selection handles on top (not clipped so rotation knob above edge stays visible)
  if (
    phase.value === 'annotate' &&
    selectedOpIndex.value >= 0 &&
    selectedOpIndex.value < ops.length
  ) {
    const selected = ops[selectedOpIndex.value];
    if (selected) {
      drawOpSelectionOverlay(ctx, selected, getHandleRadius());
    }
  }

  if (!isDrawingOp && !isTransformingOp) {
    positionFloatingElements();
  }
}

function scheduleRender() {
  if (rafRenderId !== 0) return;
  rafRenderId = requestAnimationFrame(() => {
    rafRenderId = 0;
    renderScene();
  });
}

function releaseSessionMemory() {
  initGeneration++;
  if (rafRenderId !== 0) {
    cancelAnimationFrame(rafRenderId);
    rafRenderId = 0;
  }
  isSelectingDrag = false;
  isDrawingOp = false;
  draftOp = null;
  dragStart = null;
  selectionTransformHandle = null;
  selectionTransformOrigin = null;
  isTransformingOp = false;
  opTransformHandle = null;
  opTransformOriginal = null;
  opTransformPreview = null;
  selectedOpIndex.value = -1;
  selectedOpKind.value = null;
  editingTextOpIndex = -1;
  selection = null;
  hoverWindowRect = null;
  pendingTextPos = null;
  textInputVisible.value = false;
  selectionInfoVisible.value = false;
  toolbarVisible.value = false;
  scrollBarVisible.value = false;
  if (baseImage) {
    baseImage.onload = null;
    baseImage.onerror = null;
    baseImage.src = '';
    baseImage = null;
  }
  payload = null;
  annotationState.clear();
  syncUndoRedo();
  const canvas = canvasRef.value;
  if (canvas) {
    const ctx = canvas.getContext('2d');
    ctx?.clearRect(0, 0, canvas.width, canvas.height);
    canvas.width = 0;
    canvas.height = 0;
  }
}

function computeInlineCssFontSize(canvasFontSize: number): number {
  const scale = getCanvasToCssScale();
  return Math.max(12, Math.round(canvasFontSize / Math.max(0.25, scale)));
}

function openInlineTextEditor(
  pt: Point,
  initialText = '',
  editIndex = -1,
  colorCss = activeColorHex.value,
  canvasFs = fontSize.value,
) {
  const canvas = canvasRef.value;
  if (!canvas) return;
  pendingTextPos = pt;
  editingTextOpIndex = editIndex;
  const rect = canvas.getBoundingClientRect();
  const cx = rect.left + pt.x * (rect.width / Math.max(1, canvas.width));
  const cy = rect.top + pt.y * (rect.height / Math.max(1, canvas.height));
  textInputValue.value = initialText;
  textInputStyle.value = {
    left: `${clamp(cx, 8, window.innerWidth - 180)}px`,
    top: `${clamp(cy, 8, window.innerHeight - 40)}px`,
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
    if (editIdx >= 0) {
      const ops = annotationState.getOps();
      const orig = ops[editIdx];
      if (orig && orig.kind === 'text') {
        annotationState.replaceAt(editIdx, {
          ...orig,
          text: txt,
          font_size: Math.max(10, Math.round(fontSize.value)),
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
        color: hexToRgba(activeColorHex.value),
        font_size: Math.max(10, Math.round(fontSize.value)),
      });
      setSelectedOp(count - 1);
      syncUndoRedo();
      renderScene();
    }
  }
  pendingTextPos = null;
}

function onFontSizeChange() {
  const nextFs = Math.max(10, Math.min(240, Math.round(fontSize.value || 24)));
  fontSize.value = nextFs;

  if (textInputVisible.value) {
    textInputStyle.value = {
      ...textInputStyle.value,
      fontSize: `${computeInlineCssFontSize(nextFs)}px`,
    };
  }

  if (selectedOpIndex.value >= 0) {
    const ops = annotationState.getOps();
    const sel = ops[selectedOpIndex.value];
    if (sel && sel.kind === 'text' && sel.font_size !== nextFs) {
      annotationState.replaceAt(selectedOpIndex.value, {
        ...sel,
        font_size: nextFs,
      });
      syncUndoRedo();
      renderScene();
    }
  }
}

function currentExportParams() {
  if (!payload || !selection || selection.width <= 0 || selection.height <= 0) {
    return null;
  }
  const cropRect: Rect = {
    x: selection.x,
    y: selection.y,
    width: selection.width,
    height: selection.height,
  };
  const ops = annotationState.toBackendOps({
    x: selection.x,
    y: selection.y,
  });
  return { sessionId: payload.session_id, cropRect, ops };
}

async function handleCopy() {
  if (busy) return;
  commitInlineText(true);
  const params = currentExportParams();
  if (!params) return;
  busy = true;
  try {
    await copyAnnotatedToClipboard(params.sessionId, params.cropRect, params.ops);
    releaseSessionMemory();
  } catch (err) {
    console.error('Copy failed:', err);
  } finally {
    busy = false;
  }
}

async function handleSave() {
  if (busy) return;
  commitInlineText(true);
  const params = currentExportParams();
  if (!params) return;
  busy = true;
  try {
    const saved = await saveImageDialogOrPath(
      params.sessionId,
      params.cropRect,
      params.ops,
      null,
      exportFormat.value,
    );
    if (saved) {
      releaseSessionMemory();
    }
  } catch (err) {
    const e = err as TauriErrorLike | undefined;
    if (e?.code !== 'cancelled') {
      console.error('Save failed:', err);
    }
  } finally {
    busy = false;
  }
}

async function handlePin() {
  if (busy) return;
  commitInlineText(true);
  const params = currentExportParams();
  if (!params || !payload || !selection) return;
  busy = true;
  try {
    const screenPos: Rect | null = isHistoryAnnotate.value
      ? null
      : {
          x: payload.virtual_bounds.x + selection.x,
          y: payload.virtual_bounds.y + selection.y,
          width: selection.width,
          height: selection.height,
        };
    await pinAnnotatedImage(params.sessionId, params.cropRect, params.ops, screenPos);
    releaseSessionMemory();
  } catch (err) {
    console.error('Pin failed:', err);
  } finally {
    busy = false;
  }
}

async function handleStartScroll() {
  if (busy || !payload || !selection) return;
  busy = true;
  try {
    const screenRegion: Rect = {
      x: payload.virtual_bounds.x + selection.x,
      y: payload.virtual_bounds.y + selection.y,
      width: selection.width,
      height: selection.height,
    };
    await startScrollCapture(screenRegion);
    releaseSessionMemory();
  } catch (err) {
    console.error('Start scroll capture failed:', err);
  } finally {
    busy = false;
  }
}

async function handleCancel() {
  commitInlineText(false);
  releaseSessionMemory();
  try {
    await hideOverlay();
  } catch (err) {
    console.error('Hide overlay failed:', err);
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

function findTopmostEditableOpAt(pt: Point, tolerance: number): number {
  const ops = annotationState.getOps();
  for (let i = ops.length - 1; i >= 0; i--) {
    if (isEditableShape(ops[i]) && hitTestOp(ops[i], pt, tolerance)) {
      return i;
    }
  }
  return -1;
}

function isPointInsideRect(pt: Point, r: Rect): boolean {
  return pt.x >= r.x && pt.x <= r.x + r.width && pt.y >= r.y && pt.y <= r.y + r.height;
}

function updateHoverCursor(pt: Point) {
  const handleRadius = getHandleRadius();

  if (phase.value === 'select') {
    canvasCursor.value = 'crosshair';
    return;
  }

  if (phase.value === 'annotate') {
    const ops = annotationState.getOps();
    if (selectedOpIndex.value >= 0 && selectedOpIndex.value < ops.length) {
      const hitH = hitTestHandle(ops[selectedOpIndex.value], pt, handleRadius);
      if (hitH) {
        canvasCursor.value = getHandleCursor(hitH);
        return;
      }
    }
  }

  if (selection && !isHistoryAnnotate.value) {
    const selHit = hitTestRectHandle(selection, pt, handleRadius, handleRadius);
    if (selHit) {
      canvasCursor.value = getHandleCursor(selHit);
      return;
    }
  }

  if (phase.value === 'scroll_ready' && selection) {
    canvasCursor.value = isPointInsideRect(pt, selection) ? 'move' : 'crosshair';
    return;
  }

  if (phase.value === 'annotate' && selection && isPointInsideRect(pt, selection)) {
    const hitIdx = findTopmostEditableOpAt(pt, handleRadius);
    if (hitIdx >= 0) {
      canvasCursor.value = 'move';
      return;
    }
    canvasCursor.value = activeTool.value === 'text' ? 'text' : 'crosshair';
    return;
  }

  canvasCursor.value = 'default';
}

function onPointerDown(e: PointerEvent) {
  const canvas = canvasRef.value;
  if (e.button !== 0 || !payload || !canvas) return;
  commitInlineText(true);
  const pt = clientToCanvasPoint(e.clientX, e.clientY);
  const handleRadius = getHandleRadius();

  // 1. Initial select phase: drag out a new selection
  if (phase.value === 'select') {
    isSelectingDrag = true;
    dragStart = pt;
    selection = { x: pt.x, y: pt.y, width: 0, height: 0 };
    hoverWindowRect = null;
    canvas.setPointerCapture(e.pointerId);
    renderScene();
    return;
  }

  // 2. Scroll-ready phase: allow 8-handle resize, move inside selection, or re-drag outside
  if (phase.value === 'scroll_ready' && selection) {
    const selHit = hitTestRectHandle(selection, pt, handleRadius, handleRadius);
    if (selHit) {
      selectionTransformHandle = selHit;
      selectionTransformOrigin = { ...selection };
      dragStart = pt;
      canvas.setPointerCapture(e.pointerId);
      canvasCursor.value = getHandleCursor(selHit);
      renderScene();
      return;
    }
    if (isPointInsideRect(pt, selection)) {
      selectionTransformHandle = 'move';
      selectionTransformOrigin = { ...selection };
      dragStart = pt;
      canvas.setPointerCapture(e.pointerId);
      canvasCursor.value = 'move';
      renderScene();
      return;
    }
    isSelectingDrag = true;
    dragStart = pt;
    selection = { x: pt.x, y: pt.y, width: 0, height: 0 };
    hoverWindowRect = null;
    phase.value = 'select';
    canvas.setPointerCapture(e.pointerId);
    renderScene();
    return;
  }

  // 3. Annotate phase
  if (phase.value === 'annotate' && selection) {
    const ops = annotationState.getOps();

    // 3a. Currently selected annotation: ANY handle OR body ('move') acts immediately in ANY tool!
    if (selectedOpIndex.value >= 0 && selectedOpIndex.value < ops.length) {
      const selOp = ops[selectedOpIndex.value];
      const hitH = hitTestHandle(selOp, pt, handleRadius);
      if (hitH) {
        isTransformingOp = true;
        opTransformHandle = hitH;
        opTransformOriginal = selOp;
        opTransformPreview = selOp;
        dragStart = pt;
        canvas.setPointerCapture(e.pointerId);
        canvasCursor.value = hitH === 'rotate' ? 'grabbing' : getHandleCursor(hitH);
        renderScene();
        return;
      }
    }

    // 3b. Capture selection box 8 resize handles or border move
    if (!isHistoryAnnotate.value) {
      const selHit = hitTestRectHandle(selection, pt, handleRadius, handleRadius);
      if (selHit) {
        setSelectedOp(-1);
        selectionTransformHandle = selHit;
        selectionTransformOrigin = { ...selection };
        dragStart = pt;
        canvas.setPointerCapture(e.pointerId);
        canvasCursor.value = getHandleCursor(selHit);
        renderScene();
        return;
      }
    }

    if (!isPointInsideRect(pt, selection)) {
      if (selectedOpIndex.value >= 0) {
        setSelectedOp(-1);
        renderScene();
      }
      return;
    }

    // 3c. Direct hit on ANY existing editable annotation (rect/arrow/brush/text) -> select & immediately drag-move!
    const hitIdx = findTopmostEditableOpAt(pt, handleRadius);
    if (hitIdx >= 0) {
      setSelectedOp(hitIdx);
      const targetOp = ops[hitIdx];
      isTransformingOp = true;
      opTransformHandle = 'move';
      opTransformOriginal = targetOp;
      opTransformPreview = targetOp;
      dragStart = pt;
      canvas.setPointerCapture(e.pointerId);
      canvasCursor.value = 'move';
      renderScene();
      return;
    }

    // 3d. Empty area inside selection: deselect & start drawing with activeTool
    setSelectedOp(-1);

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
        draftOp =
          maskShape.value === 'brush'
            ? {
                kind: 'mosaic',
                x: pt.x,
                y: pt.y,
                width: 0,
                height: 0,
                block_size: Math.max(8, sw * 3),
                points: [[pt.x, pt.y]],
                brush_size: maskBrushSize.value,
              }
            : {
                kind: 'mosaic',
                x: pt.x,
                y: pt.y,
                width: 0,
                height: 0,
                block_size: Math.max(8, sw * 3),
              };
        break;
      case 'blur':
        draftOp =
          maskShape.value === 'brush'
            ? {
                kind: 'blur',
                x: pt.x,
                y: pt.y,
                width: 0,
                height: 0,
                radius: Math.max(4, sw * 2),
                points: [[pt.x, pt.y]],
                brush_size: maskBrushSize.value,
              }
            : {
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
  const r = Math.max(4, (op.brush_size ?? 24) / 2);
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

function onPointerMove(e: PointerEvent) {
  const canvas = canvasRef.value;
  if (!payload || !canvas) return;
  const pt = clientToCanvasPoint(e.clientX, e.clientY);

  if (phase.value === 'select' && !isSelectingDrag) {
    hoverWindowRect = findWindowAtCanvasPoint(pt);
    scheduleRender();
    return;
  }

  if (isSelectingDrag && dragStart) {
    selection = clampRectToCanvas(normalizeRect(dragStart.x, dragStart.y, pt.x, pt.y));
    scheduleRender();
    return;
  }

  if (selectionTransformHandle && selectionTransformOrigin && dragStart) {
    const dx = pt.x - dragStart.x;
    const dy = pt.y - dragStart.y;
    selection = resizeRectByHandle(
      selectionTransformOrigin,
      selectionTransformHandle,
      dx,
      dy,
      canvas.width,
      canvas.height,
      6,
    );
    scheduleRender();
    return;
  }

  if (isTransformingOp && opTransformOriginal && opTransformHandle && dragStart) {
    opTransformPreview = transformOp(opTransformOriginal, opTransformHandle, dragStart, pt);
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
        const r = normalizeRect(dragStart.x, dragStart.y, pt.x, pt.y);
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

function resetActiveDragState() {
  if (
    !isSelectingDrag &&
    !isDrawingOp &&
    !draftOp &&
    !selectionTransformHandle &&
    !isTransformingOp
  ) {
    return;
  }
  isSelectingDrag = false;
  isDrawingOp = false;
  draftOp = null;
  selectionTransformHandle = null;
  selectionTransformOrigin = null;
  isTransformingOp = false;
  opTransformHandle = null;
  opTransformOriginal = null;
  opTransformPreview = null;
  dragStart = null;
  scheduleRender();
}

function onPointerCancel() {
  resetActiveDragState();
}

function onWindowBlur() {
  resetActiveDragState();
}

function onPointerUp(e: PointerEvent) {
  if (e.button !== 0) return;

  if (isSelectingDrag) {
    isSelectingDrag = false;
    const pt = clientToCanvasPoint(e.clientX, e.clientY);
    const dragged = dragStart
      ? clampRectToCanvas(normalizeRect(dragStart.x, dragStart.y, pt.x, pt.y))
      : null;

    if (dragged && dragged.width >= 6 && dragged.height >= 6) {
      selection = dragged;
    } else {
      const snapped = findWindowAtCanvasPoint(pt);
      selection = snapped && snapped.width >= 6 && snapped.height >= 6 ? snapped : null;
    }
    dragStart = null;

    if (selection) {
      phase.value = isScrollMode.value ? 'scroll_ready' : 'annotate';
    }
    renderScene();
    return;
  }

  if (selectionTransformHandle && selectionTransformOrigin && dragStart) {
    selectionTransformHandle = null;
    selectionTransformOrigin = null;
    dragStart = null;
    const pt = clientToCanvasPoint(e.clientX, e.clientY);
    updateHoverCursor(pt);
    renderScene();
    return;
  }

  if (isTransformingOp && opTransformOriginal && opTransformHandle && dragStart) {
    const pt = clientToCanvasPoint(e.clientX, e.clientY);
    const movedEnough = Math.hypot(pt.x - dragStart.x, pt.y - dragStart.y) >= 1;
    if (movedEnough && selectedOpIndex.value >= 0) {
      const updated = transformOp(opTransformOriginal, opTransformHandle, dragStart, pt);
      annotationState.replaceAt(selectedOpIndex.value, updated);
      syncUndoRedo();
    }
    isTransformingOp = false;
    opTransformHandle = null;
    opTransformOriginal = null;
    opTransformPreview = null;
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
      }
      syncUndoRedo();
    }
    draftOp = null;
    renderScene();
  }
}

function onCanvasDblClick(e: MouseEvent) {
  if (phase.value !== 'annotate' || !selection) return;
  const pt = clientToCanvasPoint(e.clientX, e.clientY);
  const ops = annotationState.getOps();
  for (let i = ops.length - 1; i >= 0; i--) {
    const op = ops[i];
    if (op.kind === 'text' && hitTestOp(op, pt, getHandleRadius())) {
      setSelectedOp(i);
      fontSize.value = Math.max(10, Math.round(op.font_size ?? 24));
      openInlineTextEditor(
        { x: op.x, y: op.y },
        op.text,
        i,
        rgbaToCss(hexToRgba(op.color)),
        fontSize.value,
      );
      return;
    }
  }
  if (!isScrollMode.value) {
    handleCopy();
  }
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
    if (
      phase.value === 'annotate' &&
      !isHistoryAnnotate.value &&
      !payload?.initial_crop &&
      annotationState.count() === 0
    ) {
      selection = null;
      setSelectedOp(-1);
      phase.value = 'select';
      renderScene();
    } else {
      handleCancel();
    }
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
  if (e.key === 'Enter' && phase.value === 'annotate' && selection) {
    e.preventDefault();
    handleCopy();
  }
}

async function syncExportFormatFromSettings() {
  try {
    const s = await getSettings();
    if (
      s?.default_export_format === 'png' ||
      s?.default_export_format === 'jpeg' ||
      s?.default_export_format === 'bmp'
    ) {
      exportFormat.value = s.default_export_format;
    }
  } catch {
    // Ignore outside Tauri
  }
}

function waitNextPaintTick(): Promise<void> {
  return new Promise((resolve) => {
    let settled = false;
    const done = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve();
    };
    const timer = window.setTimeout(done, 20);
    requestAnimationFrame(done);
  });
}

async function revealOverlayAfterPaint(gen: number) {
  await waitNextPaintTick();
  if (gen !== initGeneration) return;
  try {
    await showOverlayReady();
  } catch {
    // Ignore outside Tauri host
  }
  if (gen !== initGeneration) return;
  positionFloatingElements();
  requestAnimationFrame(() => {
    if (gen === initGeneration) {
      positionFloatingElements();
    }
  });
}

async function initOverlay(modeOverride?: string | null) {
  const gen = ++initGeneration;

  const modeParam =
    modeOverride !== undefined
      ? modeOverride
      : new URLSearchParams(window.location.search).get('mode');
  isScrollMode.value = modeParam === 'scroll';

  await syncExportFormatFromSettings();
  if (gen !== initGeneration) return;

  if (rafRenderId !== 0) {
    cancelAnimationFrame(rafRenderId);
    rafRenderId = 0;
  }
  isSelectingDrag = false;
  isDrawingOp = false;
  draftOp = null;
  dragStart = null;
  selectionTransformHandle = null;
  selectionTransformOrigin = null;
  isTransformingOp = false;
  opTransformHandle = null;
  opTransformOriginal = null;
  opTransformPreview = null;
  selectedOpIndex.value = -1;
  selectedOpKind.value = null;
  editingTextOpIndex = -1;
  hoverWindowRect = null;
  textInputVisible.value = false;

  const nextPayload =
    (await getActiveCaptureSession()) ??
    (await startCaptureSession(isScrollMode.value ? 'scroll' : 'region'));
  if (gen !== initGeneration) return;

  payload = nextPayload;
  isHistoryAnnotate.value = Boolean(nextPayload.is_history);

  const canvas = canvasRef.value;
  if (canvas) {
    canvas.width = nextPayload.width;
    canvas.height = nextPayload.height;
  }

  annotationState.clear();
  syncUndoRedo();
  activeTool.value = 'rect';

  if (baseImage) {
    baseImage.onload = null;
    baseImage.onerror = null;
    baseImage.src = '';
    baseImage = null;
  }

  const img = new Image();
  img.onload = () => {
    if (gen !== initGeneration) return;
    baseImage = img;
    if (payload?.initial_crop && !isScrollMode.value) {
      selection = clampRectToCanvas(payload.initial_crop);
      phase.value = 'annotate';
      hoverWindowRect = null;
    } else {
      selection = null;
      phase.value = 'select';
      if (payload?.cursor_pos) {
        const localCursor: Point = {
          x: payload.cursor_pos[0] - payload.virtual_bounds.x,
          y: payload.cursor_pos[1] - payload.virtual_bounds.y,
        };
        hoverWindowRect = findWindowAtCanvasPoint(localCursor);
      } else {
        hoverWindowRect = null;
      }
    }
    renderScene();
    revealOverlayAfterPaint(gen).catch((err) => {
      console.error('Show overlay ready failed:', err);
    });
  };
  img.onerror = () => {
    if (gen !== initGeneration) return;
    revealOverlayAfterPaint(gen).catch(() => {});
  };
  img.src = nextPayload.image_data_url;
}

onMounted(async () => {
  window.addEventListener('keydown', onWindowKeydown);
  window.addEventListener('resize', positionFloatingElements);
  window.addEventListener('blur', onWindowBlur);

  try {
    unlistenSessionReady = await listenEvent<{ mode?: string | null }>(
      'sniplet://overlay-session-ready',
      (ev) => {
        initOverlay(ev?.mode ?? null).catch((err) => {
          console.error('Overlay reload failed:', err);
        });
      },
    );
    unlistenSettingsUpdated = await listenEvent<AppSettings>(
      'sniplet://settings-updated',
      (updated) => {
        if (updated?.default_export_format) {
          exportFormat.value = updated.default_export_format;
        }
      },
    );
  } catch {
    // Running outside Tauri host
  }

  initOverlay(undefined).catch((err) => {
    console.error('Overlay initialization failed:', err);
  });
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown);
  window.removeEventListener('resize', positionFloatingElements);
  window.removeEventListener('blur', onWindowBlur);
  if (unlistenSessionReady) {
    unlistenSessionReady();
    unlistenSessionReady = null;
  }
  if (unlistenSettingsUpdated) {
    unlistenSettingsUpdated();
    unlistenSettingsUpdated = null;
  }
  releaseSessionMemory();
});
</script>

<template>
  <div
    id="overlay-stage"
    class="overlay-stage"
    :class="isHistoryAnnotate ? 'annotate-mode' : 'live-mode'"
  >
    <canvas
      id="overlay-canvas"
      ref="canvasRef"
      :style="{ cursor: canvasCursor }"
      @pointerdown="onPointerDown"
      @pointermove="onPointerMove"
      @pointerup="onPointerUp"
      @pointercancel="onPointerCancel"
      @dblclick="onCanvasDblClick"
    />
    <div
      id="selection-info"
      class="selection-info-tag liquid-glass"
      :class="{ hidden: !selectionInfoVisible }"
      :style="selectionInfoStyle"
    >
      {{ selectionInfoText }}
    </div>

    <div
      id="overlay-toolbar"
      ref="toolbarRef"
      class="overlay-toolbar liquid-glass"
      :class="{ hidden: !toolbarVisible }"
      :style="toolbarStyle"
      role="toolbar"
      aria-label="标注与导出工具栏"
    >
      <div class="overlay-tool-group">
        <button
          v-for="tool in TOOLS"
          :key="tool.kind"
          class="btn btn-sm btn-icon tool-btn"
          :class="{ active: activeTool === tool.kind }"
          :data-tool="tool.kind"
          type="button"
          :title="tool.label"
          :aria-label="tool.label"
          @click="activeTool = tool.kind"
        >
          <AppleIcon :name="tool.icon" :size="15" />
        </button>
      </div>

      <template v-if="isMaskTool">
        <span class="toolbar-sep" />
        <div class="mask-shape-segmented" role="group" aria-label="马赛克与模糊形状">
          <button
            class="mask-seg-btn"
            :class="{ active: maskShape === 'rect' }"
            data-mask-shape="rect"
            type="button"
            title="矩形区域"
            @click="maskShape = 'rect'"
          >
            矩形
          </button>
          <button
            class="mask-seg-btn"
            :class="{ active: maskShape === 'brush' }"
            data-mask-shape="brush"
            type="button"
            title="画笔涂抹"
            @click="maskShape = 'brush'"
          >
            画笔
          </button>
        </div>
        <select
          v-if="maskShape === 'brush'"
          id="mask-brush-size-select"
          v-model.number="maskBrushSize"
          class="toolbar-select"
          aria-label="涂抹画笔大小"
          title="涂抹画笔大小"
        >
          <option v-for="b in MASK_BRUSH_SIZES" :key="b.size" :value="b.size">
            {{ b.label }}
          </option>
        </select>
      </template>

      <span class="toolbar-sep" />
      <div class="overlay-swatch-group">
        <button
          v-for="c in COLORS"
          :key="c.hex"
          class="color-swatch"
          :class="{ active: activeColorHex === c.hex }"
          :data-color="c.hex"
          :style="{ background: c.hex }"
          type="button"
          :title="c.label"
          :aria-label="c.label"
          @click="activeColorHex = c.hex"
        />
      </div>

      <select
        v-if="showFontSizeControl"
        id="font-size-select"
        v-model.number="fontSize"
        class="toolbar-select"
        aria-label="字号"
        title="文字字号"
        @change="onFontSizeChange"
      >
        <option v-for="fs in fontSizeOptions" :key="fs" :value="fs">
          {{ fs }}px
        </option>
      </select>
      <select
        v-else
        id="stroke-width-select"
        v-model.number="strokeWidth"
        class="toolbar-select"
        aria-label="线宽"
        title="线宽"
      >
        <option :value="2">细</option>
        <option :value="4">中</option>
        <option :value="8">粗</option>
      </select>

      <span class="toolbar-sep" />
      <div class="overlay-tool-group">
        <button
          id="btn-undo"
          class="btn btn-sm btn-icon"
          type="button"
          title="撤销 (Ctrl+Z)"
          aria-label="撤销"
          :disabled="!canUndo"
          @click="handleUndo"
        >
          <AppleIcon name="undo" :size="15" />
        </button>
        <button
          id="btn-redo"
          class="btn btn-sm btn-icon"
          type="button"
          title="重做 (Ctrl+Y)"
          aria-label="重做"
          :disabled="!canRedo"
          @click="handleRedo"
        >
          <AppleIcon name="redo" :size="15" />
        </button>
        <button
          v-if="hasSelectedOp"
          id="btn-delete-op"
          class="btn btn-sm btn-icon btn-danger"
          type="button"
          title="删除选中标注 (Delete)"
          aria-label="删除选中标注"
          @click="handleDeleteSelected"
        >
          <AppleIcon name="trash" :size="15" />
        </button>
      </div>

      <span class="toolbar-sep" />
      <select
        id="export-format-select"
        v-model="exportFormat"
        class="toolbar-select"
        aria-label="保存格式"
        title="保存格式"
      >
        <option value="png">PNG</option>
        <option value="jpeg">JPEG</option>
        <option value="bmp">BMP</option>
      </select>

      <div class="overlay-action-group">
        <button
          id="btn-pin"
          class="btn btn-sm"
          type="button"
          title="置顶贴图"
          @click="handlePin"
        >
          <AppleIcon name="pin" :size="14" />
          <span>贴图</span>
        </button>
        <button
          id="btn-save"
          class="btn btn-sm"
          type="button"
          title="保存图片"
          @click="handleSave"
        >
          <AppleIcon name="save" :size="14" />
          <span>保存</span>
        </button>
        <button
          id="btn-copy"
          class="btn btn-sm btn-primary"
          type="button"
          title="复制到剪贴板 (Enter)"
          @click="handleCopy"
        >
          <AppleIcon name="copy" :size="14" />
          <span>复制</span>
        </button>
        <button
          id="btn-cancel"
          class="btn btn-sm btn-icon btn-danger"
          type="button"
          title="取消 (Esc)"
          aria-label="取消"
          @click="handleCancel"
        >
          <AppleIcon name="close" :size="15" />
        </button>
      </div>
    </div>

    <div
      id="scroll-select-bar"
      ref="scrollBarRef"
      class="overlay-toolbar liquid-glass"
      :class="{ hidden: !scrollBarVisible }"
      :style="scrollBarStyle"
    >
      <button id="btn-scroll-start" class="btn btn-sm btn-primary" type="button" @click="handleStartScroll">
        <AppleIcon name="scroll" :size="14" />
        <span>开始滚动截图</span>
      </button>
      <button
        id="btn-scroll-cancel"
        class="btn btn-sm btn-icon btn-danger"
        type="button"
        title="取消 (Esc)"
        aria-label="取消"
        @click="handleCancel"
      >
        <AppleIcon name="close" :size="15" />
      </button>
    </div>

    <input
      id="text-input-float"
      ref="textInputRef"
      v-model="textInputValue"
      class="text-input-float liquid-glass"
      :class="{ hidden: !textInputVisible }"
      :style="textInputStyle"
      type="text"
      placeholder="输入文字后按 Enter"
      @keydown="onTextInputKeydown"
    />
  </div>
</template>

<style scoped>
.overlay-tool-group,
.overlay-swatch-group,
.overlay-action-group {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.overlay-swatch-group {
  gap: 6px;
  padding: 0 2px;
}

.mask-shape-segmented {
  display: inline-flex;
  align-items: center;
  padding: 2px;
  border-radius: 9px;
  background: var(--color-surface-subtle, rgba(0, 0, 0, 0.06));
  border: 1px solid var(--color-border, rgba(0, 0, 0, 0.08));
  gap: 2px;
}

.mask-seg-btn {
  padding: 3px 8px;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--color-ink-secondary, #6e6e73);
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
  transition: background 0.14s ease, color 0.14s ease, transform 0.08s ease;
}

.mask-seg-btn.active {
  background: var(--color-apple-blue-soft, rgba(0, 102, 204, 0.14));
  color: var(--color-apple-blue, #0066cc);
}

.mask-seg-btn:active {
  transform: scale(0.97);
}

.overlay-toolbar {
  border-radius: 14px;
  padding: 6px 8px;
  gap: 6px;
}

.overlay-toolbar .btn {
  border-radius: 9px;
}

.overlay-toolbar .btn-icon {
  width: 30px;
  height: 28px;
  padding: 0;
}

.overlay-toolbar .btn:active:not(:disabled) {
  transform: scale(0.97);
}

.selection-info-tag {
  border-radius: 9999px;
  padding: 3px 10px;
  font-size: 11px;
  font-weight: 500;
  letter-spacing: 0.01em;
}
</style>
