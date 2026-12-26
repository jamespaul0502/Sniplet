<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue';
import {
  copyAnnotatedToClipboard,
  getActiveCaptureSession,
  getSettings,
  hideOverlay,
  listenEvent,
  pinAnnotatedImage,
  saveImageDialogOrPath,
  startCaptureSession,
  startScrollCapture,
} from '../lib/tauri-bridge';
import {
  AnnotationState,
  hexToRgba,
  normalizeRect,
  renderAnnotations,
} from '../lib/annotation-state';
import type {
  AnnotationOp,
  AppSettings,
  CaptureSessionPayload,
  ExportFormat,
  Point,
  Rect,
  TauriErrorLike,
  ToolKind,
} from '../types/sniplet';

const TOOLS: Array<{ kind: ToolKind; label: string }> = [
  { kind: 'rect', label: '矩形' },
  { kind: 'arrow', label: '箭头' },
  { kind: 'brush', label: '画笔' },
  { kind: 'text', label: '文字' },
  { kind: 'mosaic', label: '马赛克' },
  { kind: 'blur', label: '模糊' },
];

const COLORS: Array<{ hex: string; label: string }> = [
  { hex: '#ef4444', label: '红色' },
  { hex: '#f59e0b', label: '橙色' },
  { hex: '#eab308', label: '黄色' },
  { hex: '#22c55e', label: '绿色' },
  { hex: '#3b82f6', label: '蓝色' },
  { hex: '#ffffff', label: '白色' },
];

type OverlayPhase = 'select' | 'annotate' | 'scroll_ready';

const canvasRef = ref<HTMLCanvasElement | null>(null);
const toolbarRef = ref<HTMLDivElement | null>(null);
const scrollBarRef = ref<HTMLDivElement | null>(null);
const textInputRef = ref<HTMLInputElement | null>(null);

const annotationState = new AnnotationState();

const isHistoryAnnotate = ref(false);
const isScrollMode = ref(false);
const phase = ref<OverlayPhase>('select');
const hintText = ref('拖拽框选区域或悬停窗口自动识别 · Esc 取消');
const activeTool = ref<ToolKind>('rect');
const activeColorHex = ref('#ef4444');
const strokeWidth = ref(4);
const exportFormat = ref<ExportFormat>('png');
const canUndo = ref(false);
const canRedo = ref(false);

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

let payload: CaptureSessionPayload | null = null;
let baseImage: HTMLImageElement | null = null;
let selection: Rect | null = null;
let hoverWindowRect: Rect | null = null;
let dragStart: Point | null = null;
let isSelectingDrag = false;
let isDrawingOp = false;
let draftOp: AnnotationOp | null = null;
let pendingTextPos: Point | null = null;
let busy = false;
let rafRenderId = 0;
let unlistenSessionReady: (() => void) | null = null;
let unlistenSettingsUpdated: (() => void) | null = null;

function clamp(val: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, val));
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

function syncUndoRedo() {
  canUndo.value = annotationState.canUndo();
  canRedo.value = annotationState.canRedo();
}

function positionFloatingElements() {
  if (!selection || selection.width < 2 || selection.height < 2) {
    selectionInfoVisible.value = false;
    toolbarVisible.value = false;
    scrollBarVisible.value = false;
    return;
  }

  const clientSel = canvasRectToClientRect(selection);
  selectionInfoText.value = `${selection.width} × ${selection.height}`;
  selectionInfoVisible.value = true;
  const tagTop = clientSel.top >= 28 ? clientSel.top - 26 : clientSel.top + 6;
  selectionInfoStyle.value = {
    left: `${clamp(clientSel.left, 6, window.innerWidth - 110)}px`,
    top: `${clamp(tagTop, 6, window.innerHeight - 30)}px`,
  };

  if (phase.value === 'annotate') {
    scrollBarVisible.value = false;
    toolbarVisible.value = true;
    nextTick(() => {
      const tbRect = toolbarRef.value?.getBoundingClientRect();
      if (!tbRect) return;
      const prefLeft = clientSel.left + clientSel.width - tbRect.width;
      const left = clamp(prefLeft, 8, Math.max(8, window.innerWidth - tbRect.width - 8));
      let top = clientSel.top + clientSel.height + 10;
      if (top + tbRect.height > window.innerHeight - 8) {
        top = clientSel.top - tbRect.height - 10;
      }
      if (top < 8) {
        top = window.innerHeight - tbRect.height - 10;
      }
      toolbarStyle.value = {
        left: `${left}px`,
        top: `${clamp(top, 8, Math.max(8, window.innerHeight - tbRect.height - 8))}px`,
      };
    });
  } else if (phase.value === 'scroll_ready') {
    toolbarVisible.value = false;
    scrollBarVisible.value = true;
    nextTick(() => {
      const sbRect = scrollBarRef.value?.getBoundingClientRect();
      if (!sbRect) return;
      const left = clamp(
        clientSel.left + (clientSel.width - sbRect.width) / 2,
        8,
        Math.max(8, window.innerWidth - sbRect.width - 8),
      );
      let top = clientSel.top + clientSel.height + 10;
      if (top + sbRect.height > window.innerHeight - 8) {
        top = clientSel.top - sbRect.height - 10;
      }
      scrollBarStyle.value = {
        left: `${left}px`,
        top: `${clamp(top, 8, Math.max(8, window.innerHeight - sbRect.height - 8))}px`,
      };
    });
  } else {
    toolbarVisible.value = false;
    scrollBarVisible.value = false;
  }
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

  if (selection && selection.width > 0 && selection.height > 0) {
    const ops = annotationState.getOps();
    if (draftOp) {
      ops.push(draftOp);
    }
    if (ops.length > 0) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(selection.x, selection.y, selection.width, selection.height);
      ctx.clip();
      renderAnnotations(ctx, null, ops, { clear: false });
      ctx.restore();
    }
  }

  if (activeRect && activeRect.width > 0 && activeRect.height > 0 && !isHistoryAnnotate.value) {
    ctx.save();
    ctx.strokeStyle = selection ? '#3b82f6' : '#38bdf8';
    ctx.lineWidth = Math.max(2, Math.round(canvas.width / 800));
    if (!selection) {
      ctx.setLineDash([8, 4]);
    }
    ctx.strokeRect(activeRect.x, activeRect.y, activeRect.width, activeRect.height);
    ctx.restore();
  }

  if (!isDrawingOp) {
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
  if (rafRenderId !== 0) {
    cancelAnimationFrame(rafRenderId);
    rafRenderId = 0;
  }
  isSelectingDrag = false;
  isDrawingOp = false;
  draftOp = null;
  dragStart = null;
  selection = null;
  hoverWindowRect = null;
  pendingTextPos = null;
  textInputVisible.value = false;
  selectionInfoVisible.value = false;
  toolbarVisible.value = false;
  scrollBarVisible.value = false;
  if (baseImage) {
    baseImage.onload = null;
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

function openInlineTextEditor(pt: Point) {
  const canvas = canvasRef.value;
  if (!canvas) return;
  pendingTextPos = pt;
  const rect = canvas.getBoundingClientRect();
  const cx = rect.left + pt.x * (rect.width / Math.max(1, canvas.width));
  const cy = rect.top + pt.y * (rect.height / Math.max(1, canvas.height));
  textInputValue.value = '';
  textInputStyle.value = {
    left: `${clamp(cx, 8, window.innerWidth - 180)}px`,
    top: `${clamp(cy, 8, window.innerHeight - 40)}px`,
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
    annotationState.push({
      kind: 'text',
      x: pendingTextPos.x,
      y: pendingTextPos.y,
      text: txt,
      color: hexToRgba(activeColorHex.value),
      font_size: Math.max(16, strokeWidth.value * 5),
    });
    syncUndoRedo();
    renderScene();
  }
  pendingTextPos = null;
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
  annotationState.undo();
  syncUndoRedo();
  renderScene();
}

function handleRedo() {
  annotationState.redo();
  syncUndoRedo();
  renderScene();
}

function onPointerDown(e: PointerEvent) {
  const canvas = canvasRef.value;
  if (e.button !== 0 || !payload || !canvas) return;
  commitInlineText(true);
  const pt = clientToCanvasPoint(e.clientX, e.clientY);

  if (phase.value === 'select' || phase.value === 'scroll_ready') {
    isSelectingDrag = true;
    dragStart = pt;
    selection = { x: pt.x, y: pt.y, width: 0, height: 0 };
    hoverWindowRect = null;
    phase.value = 'select';
    canvas.setPointerCapture(e.pointerId);
    renderScene();
    return;
  }

  if (phase.value === 'annotate' && selection) {
    if (
      pt.x < selection.x ||
      pt.x > selection.x + selection.width ||
      pt.y < selection.y ||
      pt.y > selection.y + selection.height
    ) {
      return;
    }

    if (activeTool.value === 'text') {
      openInlineTextEditor(pt);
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
}

function onPointerMove(e: PointerEvent) {
  if (!payload) return;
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
  }
}

function resetActiveDragState() {
  if (!isSelectingDrag && !isDrawingOp && !draftOp) return;
  isSelectingDrag = false;
  isDrawingOp = false;
  draftOp = null;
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
      hintText.value = isScrollMode.value
        ? '已选定滚动区域 · 点击“开始滚动截图”或重新拖拽框选'
        : '选择工具标注，Enter 复制 · Esc 取消';
    }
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
      annotationState.push(draftOp);
      syncUndoRedo();
    }
    draftOp = null;
    renderScene();
  }
}

function onCanvasDblClick() {
  if (phase.value === 'annotate' && selection && !isScrollMode.value) {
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
      phase.value = 'select';
      hintText.value = '拖拽框选区域或悬停窗口自动识别 · Esc 取消';
      renderScene();
    } else {
      handleCancel();
    }
    return;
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

async function initOverlay(modeOverride?: string | null) {
  const modeParam =
    modeOverride !== undefined
      ? modeOverride
      : new URLSearchParams(window.location.search).get('mode');
  isScrollMode.value = modeParam === 'scroll';

  await syncExportFormatFromSettings();

  if (rafRenderId !== 0) {
    cancelAnimationFrame(rafRenderId);
    rafRenderId = 0;
  }
  isSelectingDrag = false;
  isDrawingOp = false;
  draftOp = null;
  dragStart = null;
  hoverWindowRect = null;
  textInputVisible.value = false;

  const nextPayload =
    (await getActiveCaptureSession()) ??
    (await startCaptureSession(isScrollMode.value ? 'scroll' : 'region'));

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
    baseImage.src = '';
    baseImage = null;
  }

  const img = new Image();
  img.onload = () => {
    baseImage = img;
    if (payload?.initial_crop && !isScrollMode.value) {
      selection = clampRectToCanvas(payload.initial_crop);
      phase.value = 'annotate';
      hintText.value = '标注编辑模式 · Enter 复制 · Esc 关闭';
    } else if (isScrollMode.value) {
      selection = null;
      phase.value = 'select';
      hintText.value = '拖拽框选或悬停选择要滚动截图的窗口区域 · Esc 取消';
    } else {
      selection = null;
      phase.value = 'select';
      hintText.value = '拖拽框选区域或悬停窗口自动识别 · Esc 取消';
    }
    renderScene();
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
      @pointerdown="onPointerDown"
      @pointermove="onPointerMove"
      @pointerup="onPointerUp"
      @pointercancel="onPointerCancel"
      @dblclick="onCanvasDblClick"
    />
    <div id="overlay-hint" class="overlay-hint">{{ hintText }}</div>
    <div
      id="selection-info"
      class="selection-info-tag"
      :class="{ hidden: !selectionInfoVisible }"
      :style="selectionInfoStyle"
    >
      {{ selectionInfoText }}
    </div>

    <div
      id="overlay-toolbar"
      ref="toolbarRef"
      class="overlay-toolbar"
      :class="{ hidden: !toolbarVisible }"
      :style="toolbarStyle"
      role="toolbar"
      aria-label="标注与导出工具栏"
    >
      <button
        v-for="tool in TOOLS"
        :key="tool.kind"
        class="btn btn-sm tool-btn"
        :class="{ active: activeTool === tool.kind }"
        :data-tool="tool.kind"
        type="button"
        :title="tool.label"
        @click="activeTool = tool.kind"
      >
        {{ tool.label }}
      </button>

      <span class="toolbar-sep" />
      <button
        v-for="c in COLORS"
        :key="c.hex"
        class="color-swatch"
        :class="{ active: activeColorHex === c.hex }"
        :data-color="c.hex"
        :style="{ background: c.hex }"
        type="button"
        :aria-label="c.label"
        @click="activeColorHex = c.hex"
      />

      <select
        id="stroke-width-select"
        v-model.number="strokeWidth"
        class="toolbar-select"
        aria-label="线宽"
      >
        <option :value="2">细 (2px)</option>
        <option :value="4">中 (4px)</option>
        <option :value="8">粗 (8px)</option>
      </select>

      <span class="toolbar-sep" />
      <button id="btn-undo" class="btn btn-sm" type="button" :disabled="!canUndo" @click="handleUndo">
        撤销
      </button>
      <button id="btn-redo" class="btn btn-sm" type="button" :disabled="!canRedo" @click="handleRedo">
        重做
      </button>

      <span class="toolbar-sep" />
      <select
        id="export-format-select"
        v-model="exportFormat"
        class="toolbar-select"
        aria-label="保存格式"
      >
        <option value="png">PNG</option>
        <option value="jpeg">JPEG</option>
        <option value="bmp">BMP</option>
      </select>
      <button id="btn-pin" class="btn btn-sm" type="button" @click="handlePin">贴图</button>
      <button id="btn-save" class="btn btn-sm" type="button" @click="handleSave">保存</button>
      <button id="btn-copy" class="btn btn-sm btn-success" type="button" @click="handleCopy">复制</button>
      <button id="btn-cancel" class="btn btn-sm btn-danger" type="button" @click="handleCancel">取消</button>
    </div>

    <div
      id="scroll-select-bar"
      ref="scrollBarRef"
      class="overlay-toolbar"
      :class="{ hidden: !scrollBarVisible }"
      :style="scrollBarStyle"
    >
      <button id="btn-scroll-start" class="btn btn-sm btn-primary" type="button" @click="handleStartScroll">
        开始滚动截图
      </button>
      <button id="btn-scroll-cancel" class="btn btn-sm btn-danger" type="button" @click="handleCancel">
        取消
      </button>
    </div>

    <input
      id="text-input-float"
      ref="textInputRef"
      v-model="textInputValue"
      class="text-input-float"
      :class="{ hidden: !textInputVisible }"
      :style="textInputStyle"
      type="text"
      placeholder="输入文字后按 Enter"
      @keydown="onTextInputKeydown"
    />
  </div>
</template>
