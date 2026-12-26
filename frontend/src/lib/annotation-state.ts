import type {
  AnnotationOp,
  ArrowOp,
  BackendAnnotationOp,
  BlurOp,
  ColorInput,
  MaskShape,
  MonitorInfo,
  MosaicOp,
  Point,
  Rect,
  RgbaColor,
  ToolKind,
} from '../types/sniplet';

export const TOOL_KINDS: readonly ToolKind[] = Object.freeze([
  'rect',
  'arrow',
  'brush',
  'text',
  'mosaic',
  'blur',
]);

export interface OpBounds {
  x: number;
  y: number;
  width: number;
  height: number;
  cx: number;
  cy: number;
  rotation: number;
}

export type RectResizeHandle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w';

export type TransformHandle =
  | 'move'
  | RectResizeHandle
  | 'rotate'
  | 'start'
  | 'end';

export interface CanvasLikeImageData {
  width: number;
  height: number;
  data: Uint8ClampedArray;
}

export interface Canvas2DLike {
  canvas?: { width: number; height: number };
  strokeStyle: string | CanvasGradient | CanvasPattern;
  fillStyle: string | CanvasGradient | CanvasPattern;
  lineWidth: number;
  lineCap: CanvasLineCap;
  lineJoin: CanvasLineJoin;
  font: string;
  textBaseline: CanvasTextBaseline;
  save(): void;
  restore(): void;
  beginPath(): void;
  closePath(): void;
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  arc(x: number, y: number, radius: number, startAngle: number, endAngle: number): void;
  stroke(): void;
  fill(): void;
  fillRect(x: number, y: number, w: number, h: number): void;
  strokeRect(x: number, y: number, w: number, h: number): void;
  fillText(text: string, x: number, y: number): void;
  translate?: (x: number, y: number) => void;
  rotate?: (angle: number) => void;
  setLineDash?: (segments: number[]) => void;
  getImageData?: (sx: number, sy: number, sw: number, sh: number) => CanvasLikeImageData;
  putImageData?: (imageData: CanvasLikeImageData, dx: number, dy: number) => void;
  drawImage?: (image: CanvasImageSource, dx: number, dy: number) => void;
}

const MIN_TRANSFORM_SIZE = 8;
const ROTATION_EPS = 1e-6;

export function hexToRgba(hex: ColorInput | undefined, alpha = 255): RgbaColor {
  if (Array.isArray(hex)) {
    return [
      Number(hex[0] ?? 0) & 255,
      Number(hex[1] ?? 0) & 255,
      Number(hex[2] ?? 0) & 255,
      Number(hex[3] ?? alpha) & 255,
    ];
  }
  const clean = String(hex || '#ff3b30').replace('#', '').trim();
  if (clean.length === 3) {
    const r = parseInt(clean[0] + clean[0], 16);
    const g = parseInt(clean[1] + clean[1], 16);
    const b = parseInt(clean[2] + clean[2], 16);
    return [r, g, b, alpha & 255];
  }
  if (clean.length >= 6) {
    const r = parseInt(clean.slice(0, 2), 16);
    const g = parseInt(clean.slice(2, 4), 16);
    const b = parseInt(clean.slice(4, 6), 16);
    const a = clean.length === 8 ? parseInt(clean.slice(6, 8), 16) : alpha;
    return [r, g, b, a & 255];
  }
  return [255, 59, 48, alpha & 255];
}

export function rgbaToCss(color?: RgbaColor): string {
  const [r = 255, g = 0, b = 0, a = 255] = color ?? [];
  return `rgba(${r}, ${g}, ${b}, ${(a / 255).toFixed(4)})`;
}

function normalizeRotation(angle: number | undefined): number {
  if (typeof angle !== 'number' || !Number.isFinite(angle)) return 0;
  let a = angle % (Math.PI * 2);
  if (a > Math.PI) a -= Math.PI * 2;
  if (a <= -Math.PI) a += Math.PI * 2;
  return Math.abs(a) < ROTATION_EPS ? 0 : a;
}

export function getMaskShape(op: MosaicOp | BlurOp): MaskShape {
  if (op.shape === 'rect' || op.shape === 'circle' || op.shape === 'ellipse' || op.shape === 'brush') {
    return op.shape;
  }
  if (Array.isArray(op.points) && op.points.length > 0) {
    return 'circle';
  }
  return 'rect';
}

export function isMaskBrushOp(op: MosaicOp | BlurOp): boolean {
  return Array.isArray(op.points) && op.points.length > 0;
}

export function getMaskBrushTipExtents(
  shape: MaskShape | undefined,
  brushSize: number | undefined,
): { rx: number; ry: number } {
  const size = Math.max(8, Math.min(240, typeof brushSize === 'number' && Number.isFinite(brushSize) ? brushSize : 28));
  if (shape === 'ellipse') {
    return { rx: size * 0.72, ry: size * 0.38 };
  }
  return { rx: size * 0.5, ry: size * 0.5 };
}

export function isEditableShape(op: AnnotationOp): boolean {
  return (
    op.kind === 'rect' ||
    op.kind === 'arrow' ||
    op.kind === 'brush' ||
    op.kind === 'text'
  );
}

export function getMaskBrushRadius(brushSize: number | undefined): number {
  const size = typeof brushSize === 'number' && Number.isFinite(brushSize) ? brushSize : 20;
  return Math.max(4, size * 0.5);
}

export function rotatePoint(pt: Point, cx: number, cy: number, angle: number): Point {
  if (!angle || Math.abs(angle) < ROTATION_EPS) {
    return { x: pt.x, y: pt.y };
  }
  const cos = Math.cos(angle);
  const sin = Math.sin(angle);
  const dx = pt.x - cx;
  const dy = pt.y - cy;
  return {
    x: cx + dx * cos - dy * sin,
    y: cy + dx * sin + dy * cos,
  };
}

function estimateTextDimensions(text: string, fontSize: number): { width: number; height: number } {
  const fs = Math.max(8, fontSize || 18);
  const lines = String(text ?? '').split(/\r?\n/);
  let maxLineWidth = 0;
  for (const line of lines) {
    let w = 0;
    for (let i = 0; i < line.length; i++) {
      const code = line.charCodeAt(i);
      w += code > 0x2e7f ? fs : fs * 0.6;
    }
    if (w > maxLineWidth) maxLineWidth = w;
  }
  const lineHeight = Math.ceil(fs * 1.25);
  return {
    width: Math.max(fs, Math.ceil(maxLineWidth)),
    height: Math.max(lineHeight, lines.length * lineHeight),
  };
}

function computePointsExtents(points: readonly [number, number][]) {
  let minX = points[0][0];
  let minY = points[0][1];
  let maxX = points[0][0];
  let maxY = points[0][1];
  for (let i = 1; i < points.length; i++) {
    const [px, py] = points[i];
    if (px < minX) minX = px;
    if (py < minY) minY = py;
    if (px > maxX) maxX = px;
    if (py > maxY) maxY = py;
  }
  return { minX, minY, maxX, maxY };
}

export function getOpBounds(op: AnnotationOp): OpBounds {
  switch (op.kind) {
    case 'rect': {
      const width = Math.max(0, op.width);
      const height = Math.max(0, op.height);
      return {
        x: op.x,
        y: op.y,
        width,
        height,
        cx: op.x + width / 2,
        cy: op.y + height / 2,
        rotation: normalizeRotation(op.rotation),
      };
    }
    case 'mosaic':
    case 'blur': {
      const rot = normalizeRotation(op.rotation);
      if (isMaskBrushOp(op)) {
        const pts = op.points!;
        const shape = getMaskShape(op);
        const { rx, ry } = getMaskBrushTipExtents(shape, op.brush_size);
        const { minX, minY, maxX, maxY } = computePointsExtents(pts);
        const x = minX - rx;
        const y = minY - ry;
        const width = maxX - minX + rx * 2;
        const height = maxY - minY + ry * 2;
        return {
          x,
          y,
          width,
          height,
          cx: x + width / 2,
          cy: y + height / 2,
          rotation: rot,
        };
      }
      const width = Math.max(0, op.width);
      const height = Math.max(0, op.height);
      return {
        x: op.x,
        y: op.y,
        width,
        height,
        cx: op.x + width / 2,
        cy: op.y + height / 2,
        rotation: rot,
      };
    }
    case 'arrow': {
      const minX = Math.min(op.x1, op.x2);
      const minY = Math.min(op.y1, op.y2);
      const width = Math.abs(op.x2 - op.x1);
      const height = Math.abs(op.y2 - op.y1);
      return {
        x: minX,
        y: minY,
        width,
        height,
        cx: (op.x1 + op.x2) / 2,
        cy: (op.y1 + op.y2) / 2,
        rotation: 0,
      };
    }
    case 'brush': {
      const pts = op.points || [];
      if (pts.length === 0) {
        return { x: 0, y: 0, width: 0, height: 0, cx: 0, cy: 0, rotation: normalizeRotation(op.rotation) };
      }
      const { minX, minY, maxX, maxY } = computePointsExtents(pts);
      const width = maxX - minX;
      const height = maxY - minY;
      return {
        x: minX,
        y: minY,
        width,
        height,
        cx: minX + width / 2,
        cy: minY + height / 2,
        rotation: normalizeRotation(op.rotation),
      };
    }
    case 'text': {
      const { width, height } = estimateTextDimensions(op.text, op.font_size ?? 18);
      return {
        x: op.x,
        y: op.y,
        width,
        height,
        cx: op.x + width / 2,
        cy: op.y + height / 2,
        rotation: normalizeRotation(op.rotation),
      };
    }
  }
}

function pointToSegmentDistSq(px: number, py: number, ax: number, ay: number, bx: number, by: number): number {
  const vx = bx - ax;
  const vy = by - ay;
  const wx = px - ax;
  const wy = py - ay;
  const lenSq = vx * vx + vy * vy;
  if (lenSq <= 1e-9) {
    const dx = px - ax;
    const dy = py - ay;
    return dx * dx + dy * dy;
  }
  const t = Math.max(0, Math.min(1, (wx * vx + wy * vy) / lenSq));
  const dx = px - (ax + t * vx);
  const dy = py - (ay + t * vy);
  return dx * dx + dy * dy;
}

function pointToSegmentDistance(pt: Point, ax: number, ay: number, bx: number, by: number): number {
  return Math.sqrt(pointToSegmentDistSq(pt.x, pt.y, ax, ay, bx, by));
}

function isPointWithinPolyline(
  px: number,
  py: number,
  points: readonly [number, number][],
  radius: number,
): boolean {
  const rSq = radius * radius;
  if (points.length === 0) return false;
  if (points.length === 1) {
    const dx = px - points[0][0];
    const dy = py - points[0][1];
    return dx * dx + dy * dy <= rSq;
  }
  for (let i = 1; i < points.length; i++) {
    const ax = points[i - 1][0];
    const ay = points[i - 1][1];
    const bx = points[i][0];
    const by = points[i][1];
    const minX = Math.min(ax, bx) - radius;
    const maxX = Math.max(ax, bx) + radius;
    if (px < minX || px > maxX) continue;
    const minY = Math.min(ay, by) - radius;
    const maxY = Math.max(ay, by) + radius;
    if (py < minY || py > maxY) continue;
    if (pointToSegmentDistSq(px, py, ax, ay, bx, by) <= rSq) {
      return true;
    }
  }
  return false;
}

export function getRotateHandleDistance(handleRadius = 8): number {
  return Math.max(24, Math.round(handleRadius * 3.2));
}

export function getOpHandlePositions(
  op: AnnotationOp,
  handleRadius = 8,
): Partial<Record<TransformHandle, Point>> {
  if (op.kind === 'arrow') {
    return {
      start: { x: op.x1, y: op.y1 },
      end: { x: op.x2, y: op.y2 },
    };
  }
  const b = getOpBounds(op);
  const left = b.x;
  const right = b.x + b.width;
  const top = b.y;
  const bottom = b.y + b.height;
  const rotDist = getRotateHandleDistance(handleRadius);

  const localHandles: Partial<Record<TransformHandle, Point>> = {
    nw: { x: left, y: top },
    n: { x: b.cx, y: top },
    ne: { x: right, y: top },
    e: { x: right, y: b.cy },
    se: { x: right, y: bottom },
    s: { x: b.cx, y: bottom },
    sw: { x: left, y: bottom },
    w: { x: left, y: b.cy },
    rotate: { x: b.cx, y: top - rotDist },
  };

  const out: Partial<Record<TransformHandle, Point>> = {};
  for (const [key, pos] of Object.entries(localHandles) as Array<[TransformHandle, Point]>) {
    out[key] = rotatePoint(pos, b.cx, b.cy, b.rotation);
  }
  return out;
}

export function hitTestOp(op: AnnotationOp, pt: Point, tolerance = 8): boolean {
  const tol = Math.max(2, tolerance);
  switch (op.kind) {
    case 'rect': {
      const b = getOpBounds(op);
      const local = rotatePoint(pt, b.cx, b.cy, -b.rotation);
      const pad = tol + Math.max(1, op.stroke_width ?? 2) / 2;
      const inOuter =
        local.x >= b.x - pad &&
        local.x <= b.x + b.width + pad &&
        local.y >= b.y - pad &&
        local.y <= b.y + b.height + pad;
      if (!inOuter) return false;
      if (op.filled) return true;
      const nearHoriz =
        Math.abs(local.y - b.y) <= pad || Math.abs(local.y - (b.y + b.height)) <= pad;
      const nearVert =
        Math.abs(local.x - b.x) <= pad || Math.abs(local.x - (b.x + b.width)) <= pad;
      return nearHoriz || nearVert;
    }
    case 'mosaic':
    case 'blur': {
      const shape = getMaskShape(op);
      const b = getOpBounds(op);
      const local = rotatePoint(pt, b.cx, b.cy, -b.rotation);

      if (isMaskBrushOp(op)) {
        const { rx, ry } = getMaskBrushTipExtents(shape, op.brush_size);
        const radius = Math.max(rx, ry) + tol;
        return isPointWithinPolyline(local.x, local.y, op.points!, radius);
      }
      if (shape === 'circle') {
        const r = Math.min(b.width, b.height) / 2 + tol;
        return Math.hypot(local.x - b.cx, local.y - b.cy) <= r;
      }
      if (shape === 'ellipse') {
        const rx = Math.max(1, b.width / 2) + tol;
        const ry = Math.max(1, b.height / 2) + tol;
        const nx = (local.x - b.cx) / rx;
        const ny = (local.y - b.cy) / ry;
        return nx * nx + ny * ny <= 1.0;
      }
      return (
        local.x >= b.x - tol &&
        local.x <= b.x + b.width + tol &&
        local.y >= b.y - tol &&
        local.y <= b.y + b.height + tol
      );
    }
    case 'text': {
      const b = getOpBounds(op);
      const local = rotatePoint(pt, b.cx, b.cy, -b.rotation);
      return (
        local.x >= b.x - tol &&
        local.x <= b.x + b.width + tol &&
        local.y >= b.y - tol &&
        local.y <= b.y + b.height + tol
      );
    }
    case 'arrow': {
      const sw = Math.max(1, op.stroke_width ?? 3);
      const threshold = Math.max(tol, sw / 2 + 4);
      if (pointToSegmentDistance(pt, op.x1, op.y1, op.x2, op.y2) <= threshold) {
        return true;
      }
      const dx = op.x2 - op.x1;
      const dy = op.y2 - op.y1;
      const len = Math.hypot(dx, dy);
      if (len >= 1) {
        const angle = Math.atan2(dy, dx);
        const headLen = Math.max(10, Math.min(len * 0.45, sw * 4.2));
        const headCenterX = op.x2 - Math.cos(angle) * (headLen * 0.55);
        const headCenterY = op.y2 - Math.sin(angle) * (headLen * 0.55);
        if (Math.hypot(pt.x - headCenterX, pt.y - headCenterY) <= Math.max(threshold, headLen * 0.55)) {
          return true;
        }
      }
      return false;
    }
    case 'brush': {
      const pts = op.points || [];
      if (pts.length === 0) return false;
      const b = getOpBounds(op);
      const local = rotatePoint(pt, b.cx, b.cy, -b.rotation);
      const threshold = Math.max(tol, (op.stroke_width ?? 3) / 2 + 4);
      return isPointWithinPolyline(local.x, local.y, pts, threshold);
    }
  }
}

export function hitTestHandle(
  op: AnnotationOp,
  pt: Point,
  handleRadius = 8,
): TransformHandle | null {
  const r = Math.max(4, handleRadius);
  const hitDist = r + 2;
  const handles = getOpHandlePositions(op, r);

  if (op.kind === 'arrow') {
    if (handles.start && Math.hypot(pt.x - handles.start.x, pt.y - handles.start.y) <= hitDist) {
      return 'start';
    }
    if (handles.end && Math.hypot(pt.x - handles.end.x, pt.y - handles.end.y) <= hitDist) {
      return 'end';
    }
    return hitTestOp(op, pt, r) ? 'move' : null;
  }

  const orderedHandles: TransformHandle[] = [
    'rotate',
    'nw',
    'ne',
    'se',
    'sw',
    'n',
    'e',
    's',
    'w',
  ];
  for (const key of orderedHandles) {
    const pos = handles[key];
    if (pos && Math.hypot(pt.x - pos.x, pt.y - pos.y) <= hitDist) {
      return key;
    }
  }

  const b = getOpBounds(op);
  const local = rotatePoint(pt, b.cx, b.cy, -b.rotation);
  const pad = Math.max(4, r * 0.5);
  if (
    local.x >= b.x - pad &&
    local.x <= b.x + b.width + pad &&
    local.y >= b.y - pad &&
    local.y <= b.y + b.height + pad
  ) {
    return 'move';
  }
  return null;
}

export function transformOp(
  originalOp: AnnotationOp,
  handle: TransformHandle,
  startPt: Point,
  currentPt: Point,
): AnnotationOp {
  const op = cloneOp(originalOp);
  const dx = currentPt.x - startPt.x;
  const dy = currentPt.y - startPt.y;

  if (handle === 'move') {
    switch (op.kind) {
      case 'rect':
        op.x = Math.round(op.x + dx);
        op.y = Math.round(op.y + dy);
        return op;
      case 'mosaic':
      case 'blur':
        op.x = Math.round(op.x + dx);
        op.y = Math.round(op.y + dy);
        if (isMaskBrushOp(op)) {
          op.points = op.points!.map(([px, py]) => [px + dx, py + dy]);
        }
        return op;
      case 'arrow':
        op.x1 = Math.round(op.x1 + dx);
        op.y1 = Math.round(op.y1 + dy);
        op.x2 = Math.round(op.x2 + dx);
        op.y2 = Math.round(op.y2 + dy);
        return op;
      case 'brush':
        op.points = op.points.map(([px, py]) => [px + dx, py + dy]);
        return op;
      case 'text':
        op.x = Math.round(op.x + dx);
        op.y = Math.round(op.y + dy);
        return op;
    }
  }

  if (op.kind === 'arrow') {
    if (handle === 'start') {
      op.x1 = Math.round(op.x1 + dx);
      op.y1 = Math.round(op.y1 + dy);
    } else if (handle === 'end') {
      op.x2 = Math.round(op.x2 + dx);
      op.y2 = Math.round(op.y2 + dy);
    }
    return op;
  }

  const b = getOpBounds(originalOp);

  if (handle === 'rotate') {
    const startAngle = Math.atan2(startPt.y - b.cy, startPt.x - b.cx);
    const currAngle = Math.atan2(currentPt.y - b.cy, currentPt.x - b.cx);
    const nextRot = normalizeRotation(b.rotation + (currAngle - startAngle));
    op.rotation = nextRot;
    return op;
  }

  // 8-direction resize (rotation-aware so opposite edge stays anchored)
  const theta = b.rotation;
  const cosNeg = Math.cos(-theta);
  const sinNeg = Math.sin(-theta);
  const ldx = dx * cosNeg - dy * sinNeg;
  const ldy = dx * sinNeg + dy * cosNeg;

  let left = b.x;
  let right = b.x + b.width;
  let top = b.y;
  let bottom = b.y + b.height;

  if (handle.includes('w')) {
    left = Math.min(right - MIN_TRANSFORM_SIZE, b.x + ldx);
  }
  if (handle.includes('e')) {
    right = Math.max(left + MIN_TRANSFORM_SIZE, b.x + b.width + ldx);
  }
  if (handle.includes('n')) {
    top = Math.min(bottom - MIN_TRANSFORM_SIZE, b.y + ldy);
  }
  if (handle.includes('s')) {
    bottom = Math.max(top + MIN_TRANSFORM_SIZE, b.y + b.height + ldy);
  }

  let newW = Math.max(MIN_TRANSFORM_SIZE, right - left);
  let newH = Math.max(MIN_TRANSFORM_SIZE, bottom - top);

  // Enforce 1:1 square lock for 'circle' mask shape!
  if ((op.kind === 'mosaic' || op.kind === 'blur') && getMaskShape(op) === 'circle') {
    const side =
      handle === 'e' || handle === 'w'
        ? newW
        : handle === 'n' || handle === 's'
          ? newH
          : Math.max(newW, newH);
    if (handle.includes('w')) {
      left = right - side;
    } else if (handle.includes('e')) {
      right = left + side;
    } else {
      left = b.cx - side / 2;
      right = b.cx + side / 2;
    }
    if (handle.includes('n')) {
      top = bottom - side;
    } else if (handle.includes('s')) {
      bottom = top + side;
    } else {
      top = b.cy - side / 2;
      bottom = b.cy + side / 2;
    }
    newW = side;
    newH = side;
  }

  const localShiftX = (left + right) / 2 - b.cx;
  const localShiftY = (top + bottom) / 2 - b.cy;
  const cosPos = Math.cos(theta);
  const sinPos = Math.sin(theta);
  const newCx = b.cx + (localShiftX * cosPos - localShiftY * sinPos);
  const newCy = b.cy + (localShiftX * sinPos + localShiftY * cosPos);
  const newX = newCx - newW / 2;
  const newY = newCy - newH / 2;

  switch (op.kind) {
    case 'rect':
      op.x = Math.round(newX);
      op.y = Math.round(newY);
      op.width = Math.round(newW);
      op.height = Math.round(newH);
      return op;
    case 'mosaic':
    case 'blur':
      op.x = Math.round(newX);
      op.y = Math.round(newY);
      op.width = Math.round(newW);
      op.height = Math.round(newH);
      if (isMaskBrushOp(op)) {
        const r = getMaskBrushRadius(op.brush_size);
        const origExt = computePointsExtents(op.points!);
        const origSpanW = origExt.maxX - origExt.minX;
        const origSpanH = origExt.maxY - origExt.minY;
        const targetMinX = newX + r;
        const targetMinY = newY + r;
        const targetSpanW = Math.max(1, newW - r * 2);
        const targetSpanH = Math.max(1, newH - r * 2);
        op.points = op.points!.map(([px, py]) => {
          const u = origSpanW > 1e-3 ? (px - origExt.minX) / origSpanW : 0.5;
          const v = origSpanH > 1e-3 ? (py - origExt.minY) / origSpanH : 0.5;
          return [targetMinX + u * targetSpanW, targetMinY + v * targetSpanH];
        });
      }
      return op;
    case 'brush': {
      op.points = op.points.map(([px, py]) => {
        const u = b.width > 1e-3 ? (px - b.x) / b.width : 0.5;
        const v = b.height > 1e-3 ? (py - b.y) / b.height : 0.5;
        return [newX + u * newW, newY + v * newH];
      });
      return op;
    }
    case 'text': {
      const scaleX = b.width > 0 ? newW / b.width : 1;
      const scaleY = b.height > 0 ? newH / b.height : 1;
      let scale = scaleY;
      if (handle === 'e' || handle === 'w') {
        scale = scaleX;
      } else if (handle === 'n' || handle === 's') {
        scale = scaleY;
      } else {
        scale = (scaleX + scaleY) / 2;
      }
      const nextFontSize = Math.max(10, Math.min(240, Math.round((op.font_size ?? 18) * scale)));
      op.font_size = nextFontSize;
      op.x = Math.round(newX);
      op.y = Math.round(newY);
      return op;
    }
  }
}

export function getRectHandlePositions(rect: Rect): Record<RectResizeHandle, Point> {
  const left = rect.x;
  const right = rect.x + rect.width;
  const top = rect.y;
  const bottom = rect.y + rect.height;
  const cx = left + rect.width / 2;
  const cy = top + rect.height / 2;
  return {
    nw: { x: left, y: top },
    n: { x: cx, y: top },
    ne: { x: right, y: top },
    e: { x: right, y: cy },
    se: { x: right, y: bottom },
    s: { x: cx, y: bottom },
    sw: { x: left, y: bottom },
    w: { x: left, y: cy },
  };
}

export function hitTestRectHandle(
  rect: Rect,
  pt: Point,
  handleRadius = 8,
  borderTolerance = 6,
): RectResizeHandle | 'move' | null {
  const r = Math.max(4, handleRadius) + 2;
  const handles = getRectHandlePositions(rect);
  const order: RectResizeHandle[] = ['nw', 'ne', 'se', 'sw', 'n', 'e', 's', 'w'];
  for (const h of order) {
    const pos = handles[h];
    if (Math.hypot(pt.x - pos.x, pt.y - pos.y) <= r) {
      return h;
    }
  }
  const tol = Math.max(4, borderTolerance);
  const left = rect.x;
  const right = rect.x + rect.width;
  const top = rect.y;
  const bottom = rect.y + rect.height;
  const nearX = pt.x >= left - tol && pt.x <= right + tol;
  const nearY = pt.y >= top - tol && pt.y <= bottom + tol;
  if (nearX && nearY) {
    const onHorizontalEdge =
      Math.abs(pt.y - top) <= tol || Math.abs(pt.y - bottom) <= tol;
    const onVerticalEdge =
      Math.abs(pt.x - left) <= tol || Math.abs(pt.x - right) <= tol;
    if (onHorizontalEdge || onVerticalEdge) {
      return 'move';
    }
  }
  return null;
}

export function resizeRectByHandle(
  original: Rect,
  handle: RectResizeHandle | 'move',
  dx: number,
  dy: number,
  boundsWidth: number,
  boundsHeight: number,
  minSize = 6,
): Rect {
  const maxW = Math.max(minSize, Math.round(boundsWidth));
  const maxH = Math.max(minSize, Math.round(boundsHeight));

  if (handle === 'move') {
    const w = Math.min(original.width, maxW);
    const h = Math.min(original.height, maxH);
    const x = Math.max(0, Math.min(maxW - w, Math.round(original.x + dx)));
    const y = Math.max(0, Math.min(maxH - h, Math.round(original.y + dy)));
    return { x, y, width: w, height: h };
  }

  let left = original.x;
  let right = original.x + original.width;
  let top = original.y;
  let bottom = original.y + original.height;

  if (handle.includes('w')) {
    left = Math.max(0, Math.min(right - minSize, Math.round(original.x + dx)));
  }
  if (handle.includes('e')) {
    right = Math.min(maxW, Math.max(left + minSize, Math.round(original.x + original.width + dx)));
  }
  if (handle.includes('n')) {
    top = Math.max(0, Math.min(bottom - minSize, Math.round(original.y + dy)));
  }
  if (handle.includes('s')) {
    bottom = Math.min(maxH, Math.max(top + minSize, Math.round(original.y + original.height + dy)));
  }

  return {
    x: left,
    y: top,
    width: Math.max(minSize, right - left),
    height: Math.max(minSize, bottom - top),
  };
}

export interface ClientBounds {
  left: number;
  top: number;
  width: number;
  height: number;
}

function clampNum(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, v));
}

function rectIntersectionArea(a: Rect, b: Rect): number {
  const x0 = Math.max(a.x, b.x);
  const y0 = Math.max(a.y, b.y);
  const x1 = Math.min(a.x + a.width, b.x + b.width);
  const y1 = Math.min(a.y + a.height, b.y + b.height);
  if (x1 <= x0 || y1 <= y0) return 0;
  return (x1 - x0) * (y1 - y0);
}

export function resolveMonitorClientBounds(
  selectionCanvas: Rect,
  virtualBounds: Rect,
  canvasWidth: number,
  canvasHeight: number,
  canvasClientRect: ClientBounds,
  monitors?: readonly MonitorInfo[],
  cursorMonitorIndex?: number | null,
  viewportWidth = canvasClientRect.width,
  viewportHeight = canvasClientRect.height,
): ClientBounds {
  const fallback: ClientBounds = {
    left: 0,
    top: 0,
    width: Math.max(1, viewportWidth),
    height: Math.max(1, viewportHeight),
  };
  if (!monitors || monitors.length === 0) {
    return fallback;
  }

  const selPhys: Rect = {
    x: virtualBounds.x + selectionCanvas.x,
    y: virtualBounds.y + selectionCanvas.y,
    width: selectionCanvas.width,
    height: selectionCanvas.height,
  };
  const cx = selPhys.x + selPhys.width / 2;
  const cy = selPhys.y + selPhys.height / 2;

  let chosen: MonitorInfo | undefined = monitors.find(
    (m) =>
      cx >= m.rect.x &&
      cx <= m.rect.x + m.rect.width &&
      cy >= m.rect.y &&
      cy <= m.rect.y + m.rect.height,
  );

  if (!chosen) {
    let bestArea = 0;
    for (const m of monitors) {
      const area = rectIntersectionArea(selPhys, m.rect);
      if (area > bestArea) {
        bestArea = area;
        chosen = m;
      }
    }
  }

  if (!chosen && typeof cursorMonitorIndex === 'number' && monitors[cursorMonitorIndex]) {
    chosen = monitors[cursorMonitorIndex];
  }
  if (!chosen) {
    chosen = monitors.find((m) => m.is_primary) ?? monitors[0];
  }
  if (!chosen) return fallback;

  const wa = chosen.work_area;
  const lx0 = clampNum(wa.x - virtualBounds.x, 0, canvasWidth);
  const ly0 = clampNum(wa.y - virtualBounds.y, 0, canvasHeight);
  const lx1 = clampNum(wa.x + wa.width - virtualBounds.x, 0, canvasWidth);
  const ly1 = clampNum(wa.y + wa.height - virtualBounds.y, 0, canvasHeight);

  const sx = canvasClientRect.width / Math.max(1, canvasWidth);
  const sy = canvasClientRect.height / Math.max(1, canvasHeight);

  const left = clampNum(canvasClientRect.left + lx0 * sx, 0, viewportWidth);
  const top = clampNum(canvasClientRect.top + ly0 * sy, 0, viewportHeight);
  const right = clampNum(canvasClientRect.left + lx1 * sx, left, viewportWidth);
  const bottom = clampNum(canvasClientRect.top + ly1 * sy, top, viewportHeight);

  if (right - left < 60 || bottom - top < 60) {
    return fallback;
  }
  return {
    left,
    top,
    width: right - left,
    height: bottom - top,
  };
}

export function computeToolbarPosition(
  selectionClient: ClientBounds,
  toolbarSize: { width: number; height: number },
  safeBounds: ClientBounds,
  align: 'right' | 'center' = 'right',
  margin = 8,
): { left: number; top: number } {
  const safeRight = safeBounds.left + safeBounds.width;
  const safeBottom = safeBounds.top + safeBounds.height;

  let left =
    align === 'center'
      ? selectionClient.left + (selectionClient.width - toolbarSize.width) / 2
      : selectionClient.left + selectionClient.width - toolbarSize.width;

  let top = selectionClient.top + selectionClient.height + 10;
  if (top + toolbarSize.height > safeBottom - margin) {
    top = selectionClient.top - toolbarSize.height - 10;
  }
  if (top < safeBounds.top + margin) {
    top = safeBottom - toolbarSize.height - 16;
    left = safeBounds.left + (safeBounds.width - toolbarSize.width) / 2;
  }

  const maxLeft = Math.max(safeBounds.left + margin, safeRight - toolbarSize.width - margin);
  const maxTop = Math.max(safeBounds.top + margin, safeBottom - toolbarSize.height - margin);
  return {
    left: Math.round(clampNum(left, safeBounds.left + margin, maxLeft)),
    top: Math.round(clampNum(top, safeBounds.top + margin, maxTop)),
  };
}

export function getHandleCursor(handle: TransformHandle | null): string {
  switch (handle) {
    case 'nw':
    case 'se':
      return 'nwse-resize';
    case 'ne':
    case 'sw':
      return 'nesw-resize';
    case 'n':
    case 's':
      return 'ns-resize';
    case 'e':
    case 'w':
      return 'ew-resize';
    case 'rotate':
      return 'grab';
    case 'start':
    case 'end':
      return 'crosshair';
    case 'move':
      return 'move';
    default:
      return 'default';
  }
}

export function drawOpSelectionOverlay(
  ctx: CanvasRenderingContext2D,
  op: AnnotationOp,
  handleRadius = 6,
): void {
  const handles = getOpHandlePositions(op, handleRadius);
  const r = Math.max(4, handleRadius);

  ctx.save();
  if (op.kind === 'arrow') {
    ctx.strokeStyle = '#38bdf8';
    ctx.lineWidth = Math.max(1.5, r * 0.25);
    ctx.setLineDash([5, 4]);
    ctx.beginPath();
    ctx.moveTo(op.x1, op.y1);
    ctx.lineTo(op.x2, op.y2);
    ctx.stroke();
    ctx.setLineDash([]);

    for (const key of ['start', 'end'] as const) {
      const pos = handles[key];
      if (!pos) continue;
      ctx.beginPath();
      ctx.arc(pos.x, pos.y, r, 0, Math.PI * 2);
      ctx.fillStyle = '#ffffff';
      ctx.fill();
      ctx.lineWidth = Math.max(1.5, r * 0.28);
      ctx.strokeStyle = '#0066cc';
      ctx.stroke();
    }
    ctx.restore();
    return;
  }

  const b = getOpBounds(op);
  ctx.save();
  ctx.translate(b.cx, b.cy);
  if (Math.abs(b.rotation) > ROTATION_EPS) {
    ctx.rotate(b.rotation);
  }
  ctx.strokeStyle = '#38bdf8';
  ctx.lineWidth = Math.max(1.5, r * 0.25);
  ctx.setLineDash([5, 4]);
  ctx.strokeRect(-b.width / 2, -b.height / 2, b.width, b.height);
  ctx.setLineDash([]);

  if (handles.rotate) {
    const rotDist = getRotateHandleDistance(r);
    ctx.beginPath();
    ctx.moveTo(0, -b.height / 2);
    ctx.lineTo(0, -b.height / 2 - rotDist);
    ctx.strokeStyle = '#38bdf8';
    ctx.lineWidth = Math.max(1.5, r * 0.25);
    ctx.stroke();
  }
  ctx.restore();

  const boxHandles: RectResizeHandle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];
  for (const key of boxHandles) {
    const pos = handles[key];
    if (!pos) continue;
    const size = r * 1.7;
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(pos.x - size / 2, pos.y - size / 2, size, size);
    ctx.lineWidth = Math.max(1.5, r * 0.25);
    ctx.strokeStyle = '#0066cc';
    ctx.strokeRect(pos.x - size / 2, pos.y - size / 2, size, size);
  }

  if (handles.rotate) {
    ctx.beginPath();
    ctx.arc(handles.rotate.x, handles.rotate.y, r * 1.05, 0, Math.PI * 2);
    ctx.fillStyle = '#3b82f6';
    ctx.fill();
    ctx.lineWidth = Math.max(1.5, r * 0.28);
    ctx.strokeStyle = '#ffffff';
    ctx.stroke();
  }

  ctx.restore();
}

function cloneOp(op: AnnotationOp): AnnotationOp {
  if (!op || typeof op !== 'object') {
    throw new TypeError('AnnotationOp must be an object');
  }
  switch (op.kind) {
    case 'rect': {
      const cloned: AnnotationOp = {
        ...op,
        color: Array.isArray(op.color) ? ([...op.color] as RgbaColor) : op.color,
      };
      if (op.rotation !== undefined) {
        cloned.rotation = normalizeRotation(op.rotation);
      }
      return cloned;
    }
    case 'arrow':
      return {
        ...op,
        color: Array.isArray(op.color) ? ([...op.color] as RgbaColor) : op.color,
      };
    case 'brush': {
      const cloned: AnnotationOp = {
        ...op,
        color: Array.isArray(op.color) ? ([...op.color] as RgbaColor) : op.color,
        points: op.points.map((pt) => [Number(pt[0]), Number(pt[1])] as [number, number]),
      };
      if (op.rotation !== undefined) {
        cloned.rotation = normalizeRotation(op.rotation);
      }
      return cloned;
    }
    case 'text': {
      const cloned: AnnotationOp = {
        ...op,
        color: Array.isArray(op.color) ? ([...op.color] as RgbaColor) : op.color,
      };
      if (op.rotation !== undefined) {
        cloned.rotation = normalizeRotation(op.rotation);
      }
      return cloned;
    }
    case 'mosaic': {
      const cloned: MosaicOp = { ...op };
      if (Array.isArray(op.points)) {
        cloned.points = op.points.map((pt) => [Number(pt[0]), Number(pt[1])] as [number, number]);
      }
      if (op.rotation !== undefined) {
        cloned.rotation = normalizeRotation(op.rotation);
      }
      return cloned;
    }
    case 'blur': {
      const cloned: BlurOp = { ...op };
      if (Array.isArray(op.points)) {
        cloned.points = op.points.map((pt) => [Number(pt[0]), Number(pt[1])] as [number, number]);
      }
      if (op.rotation !== undefined) {
        cloned.rotation = normalizeRotation(op.rotation);
      }
      return cloned;
    }
  }
}

export function normalizeRect(x1: number, y1: number, x2: number, y2: number): Rect {
  const x = Math.round(Math.min(x1, x2));
  const y = Math.round(Math.min(y1, y2));
  const width = Math.max(0, Math.round(Math.abs(x2 - x1)));
  const height = Math.max(0, Math.round(Math.abs(y2 - y1)));
  return { x, y, width, height };
}

export function normalizeSquareRect(x1: number, y1: number, x2: number, y2: number): Rect {
  const dx = x2 - x1;
  const dy = y2 - y1;
  const side = Math.max(0, Math.round(Math.max(Math.abs(dx), Math.abs(dy))));
  const x = dx < 0 ? Math.round(x1 - side) : Math.round(x1);
  const y = dy < 0 ? Math.round(y1 - side) : Math.round(y1);
  return { x, y, width: side, height: side };
}

export function translateOpToCrop(
  op: AnnotationOp,
  cropOrigin: Point = { x: 0, y: 0 },
): BackendAnnotationOp {
  const ox = Math.round(cropOrigin?.x ?? 0);
  const oy = Math.round(cropOrigin?.y ?? 0);

  switch (op.kind) {
    case 'rect': {
      const rot = normalizeRotation(op.rotation);
      const out: Extract<BackendAnnotationOp, { kind: 'rect' }> = {
        kind: 'rect',
        x: Math.round(op.x) - ox,
        y: Math.round(op.y) - oy,
        width: Math.max(0, Math.round(op.width)),
        height: Math.max(0, Math.round(op.height)),
        color: hexToRgba(op.color),
        stroke_width: Math.max(1, Math.round(op.stroke_width ?? 2)),
        filled: Boolean(op.filled),
      };
      if (Math.abs(rot) > ROTATION_EPS) {
        out.rotation = rot;
      }
      return out;
    }
    case 'arrow':
      return {
        kind: 'arrow',
        x1: Math.round(op.x1) - ox,
        y1: Math.round(op.y1) - oy,
        x2: Math.round(op.x2) - ox,
        y2: Math.round(op.y2) - oy,
        color: hexToRgba(op.color),
        stroke_width: Math.max(1, Math.round(op.stroke_width ?? 3)),
      };
    case 'brush': {
      const rot = normalizeRotation(op.rotation);
      const out: Extract<BackendAnnotationOp, { kind: 'brush' }> = {
        kind: 'brush',
        points: (op.points || []).map(([px, py]) => [Number(px) - ox, Number(py) - oy]),
        color: hexToRgba(op.color),
        stroke_width: Math.max(1, Math.round(op.stroke_width ?? 3)),
      };
      if (Math.abs(rot) > ROTATION_EPS) {
        out.rotation = rot;
      }
      return out;
    }
    case 'text': {
      const rot = normalizeRotation(op.rotation);
      const out: Extract<BackendAnnotationOp, { kind: 'text' }> = {
        kind: 'text',
        x: Math.round(op.x) - ox,
        y: Math.round(op.y) - oy,
        text: String(op.text ?? ''),
        color: hexToRgba(op.color),
        font_size: Math.max(8, Math.round(op.font_size ?? 18)),
      };
      if (Math.abs(rot) > ROTATION_EPS) {
        out.rotation = rot;
      }
      return out;
    }
    case 'mosaic': {
      const rot = normalizeRotation(op.rotation);
      const out: MosaicOp = {
        kind: 'mosaic',
        x: Math.round(op.x) - ox,
        y: Math.round(op.y) - oy,
        width: Math.max(0, Math.round(op.width)),
        height: Math.max(0, Math.round(op.height)),
        block_size: Math.max(2, Math.round(op.block_size ?? 10)),
      };
      if (op.shape && (op.shape !== 'rect' || isMaskBrushOp(op))) {
        out.shape = op.shape;
      }
      if (Math.abs(rot) > ROTATION_EPS) {
        out.rotation = rot;
      }
      if (isMaskBrushOp(op)) {
        out.points = op.points!.map(([px, py]) => [Number(px) - ox, Number(py) - oy]);
        out.brush_size = Math.max(8, Math.round(op.brush_size ?? 28));
      }
      return out;
    }
    case 'blur': {
      const rot = normalizeRotation(op.rotation);
      const out: BlurOp = {
        kind: 'blur',
        x: Math.round(op.x) - ox,
        y: Math.round(op.y) - oy,
        width: Math.max(0, Math.round(op.width)),
        height: Math.max(0, Math.round(op.height)),
        radius: Math.max(1, Math.round(op.radius ?? 6)),
      };
      if (op.shape && (op.shape !== 'rect' || isMaskBrushOp(op))) {
        out.shape = op.shape;
      }
      if (Math.abs(rot) > ROTATION_EPS) {
        out.rotation = rot;
      }
      if (isMaskBrushOp(op)) {
        out.points = op.points!.map(([px, py]) => [Number(px) - ox, Number(py) - oy]);
        out.brush_size = Math.max(8, Math.round(op.brush_size ?? 28));
      }
      return out;
    }
    default: {
      const unknownKind = (op as { kind?: string })?.kind;
      throw new Error(`Unsupported annotation kind: ${unknownKind}`);
    }
  }
}

interface HistorySnapshot {
  ops: AnnotationOp[];
  affectedOp: AnnotationOp;
}

export class AnnotationState {
  private ops: AnnotationOp[] = [];
  private undoStack: HistorySnapshot[] = [];
  private redoStack: HistorySnapshot[] = [];

  push(op: AnnotationOp): number {
    if (!op || !TOOL_KINDS.includes(op.kind)) {
      throw new Error(`Invalid annotation op kind: ${(op as { kind?: string })?.kind}`);
    }
    const cloned = cloneOp(op);
    this.undoStack.push({
      ops: this.ops.map(cloneOp),
      affectedOp: cloneOp(cloned),
    });
    this.ops.push(cloned);
    this.redoStack = [];
    return this.ops.length;
  }

  replaceAt(index: number, op: AnnotationOp): boolean {
    if (!op || !TOOL_KINDS.includes(op.kind)) {
      throw new Error(`Invalid annotation op kind: ${(op as { kind?: string })?.kind}`);
    }
    if (!Number.isInteger(index) || index < 0 || index >= this.ops.length) {
      return false;
    }
    const cloned = cloneOp(op);
    this.undoStack.push({
      ops: this.ops.map(cloneOp),
      affectedOp: cloneOp(cloned),
    });
    this.ops[index] = cloned;
    this.redoStack = [];
    return true;
  }

  removeAt(index: number): AnnotationOp | null {
    if (!Number.isInteger(index) || index < 0 || index >= this.ops.length) {
      return null;
    }
    const removed = cloneOp(this.ops[index]);
    this.undoStack.push({
      ops: this.ops.map(cloneOp),
      affectedOp: cloneOp(removed),
    });
    this.ops.splice(index, 1);
    this.redoStack = [];
    return removed;
  }

  undo(): AnnotationOp | null {
    const prev = this.undoStack.pop();
    if (!prev) return null;
    this.redoStack.push({
      ops: this.ops.map(cloneOp),
      affectedOp: cloneOp(prev.affectedOp),
    });
    this.ops = prev.ops.map(cloneOp);
    return cloneOp(prev.affectedOp);
  }

  redo(): AnnotationOp | null {
    const next = this.redoStack.pop();
    if (!next) return null;
    this.undoStack.push({
      ops: this.ops.map(cloneOp),
      affectedOp: cloneOp(next.affectedOp),
    });
    this.ops = next.ops.map(cloneOp);
    return cloneOp(next.affectedOp);
  }

  clear(): void {
    this.ops = [];
    this.undoStack = [];
    this.redoStack = [];
  }

  canUndo(): boolean {
    return this.undoStack.length > 0;
  }

  canRedo(): boolean {
    return this.redoStack.length > 0;
  }

  count(): number {
    return this.ops.length;
  }

  getOps(): AnnotationOp[] {
    return this.ops.map(cloneOp);
  }

  toBackendOps(cropOrigin: Point = { x: 0, y: 0 }): BackendAnnotationOp[] {
    return this.ops.map((op) => translateOpToCrop(op, cropOrigin));
  }
}

function mosaicBufferInPlace(
  data: Uint8ClampedArray,
  w: number,
  h: number,
  blockSize: number,
): void {
  const step = Math.max(2, Math.round(blockSize || 10));
  for (let by = 0; by < h; by += step) {
    const bh = Math.min(step, h - by);
    for (let bx = 0; bx < w; bx += step) {
      const bw = Math.min(step, w - bx);
      let sr = 0;
      let sg = 0;
      let sb = 0;
      let sa = 0;
      let cnt = 0;
      for (let py = by; py < by + bh; py++) {
        for (let px = bx; px < bx + bw; px++) {
          const idx = (py * w + px) * 4;
          sr += data[idx];
          sg += data[idx + 1];
          sb += data[idx + 2];
          sa += data[idx + 3];
          cnt++;
        }
      }
      if (cnt === 0) continue;
      const r = Math.round(sr / cnt);
      const g = Math.round(sg / cnt);
      const b = Math.round(sb / cnt);
      const a = Math.round(sa / cnt);
      for (let py = by; py < by + bh; py++) {
        for (let px = bx; px < bx + bw; px++) {
          const idx = (py * w + px) * 4;
          data[idx] = r;
          data[idx + 1] = g;
          data[idx + 2] = b;
          data[idx + 3] = a;
        }
      }
    }
  }
}

function boxBlurBufferInPlace(
  src: Uint8ClampedArray,
  bw: number,
  bh: number,
  radius: number,
): void {
  const tmp = new Uint8ClampedArray(src.length);
  const r = Math.max(1, Math.round(Number.isFinite(radius) && radius > 0 ? radius : 6));
  const effRx = Math.min(r, bw - 1);
  const effRy = Math.min(r, bh - 1);

  for (let py = 0; py < bh; py++) {
    const rowBase = py * bw;
    let sr = 0;
    let sg = 0;
    let sb = 0;
    let sa = 0;
    let cnt = 0;

    for (let kx = 0; kx <= effRx; kx++) {
      const idx = (rowBase + kx) * 4;
      sr += src[idx];
      sg += src[idx + 1];
      sb += src[idx + 2];
      sa += src[idx + 3];
      cnt++;
    }

    let outIdx = rowBase * 4;
    tmp[outIdx] = Math.round(sr / cnt);
    tmp[outIdx + 1] = Math.round(sg / cnt);
    tmp[outIdx + 2] = Math.round(sb / cnt);
    tmp[outIdx + 3] = Math.round(sa / cnt);

    for (let px = 1; px < bw; px++) {
      const addX = px + r;
      if (addX < bw) {
        const idx = (rowBase + addX) * 4;
        sr += src[idx];
        sg += src[idx + 1];
        sb += src[idx + 2];
        sa += src[idx + 3];
        cnt++;
      }
      const removeX = px - r - 1;
      if (removeX >= 0) {
        const idx = (rowBase + removeX) * 4;
        sr -= src[idx];
        sg -= src[idx + 1];
        sb -= src[idx + 2];
        sa -= src[idx + 3];
        cnt--;
      }
      outIdx = (rowBase + px) * 4;
      tmp[outIdx] = Math.round(sr / cnt);
      tmp[outIdx + 1] = Math.round(sg / cnt);
      tmp[outIdx + 2] = Math.round(sb / cnt);
      tmp[outIdx + 3] = Math.round(sa / cnt);
    }
  }

  for (let px = 0; px < bw; px++) {
    let sr = 0;
    let sg = 0;
    let sb = 0;
    let sa = 0;
    let cnt = 0;

    for (let ky = 0; ky <= effRy; ky++) {
      const idx = (ky * bw + px) * 4;
      sr += tmp[idx];
      sg += tmp[idx + 1];
      sb += tmp[idx + 2];
      sa += tmp[idx + 3];
      cnt++;
    }

    let outIdx = px * 4;
    src[outIdx] = Math.round(sr / cnt);
    src[outIdx + 1] = Math.round(sg / cnt);
    src[outIdx + 2] = Math.round(sb / cnt);
    src[outIdx + 3] = Math.round(sa / cnt);

    for (let py = 1; py < bh; py++) {
      const addY = py + r;
      if (addY < bh) {
        const idx = (addY * bw + px) * 4;
        sr += tmp[idx];
        sg += tmp[idx + 1];
        sb += tmp[idx + 2];
        sa += tmp[idx + 3];
        cnt++;
      }
      const removeY = py - r - 1;
      if (removeY >= 0) {
        const idx = (removeY * bw + px) * 4;
        sr -= tmp[idx];
        sg -= tmp[idx + 1];
        sb -= tmp[idx + 2];
        sa -= tmp[idx + 3];
        cnt--;
      }
      outIdx = (py * bw + px) * 4;
      src[outIdx] = Math.round(sr / cnt);
      src[outIdx + 1] = Math.round(sg / cnt);
      src[outIdx + 2] = Math.round(sb / cnt);
      src[outIdx + 3] = Math.round(sa / cnt);
    }
  }
}

function applyMosaicCanvas(
  ctx: CanvasRenderingContext2D | Canvas2DLike,
  x: number,
  y: number,
  width: number,
  height: number,
  blockSize: number,
): void {
  const cw = ctx.canvas?.width ?? 0;
  const ch = ctx.canvas?.height ?? 0;
  const x0 = Math.max(0, Math.floor(x));
  const y0 = Math.max(0, Math.floor(y));
  const x1 = Math.min(cw, Math.ceil(x + width));
  const y1 = Math.min(ch, Math.ceil(y + height));
  const w = x1 - x0;
  const h = y1 - y0;
  if (w <= 0 || h <= 0 || !ctx.getImageData || !ctx.putImageData) return;

  const imgData = ctx.getImageData(x0, y0, w, h);
  mosaicBufferInPlace(imgData.data, w, h, blockSize);
  ctx.putImageData(imgData as ImageData, x0, y0);
}

function applyBoxBlurCanvas(
  ctx: CanvasRenderingContext2D | Canvas2DLike,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number,
): void {
  const cw = ctx.canvas?.width ?? 0;
  const ch = ctx.canvas?.height ?? 0;
  const x0 = Math.max(0, Math.floor(x));
  const y0 = Math.max(0, Math.floor(y));
  const x1 = Math.min(cw, Math.ceil(x + width));
  const y1 = Math.min(ch, Math.ceil(y + height));
  const bw = x1 - x0;
  const bh = y1 - y0;
  if (bw <= 0 || bh <= 0 || !ctx.getImageData || !ctx.putImageData) return;

  const imgData = ctx.getImageData(x0, y0, bw, bh);
  boxBlurBufferInPlace(imgData.data, bw, bh, radius);
  ctx.putImageData(imgData as ImageData, x0, y0);
}

function applyBrushMaskCanvas(
  ctx: CanvasRenderingContext2D | Canvas2DLike,
  points: readonly [number, number][],
  shape: MaskShape,
  brushSize: number | undefined,
  rotation: number,
  mode: 'mosaic' | 'blur',
  param: number,
): void {
  const cw = ctx.canvas?.width ?? 0;
  const ch = ctx.canvas?.height ?? 0;
  if (cw <= 0 || ch <= 0 || points.length === 0 || !ctx.getImageData || !ctx.putImageData) {
    return;
  }

  let effPoints: readonly [number, number][] = points;
  if (Math.abs(rotation) > ROTATION_EPS) {
    const ext = computePointsExtents(points);
    const bcx = (ext.minX + ext.maxX) / 2;
    const bcy = (ext.minY + ext.maxY) / 2;
    const cos = Math.cos(rotation);
    const sin = Math.sin(rotation);
    effPoints = points.map(([px, py]) => {
      const dx = px - bcx;
      const dy = py - bcy;
      return [bcx + dx * cos - dy * sin, bcy + dx * sin + dy * cos] as [number, number];
    });
  }

  const { rx, ry } = getMaskBrushTipExtents(shape, brushSize);
  const { minX, minY, maxX, maxY } = computePointsExtents(effPoints);
  const pad = mode === 'blur' ? Math.min(24, Math.max(1, Math.round(param || 6))) : 0;
  const x0 = Math.max(0, Math.floor(minX - rx) - pad);
  const y0 = Math.max(0, Math.floor(minY - ry) - pad);
  const x1 = Math.min(cw, Math.ceil(maxX + rx) + pad);
  const y1 = Math.min(ch, Math.ceil(maxY + ry) + pad);
  const w = x1 - x0;
  const h = y1 - y0;
  if (w <= 0 || h <= 0) return;

  const imgData = ctx.getImageData(x0, y0, w, h);
  const orig = new Uint8ClampedArray(imgData.data);

  if (mode === 'mosaic') {
    mosaicBufferInPlace(imgData.data, w, h, param);
  } else {
    boxBlurBufferInPlace(imgData.data, w, h, param);
  }

  const out = imgData.data;

  if (shape === 'rect' || shape === 'ellipse') {
    const mask = new Uint8Array(w * h);
    const step = Math.max(1, (shape === 'rect' ? rx : ry) * 0.25);
    const invRxSq = rx > 0 ? 1 / (rx * rx) : 0;
    const invRySq = ry > 0 ? 1 / (ry * ry) : 0;

    const stampAt = (sx: number, sy: number) => {
      const px0 = Math.max(0, Math.floor(sx - rx - x0));
      const py0 = Math.max(0, Math.floor(sy - ry - y0));
      const px1 = Math.min(w - 1, Math.ceil(sx + rx - x0));
      const py1 = Math.min(h - 1, Math.ceil(sy + ry - y0));
      if (shape === 'rect') {
        for (let py = py0; py <= py1; py++) {
          const cy = y0 + py + 0.5;
          if (Math.abs(cy - sy) > ry) continue;
          const rowBase = py * w;
          for (let px = px0; px <= px1; px++) {
            const cx = x0 + px + 0.5;
            if (Math.abs(cx - sx) <= rx) {
              mask[rowBase + px] = 1;
            }
          }
        }
      } else {
        for (let py = py0; py <= py1; py++) {
          const dy = y0 + py + 0.5 - sy;
          const dyNorm = dy * dy * invRySq;
          if (dyNorm > 1) continue;
          const rowBase = py * w;
          for (let px = px0; px <= px1; px++) {
            const dx = x0 + px + 0.5 - sx;
            if (dx * dx * invRxSq + dyNorm <= 1.0) {
              mask[rowBase + px] = 1;
            }
          }
        }
      }
    };

    stampAt(effPoints[0][0], effPoints[0][1]);
    for (let i = 1; i < effPoints.length; i++) {
      const ax = effPoints[i - 1][0];
      const ay = effPoints[i - 1][1];
      const bx = effPoints[i][0];
      const by = effPoints[i][1];
      const dist = Math.hypot(bx - ax, by - ay);
      const steps = Math.max(1, Math.ceil(dist / step));
      for (let s = 1; s <= steps; s++) {
        const t = s / steps;
        stampAt(ax + (bx - ax) * t, ay + (by - ay) * t);
      }
    }

    for (let i = 0; i < w * h; i++) {
      if (mask[i] === 0) {
        const idx = i * 4;
        out[idx] = orig[idx];
        out[idx + 1] = orig[idx + 1];
        out[idx + 2] = orig[idx + 2];
        out[idx + 3] = orig[idx + 3];
      }
    }
  } else {
    // Circular tip ('circle' or legacy 'brush'): exact continuous capsule distance <= rx
    for (let py = 0; py < h; py++) {
      const cy = y0 + py + 0.5;
      const rowBase = py * w;
      for (let px = 0; px < w; px++) {
        const cx = x0 + px + 0.5;
        if (!isPointWithinPolyline(cx, cy, effPoints, rx)) {
          const idx = (rowBase + px) * 4;
          out[idx] = orig[idx];
          out[idx + 1] = orig[idx + 1];
          out[idx + 2] = orig[idx + 2];
          out[idx + 3] = orig[idx + 3];
        }
      }
    }
  }

  ctx.putImageData(imgData as ImageData, x0, y0);
}

function applyGeometricMaskCanvas(
  ctx: CanvasRenderingContext2D | Canvas2DLike,
  x: number,
  y: number,
  width: number,
  height: number,
  shape: 'rect' | 'circle' | 'ellipse',
  rotation: number,
  mode: 'mosaic' | 'blur',
  param: number,
): void {
  const cw = ctx.canvas?.width ?? 0;
  const ch = ctx.canvas?.height ?? 0;
  if (cw <= 0 || ch <= 0 || width <= 0 || height <= 0 || !ctx.getImageData || !ctx.putImageData) {
    return;
  }

  const cx = x + width / 2;
  const cy = y + height / 2;
  const hw = width / 2;
  const hh = height / 2;
  const cos = Math.cos(rotation);
  const sin = Math.sin(rotation);
  const halfExtentX = Math.abs(hw * cos) + Math.abs(hh * sin);
  const halfExtentY = Math.abs(hw * sin) + Math.abs(hh * cos);

  const pad = mode === 'blur' ? Math.min(24, Math.max(1, Math.round(param || 6))) : 0;
  const x0 = Math.max(0, Math.floor(cx - halfExtentX) - pad);
  const y0 = Math.max(0, Math.floor(cy - halfExtentY) - pad);
  const x1 = Math.min(cw, Math.ceil(cx + halfExtentX) + pad);
  const y1 = Math.min(ch, Math.ceil(cy + halfExtentY) + pad);
  const w = x1 - x0;
  const h = y1 - y0;
  if (w <= 0 || h <= 0) return;

  const imgData = ctx.getImageData(x0, y0, w, h);
  const orig = new Uint8ClampedArray(imgData.data);

  if (mode === 'mosaic') {
    mosaicBufferInPlace(imgData.data, w, h, param);
  } else {
    boxBlurBufferInPlace(imgData.data, w, h, param);
  }

  const cosNeg = cos;
  const sinNeg = -sin;
  const circleR = Math.min(hw, hh);
  const circleRSq = circleR * circleR;
  const out = imgData.data;

  for (let py = 0; py < h; py++) {
    const gy = y0 + py + 0.5 - cy;
    const rowBase = py * w;
    for (let px = 0; px < w; px++) {
      const gx = x0 + px + 0.5 - cx;
      const lx = gx * cosNeg - gy * sinNeg;
      const ly = gx * sinNeg + gy * cosNeg;
      let inside = false;
      if (shape === 'rect') {
        inside = Math.abs(lx) <= hw && Math.abs(ly) <= hh;
      } else if (shape === 'circle') {
        inside = circleR > 0 && lx * lx + ly * ly <= circleRSq;
      } else {
        inside = hw > 0 && hh > 0 && (lx * lx) / (hw * hw) + (ly * ly) / (hh * hh) <= 1.0;
      }
      if (!inside) {
        const idx = (rowBase + px) * 4;
        out[idx] = orig[idx];
        out[idx + 1] = orig[idx + 1];
        out[idx + 2] = orig[idx + 2];
        out[idx + 3] = orig[idx + 3];
      }
    }
  }

  ctx.putImageData(imgData as ImageData, x0, y0);
}

function drawArrowCanvas(ctx: CanvasRenderingContext2D | Canvas2DLike, op: ArrowOp): void {
  const sw = Math.max(1, op.stroke_width ?? 3);
  const colorCss = rgbaToCss(hexToRgba(op.color));
  const dx = op.x2 - op.x1;
  const dy = op.y2 - op.y1;
  const len = Math.hypot(dx, dy);
  if (len < 1) return;

  const angle = Math.atan2(dy, dx);
  const headLen = Math.max(10, Math.min(len * 0.45, sw * 4.2));
  const headSpread = Math.PI / 6;

  const shaftEndX = op.x2 - Math.cos(angle) * (headLen * 0.65);
  const shaftEndY = op.y2 - Math.sin(angle) * (headLen * 0.65);

  ctx.save();
  ctx.strokeStyle = colorCss;
  ctx.fillStyle = colorCss;
  ctx.lineWidth = sw;
  ctx.lineCap = 'round';
  ctx.beginPath();
  ctx.moveTo(op.x1, op.y1);
  ctx.lineTo(shaftEndX, shaftEndY);
  ctx.stroke();

  ctx.beginPath();
  ctx.moveTo(op.x2, op.y2);
  ctx.lineTo(
    op.x2 - headLen * Math.cos(angle - headSpread),
    op.y2 - headLen * Math.sin(angle - headSpread),
  );
  ctx.lineTo(
    op.x2 - headLen * Math.cos(angle + headSpread),
    op.y2 - headLen * Math.sin(angle + headSpread),
  );
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

export function renderAnnotations(
  ctx: CanvasRenderingContext2D | Canvas2DLike | null,
  baseSource: CanvasLikeImageData | CanvasImageSource | null,
  ops: readonly AnnotationOp[],
  options: { clear?: boolean } = {},
): void {
  if (!ctx) return;

  if (baseSource && options.clear !== false) {
    if (
      typeof baseSource === 'object' &&
      'data' in baseSource &&
      typeof baseSource.width === 'number' &&
      typeof baseSource.height === 'number' &&
      ctx.putImageData
    ) {
      ctx.putImageData(baseSource as ImageData, 0, 0);
    } else if (ctx.drawImage) {
      ctx.drawImage(baseSource as CanvasImageSource, 0, 0);
    }
  }

  for (const op of ops || []) {
    if (!op) continue;
    switch (op.kind) {
      case 'rect': {
        const sw = Math.max(1, op.stroke_width ?? 2);
        const css = rgbaToCss(hexToRgba(op.color));
        const rot = normalizeRotation(op.rotation);
        ctx.save();
        if (Math.abs(rot) > ROTATION_EPS && ctx.translate && ctx.rotate) {
          const cx = op.x + op.width / 2;
          const cy = op.y + op.height / 2;
          ctx.translate(cx, cy);
          ctx.rotate(rot);
          if (op.filled) {
            ctx.fillStyle = css;
            ctx.fillRect(-op.width / 2, -op.height / 2, op.width, op.height);
          } else {
            ctx.strokeStyle = css;
            ctx.lineWidth = sw;
            ctx.strokeRect(-op.width / 2, -op.height / 2, op.width, op.height);
          }
        } else {
          if (op.filled) {
            ctx.fillStyle = css;
            ctx.fillRect(op.x, op.y, op.width, op.height);
          } else {
            ctx.strokeStyle = css;
            ctx.lineWidth = sw;
            ctx.strokeRect(op.x, op.y, op.width, op.height);
          }
        }
        ctx.restore();
        break;
      }
      case 'arrow': {
        drawArrowCanvas(ctx, op);
        break;
      }
      case 'brush': {
        const pts = op.points || [];
        if (pts.length === 0) break;
        const sw = Math.max(1, op.stroke_width ?? 3);
        const css = rgbaToCss(hexToRgba(op.color));
        const rot = normalizeRotation(op.rotation);
        ctx.save();
        ctx.strokeStyle = css;
        ctx.fillStyle = css;
        ctx.lineWidth = sw;
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';
        if (Math.abs(rot) > ROTATION_EPS && ctx.translate && ctx.rotate) {
          const b = getOpBounds(op);
          ctx.translate(b.cx, b.cy);
          ctx.rotate(rot);
          if (pts.length === 1) {
            ctx.beginPath();
            ctx.arc(pts[0][0] - b.cx, pts[0][1] - b.cy, sw / 2, 0, Math.PI * 2);
            ctx.fill();
          } else {
            ctx.beginPath();
            ctx.moveTo(pts[0][0] - b.cx, pts[0][1] - b.cy);
            for (let i = 1; i < pts.length; i++) {
              ctx.lineTo(pts[i][0] - b.cx, pts[i][1] - b.cy);
            }
            ctx.stroke();
          }
        } else {
          if (pts.length === 1) {
            ctx.beginPath();
            ctx.arc(pts[0][0], pts[0][1], sw / 2, 0, Math.PI * 2);
            ctx.fill();
          } else {
            ctx.beginPath();
            ctx.moveTo(pts[0][0], pts[0][1]);
            for (let i = 1; i < pts.length; i++) {
              ctx.lineTo(pts[i][0], pts[i][1]);
            }
            ctx.stroke();
          }
        }
        ctx.restore();
        break;
      }
      case 'text': {
        if (!op.text) break;
        const fs = Math.max(8, op.font_size ?? 18);
        const rot = normalizeRotation(op.rotation);
        ctx.save();
        ctx.fillStyle = rgbaToCss(hexToRgba(op.color));
        ctx.font = `${fs}px "Segoe UI", "Microsoft YaHei UI", sans-serif`;
        ctx.textBaseline = 'top';
        if (Math.abs(rot) > ROTATION_EPS && ctx.translate && ctx.rotate) {
          const b = getOpBounds(op);
          ctx.translate(b.cx, b.cy);
          ctx.rotate(rot);
          ctx.fillText(op.text, op.x - b.cx, op.y - b.cy);
        } else {
          ctx.fillText(op.text, op.x, op.y);
        }
        ctx.restore();
        break;
      }
      case 'mosaic': {
        const shape = getMaskShape(op);
        const rot = normalizeRotation(op.rotation);
        const blockSize = op.block_size ?? 10;
        if (isMaskBrushOp(op)) {
          applyBrushMaskCanvas(ctx, op.points!, shape, op.brush_size, rot, 'mosaic', blockSize);
        } else if (shape === 'rect' && Math.abs(rot) <= ROTATION_EPS) {
          applyMosaicCanvas(ctx, op.x, op.y, op.width, op.height, blockSize);
        } else {
          const geomShape = shape === 'brush' ? 'rect' : shape;
          applyGeometricMaskCanvas(ctx, op.x, op.y, op.width, op.height, geomShape, rot, 'mosaic', blockSize);
        }
        break;
      }
      case 'blur': {
        const shape = getMaskShape(op);
        const rot = normalizeRotation(op.rotation);
        const radius = op.radius ?? 6;
        if (isMaskBrushOp(op)) {
          applyBrushMaskCanvas(ctx, op.points!, shape, op.brush_size, rot, 'blur', radius);
        } else if (shape === 'rect' && Math.abs(rot) <= ROTATION_EPS) {
          applyBoxBlurCanvas(ctx, op.x, op.y, op.width, op.height, radius);
        } else {
          const geomShape = shape === 'brush' ? 'rect' : shape;
          applyGeometricMaskCanvas(ctx, op.x, op.y, op.width, op.height, geomShape, rot, 'blur', radius);
        }
        break;
      }
    }
  }
}
