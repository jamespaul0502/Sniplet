import { describe, expect, it } from 'vitest';
import {
  AnnotationState,
  TOOL_KINDS,
  hexToRgba,
  normalizeRect,
  renderAnnotations,
  rgbaToCss,
  translateOpToCrop,
  type Canvas2DLike,
} from '../src/lib/annotation-state';
import type { AnnotationOp } from '../src/types/sniplet';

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

  it('toBackendOps translates all 6 tools relative to crop origin with RGBA colors', () => {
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

    expect(normalizeRect(50, 80, 10, 30)).toEqual({ x: 10, y: 30, width: 40, height: 50 });
    expect(hexToRgba('#abc', 128)).toEqual([170, 187, 204, 128]);
    expect(rgbaToCss([255, 0, 0, 255])).toBe('rgba(255, 0, 0, 1.0000)');
    expect(() => translateOpToCrop({ kind: 'bogus' } as unknown as AnnotationOp)).toThrow(
      /Unsupported annotation kind/,
    );
  });

  it('renderAnnotations executes all 6 tools and updates canvas pixel regions for mosaic/blur', () => {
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

    const tileR = ctx.backing[(10 * 100 + 60) * 4];
    expect(ctx.backing[(17 * 100 + 67) * 4]).toBe(tileR);
    expect(ctx.backing[0]).toBe(originalBacking[0]);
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
