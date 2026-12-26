import { describe, expect, it } from 'vitest';
import {
  AnnotationState,
  TOOL_KINDS,
  computeToolbarPosition,
  getMaskShape,
  getOpBounds,
  getOpHandlePositions,
  getRotateHandleDistance,
  hexToRgba,
  hitTestHandle,
  hitTestOp,
  hitTestRectHandle,
  isEditableShape,
  normalizeRect,
  normalizeSquareRect,
  renderAnnotations,
  resizeRectByHandle,
  resolveMonitorClientBounds,
  rgbaToCss,
  transformOp,
  translateOpToCrop,
  type Canvas2DLike,
} from '../src/lib/annotation-state';
import {
  APPLE_PALETTE,
  FONT_SIZE_PRESETS,
  MASK_BRUSH_PRESETS,
  STROKE_PRESETS,
  createDefaultToolSettings,
  normalizeToolSettings,
} from '../src/lib/tool-settings';
import type { AnnotationOp, MonitorInfo, Rect } from '../src/types/sniplet';

function createMockCanvasContext(width: number, height: number) {
  const calls: Array<unknown[]> = [];
  const backing = new Uint8ClampedArray(width * height * 4);
  for (let i = 0; i < backing.length; i += 4) {
    backing[i] = (i * 3) & 255;
    backing[i + 1] = (i * 7) & 255;
    backing[i + 2] = (i * 11) & 255;
    backing[i + 3] = 255;
  }

  const ctx: Canvas2DLike & { calls: Array<unknown[]>; backing: Uint8ClampedArray } = {
    calls,
    backing,
    canvas: { width, height },
    strokeStyle: '',
    fillStyle: '',
    lineWidth: 1,
    lineCap: 'butt',
    lineJoin: 'miter',
    font: '',
    textBaseline: 'alphabetic',
    save() {
      calls.push(['save']);
    },
    restore() {
      calls.push(['restore']);
    },
    translate(x, y) {
      calls.push(['translate', x, y]);
    },
    rotate(angle) {
      calls.push(['rotate', angle]);
    },
    beginPath() {
      calls.push(['beginPath']);
    },
    closePath() {
      calls.push(['closePath']);
    },
    moveTo(x, y) {
      calls.push(['moveTo', x, y]);
    },
    lineTo(x, y) {
      calls.push(['lineTo', x, y]);
    },
    arc(x, y, r, s, e) {
      calls.push(['arc', x, y, r, s, e]);
    },
    stroke() {
      calls.push(['stroke', this.strokeStyle, this.lineWidth]);
    },
    fill() {
      calls.push(['fill', this.fillStyle]);
    },
    fillRect(x, y, w, h) {
      calls.push(['fillRect', x, y, w, h, this.fillStyle]);
    },
    strokeRect(x, y, w, h) {
      calls.push(['strokeRect', x, y, w, h, this.strokeStyle, this.lineWidth]);
    },
    fillText(text, x, y) {
      calls.push(['fillText', text, x, y, this.fillStyle]);
    },
    getImageData(x0, y0, w, h) {
      const data = new Uint8ClampedArray(w * h * 4);
      for (let row = 0; row < h; row++) {
        for (let col = 0; col < w; col++) {
          const src = ((y0 + row) * width + (x0 + col)) * 4;
          const dst = (row * w + col) * 4;
          data[dst] = backing[src];
          data[dst + 1] = backing[src + 1];
          data[dst + 2] = backing[src + 2];
          data[dst + 3] = backing[src + 3];
        }
      }
      return { width: w, height: h, data };
    },
    putImageData(imgData, x0, y0) {
      calls.push(['putImageData', x0, y0, imgData.width, imgData.height]);
      for (let row = 0; row < imgData.height; row++) {
        for (let col = 0; col < imgData.width; col++) {
          const src = (row * imgData.width + col) * 4;
          const dst = ((y0 + row) * width + (x0 + col)) * 4;
          backing[dst] = imgData.data[src];
          backing[dst + 1] = imgData.data[src + 1];
          backing[dst + 2] = imgData.data[src + 2];
          backing[dst + 3] = imgData.data[src + 3];
        }
      }
    },
  };

  return ctx;
}

describe('annotation-state', () => {
  it('TOOL_KINDS covers all 6 required annotation tools', () => {
    expect(TOOL_KINDS).toEqual(['rect', 'arrow', 'brush', 'text', 'mosaic', 'blur']);
  });

  it('AnnotationState supports all 6 tools, undo/redo, clear, and clone safety', () => {
    const state = new AnnotationState();
    expect(state.count()).toBe(0);
    expect(state.canUndo()).toBe(false);
    expect(state.canRedo()).toBe(false);
    expect(state.undo()).toBeNull();
    expect(state.redo()).toBeNull();

    expect(() => state.push({ kind: 'unknown' } as unknown as AnnotationOp)).toThrow(
      /Invalid annotation op kind/,
    );

    const sampleOps: AnnotationOp[] = [
      { kind: 'rect', x: 10, y: 20, width: 30, height: 40, color: '#ef4444', stroke_width: 2, filled: false },
      { kind: 'arrow', x1: 15, y1: 25, x2: 75, y2: 85, color: '#22c55e', stroke_width: 3 },
      { kind: 'brush', points: [[12, 14], [18, 22], [25, 30]], color: '#3b82f6', stroke_width: 4 },
      { kind: 'text', x: 30, y: 50, text: 'Sniplet', color: '#ffffff', font_size: 18 },
      { kind: 'mosaic', x: 40, y: 40, width: 24, height: 24, block_size: 8 },
      { kind: 'blur', x: 70, y: 70, width: 30, height: 30, radius: 5 },
    ];

    for (const op of sampleOps) {
      state.push(op);
    }
    expect(state.count()).toBe(6);
    expect(state.canUndo()).toBe(true);
    expect(state.canRedo()).toBe(false);

    const snapshot = state.getOps();
    const brushSnap = snapshot[2];
    if (brushSnap.kind === 'brush') {
      brushSnap.points[0][0] = 9999;
    }
    const storedBrush = state.getOps()[2];
    expect(storedBrush.kind === 'brush' && storedBrush.points[0][0]).toBe(12);

    const undone1 = state.undo();
    expect(undone1?.kind).toBe('blur');
    const undone2 = state.undo();
    expect(undone2?.kind).toBe('mosaic');
    expect(state.count()).toBe(4);
    expect(state.canRedo()).toBe(true);

    const redone = state.redo();
    expect(redone?.kind).toBe('mosaic');
    expect(state.count()).toBe(5);

    state.push({ kind: 'rect', x: 1, y: 2, width: 5, height: 5, color: '#000', stroke_width: 1, filled: true });
    expect(state.canRedo()).toBe(false);
    expect(state.count()).toBe(6);

    state.clear();
    expect(state.count()).toBe(0);
    expect(state.canUndo()).toBe(false);
    expect(state.canRedo()).toBe(false);
  });

  it('AnnotationState.replaceAt and removeAt snapshot full history for undo/redo', () => {
    const state = new AnnotationState();
    const r0: AnnotationOp = {
      kind: 'rect',
      x: 10,
      y: 20,
      width: 50,
      height: 30,
      color: '#ef4444',
      stroke_width: 2,
      filled: false,
    };
    const t0: AnnotationOp = {
      kind: 'text',
      x: 100,
      y: 120,
      text: 'Hello',
      color: '#ffffff',
      font_size: 20,
    };
    state.push(r0);
    state.push(t0);

    // Out-of-bounds guards
    expect(state.replaceAt(-1, r0)).toBe(false);
    expect(state.replaceAt(99, r0)).toBe(false);
    expect(state.removeAt(-1)).toBeNull();
    expect(state.removeAt(99)).toBeNull();

    // Move + rotate rect via replaceAt
    const rMoved: AnnotationOp = { ...r0, x: 45, y: 65, rotation: Math.PI / 4 };
    expect(state.replaceAt(0, rMoved)).toBe(true);
    const afterMove = state.getOps()[0];
    expect(afterMove.kind === 'rect' && afterMove.x).toBe(45);
    expect(afterMove.kind === 'rect' && afterMove.rotation).toBeCloseTo(Math.PI / 4, 6);

    // Remove text via removeAt
    const removed = state.removeAt(1);
    expect(removed?.kind).toBe('text');
    expect(state.count()).toBe(1);

    // Undo delete restores text
    state.undo();
    expect(state.count()).toBe(2);
    expect(state.getOps()[1].kind).toBe('text');

    // Undo replaceAt restores original rect position and zero rotation
    state.undo();
    const restoredRect = state.getOps()[0];
    expect(restoredRect.kind === 'rect' && restoredRect.x).toBe(10);
    expect(restoredRect.kind === 'rect' && (restoredRect.rotation ?? 0)).toBe(0);

    // Redo replaceAt reapplies move + rotation
    state.redo();
    const redoneRect = state.getOps()[0];
    expect(redoneRect.kind === 'rect' && redoneRect.x).toBe(45);
    expect(redoneRect.kind === 'rect' && redoneRect.rotation).toBeCloseTo(Math.PI / 4, 6);

    // Redo delete removes text again
    state.redo();
    expect(state.count()).toBe(1);

    // Remove the last remaining op: count is 0, but canUndo() MUST remain true!
    state.removeAt(0);
    expect(state.count()).toBe(0);
    expect(state.canUndo()).toBe(true);
    state.undo();
    expect(state.count()).toBe(1);
  });

  it('toBackendOps translates all 6 tools relative to crop origin with RGBA colors and rotation', () => {
    const state = new AnnotationState();
    state.push({ kind: 'rect', x: 110, y: 220, width: 40, height: 20, color: '#ff0080', stroke_width: 3, filled: false });
    state.push({ kind: 'arrow', x1: 120, y1: 230, x2: 180, y2: 260, color: '#0f0', stroke_width: 4 });
    state.push({ kind: 'brush', points: [[105, 205], [115, 215]], color: [10, 20, 30, 200], stroke_width: 5 });
    state.push({ kind: 'text', x: 130, y: 240, text: 'Hi', color: '#112233', font_size: 20 });
    state.push({ kind: 'mosaic', x: 140, y: 250, width: 20, height: 20, block_size: 10 });
    state.push({ kind: 'blur', x: 150, y: 260, width: 16, height: 16, radius: 4 });

    const backendOps = state.toBackendOps({ x: 100, y: 200 });
    expect(backendOps).toEqual([
      { kind: 'rect', x: 10, y: 20, width: 40, height: 20, color: [255, 0, 128, 255], stroke_width: 3, filled: false },
      { kind: 'arrow', x1: 20, y1: 30, x2: 80, y2: 60, color: [0, 255, 0, 255], stroke_width: 4 },
      { kind: 'brush', points: [[5, 5], [15, 15]], color: [10, 20, 30, 200], stroke_width: 5 },
      { kind: 'text', x: 30, y: 40, text: 'Hi', color: [17, 34, 51, 255], font_size: 20 },
      { kind: 'mosaic', x: 40, y: 50, width: 20, height: 20, block_size: 10 },
      { kind: 'blur', x: 50, y: 60, width: 16, height: 16, radius: 4 },
    ]);

    // Non-zero rotation is preserved on rect, brush, and text
    const rotRect = translateOpToCrop(
      { kind: 'rect', x: 110, y: 220, width: 40, height: 20, color: '#ff0000', stroke_width: 2, filled: false, rotation: 0.5 },
      { x: 100, y: 200 },
    );
    expect(rotRect.kind === 'rect' && rotRect.rotation).toBeCloseTo(0.5, 6);

    const rotBrush = translateOpToCrop(
      { kind: 'brush', points: [[110, 220], [130, 240]], color: '#00ff00', stroke_width: 3, rotation: -0.75 },
      { x: 100, y: 200 },
    );
    expect(rotBrush.kind === 'brush' && rotBrush.rotation).toBeCloseTo(-0.75, 6);

    const rotText = translateOpToCrop(
      { kind: 'text', x: 110, y: 220, text: 'Rot', color: '#0000ff', font_size: 18, rotation: Math.PI / 6 },
      { x: 100, y: 200 },
    );
    expect(rotText.kind === 'text' && rotText.rotation).toBeCloseTo(Math.PI / 6, 6);

    expect(normalizeRect(50, 80, 10, 30)).toEqual({ x: 10, y: 30, width: 40, height: 50 });
    expect(hexToRgba('#abc', 128)).toEqual([170, 187, 204, 128]);
    expect(rgbaToCss([255, 0, 0, 255])).toBe('rgba(255, 0, 0, 1.0000)');
    expect(() => translateOpToCrop({ kind: 'bogus' } as unknown as AnnotationOp)).toThrow(
      /Unsupported annotation kind/,
    );
  });

  it('renderAnnotations executes all 6 tools, applies rotation transforms, and updates mosaic/blur pixels', () => {
    const ctx = createMockCanvasContext(100, 100);
    const originalBacking = new Uint8ClampedArray(ctx.backing);

    const ops: AnnotationOp[] = [
      { kind: 'rect', x: 5, y: 5, width: 20, height: 15, color: '#ff0000', stroke_width: 2, filled: false },
      { kind: 'arrow', x1: 10, y1: 30, x2: 50, y2: 30, color: '#00ff00', stroke_width: 3 },
      { kind: 'brush', points: [[5, 50], [20, 55]], color: '#0000ff', stroke_width: 4 },
      { kind: 'text', x: 10, y: 70, text: 'OK', color: '#ffffff', font_size: 16 },
      { kind: 'mosaic', x: 60, y: 10, width: 24, height: 24, block_size: 8 },
      { kind: 'blur', x: 60, y: 50, width: 24, height: 24, radius: 3 },
    ];

    renderAnnotations(ctx, null, ops);

    expect(ctx.calls.some((c) => c[0] === 'strokeRect')).toBe(true);
    expect(ctx.calls.some((c) => c[0] === 'fill')).toBe(true);
    expect(ctx.calls.some((c) => c[0] === 'stroke')).toBe(true);
    expect(ctx.calls.some((c) => c[0] === 'fillText' && c[1] === 'OK')).toBe(true);
    expect(ctx.calls.filter((c) => c[0] === 'putImageData').length).toBe(2);
    // Zero-rotation fast path does not call rotate
    expect(ctx.calls.some((c) => c[0] === 'rotate')).toBe(false);

    const tileR = ctx.backing[(10 * 100 + 60) * 4];
    expect(ctx.backing[(17 * 100 + 67) * 4]).toBe(tileR);
    expect(ctx.backing[0]).toBe(originalBacking[0]);

    // Rotated rect, brush, and text invoke translate + rotate around center
    const rotCtx = createMockCanvasContext(100, 100);
    renderAnnotations(rotCtx, null, [
      { kind: 'rect', x: 20, y: 20, width: 40, height: 20, color: '#ff0000', stroke_width: 2, filled: false, rotation: Math.PI / 4 },
      { kind: 'brush', points: [[10, 10], [30, 30]], color: '#00ff00', stroke_width: 3, rotation: -0.4 },
      { kind: 'text', x: 40, y: 40, text: 'Spin', color: '#ffffff', font_size: 16, rotation: 0.8 },
    ]);
    const rotateCalls = rotCtx.calls.filter((c) => c[0] === 'rotate');
    expect(rotateCalls.length).toBe(3);
    expect(rotateCalls[0][1]).toBeCloseTo(Math.PI / 4, 6);
    expect(rotateCalls[1][1]).toBeCloseTo(-0.4, 6);
    expect(rotateCalls[2][1]).toBeCloseTo(0.8, 6);
    expect(rotCtx.calls.some((c) => c[0] === 'translate' && c[1] === 40 && c[2] === 30)).toBe(true);
  });

  it('getOpBounds computes exact bounds and center for all 6 annotation kinds', () => {
    expect(
      getOpBounds({ kind: 'rect', x: 10, y: 20, width: 100, height: 60, color: '#f00', stroke_width: 2, filled: false, rotation: 0.5 }),
    ).toEqual({ x: 10, y: 20, width: 100, height: 60, cx: 60, cy: 50, rotation: 0.5 });

    expect(
      getOpBounds({ kind: 'arrow', x1: 80, y1: 60, x2: 20, y2: 10, color: '#0f0', stroke_width: 3 }),
    ).toEqual({ x: 20, y: 10, width: 60, height: 50, cx: 50, cy: 35, rotation: 0 });

    expect(
      getOpBounds({ kind: 'brush', points: [[10, 40], [50, 10], [30, 70]], color: '#00f', stroke_width: 4, rotation: -0.2 }),
    ).toEqual({ x: 10, y: 10, width: 40, height: 60, cx: 30, cy: 40, rotation: -0.2 });

    const tb = getOpBounds({ kind: 'text', x: 50, y: 60, text: '测试AB', color: '#fff', font_size: 20, rotation: 0.3 });
    expect(tb.x).toBe(50);
    expect(tb.y).toBe(60);
    expect(tb.width).toBeGreaterThanOrEqual(60);
    expect(tb.height).toBeGreaterThanOrEqual(25);
    expect(tb.cx).toBe(tb.x + tb.width / 2);
    expect(tb.cy).toBe(tb.y + tb.height / 2);
    expect(tb.rotation).toBeCloseTo(0.3, 6);

    expect(getOpBounds({ kind: 'mosaic', x: 5, y: 15, width: 30, height: 20, block_size: 8 })).toEqual({
      x: 5,
      y: 15,
      width: 30,
      height: 20,
      cx: 20,
      cy: 25,
      rotation: 0,
    });
    expect(getOpBounds({ kind: 'blur', x: 8, y: 12, width: 40, height: 50, radius: 6 })).toEqual({
      x: 8,
      y: 12,
      width: 40,
      height: 50,
      cx: 28,
      cy: 37,
      rotation: 0,
    });
  });

  it('hitTestOp accurately detects hits and misses including rotated rect, brush, text, and arrow', () => {
    // 100x20 horizontal rect centered at (150, 110), rotated 90 degrees -> becomes 20x100 vertical rect!
    const rotatedRect: AnnotationOp = {
      kind: 'rect',
      x: 100,
      y: 100,
      width: 100,
      height: 20,
      color: '#ef4444',
      stroke_width: 2,
      filled: false,
      rotation: Math.PI / 2,
    };
    // Center is (150, 110). After 90deg rotation, (150, 155) is inside rotated rect, while (195, 110) is outside!
    expect(hitTestOp(rotatedRect, { x: 150, y: 155 }, 4)).toBe(true);
    expect(hitTestOp(rotatedRect, { x: 195, y: 110 }, 4)).toBe(false);

    // Arrow from (10, 10) to (110, 110)
    const arrow: AnnotationOp = { kind: 'arrow', x1: 10, y1: 10, x2: 110, y2: 110, color: '#22c55e', stroke_width: 4 };
    expect(hitTestOp(arrow, { x: 60, y: 60 }, 6)).toBe(true);
    expect(hitTestOp(arrow, { x: 60, y: 10 }, 6)).toBe(false);

    // Rotated horizontal brush stroke (0,50)->(100,50) rotated 90deg around (50,50) becomes vertical (50,0)->(50,100)
    const rotatedBrush: AnnotationOp = {
      kind: 'brush',
      points: [[0, 50], [100, 50]],
      color: '#3b82f6',
      stroke_width: 4,
      rotation: Math.PI / 2,
    };
    expect(hitTestOp(rotatedBrush, { x: 50, y: 90 }, 6)).toBe(true);
    expect(hitTestOp(rotatedBrush, { x: 90, y: 50 }, 6)).toBe(false);

    // Rotated text
    const rotatedText: AnnotationOp = {
      kind: 'text',
      x: 100,
      y: 100,
      text: 'Sniplet',
      color: '#ffffff',
      font_size: 20,
      rotation: Math.PI / 2,
    };
    const tb = getOpBounds(rotatedText);
    expect(hitTestOp(rotatedText, { x: tb.cx, y: tb.cy + tb.width / 2 - 4 }, 4)).toBe(true);
    expect(hitTestOp(rotatedText, { x: tb.cx + 80, y: tb.cy }, 4)).toBe(false);
  });

  it('hitTestHandle detects arrow endpoints, 8 resize handles, rotate knob (even rotated), and move body', () => {
    const arrow: AnnotationOp = { kind: 'arrow', x1: 20, y1: 30, x2: 120, y2: 80, color: '#ef4444', stroke_width: 4 };
    expect(hitTestHandle(arrow, { x: 20, y: 30 }, 8)).toBe('start');
    expect(hitTestHandle(arrow, { x: 120, y: 80 }, 8)).toBe('end');
    expect(hitTestHandle(arrow, { x: 70, y: 55 }, 8)).toBe('move');
    expect(hitTestHandle(arrow, { x: 10, y: 200 }, 8)).toBeNull();

    const rect: AnnotationOp = {
      kind: 'rect',
      x: 100,
      y: 100,
      width: 120,
      height: 80,
      color: '#3b82f6',
      stroke_width: 2,
      filled: false,
      rotation: Math.PI / 4,
    };
    const handles = getOpHandlePositions(rect, 8);
    expect(handles.rotate).toBeDefined();
    for (const key of ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w', 'rotate'] as const) {
      const pos = handles[key]!;
      expect(hitTestHandle(rect, pos, 8)).toBe(key);
    }
    expect(hitTestHandle(rect, { x: 160, y: 140 }, 8)).toBe('move');
    expect(hitTestHandle(rect, { x: 400, y: 400 }, 8)).toBeNull();

    // Mosaic now has 8 resize handles + rotate handle + move
    const mosaic: AnnotationOp = { kind: 'mosaic', x: 50, y: 50, width: 60, height: 40, block_size: 8 };
    const mHandles = getOpHandlePositions(mosaic, 8);
    expect(mHandles.rotate).toBeDefined();
    expect(hitTestHandle(mosaic, { x: 80, y: 50 - getRotateHandleDistance(8) }, 8)).toBe('rotate');
    expect(hitTestHandle(mosaic, { x: 110, y: 90 }, 8)).toBe('se');
  });

  it('transformOp handles move, resize with min-size, rotated resize, rotate angle, and arrow endpoint drag', () => {
    // 1. Move rect
    const rect: AnnotationOp = { kind: 'rect', x: 100, y: 100, width: 80, height: 60, color: '#f00', stroke_width: 2, filled: false };
    const moved = transformOp(rect, 'move', { x: 120, y: 120 }, { x: 150, y: 145 });
    expect(moved.kind === 'rect' && { x: moved.x, y: moved.y, width: moved.width, height: moved.height }).toEqual({
      x: 130,
      y: 125,
      width: 80,
      height: 60,
    });

    // 2. Resize SE & NW with min-size clamp
    const resizedSe = transformOp(rect, 'se', { x: 180, y: 160 }, { x: 220, y: 200 });
    expect(resizedSe.kind === 'rect' && { x: resizedSe.x, y: resizedSe.y, width: resizedSe.width, height: resizedSe.height }).toEqual({
      x: 100,
      y: 100,
      width: 120,
      height: 100,
    });
    const clampedMin = transformOp(rect, 'se', { x: 180, y: 160 }, { x: 50, y: 50 });
    expect(clampedMin.kind === 'rect' && clampedMin.width).toBeGreaterThanOrEqual(8);
    expect(clampedMin.kind === 'rect' && clampedMin.height).toBeGreaterThanOrEqual(8);

    // 3. Rotate rect by +90 degrees from top-center knob
    const rotDist = getRotateHandleDistance(8);
    const rotated = transformOp(
      rect,
      'rotate',
      { x: 140, y: 100 - rotDist },
      { x: 140 + rotDist, y: 130 },
    );
    expect(rotated.kind === 'rect' && rotated.rotation).toBeCloseTo(Math.PI / 2, 2);

    // 4. Arrow endpoint drag + move
    const arrow: AnnotationOp = { kind: 'arrow', x1: 10, y1: 20, x2: 110, y2: 70, color: '#0f0', stroke_width: 3 };
    const arrowEnd = transformOp(arrow, 'end', { x: 110, y: 70 }, { x: 150, y: 90 });
    expect(arrowEnd.kind === 'arrow' && [arrowEnd.x1, arrowEnd.y1, arrowEnd.x2, arrowEnd.y2]).toEqual([10, 20, 150, 90]);
    const arrowStart = transformOp(arrow, 'start', { x: 10, y: 20 }, { x: 30, y: 40 });
    expect(arrowStart.kind === 'arrow' && [arrowStart.x1, arrowStart.y1, arrowStart.x2, arrowStart.y2]).toEqual([30, 40, 110, 70]);

    // 5. Brush resize scales points proportionally
    const brush: AnnotationOp = { kind: 'brush', points: [[10, 10], [50, 30]], color: '#00f', stroke_width: 3 };
    const brushScaled = transformOp(brush, 'se', { x: 50, y: 30 }, { x: 90, y: 50 });
    expect(brushScaled.kind === 'brush' && brushScaled.points).toEqual([[10, 10], [90, 50]]);

    // 6. Text resize adjusts font_size cleanly
    const text: AnnotationOp = { kind: 'text', x: 50, y: 50, text: 'Sniplet', color: '#fff', font_size: 20 };
    const tb = getOpBounds(text);
    const textBigger = transformOp(text, 's', { x: tb.cx, y: tb.y + tb.height }, { x: tb.cx, y: tb.y + tb.height * 2 });
    expect(textBigger.kind === 'text' && textBigger.font_size).toBeGreaterThan(20);
  });

  it('direct move works cleanly for all 4 editable shapes (rect, arrow, brush, text) and hollow rect borders vs selected interior', () => {
    // Large hollow rect: border hits in hitTestOp, far center does not; selected hitTestHandle returns 'move' inside!
    const hollowRect: AnnotationOp = {
      kind: 'rect',
      x: 50,
      y: 50,
      width: 200,
      height: 150,
      color: '#ef4444',
      stroke_width: 4,
      filled: false,
    };
    expect(hitTestOp(hollowRect, { x: 150, y: 50 }, 8)).toBe(true); // top border
    expect(hitTestOp(hollowRect, { x: 150, y: 125 }, 8)).toBe(false); // far interior when unselected
    expect(hitTestHandle(hollowRect, { x: 150, y: 125 }, 8)).toBe('move'); // interior when selected

    const movedRect = transformOp(hollowRect, 'move', { x: 150, y: 125 }, { x: 180, y: 155 });
    expect(movedRect.kind === 'rect' && [movedRect.x, movedRect.y]).toEqual([80, 80]);

    // Arrow move
    const arrow: AnnotationOp = { kind: 'arrow', x1: 20, y1: 30, x2: 120, y2: 90, color: '#22c55e', stroke_width: 4 };
    expect(hitTestOp(arrow, { x: 70, y: 60 }, 8)).toBe(true);
    expect(hitTestHandle(arrow, { x: 70, y: 60 }, 8)).toBe('move');
    const movedArrow = transformOp(arrow, 'move', { x: 70, y: 60 }, { x: 95, y: 75 });
    expect(movedArrow.kind === 'arrow' && [movedArrow.x1, movedArrow.y1, movedArrow.x2, movedArrow.y2]).toEqual([45, 45, 145, 105]);

    // Brush move
    const brush: AnnotationOp = { kind: 'brush', points: [[10, 20], [40, 60]], color: '#3b82f6', stroke_width: 4 };
    expect(hitTestOp(brush, { x: 25, y: 40 }, 8)).toBe(true);
    expect(hitTestHandle(brush, { x: 25, y: 40 }, 8)).toBe('move');
    const movedBrush = transformOp(brush, 'move', { x: 25, y: 40 }, { x: 35, y: 55 });
    expect(movedBrush.kind === 'brush' && movedBrush.points).toEqual([[20, 35], [50, 75]]);

    // Text move & live font_size update via AnnotationState.replaceAt (undoable)
    const text: AnnotationOp = { kind: 'text', x: 60, y: 80, text: '标注', color: '#ffffff', font_size: 24 };
    expect(hitTestOp(text, { x: 75, y: 92 }, 8)).toBe(true);
    expect(hitTestHandle(text, { x: 75, y: 92 }, 8)).toBe('move');
    const movedText = transformOp(text, 'move', { x: 75, y: 92 }, { x: 105, y: 112 });
    expect(movedText.kind === 'text' && [movedText.x, movedText.y]).toEqual([90, 100]);

    const state = new AnnotationState();
    state.push(text);
    state.replaceAt(0, { ...text, font_size: 48 });
    const afterUpdate = state.getOps()[0];
    expect(afterUpdate.kind === 'text' && afterUpdate.font_size).toBe(48);
    state.undo();
    const afterUndo = state.getOps()[0];
    expect(afterUndo.kind === 'text' && afterUndo.font_size).toBe(24);
    state.redo();
    const afterRedo = state.getOps()[0];
    expect(afterRedo.kind === 'text' && afterRedo.font_size).toBe(48);
  });

  it('brush-mode mosaic and blur support bounds, crop translation, hit-testing, transforms, and stroke-masked rendering', () => {
    const mosaicBrush: AnnotationOp = {
      kind: 'mosaic',
      x: 10,
      y: 10,
      width: 60,
      height: 60,
      block_size: 8,
      points: [[20, 20], [60, 60]],
      brush_size: 16,
    };
    const blurBrush: AnnotationOp = {
      kind: 'blur',
      x: 10,
      y: 10,
      width: 60,
      height: 60,
      radius: 4,
      points: [[20, 20], [60, 60]],
      brush_size: 16,
    };

    // Bounds expand by brush_size / 2 = 8 around [20..60]
    expect(getOpBounds(mosaicBrush)).toEqual({
      x: 12,
      y: 12,
      width: 56,
      height: 56,
      cx: 40,
      cy: 40,
      rotation: 0,
    });

    // Hit-test along diagonal stroke hits (40,40) and misses far corner (20,60)
    expect(hitTestOp(mosaicBrush, { x: 40, y: 40 }, 4)).toBe(true);
    expect(hitTestOp(mosaicBrush, { x: 20, y: 60 }, 4)).toBe(false);
    expect(hitTestOp(blurBrush, { x: 40, y: 40 }, 4)).toBe(true);
    expect(hitTestOp(blurBrush, { x: 20, y: 60 }, 4)).toBe(false);

    // Crop translation shifts both bbox and points while preserving brush_size
    const backendMosaic = translateOpToCrop(mosaicBrush, { x: 10, y: 5 });
    expect(backendMosaic).toEqual({
      kind: 'mosaic',
      x: 0,
      y: 5,
      width: 60,
      height: 60,
      block_size: 8,
      points: [[10, 15], [50, 55]],
      brush_size: 16,
    });
    const backendBlur = translateOpToCrop(blurBrush, { x: 10, y: 5 });
    expect(backendBlur).toEqual({
      kind: 'blur',
      x: 0,
      y: 5,
      width: 60,
      height: 60,
      radius: 4,
      points: [[10, 15], [50, 55]],
      brush_size: 16,
    });

    // Transform move shifts points
    const movedMask = transformOp(mosaicBrush, 'move', { x: 20, y: 20 }, { x: 30, y: 35 });
    expect(movedMask.kind === 'mosaic' && movedMask.points).toEqual([[30, 35], [70, 75]]);

    // Rendering brush-mode mosaic modifies pixels along the stroke but leaves distant corner inside bbox untouched!
    const ctxM = createMockCanvasContext(100, 100);
    // Create high-contrast checkerboard so mosaic/blur definitely change pixels
    for (let y = 0; y < 100; y++) {
      for (let x = 0; x < 100; x++) {
        const idx = (y * 100 + x) * 4;
        const v = (x + y) % 2 === 0 ? 250 : 10;
        ctxM.backing[idx] = v;
        ctxM.backing[idx + 1] = v;
        ctxM.backing[idx + 2] = v;
        ctxM.backing[idx + 3] = 255;
      }
    }
    const origM = new Uint8ClampedArray(ctxM.backing);
    renderAnnotations(ctxM, null, [mosaicBrush]);
    // Pixel right on stroke center (40, 40) is mosaicked (averaged ~130, changed from 250)
    expect(ctxM.backing[(40 * 100 + 40) * 4]).not.toBe(origM[(40 * 100 + 40) * 4]);
    // Distant pixel (20, 60) inside bbox [12..68] x [12..68] is > 8px from diagonal -> UNTOUCHED!
    expect(ctxM.backing[(60 * 100 + 20) * 4]).toBe(origM[(60 * 100 + 20) * 4]);

    // Same verification for brush-mode blur
    const ctxB = createMockCanvasContext(100, 100);
    ctxB.backing.set(origM);
    renderAnnotations(ctxB, null, [blurBrush]);
    expect(ctxB.backing[(40 * 100 + 40) * 4]).not.toBe(origM[(40 * 100 + 40) * 4]);
    expect(ctxB.backing[(60 * 100 + 20) * 4]).toBe(origM[(60 * 100 + 20) * 4]);
  });

  it('mosaic & blur are non-editable while rect/arrow/brush/text are editable, and all 3 brush-tip shapes (rect, circle, ellipse) render distinct masked strokes cleanly', () => {
    // Only rect, arrow, brush, text are editable; mosaic & blur are strictly non-editable!
    expect(isEditableShape({ kind: 'rect', x: 0, y: 0, width: 20, height: 20, color: '#ff3b30', stroke_width: 2, filled: false })).toBe(true);
    expect(isEditableShape({ kind: 'arrow', x1: 0, y1: 0, x2: 20, y2: 20, color: '#ff3b30', stroke_width: 2 })).toBe(true);
    expect(isEditableShape({ kind: 'brush', points: [[0, 0], [10, 10]], color: '#ff3b30', stroke_width: 2 })).toBe(true);
    expect(isEditableShape({ kind: 'text', x: 0, y: 0, text: 'Hi', color: '#ff3b30', font_size: 20 })).toBe(true);
    expect(isEditableShape({ kind: 'mosaic', x: 0, y: 0, width: 20, height: 20, block_size: 8 })).toBe(false);
    expect(isEditableShape({ kind: 'blur', x: 0, y: 0, width: 20, height: 20, radius: 6 })).toBe(false);

    // High-contrast checkerboard so mosaic/blur definitely modify masked pixels
    const makeCheckerCtx = () => {
      const ctx = createMockCanvasContext(100, 100);
      for (let y = 0; y < 100; y++) {
        for (let x = 0; x < 100; x++) {
          const idx = (y * 100 + x) * 4;
          const v = (x + y) % 2 === 0 ? 245 : 15;
          ctx.backing[idx] = v;
          ctx.backing[idx + 1] = v;
          ctx.backing[idx + 2] = v;
          ctx.backing[idx + 3] = 255;
        }
      }
      return ctx;
    };

    // 1. Square brush tip ('rect', brush_size=20 -> half=10) at (50, 50) hits sharp corner (59, 59)
    const rectTipMosaic: AnnotationOp = {
      kind: 'mosaic',
      x: 40,
      y: 40,
      width: 20,
      height: 20,
      block_size: 8,
      shape: 'rect',
      points: [[50, 50]],
      brush_size: 20,
    };
    const ctxRectTip = makeCheckerCtx();
    const orig = new Uint8ClampedArray(ctxRectTip.backing);
    renderAnnotations(ctxRectTip, null, [rectTipMosaic]);
    expect(ctxRectTip.backing[(50 * 100 + 50) * 4]).not.toBe(orig[(50 * 100 + 50) * 4]);
    expect(ctxRectTip.backing[(59 * 100 + 59) * 4]).not.toBe(orig[(59 * 100 + 59) * 4]);
    expect(ctxRectTip.backing[(20 * 100 + 20) * 4]).toBe(orig[(20 * 100 + 20) * 4]);

    // 2. Circular brush tip ('circle', brush_size=20 -> r=10) at (50, 50) hits center (50, 50) but leaves sharp corner (59, 59) UNTOUCHED!
    const circleTipMosaic: AnnotationOp = {
      kind: 'mosaic',
      x: 40,
      y: 40,
      width: 20,
      height: 20,
      block_size: 8,
      shape: 'circle',
      points: [[50, 50]],
      brush_size: 20,
    };
    const ctxCircleTip = makeCheckerCtx();
    renderAnnotations(ctxCircleTip, null, [circleTipMosaic]);
    expect(ctxCircleTip.backing[(50 * 100 + 50) * 4]).not.toBe(orig[(50 * 100 + 50) * 4]);
    expect(ctxCircleTip.backing[(59 * 100 + 59) * 4]).toBe(orig[(59 * 100 + 59) * 4]);

    // 3. Horizontal ellipse brush tip ('ellipse', brush_size=20 -> rx=14.4, ry=7.6) at (50, 50)
    // extends horizontally to (63, 50) (dx=13 <= 14.4) while leaving vertical (50, 59) (dy=9 > 7.6) UNTOUCHED!
    const ellipseTipBlur: AnnotationOp = {
      kind: 'blur',
      x: 36,
      y: 42,
      width: 29,
      height: 16,
      radius: 4,
      shape: 'ellipse',
      points: [[50, 50]],
      brush_size: 20,
    };
    const ctxEllipseTip = makeCheckerCtx();
    renderAnnotations(ctxEllipseTip, null, [ellipseTipBlur]);
    expect(ctxEllipseTip.backing[(50 * 100 + 63) * 4]).not.toBe(orig[(50 * 100 + 63) * 4]);
    expect(ctxEllipseTip.backing[(59 * 100 + 50) * 4]).toBe(orig[(59 * 100 + 50) * 4]);

    // Crop translation preserves shape, points, and brush_size for all 3 brush tips
    expect(translateOpToCrop(rectTipMosaic, { x: 10, y: 10 })).toEqual({
      kind: 'mosaic',
      x: 30,
      y: 30,
      width: 20,
      height: 20,
      block_size: 8,
      shape: 'rect',
      points: [[40, 40]],
      brush_size: 20,
    });
    expect(translateOpToCrop(ellipseTipBlur, { x: 5, y: 5 })).toEqual({
      kind: 'blur',
      x: 31,
      y: 37,
      width: 29,
      height: 16,
      radius: 4,
      shape: 'ellipse',
      points: [[45, 45]],
      brush_size: 20,
    });

    // Undo/redo works cleanly for brush-tip mosaic & blur
    const state = new AnnotationState();
    state.push(rectTipMosaic);
    state.push(ellipseTipBlur);
    expect(state.count()).toBe(2);
    state.undo();
    expect(state.count()).toBe(1);
    state.redo();
    expect(state.count()).toBe(2);

    // Legacy geometric circle/ellipse (points empty) remain supported for backward compatibility
    expect(normalizeSquareRect(100, 100, 150, 120)).toEqual({ x: 100, y: 100, width: 50, height: 50 });
    expect(getMaskShape({ kind: 'mosaic', x: 20, y: 20, width: 60, height: 60, block_size: 8, shape: 'circle' })).toBe('circle');
  });

  it('per-tool independent settings in tool-settings.ts isolate each tool cleanly, default rect to hollow 2px red, and clamp invalid values', () => {
    expect(APPLE_PALETTE.length).toBe(8);
    expect(STROKE_PRESETS).toEqual([2, 4, 8]);
    expect(MASK_BRUSH_PRESETS).toEqual([16, 28, 46]);
    expect(FONT_SIZE_PRESETS).toEqual([14, 18, 24, 32, 48, 64]);

    const a = createDefaultToolSettings();
    const b = createDefaultToolSettings();
    expect(a.rect).toEqual({ color: '#ff3b30', strokeWidth: 2, filled: false });

    a.rect.color = '#007aff';
    a.rect.strokeWidth = 8;
    a.arrow.strokeWidth = 8;
    a.mosaic.shape = 'rect';
    a.blur.shape = 'ellipse';

    // Changing one tool's settings never leaks into other tools or independent copies
    expect(a.arrow.color).toBe('#ff3b30');
    expect(a.brush.color).toBe('#ff3b30');
    expect(a.text.color).toBe('#ff3b30');
    expect(a.mosaic.shape).toBe('rect');
    expect(a.blur.shape).toBe('ellipse');
    expect(b.rect).toEqual({ color: '#ff3b30', strokeWidth: 2, filled: false });
    expect(b.mosaic.shape).toBe('circle');

    // normalizeToolSettings always enforces rect.filled = false even when legacy JSON had filled: true
    const normalized = normalizeToolSettings({
      rect: { color: 'bad', strokeWidth: 99, filled: true },
      mosaic: { shape: 'brush' as unknown as 'circle', brushSize: 2, blockSize: 200 },
      blur: { shape: 'ellipse', brushSize: 46, radius: 0 },
    });
    expect(normalized.rect).toEqual({ color: '#ff3b30', strokeWidth: 24, filled: false });
    expect(normalized.mosaic).toEqual({ shape: 'circle', brushSize: 8, blockSize: 32 });
    expect(normalized.blur).toEqual({ shape: 'ellipse', brushSize: 46, radius: 2 });
  });

  it('hitTestRectHandle and resizeRectByHandle support 8-handle selection resizing and border dragging', () => {
    const sel: Rect = { x: 100, y: 100, width: 200, height: 150 };
    expect(hitTestRectHandle(sel, { x: 100, y: 100 }, 8)).toBe('nw');
    expect(hitTestRectHandle(sel, { x: 200, y: 100 }, 8)).toBe('n');
    expect(hitTestRectHandle(sel, { x: 300, y: 250 }, 8)).toBe('se');
    expect(hitTestRectHandle(sel, { x: 150, y: 100 }, 8)).toBe('move');
    expect(hitTestRectHandle(sel, { x: 200, y: 175 }, 8)).toBeNull();

    // Resize NW clamped to canvas (0, 0)
    expect(resizeRectByHandle(sel, 'nw', -150, -120, 1920, 1080, 6)).toEqual({
      x: 0,
      y: 0,
      width: 300,
      height: 250,
    });
    // Min size 6x6 enforced
    expect(resizeRectByHandle(sel, 'se', -500, -500, 1920, 1080, 6)).toEqual({
      x: 100,
      y: 100,
      width: 6,
      height: 6,
    });
    // Move clamped inside canvas
    expect(resizeRectByHandle(sel, 'move', 2000, -300, 1920, 1080, 6)).toEqual({
      x: 1720,
      y: 0,
      width: 200,
      height: 150,
    });
  });

  it('multi-monitor safe toolbar positioning keeps toolbar strictly inside shorter secondary monitor and fullscreen work_area', () => {
    // Primary monitor: 2560x1440 (work_area height 1400)
    // Secondary shorter monitor on right: 1920x1080 (work_area height 1040)
    // Virtual desktop: 4480x1440 -> below y=1080 on right monitor is invisible black dead zone!
    const monitors: MonitorInfo[] = [
      {
        rect: { x: 0, y: 0, width: 2560, height: 1440 },
        work_area: { x: 0, y: 0, width: 2560, height: 1400 },
        scale_factor: 1,
        is_primary: true,
      },
      {
        rect: { x: 2560, y: 0, width: 1920, height: 1080 },
        work_area: { x: 2560, y: 0, width: 1920, height: 1040 },
        scale_factor: 1,
        is_primary: false,
      },
    ];
    const virtualBounds: Rect = { x: 0, y: 0, width: 4480, height: 1440 };
    const canvasClient = { left: 0, top: 0, width: 4480, height: 1440 };

    // Case 1: Selection near bottom of shorter secondary monitor (y: 800..1080)
    const selNearBottom: Rect = { x: 3000, y: 800, width: 600, height: 280 };
    const safe2 = resolveMonitorClientBounds(
      selNearBottom,
      virtualBounds,
      4480,
      1440,
      canvasClient,
      monitors,
      1,
      4480,
      1440,
    );
    expect(safe2).toEqual({ left: 2560, top: 0, width: 1920, height: 1040 });

    const tbPos = computeToolbarPosition(
      { left: 3000, top: 800, width: 600, height: 280 },
      { width: 520, height: 42 },
      safe2,
      'right',
      8,
    );
    // Must flip ABOVE selection (not into dead black space y > 1040!)
    expect(tbPos.top + 42).toBeLessThanOrEqual(1040 - 8);
    expect(tbPos.top).toBe(800 - 42 - 10);
    expect(tbPos.left).toBeGreaterThanOrEqual(2560 + 8);

    // Case 2: Fullscreen selection on Monitor 2 (0..1920 x 0..1080)
    const fullSel: Rect = { x: 2560, y: 0, width: 1920, height: 1080 };
    const safeFull = resolveMonitorClientBounds(
      fullSel,
      virtualBounds,
      4480,
      1440,
      canvasClient,
      monitors,
      1,
      4480,
      1440,
    );
    const fullPos = computeToolbarPosition(
      { left: 2560, top: 0, width: 1920, height: 1080 },
      { width: 520, height: 42 },
      safeFull,
      'right',
      8,
    );
    // Must sit inside bottom-center of Monitor 2's work_area!
    expect(fullPos.top).toBe(1040 - 42 - 16);
    expect(fullPos.left).toBe(Math.round(2560 + (1920 - 520) / 2));
    expect(fullPos.top + 42).toBeLessThanOrEqual(1040);
  });

  it('blur uses O(1) sliding window across small, large, and huge radii without hanging', () => {
    // 1. Small radius (r=1) on a 5x5 zeroed ROI with a single [255, 0, 0, 255] impulse at (2, 2)
    const smallCtx = createMockCanvasContext(10, 10);
    smallCtx.backing.fill(0);
    for (let i = 3; i < smallCtx.backing.length; i += 4) {
      smallCtx.backing[i] = 255;
    }
    const centerIdx = (4 * 10 + 4) * 4; // (4, 4) = center of ROI (2, 2, 5, 5)
    smallCtx.backing[centerIdx] = 255;

    renderAnnotations(smallCtx, null, [{ kind: 'blur', x: 2, y: 2, width: 5, height: 5, radius: 1 }]);

    // Horizontal pass spreads 255 -> round(255/3)=85 across x=3..5; vertical pass averages 85/3 -> 28
    expect(smallCtx.backing[centerIdx]).toBe(28);
    expect(smallCtx.backing[(3 * 10 + 3) * 4]).toBe(28);
    // Corner (2, 2) is outside radius 1 of (4, 4)
    expect(smallCtx.backing[(2 * 10 + 2) * 4]).toBe(0);
    // Pixels outside ROI remain untouched
    expect(smallCtx.backing[0]).toBe(0);

    // 2. Large & huge radii (exceeding ROI dimensions) remain fast and converge to uniform ROI mean
    for (const radius of [25, 9999, 100000]) {
      const ctx = createMockCanvasContext(64, 64);
      const outsidePixelBefore = Array.from(ctx.backing.slice(0, 4));

      const t0 = performance.now();
      renderAnnotations(ctx, null, [{ kind: 'blur', x: 10, y: 12, width: 20, height: 16, radius }]);
      const elapsedMs = performance.now() - t0;

      expect(elapsedMs).toBeLessThan(500);

      // When radius >= max(bw, bh), every pixel in the ROI averages the whole ROI to identical RGBA
      const refIdx = (12 * 64 + 10) * 4;
      const refRgba = Array.from(ctx.backing.slice(refIdx, refIdx + 4));
      for (const ch of refRgba) {
        expect(Number.isInteger(ch)).toBe(true);
        expect(ch).toBeGreaterThanOrEqual(0);
        expect(ch).toBeLessThanOrEqual(255);
      }

      for (let py = 12; py < 28; py++) {
        for (let px = 10; px < 30; px++) {
          const idx = (py * 64 + px) * 4;
          expect(Array.from(ctx.backing.slice(idx, idx + 4))).toEqual(refRgba);
        }
      }

      // Pixel outside ROI is untouched
      expect(Array.from(ctx.backing.slice(0, 4))).toEqual(outsidePixelBefore);
    }
  });
});
