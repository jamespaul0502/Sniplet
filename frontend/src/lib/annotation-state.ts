import type {
  AnnotationOp,
  ArrowOp,
  BackendAnnotationOp,
  ColorInput,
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
  getImageData?: (sx: number, sy: number, sw: number, sh: number) => CanvasLikeImageData;
  putImageData?: (imageData: CanvasLikeImageData, dx: number, dy: number) => void;
  drawImage?: (image: CanvasImageSource, dx: number, dy: number) => void;
}

export function hexToRgba(hex: ColorInput | undefined, alpha = 255): RgbaColor {
  if (Array.isArray(hex)) {
    return [
      Number(hex[0] ?? 0) & 255,
      Number(hex[1] ?? 0) & 255,
      Number(hex[2] ?? 0) & 255,
      Number(hex[3] ?? alpha) & 255,
    ];
  }
  const clean = String(hex || '#ef4444').replace('#', '').trim();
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
  return [239, 68, 68, alpha & 255];
}

export function rgbaToCss(color?: RgbaColor): string {
  const [r = 255, g = 0, b = 0, a = 255] = color ?? [];
  return `rgba(${r}, ${g}, ${b}, ${(a / 255).toFixed(4)})`;
}

function cloneOp(op: AnnotationOp): AnnotationOp {
  if (!op || typeof op !== 'object') {
    throw new TypeError('AnnotationOp must be an object');
  }
  switch (op.kind) {
    case 'rect':
      return {
        ...op,
        color: Array.isArray(op.color) ? ([...op.color] as RgbaColor) : op.color,
      };
    case 'arrow':
      return {
        ...op,
        color: Array.isArray(op.color) ? ([...op.color] as RgbaColor) : op.color,
      };
    case 'brush':
      return {
        ...op,
        color: Array.isArray(op.color) ? ([...op.color] as RgbaColor) : op.color,
        points: op.points.map((pt) => [Number(pt[0]), Number(pt[1])] as [number, number]),
      };
    case 'text':
      return {
        ...op,
        color: Array.isArray(op.color) ? ([...op.color] as RgbaColor) : op.color,
      };
    case 'mosaic':
      return { ...op };
    case 'blur':
      return { ...op };
  }
}

export function normalizeRect(x1: number, y1: number, x2: number, y2: number): Rect {
  const x = Math.round(Math.min(x1, x2));
  const y = Math.round(Math.min(y1, y2));
  const width = Math.max(0, Math.round(Math.abs(x2 - x1)));
  const height = Math.max(0, Math.round(Math.abs(y2 - y1)));
  return { x, y, width, height };
}

export function translateOpToCrop(
  op: AnnotationOp,
  cropOrigin: Point = { x: 0, y: 0 },
): BackendAnnotationOp {
  const ox = Math.round(cropOrigin?.x ?? 0);
  const oy = Math.round(cropOrigin?.y ?? 0);

  switch (op.kind) {
    case 'rect':
      return {
        kind: 'rect',
        x: Math.round(op.x) - ox,
        y: Math.round(op.y) - oy,
        width: Math.max(0, Math.round(op.width)),
        height: Math.max(0, Math.round(op.height)),
        color: hexToRgba(op.color),
        stroke_width: Math.max(1, Math.round(op.stroke_width ?? 2)),
        filled: Boolean(op.filled),
      };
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
    case 'brush':
      return {
        kind: 'brush',
        points: (op.points || []).map(([px, py]) => [Number(px) - ox, Number(py) - oy]),
        color: hexToRgba(op.color),
        stroke_width: Math.max(1, Math.round(op.stroke_width ?? 3)),
      };
    case 'text':
      return {
        kind: 'text',
        x: Math.round(op.x) - ox,
        y: Math.round(op.y) - oy,
        text: String(op.text ?? ''),
        color: hexToRgba(op.color),
        font_size: Math.max(8, Math.round(op.font_size ?? 18)),
      };
    case 'mosaic':
      return {
        kind: 'mosaic',
        x: Math.round(op.x) - ox,
        y: Math.round(op.y) - oy,
        width: Math.max(0, Math.round(op.width)),
        height: Math.max(0, Math.round(op.height)),
        block_size: Math.max(2, Math.round(op.block_size ?? 10)),
      };
    case 'blur':
      return {
        kind: 'blur',
        x: Math.round(op.x) - ox,
        y: Math.round(op.y) - oy,
        width: Math.max(0, Math.round(op.width)),
        height: Math.max(0, Math.round(op.height)),
        radius: Math.max(1, Math.round(op.radius ?? 6)),
      };
    default: {
      const unknownKind = (op as { kind?: string })?.kind;
      throw new Error(`Unsupported annotation kind: ${unknownKind}`);
    }
  }
}

export class AnnotationState {
  private ops: AnnotationOp[] = [];
  private redoStack: AnnotationOp[] = [];

  push(op: AnnotationOp): number {
    if (!op || !TOOL_KINDS.includes(op.kind)) {
      throw new Error(`Invalid annotation op kind: ${(op as { kind?: string })?.kind}`);
    }
    this.ops.push(cloneOp(op));
    this.redoStack = [];
    return this.ops.length;
  }

  undo(): AnnotationOp | null {
    const op = this.ops.pop();
    if (!op) return null;
    this.redoStack.push(op);
    return cloneOp(op);
  }

  redo(): AnnotationOp | null {
    const op = this.redoStack.pop();
    if (!op) return null;
    this.ops.push(op);
    return cloneOp(op);
  }

  clear(): void {
    this.ops = [];
    this.redoStack = [];
  }

  canUndo(): boolean {
    return this.ops.length > 0;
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
  const data = imgData.data;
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
  const src = imgData.data;
  const tmp = new Uint8ClampedArray(src.length);
  const r = Math.max(1, Math.round(Number.isFinite(radius) && radius > 0 ? radius : 6));
  const effRx = Math.min(r, bw - 1);
  const effRy = Math.min(r, bh - 1);

  // Horizontal separable pass: O(bw * bh) sliding-window running sums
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

  // Vertical separable pass: O(bw * bh) sliding-window running sums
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
        ctx.save();
        if (op.filled) {
          ctx.fillStyle = css;
          ctx.fillRect(op.x, op.y, op.width, op.height);
        } else {
          ctx.strokeStyle = css;
          ctx.lineWidth = sw;
          ctx.strokeRect(op.x, op.y, op.width, op.height);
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
        ctx.save();
        ctx.strokeStyle = css;
        ctx.fillStyle = css;
        ctx.lineWidth = sw;
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';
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
        ctx.restore();
        break;
      }
      case 'text': {
        if (!op.text) break;
        const fs = Math.max(8, op.font_size ?? 18);
        ctx.save();
        ctx.fillStyle = rgbaToCss(hexToRgba(op.color));
        ctx.font = `${fs}px "Segoe UI", "Microsoft YaHei UI", sans-serif`;
        ctx.textBaseline = 'top';
        ctx.fillText(op.text, op.x, op.y);
        ctx.restore();
        break;
      }
      case 'mosaic': {
        applyMosaicCanvas(ctx, op.x, op.y, op.width, op.height, op.block_size ?? 10);
        break;
      }
      case 'blur': {
        applyBoxBlurCanvas(ctx, op.x, op.y, op.width, op.height, op.radius ?? 6);
        break;
      }
    }
  }
}
