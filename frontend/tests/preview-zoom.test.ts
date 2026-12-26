import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as Vue from 'vue';
import { createRenderer, defineComponent, h, markRaw, nextTick, ref, ssrContextKey } from 'vue';
import { compileScript, compileTemplate, parse as parseSfc } from 'vue/compiler-sfc';
import AnnotationCanvas, {
  ANNOT_MAX_ZOOM,
  ANNOT_MIN_ZOOM,
  clampCanvasZoom,
  computeAnchoredZoomPan,
  computeCanvasDisplayDimensions,
  isTextInputElement,
  mapClientToCanvasPoint,
  stepCanvasZoom,
} from '../src/components/AnnotationCanvas.vue';
import annotationCanvasRaw from '../src/components/AnnotationCanvas.vue?raw';
import AnnotationToolbars from '../src/components/AnnotationToolbars.vue';
import annotationToolbarsRaw from '../src/components/AnnotationToolbars.vue?raw';
import AppleIcon from '../src/components/AppleIcon.vue';
import appleIconRaw from '../src/components/AppleIcon.vue?raw';
import PreviewView, {
  LIGHTBOX_MAX_ZOOM,
  LIGHTBOX_MIN_ZOOM,
  isEditableKeyTarget,
  stepLightboxZoom,
} from '../src/views/PreviewView.vue';
import previewViewRaw from '../src/views/PreviewView.vue?raw';
import type { HistoryEntry } from '../src/types/sniplet';

// ---------------------------------------------------------------------------
// Attach client render() to Vitest SSR-compiled Vue SFCs so createRenderer
// mounts the real <template> and real <script setup> in Node without jsdom.
// ---------------------------------------------------------------------------

function enableClientRender(comp: Record<string, unknown>, sfcSource: string, name: string) {
  if (typeof comp.render === 'function') return;
  const { descriptor } = parseSfc(sfcSource, { filename: name });
  if (!descriptor.template) return;
  const id = `test-${name.replace(/[^a-z0-9]/gi, '-')}`;
  const scriptCompiled = descriptor.scriptSetup
    ? compileScript(descriptor, { id, inlineTemplate: false })
    : null;
  const compiled = compileTemplate({
    source: descriptor.template.content,
    filename: name,
    id,
    ssr: false,
    compilerOptions: {
      mode: 'function',
      hoistStatic: false,
      bindingMetadata: scriptCompiled?.bindings,
    },
  });
  const renderFn = new Function('Vue', compiled.code)(Vue);
  comp.render = renderFn;
  delete comp.ssrRender;
}

enableClientRender(AppleIcon as unknown as Record<string, unknown>, appleIconRaw, 'AppleIcon.vue');
enableClientRender(
  AnnotationToolbars as unknown as Record<string, unknown>,
  annotationToolbarsRaw,
  'AnnotationToolbars.vue',
);
enableClientRender(
  AnnotationCanvas as unknown as Record<string, unknown>,
  annotationCanvasRaw,
  'AnnotationCanvas.vue',
);
enableClientRender(PreviewView as unknown as Record<string, unknown>, previewViewRaw, 'PreviewView.vue');

// ---------------------------------------------------------------------------
// Minimal in-memory DOM + Vue 3 custom renderer harness (zero extra deps)
// ---------------------------------------------------------------------------

interface RectLike {
  left: number;
  top: number;
  width: number;
  height: number;
  right: number;
  bottom: number;
}

class FakeNode {
  nodeType: number;
  parentNode: FakeElement | null = null;
  childNodes: FakeNode[] = [];
  protected _text = '';

  constructor(nodeType: number, text = '') {
    this.nodeType = nodeType;
    this._text = text;
    markRaw(this);
  }

  get nextSibling(): FakeNode | null {
    if (!this.parentNode) return null;
    const idx = this.parentNode.childNodes.indexOf(this);
    if (idx < 0 || idx + 1 >= this.parentNode.childNodes.length) return null;
    return this.parentNode.childNodes[idx + 1];
  }

  get textContent(): string {
    if (this.nodeType === 3 || this.nodeType === 8) return this._text;
    return this.childNodes.map((c) => c.textContent).join('');
  }

  set textContent(val: string) {
    this._text = String(val ?? '');
    if (this.nodeType === 1) {
      this.childNodes = [];
    }
  }
}

class FakeClassList {
  private el: FakeElement;
  constructor(el: FakeElement) {
    this.el = el;
  }
  private list(): string[] {
    return this.el.className
      .split(/\s+/)
      .map((s) => s.trim())
      .filter(Boolean);
  }
  contains(cls: string): boolean {
    return this.list().includes(cls);
  }
  add(...tokens: string[]) {
    const set = new Set(this.list());
    for (const t of tokens) if (t) set.add(t);
    this.el.className = Array.from(set).join(' ');
  }
  remove(...tokens: string[]) {
    const removeSet = new Set(tokens);
    this.el.className = this.list()
      .filter((t) => !removeSet.has(t))
      .join(' ');
  }
}

function createMock2DContext(canvas: FakeElement) {
  return {
    canvas,
    strokeStyle: '',
    fillStyle: '',
    lineWidth: 1,
    lineCap: 'butt',
    lineJoin: 'miter',
    font: '',
    textBaseline: 'alphabetic',
    clearRect: vi.fn(),
    drawImage: vi.fn(),
    save: vi.fn(),
    restore: vi.fn(),
    translate: vi.fn(),
    rotate: vi.fn(),
    beginPath: vi.fn(),
    closePath: vi.fn(),
    moveTo: vi.fn(),
    lineTo: vi.fn(),
    arc: vi.fn(),
    stroke: vi.fn(),
    fill: vi.fn(),
    fillRect: vi.fn(),
    strokeRect: vi.fn(),
    fillText: vi.fn(),
    setLineDash: vi.fn(),
    measureText: (txt: string) => ({ width: txt.length * 10 }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: Math.max(1, w),
      height: Math.max(1, h),
      data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4),
    }),
    putImageData: vi.fn(),
  };
}

let activeDocElement: FakeElement | null = null;

class FakeElement extends FakeNode {
  tagName: string;
  id = '';
  className = '';
  classList: FakeClassList;
  style: Record<string, string> = {};
  attributes = new Map<string, string>();
  listeners = new Map<string, Set<(...args: unknown[]) => void>>();
  value = '';
  disabled = false;
  isContentEditable = false;
  width = 0;
  height = 0;
  naturalWidth = 0;
  naturalHeight = 0;
  clientWidth = 800;
  clientHeight = 600;
  capturedPointers = new Set<number>();
  rectOverride: Partial<RectLike> | null = null;
  private ctx2d: ReturnType<typeof createMock2DContext> | null = null;

  constructor(tag: string) {
    super(1);
    this.tagName = tag.toUpperCase();
    this.classList = new FakeClassList(this);
  }

  getAttribute(name: string): string | null {
    if (name === 'id') return this.id || null;
    if (name === 'class') return this.className || null;
    return this.attributes.has(name) ? (this.attributes.get(name) ?? null) : null;
  }

  setAttribute(name: string, val: string) {
    if (name === 'id') this.id = val;
    else if (name === 'class') this.className = val;
    else this.attributes.set(name, String(val));
  }

  removeAttribute(name: string) {
    if (name === 'id') this.id = '';
    else if (name === 'class') this.className = '';
    else this.attributes.delete(name);
  }

  addEventListener(type: string, fn: (...args: unknown[]) => void) {
    const key = type.toLowerCase();
    let set = this.listeners.get(key);
    if (!set) {
      set = new Set();
      this.listeners.set(key, set);
    }
    set.add(fn);
  }

  removeEventListener(type: string, fn: (...args: unknown[]) => void) {
    this.listeners.get(type.toLowerCase())?.delete(fn);
  }

  dispatchEvent(raw: Record<string, unknown> & { type: string }) {
    let defaultPrevented = false;
    let propagationStopped = false;
    const event = {
      ...raw,
      target: raw.target ?? this,
      currentTarget: this as FakeElement | null,
      get defaultPrevented() {
        return defaultPrevented;
      },
      preventDefault() {
        defaultPrevented = true;
      },
      stopPropagation() {
        propagationStopped = true;
      },
    };
    let cursor: FakeElement | null = this;
    while (cursor && !propagationStopped) {
      event.currentTarget = cursor;
      const set = cursor.listeners.get(raw.type.toLowerCase());
      if (set) {
        for (const fn of Array.from(set)) {
          fn(event);
        }
      }
      cursor = raw.bubbles === false ? null : cursor.parentNode;
    }
    return event;
  }

  matchesSimple(selector: string): boolean {
    const s = selector.trim();
    if (!s) return false;
    if (s.startsWith('#')) return this.id === s.slice(1);
    if (s.startsWith('.')) return this.classList.contains(s.slice(1));
    if (s.startsWith('[') && s.endsWith(']')) {
      const inner = s.slice(1, -1);
      const eq = inner.indexOf('=');
      if (eq < 0) return this.getAttribute(inner) !== null;
      const k = inner.slice(0, eq).trim();
      const v = inner.slice(eq + 1).trim().replace(/^["']|["']$/g, '');
      return this.getAttribute(k) === v;
    }
    const dotIdx = s.indexOf('.');
    if (dotIdx > 0) {
      const tag = s.slice(0, dotIdx).toUpperCase();
      const cls = s.slice(dotIdx + 1);
      return this.tagName === tag && this.classList.contains(cls);
    }
    return this.tagName === s.toUpperCase();
  }

  closest(selectorList: string): FakeElement | null {
    const selectors = selectorList.split(',').map((s) => s.trim());
    let cur: FakeElement | null = this;
    while (cur) {
      if (selectors.some((sel) => cur!.matchesSimple(sel))) return cur;
      cur = cur.parentNode;
    }
    return null;
  }

  querySelectorAll(selector: string): FakeElement[] {
    const parts = selector.trim().split(/\s+/);
    const results: FakeElement[] = [];
    const walk = (node: FakeNode, ancestors: FakeElement[]) => {
      for (const child of node.childNodes) {
        if (child instanceof FakeElement) {
          if (child.matchesSimple(parts[parts.length - 1])) {
            let ok = true;
            let idx = parts.length - 2;
            let aIdx = ancestors.length - 1;
            while (idx >= 0) {
              while (aIdx >= 0 && !ancestors[aIdx].matchesSimple(parts[idx])) {
                aIdx--;
              }
              if (aIdx < 0) {
                ok = false;
                break;
              }
              idx--;
              aIdx--;
            }
            if (ok) results.push(child);
          }
          walk(child, [...ancestors, child]);
        }
      }
    };
    walk(this, []);
    return results;
  }

  querySelector(selector: string): FakeElement | null {
    return this.querySelectorAll(selector)[0] ?? null;
  }

  focus() {
    activeDocElement = this;
  }

  blur() {
    if (activeDocElement === this) activeDocElement = null;
  }

  select() {
    // no-op
  }

  setPointerCapture(id: number) {
    this.capturedPointers.add(id);
  }

  releasePointerCapture(id: number) {
    this.capturedPointers.delete(id);
  }

  getContext(type: string) {
    if (type !== '2d') return null;
    if (!this.ctx2d) this.ctx2d = createMock2DContext(this);
    return this.ctx2d;
  }

  getBoundingClientRect(): RectLike {
    if (this.rectOverride) {
      const left = this.rectOverride.left ?? 0;
      const top = this.rectOverride.top ?? 0;
      const width = this.rectOverride.width ?? 0;
      const height = this.rectOverride.height ?? 0;
      return { left, top, width, height, right: left + width, bottom: top + height };
    }
    // Derive realistic centered + translated rect for canvas/img inside a stage
    const parsedW = parseFloat(this.style.width || '');
    const parsedH = parseFloat(this.style.height || '');
    const width = Number.isFinite(parsedW) && parsedW > 0 ? parsedW : this.clientWidth;
    const height = Number.isFinite(parsedH) && parsedH > 0 ? parsedH : this.clientHeight;

    let tx = 0;
    let ty = 0;
    const tr = this.style.transform || '';
    const match = tr.match(/translate3d\(\s*([-\d.]+)px\s*,\s*([-\d.]+)px/);
    if (match) {
      tx = parseFloat(match[1]) || 0;
      ty = parseFloat(match[2]) || 0;
    }

    if (
      this.parentNode &&
      (this.tagName === 'CANVAS' || this.tagName === 'IMG')
    ) {
      const parentRect = this.parentNode.getBoundingClientRect();
      const left = parentRect.left + (parentRect.width - width) / 2 + tx;
      const top = parentRect.top + (parentRect.height - height) / 2 + ty;
      return { left, top, width, height, right: left + width, bottom: top + height };
    }
    return { left: tx, top: ty, width, height, right: tx + width, bottom: ty + height };
  }
}

function patchListener(
  el: FakeElement,
  eventName: string,
  prev: unknown,
  next: unknown,
) {
  const removeFn = (fn: unknown) => {
    if (Array.isArray(fn)) fn.forEach(removeFn);
    else if (typeof fn === 'function') el.removeEventListener(eventName, fn as () => void);
  };
  const addFn = (fn: unknown) => {
    if (Array.isArray(fn)) fn.forEach(addFn);
    else if (typeof fn === 'function') el.addEventListener(eventName, fn as () => void);
  };
  if (prev) removeFn(prev);
  if (next) addFn(next);
}

const { createApp: createBaseFakeApp } = createRenderer<FakeNode, FakeElement>({
  createElement: (tag) => new FakeElement(tag),
  createText: (text) => new FakeNode(3, text),
  createComment: (text) => new FakeNode(8, text),
  setText: (node, text) => {
    node.textContent = text;
  },
  setElementText: (el, text) => {
    el.childNodes = [];
    if (text) {
      const t = new FakeNode(3, text);
      t.parentNode = el;
      el.childNodes.push(t);
    }
  },
  insert: (child, parent, anchor) => {
    if (child.parentNode) {
      const oldIdx = child.parentNode.childNodes.indexOf(child);
      if (oldIdx >= 0) child.parentNode.childNodes.splice(oldIdx, 1);
    }
    child.parentNode = parent;
    if (anchor) {
      const idx = parent.childNodes.indexOf(anchor);
      if (idx >= 0) {
        parent.childNodes.splice(idx, 0, child);
        return;
      }
    }
    parent.childNodes.push(child);
  },
  remove: (child) => {
    if (!child.parentNode) return;
    const idx = child.parentNode.childNodes.indexOf(child);
    if (idx >= 0) child.parentNode.childNodes.splice(idx, 1);
    child.parentNode = null;
  },
  parentNode: (node) => node.parentNode,
  nextSibling: (node) => node.nextSibling,
  insertStaticContent: (content, parent, anchor) => {
    const node = new FakeNode(3, content);
    node.parentNode = parent;
    if (anchor) {
      const idx = parent.childNodes.indexOf(anchor);
      if (idx >= 0) {
        parent.childNodes.splice(idx, 0, node);
        return [node, node];
      }
    }
    parent.childNodes.push(node);
    return [node, node];
  },
  patchProp: (el, key, prevValue, nextValue) => {
    if (key === 'class') {
      el.className = nextValue == null ? '' : String(nextValue);
    } else if (key === 'style') {
      if (nextValue == null) {
        el.style = {};
      } else if (typeof nextValue === 'string') {
        const nextStyle: Record<string, string> = {};
        for (const decl of nextValue.split(';')) {
          const [k, v] = decl.split(':');
          if (k && v) nextStyle[k.trim()] = v.trim();
        }
        el.style = nextStyle;
      } else if (typeof nextValue === 'object') {
        const nextObj = nextValue as Record<string, string | undefined>;
        const prevObj = (prevValue && typeof prevValue === 'object' ? prevValue : {}) as Record<
          string,
          string | undefined
        >;
        for (const k of Object.keys(prevObj)) {
          if (!(k in nextObj)) delete el.style[k];
        }
        for (const [k, v] of Object.entries(nextObj)) {
          if (v == null) delete el.style[k];
          else el.style[k] = String(v);
        }
      }
    } else if (/^on[A-Z]/.test(key)) {
      const eventName = key.slice(2).toLowerCase();
      patchListener(el, eventName, prevValue, nextValue);
    } else if (key === 'id') {
      el.id = nextValue == null ? '' : String(nextValue);
    } else if (key === 'value') {
      el.value = nextValue == null ? '' : String(nextValue);
    } else if (key === 'disabled') {
      el.disabled = Boolean(nextValue);
    } else if (nextValue == null || nextValue === false) {
      el.removeAttribute(key);
    } else {
      el.setAttribute(key, String(nextValue));
    }
  },
});

function createFakeApp(rootComponent: Parameters<typeof createBaseFakeApp>[0]) {
  const app = createBaseFakeApp(rootComponent);
  app.provide(ssrContextKey, { modules: new Set() });
  return app;
}

async function flushUi() {
  await nextTick();
  await new Promise((r) => setTimeout(r, 0));
  await nextTick();
}

// ---------------------------------------------------------------------------
// Global browser mocks (window, document, Image, localStorage, rAF)
// ---------------------------------------------------------------------------

interface MockEnv {
  windowListeners: Map<string, Set<(...args: unknown[]) => void>>;
  eventHandlers: Map<string, (payload: unknown) => void>;
  dispatchWindowEvent: (type: string, init?: Record<string, unknown>) => { defaultPrevented: boolean };
  setMockImageSize: (w: number, h: number) => void;
  cleanup: () => void;
}

function setupMockEnvironment(entries: HistoryEntry[], search = '?id=img-1'): MockEnv {
  activeDocElement = null;
  const windowListeners = new Map<string, Set<(...args: unknown[]) => void>>();
  const eventHandlers = new Map<string, (payload: unknown) => void>();
  let mockImgW = 1000;
  let mockImgH = 600;

  const storage = new Map<string, string>();
  const mockLocalStorage = {
    getItem: (k: string) => storage.get(k) ?? null,
    setItem: (k: string, v: string) => {
      storage.set(k, String(v));
    },
    removeItem: (k: string) => {
      storage.delete(k);
    },
    clear: () => storage.clear(),
  };

  class MockImage {
    naturalWidth = mockImgW;
    naturalHeight = mockImgH;
    onload: (() => void) | null = null;
    onerror: (() => void) | null = null;
    private _src = '';
    get src() {
      return this._src;
    }
    set src(val: string) {
      this._src = val;
      if (val) {
        this.naturalWidth = mockImgW;
        this.naturalHeight = mockImgH;
        queueMicrotask(() => {
          this.onload?.();
        });
      }
    }
  }

  const fakeWindow = {
    location: { search },
    addEventListener(type: string, fn: (...args: unknown[]) => void) {
      const k = type.toLowerCase();
      let set = windowListeners.get(k);
      if (!set) {
        set = new Set();
        windowListeners.set(k, set);
      }
      set.add(fn);
    },
    removeEventListener(type: string, fn: (...args: unknown[]) => void) {
      windowListeners.get(type.toLowerCase())?.delete(fn);
    },
    close: vi.fn(),
    __TAURI__: {
      core: {
        invoke: vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
          if (cmd === 'list_history') return entries;
          if (cmd === 'get_history_image_data_url') {
            return `data:image/png;base64,MOCK_${String(args?.id ?? '')}`;
          }
          if (cmd === 'get_settings') {
            return { default_export_format: 'png' };
          }
          return null;
        }),
      },
      event: {
        listen: vi.fn(async (name: string, cb: (evt: { payload: unknown }) => void) => {
          eventHandlers.set(name, (payload) => cb({ payload }));
          return () => {
            eventHandlers.delete(name);
          };
        }),
      },
      webviewWindow: {
        getCurrentWebviewWindow: () => ({
          isMaximized: async () => false,
          minimize: async () => {},
          toggleMaximize: async () => {},
          close: async () => {},
          startDragging: async () => {},
        }),
      },
    },
  };

  const fakeDocument = {
    get activeElement() {
      return activeDocElement;
    },
  };

  vi.stubGlobal('window', fakeWindow);
  vi.stubGlobal('document', fakeDocument);
  vi.stubGlobal('Image', MockImage);
  vi.stubGlobal('localStorage', mockLocalStorage);
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
    cb(0);
    return 1;
  });
  vi.stubGlobal('cancelAnimationFrame', () => {});

  const dispatchWindowEvent = (type: string, init: Record<string, unknown> = {}) => {
    let defaultPrevented = false;
    const evt = {
      type,
      ...init,
      get defaultPrevented() {
        return defaultPrevented;
      },
      preventDefault() {
        defaultPrevented = true;
      },
    };
    const set = windowListeners.get(type.toLowerCase());
    if (set) {
      for (const fn of Array.from(set)) {
        fn(evt);
      }
    }
    return { defaultPrevented };
  };

  return {
    windowListeners,
    eventHandlers,
    dispatchWindowEvent,
    setMockImageSize: (w: number, h: number) => {
      mockImgW = w;
      mockImgH = h;
    },
    cleanup: () => {
      activeDocElement = null;
      vi.unstubAllGlobals();
    },
  };
}

const SAMPLE_ENTRIES: HistoryEntry[] = [
  {
    id: 'img-1',
    created_at_ms: 1_700_000_001_000,
    width: 1000,
    height: 600,
    source: 'region',
    file_path: 'C:\\Sniplet\\img-1.png',
  },
  {
    id: 'img-2',
    created_at_ms: 1_700_000_002_000,
    width: 1200,
    height: 800,
    source: 'window',
    file_path: 'C:\\Sniplet\\img-2.png',
  },
];

// ---------------------------------------------------------------------------
// 1. Pure math & helper unit tests
// ---------------------------------------------------------------------------

describe('AnnotationCanvas zoom & coordinate math helpers', () => {
  it('clampCanvasZoom and stepCanvasZoom match PreviewView zoom bounds and stepping', () => {
    expect(ANNOT_MIN_ZOOM).toBe(LIGHTBOX_MIN_ZOOM);
    expect(ANNOT_MAX_ZOOM).toBe(LIGHTBOX_MAX_ZOOM);
    expect(clampCanvasZoom(0.01)).toBe(ANNOT_MIN_ZOOM);
    expect(clampCanvasZoom(99)).toBe(ANNOT_MAX_ZOOM);
    expect(clampCanvasZoom(2.5)).toBe(2.5);
    expect(stepCanvasZoom(1, 'in')).toBe(stepLightboxZoom(1, 'in'));
    expect(stepCanvasZoom(1, 'out')).toBe(stepLightboxZoom(1, 'out'));
    expect(stepCanvasZoom(0.5, 'in')).toBe(0.63);
  });

  it('computeCanvasDisplayDimensions uses fit dimensions in fit mode and natural*scale in custom mode', () => {
    expect(
      computeCanvasDisplayDimensions({
        naturalWidth: 1000,
        naturalHeight: 600,
        fitWidth: 500,
        fitHeight: 300,
        zoomMode: 'fit',
        zoomScale: 2,
      }),
    ).toEqual({ width: 500, height: 300 });

    expect(
      computeCanvasDisplayDimensions({
        naturalWidth: 1000,
        naturalHeight: 600,
        fitWidth: 500,
        fitHeight: 300,
        zoomMode: 'custom',
        zoomScale: 2,
      }),
    ).toEqual({ width: 2000, height: 1200 });

    expect(
      computeCanvasDisplayDimensions({
        naturalWidth: 1000,
        naturalHeight: 600,
        fitWidth: 500,
        fitHeight: 300,
        zoomMode: 'custom',
        zoomScale: 0.5,
      }),
    ).toEqual({ width: 500, height: 300 });
  });

  it('computeAnchoredZoomPan keeps the cursor point stationary and is invertible', () => {
    // Stage center at (500, 400), cursor at (700, 400) (+200px from center), zoom 1 -> 2
    const zoomedIn = computeAnchoredZoomPan({
      oldScale: 1,
      newScale: 2,
      oldPanX: 0,
      oldPanY: 0,
      cursorX: 700,
      cursorY: 400,
      stageCenterX: 500,
      stageCenterY: 400,
    });
    expect(zoomedIn).toEqual({ panX: -200, panY: 0 });

    // Zoom back 2 -> 1 at the same cursor returns to (0, 0)
    const zoomedOut = computeAnchoredZoomPan({
      oldScale: 2,
      newScale: 1,
      oldPanX: zoomedIn.panX,
      oldPanY: zoomedIn.panY,
      cursorX: 700,
      cursorY: 400,
      stageCenterX: 500,
      stageCenterY: 400,
    });
    expect(zoomedOut).toEqual({ panX: 0, panY: 0 });
  });

  it('mapClientToCanvasPoint stays exact at 200% and 50% zoom with non-zero pan', () => {
    // 1000x600 canvas at 200% zoom (2000x1200 CSS px), panned so rect starts at (-360, -140)
    const pt200 = mapClientToCanvasPoint(
      -360 + 400, // 400 CSS px from left = 200 canvas px at 200%
      -140 + 300, // 300 CSS px from top  = 150 canvas px at 200%
      { left: -360, top: -140, width: 2000, height: 1200 },
      1000,
      600,
    );
    expect(pt200).toEqual({ x: 200, y: 150 });

    // 1000x600 canvas at 50% zoom (500x300 CSS px), panned so rect starts at (240, 180)
    const pt50 = mapClientToCanvasPoint(
      240 + 250, // 250 CSS px from left = 500 canvas px at 50%
      180 + 150, // 150 CSS px from top  = 300 canvas px at 50%
      { left: 240, top: 180, width: 500, height: 300 },
      1000,
      600,
    );
    expect(pt50).toEqual({ x: 500, y: 300 });
  });

  it('isTextInputElement and isEditableKeyTarget detect inputs, textareas, and contenteditable', () => {
    const input = new FakeElement('input');
    const textarea = new FakeElement('textarea');
    const divEditable = new FakeElement('div');
    divEditable.isContentEditable = true;
    const button = new FakeElement('button');

    expect(isTextInputElement(input as unknown as EventTarget)).toBe(true);
    expect(isTextInputElement(textarea as unknown as EventTarget)).toBe(true);
    expect(isTextInputElement(divEditable as unknown as EventTarget)).toBe(true);
    expect(isTextInputElement(button as unknown as EventTarget)).toBe(false);

    expect(isEditableKeyTarget(input as unknown as EventTarget)).toBe(true);
    expect(isEditableKeyTarget(textarea as unknown as EventTarget)).toBe(true);
    expect(isEditableKeyTarget(divEditable as unknown as EventTarget)).toBe(true);
    expect(isEditableKeyTarget(button as unknown as EventTarget)).toBe(false);
  });
});

// ---------------------------------------------------------------------------
// 2. PreviewView + AnnotationCanvas integrated component tests
// ---------------------------------------------------------------------------

describe('PreviewView & AnnotationCanvas zoom/pan component integration', () => {
  let env: MockEnv;
  let unmountApp: (() => void) | null = null;

  beforeEach(() => {
    env = setupMockEnvironment(SAMPLE_ENTRIES, '?id=img-1');
  });

  afterEach(() => {
    unmountApp?.();
    unmountApp = null;
    env.cleanup();
  });

  it('keeps .preview-zoom-group visible in annotate mode while hiding preview-only export buttons', async () => {
    const root = new FakeElement('div');
    const app = createFakeApp(PreviewView);
    app.mount(root);
    unmountApp = () => app.unmount();
    await flushUi();

    // Preview mode: brand icon + zoom controls + copy/save/pin/delete all visible
    const brandImg = root.querySelector('.brand-mark img.brand-mark-img');
    expect(brandImg).not.toBeNull();
    expect(brandImg?.getAttribute('alt')).toBe('Sniplet');
    expect(brandImg?.getAttribute('src')).toBeTruthy();
    expect(root.querySelector('.brand-mark')?.textContent.trim()).toBe('');
    expect(root.querySelector('.preview-zoom-group')).not.toBeNull();
    expect(root.querySelector('#btn-preview-zoom-in')).not.toBeNull();
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('适应');
    expect(root.querySelector('#btn-preview-copy')).not.toBeNull();

    // Switch to annotate mode
    const btnAnnotate = root.querySelector('#btn-mode-annotate')!;
    btnAnnotate.dispatchEvent({ type: 'click' });
    await flushUi();

    // Zoom controls remain visible in topbar, while preview-only export buttons are hidden
    expect(root.querySelector('.preview-zoom-group')).not.toBeNull();
    expect(root.querySelector('#btn-preview-zoom-in')).not.toBeNull();
    expect(root.querySelector('#btn-preview-zoom-out')).not.toBeNull();
    expect(root.querySelector('#btn-preview-zoom-actual')).not.toBeNull();
    expect(root.querySelector('#btn-preview-zoom-fit')).not.toBeNull();
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('适应');
    expect(root.querySelector('#btn-preview-copy')).toBeNull();
    expect(root.querySelector('#btn-preview-save')).toBeNull();
    expect(root.querySelector('#btn-toolbar-pan')).not.toBeNull();
    expect(root.querySelector('.preview-statusbar')?.textContent).toContain('滚轮缩放');
    expect(root.querySelector('.preview-statusbar')?.textContent).toContain('抓手');
    expect(root.querySelector('.preview-statusbar')?.textContent).toContain('拖动图片');
  });

  it('preserves zoomMode, zoomScale, panX, panY across preview <-> annotate and resets on switching image', async () => {
    const root = new FakeElement('div');
    const app = createFakeApp(PreviewView);
    app.mount(root);
    unmountApp = () => app.unmount();
    await flushUi();

    // Set 1:1 then zoom in once (100% -> 125%)
    root.querySelector('#btn-preview-zoom-actual')!.dispatchEvent({ type: 'click' });
    await flushUi();
    root.querySelector('#btn-preview-zoom-in')!.dispatchEvent({ type: 'click' });
    await flushUi();
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('125%');

    // Drag image in preview mode to create non-zero pan (panX = 75, panY = -45)
    const img = root.querySelector('#preview-image')!;
    img.dispatchEvent({ type: 'pointerdown', button: 0, clientX: 200, clientY: 200, pointerId: 1 });
    img.dispatchEvent({ type: 'pointermove', button: 0, clientX: 275, clientY: 155, pointerId: 1 });
    img.dispatchEvent({ type: 'pointerup', button: 0, clientX: 275, clientY: 155, pointerId: 1 });
    await flushUi();
    expect(img.style.transform).toBe('translate3d(75px, -45px, 0)');

    // Switch to annotate mode -> zoom & pan MUST be preserved!
    root.querySelector('#btn-mode-annotate')!.dispatchEvent({ type: 'click' });
    await flushUi();
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('125%');
    const canvas = root.querySelector('canvas.annot-canvas-el')!;
    expect(canvas.style.width).toBe('1250px');
    expect(canvas.style.height).toBe('750px');
    expect(canvas.style.maxWidth).toBe('none');
    expect(canvas.style.flexShrink).toBe('0');
    expect(canvas.style.transform).toBe('translate3d(75px, -45px, 0)');

    // Zoom in via keyboard '+' in annotate mode (125% -> 156%)
    env.dispatchWindowEvent('keydown', { key: '+' });
    await flushUi();
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('156%');

    // Switch back to preview mode -> preserved!
    root.querySelector('#btn-mode-preview')!.dispatchEvent({ type: 'click' });
    await flushUi();
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('156%');
    const imgAfter = root.querySelector('#preview-image')!;
    expect(imgAfter.style.width).toBe('1560px');

    // Navigate to next image (img-2) -> zoom & pan MUST reset to fit!
    root.querySelector('#btn-preview-next')!.dispatchEvent({ type: 'click' });
    await flushUi();
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('适应');
    const img2 = root.querySelector('#preview-image')!;
    expect(img2.style.transform).toBeUndefined();
  });

  it('steps smoothly from actual fitted ratio in annotate mode instead of jumping from 100%', async () => {
    const root = new FakeElement('div');
    const app = createFakeApp(PreviewView);
    app.mount(root);
    unmountApp = () => app.unmount();
    await flushUi();

    // Switch to annotate mode on 1000x600 image inside default 800x600 stage -> availW=768, fitRatio=0.768 -> 77%
    root.querySelector('#btn-mode-annotate')!.dispatchEvent({ type: 'click' });
    await flushUi();
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('适应');

    // Clicking '+' steps smoothly from ~0.77 -> ~0.96 (NOT jumping to 125%!)
    root.querySelector('#btn-preview-zoom-in')!.dispatchEvent({ type: 'click' });
    await flushUi();
    const label = root.querySelector('#preview-zoom-label')?.textContent || '';
    const pct = parseInt(label, 10);
    expect(pct).toBeGreaterThan(80);
    expect(pct).toBeLessThan(115);
  });

  it('handles wheel and Ctrl+wheel zoom in AnnotationCanvas and emits zoom/pan updates', async () => {
    const zoomMode = ref<'fit' | 'custom'>('custom');
    const zoomScale = ref(1);
    const panX = ref(0);
    const panY = ref(0);
    const emitted: Array<{ type: string; value: unknown }> = [];

    const Host = defineComponent({
      setup() {
        return () =>
          h(AnnotationCanvas, {
            imageUrl: 'data:image/png;base64,TEST',
            imageWidth: 1000,
            imageHeight: 600,
            zoomMode: zoomMode.value,
            zoomScale: zoomScale.value,
            panX: panX.value,
            panY: panY.value,
            'onUpdate:zoomMode': (v: 'fit' | 'custom') => {
              zoomMode.value = v;
              emitted.push({ type: 'zoomMode', value: v });
            },
            'onUpdate:zoomScale': (v: number) => {
              zoomScale.value = v;
              emitted.push({ type: 'zoomScale', value: v });
            },
            'onUpdate:panX': (v: number) => {
              panX.value = v;
              emitted.push({ type: 'panX', value: v });
            },
            'onUpdate:panY': (v: number) => {
              panY.value = v;
              emitted.push({ type: 'panY', value: v });
            },
          });
      },
    });

    const root = new FakeElement('div');
    const app = createFakeApp(Host);
    app.mount(root);
    unmountApp = () => app.unmount();
    await flushUi();

    const stage = root.querySelector('.annot-canvas-stage')!;
    stage.rectOverride = { left: 0, top: 0, width: 800, height: 600 };

    // Plain wheel zoom in at cursor (600, 300) -> +200px right of stage center (400, 300)
    const wheelIn = stage.dispatchEvent({
      type: 'wheel',
      deltaY: -120,
      clientX: 600,
      clientY: 300,
    });
    await flushUi();
    expect(wheelIn.defaultPrevented).toBe(true);
    expect(zoomMode.value).toBe('custom');
    expect(zoomScale.value).toBe(1.25);
    // cursor offset = +200, ratio = 1.25 -> panX = 200 * (1 - 1.25) = -50
    expect(panX.value).toBe(-50);
    expect(panY.value).toBe(0);
    expect(emitted.some((e) => e.type === 'zoomScale' && e.value === 1.25)).toBe(true);

    // Ctrl + wheel zoom out at the same cursor -> returns to 1.0 and panX = 0
    const ctrlWheelOut = stage.dispatchEvent({
      type: 'wheel',
      ctrlKey: true,
      deltaY: 120,
      clientX: 600,
      clientY: 300,
    });
    await flushUi();
    expect(ctrlWheelOut.defaultPrevented).toBe(true);
    expect(zoomScale.value).toBe(1);
    expect(panX.value).toBe(0);
    expect(panY.value).toBe(0);
  });

  it('pans with Space + left-drag and middle-mouse drag without creating annotation ops', async () => {
    const zoomMode = ref<'fit' | 'custom'>('custom');
    const zoomScale = ref(2);
    const panX = ref(0);
    const panY = ref(0);
    const canvasCompRef = ref<InstanceType<typeof AnnotationCanvas> | null>(null);

    const Host = defineComponent({
      setup() {
        return () =>
          h(AnnotationCanvas, {
            ref: canvasCompRef,
            imageUrl: 'data:image/png;base64,TEST',
            imageWidth: 1000,
            imageHeight: 600,
            zoomMode: zoomMode.value,
            zoomScale: zoomScale.value,
            panX: panX.value,
            panY: panY.value,
            'onUpdate:zoomMode': (v: 'fit' | 'custom') => {
              zoomMode.value = v;
            },
            'onUpdate:zoomScale': (v: number) => {
              zoomScale.value = v;
            },
            'onUpdate:panX': (v: number) => {
              panX.value = v;
            },
            'onUpdate:panY': (v: number) => {
              panY.value = v;
            },
          });
      },
    });

    const root = new FakeElement('div');
    const app = createFakeApp(Host);
    app.mount(root);
    unmountApp = () => app.unmount();
    await flushUi();

    const canvas = root.querySelector('canvas.annot-canvas-el')!;
    const stage = root.querySelector('.annot-canvas-stage')!;

    // 1. Space + left-drag directly over canvas (default tool is 'rect')
    const keyRes = env.dispatchWindowEvent('keydown', { code: 'Space', key: ' ' });
    await flushUi();
    expect(keyRes.defaultPrevented).toBe(true);
    expect(canvasCompRef.value?.isSpacePressed()).toBe(true);
    expect(canvas.style.cursor).toBe('grab');

    canvas.dispatchEvent({ type: 'pointerdown', button: 0, clientX: 100, clientY: 100, pointerId: 1 });
    await flushUi();
    expect(canvasCompRef.value?.isPanning()).toBe(true);
    expect(canvas.style.cursor).toBe('grabbing');

    stage.dispatchEvent({ type: 'pointermove', button: 0, clientX: 180, clientY: 145, pointerId: 1 });
    stage.dispatchEvent({ type: 'pointerup', button: 0, clientX: 180, clientY: 145, pointerId: 1 });
    env.dispatchWindowEvent('keyup', { code: 'Space', key: ' ' });
    await flushUi();

    expect(panX.value).toBe(80);
    expect(panY.value).toBe(45);
    expect(canvasCompRef.value?.getOpsCount()).toBe(0);
    expect(canvasCompRef.value?.isSpacePressed()).toBe(false);

    // 2. Middle mouse drag directly over canvas
    canvas.dispatchEvent({ type: 'pointerdown', button: 1, clientX: 200, clientY: 200, pointerId: 2 });
    stage.dispatchEvent({ type: 'pointermove', button: 1, clientX: 170, clientY: 230, pointerId: 2 });
    stage.dispatchEvent({ type: 'pointerup', button: 1, clientX: 170, clientY: 230, pointerId: 2 });
    await flushUi();

    expect(panX.value).toBe(50);
    expect(panY.value).toBe(75);
    expect(canvasCompRef.value?.getOpsCount()).toBe(0);

    // 3. Normal left-drag (no Space) DOES create a rectangle annotation op
    canvas.dispatchEvent({ type: 'pointerdown', button: 0, clientX: 200, clientY: 200, pointerId: 3 });
    canvas.dispatchEvent({ type: 'pointermove', button: 0, clientX: 300, clientY: 280, pointerId: 3 });
    canvas.dispatchEvent({ type: 'pointerup', button: 0, clientX: 300, clientY: 280, pointerId: 3 });
    await flushUi();
    expect(canvasCompRef.value?.getOpsCount()).toBe(1);
  });

  it('does NOT trigger pan mode or zoom shortcuts when inline text input is active', async () => {
    const root = new FakeElement('div');
    const app = createFakeApp(PreviewView);
    app.mount(root);
    unmountApp = () => app.unmount();
    await flushUi();

    // Switch to annotate mode
    root.querySelector('#btn-mode-annotate')!.dispatchEvent({ type: 'click' });
    await flushUi();

    // Click Text tool button
    const textToolBtn = root.querySelector('[data-tool="text"]');
    expect(textToolBtn !== null).toBe(true);
    textToolBtn!.dispatchEvent({ type: 'click' });
    await flushUi();

    // Click on canvas to open inline text input
    const canvas = root.querySelector('canvas.annot-canvas-el')!;
    canvas.dispatchEvent({ type: 'pointerdown', button: 0, clientX: 400, clientY: 300, pointerId: 1 });
    await flushUi();

    const textInput = root.querySelector('input.annot-text-input')!;
    expect(textInput !== null).toBe(true);
    expect(textInput.classList.contains('hidden')).toBe(false);
    expect(activeDocElement === textInput).toBe(true);

    // Pressing Space must NOT preventDefault or switch canvas cursor to 'grab'
    const spaceRes = env.dispatchWindowEvent('keydown', {
      code: 'Space',
      key: ' ',
      target: textInput,
    });
    await flushUi();
    expect(spaceRes.defaultPrevented).toBe(false);
    expect(canvas.style.cursor).not.toBe('grab');

    // Pressing '+' or '1' while typing in text input must NOT trigger zoom shortcuts
    const plusRes = env.dispatchWindowEvent('keydown', { key: '+', target: textInput });
    const oneRes = env.dispatchWindowEvent('keydown', { key: '1', target: textInput });
    await flushUi();
    expect(plusRes.defaultPrevented).toBe(false);
    expect(oneRes.defaultPrevented).toBe(false);
    expect(root.querySelector('#preview-zoom-label')?.textContent).toBe('适应');

    // Text input style updates reactively when zoom/pan changes via wheel while open
    const initialLeft = textInput.style.left;
    const initialFontSize = textInput.style.fontSize;
    const stage = root.querySelector('.annot-canvas-stage')!;
    stage.rectOverride = { left: 0, top: 0, width: 800, height: 600 };
    stage.dispatchEvent({ type: 'wheel', deltaY: -120, clientX: 600, clientY: 300 });
    stage.dispatchEvent({ type: 'wheel', deltaY: -120, clientX: 600, clientY: 300 });
    await flushUi();
    expect(textInput.style.left !== initialLeft || textInput.style.fontSize !== initialFontSize).toBe(true);
  });

  it('maps clientToCanvasPoint accurately at 200% and 50% zoom with non-zero pan', async () => {
    const zoomMode = ref<'fit' | 'custom'>('custom');
    const zoomScale = ref(2);
    const panX = ref(120);
    const panY = ref(-60);
    const canvasCompRef = ref<InstanceType<typeof AnnotationCanvas> | null>(null);

    const Host = defineComponent({
      setup() {
        return () =>
          h(AnnotationCanvas, {
            ref: canvasCompRef,
            imageUrl: 'data:image/png;base64,TEST',
            imageWidth: 1000,
            imageHeight: 600,
            zoomMode: zoomMode.value,
            zoomScale: zoomScale.value,
            panX: panX.value,
            panY: panY.value,
          });
      },
    });

    const root = new FakeElement('div');
    const app = createFakeApp(Host);
    app.mount(root);
    unmountApp = () => app.unmount();
    await flushUi();

    const stage = root.querySelector('.annot-canvas-stage')!;
    stage.rectOverride = { left: 0, top: 0, width: 800, height: 600 };

    // At 200% zoom (2000x1200) inside 800x600 stage with pan(120, -60):
    // canvasRect.left = (800 - 2000)/2 + 120 = -480
    // canvasRect.top  = (600 - 1200)/2 - 60  = -360
    // Clicking client (520, 240) -> (520 - (-480)) / 2 = 500, (240 - (-360)) / 2 = 300 (exact center!)
    expect(canvasCompRef.value?.clientToCanvasPoint(520, 240)).toEqual({ x: 500, y: 300 });
    // Clicking client (-480 + 200, -360 + 100) = (-280, -260) -> (100, 50)
    expect(canvasCompRef.value?.clientToCanvasPoint(-280, -260)).toEqual({ x: 100, y: 50 });

    // Switch to 50% zoom (500x300) with pan(-40, 30):
    // canvasRect.left = (800 - 500)/2 - 40 = 110
    // canvasRect.top  = (600 - 300)/2 + 30 = 180
    zoomScale.value = 0.5;
    panX.value = -40;
    panY.value = 30;
    await flushUi();

    // Clicking client (110 + 250, 180 + 150) = (360, 330) -> (500, 300) (exact center!)
    expect(canvasCompRef.value?.clientToCanvasPoint(360, 330)).toEqual({ x: 500, y: 300 });
    // Clicking client (110 + 50, 180 + 25) = (160, 205) -> (100, 50)
    expect(canvasCompRef.value?.clientToCanvasPoint(160, 205)).toEqual({ x: 100, y: 50 });
  });

  it('toggles pan/hand button to left-drag zoomed image without drawing ops and exits cleanly on drawing tool click', async () => {
    const zoomMode = ref<'fit' | 'custom'>('custom');
    const zoomScale = ref(2);
    const panX = ref(0);
    const panY = ref(0);
    const canvasCompRef = ref<InstanceType<typeof AnnotationCanvas> | null>(null);

    const Host = defineComponent({
      setup() {
        return () =>
          h(AnnotationCanvas, {
            ref: canvasCompRef,
            imageUrl: 'data:image/png;base64,TEST',
            imageWidth: 1000,
            imageHeight: 600,
            zoomMode: zoomMode.value,
            zoomScale: zoomScale.value,
            panX: panX.value,
            panY: panY.value,
            'onUpdate:zoomMode': (v: 'fit' | 'custom') => {
              zoomMode.value = v;
            },
            'onUpdate:zoomScale': (v: number) => {
              zoomScale.value = v;
            },
            'onUpdate:panX': (v: number) => {
              panX.value = v;
            },
            'onUpdate:panY': (v: number) => {
              panY.value = v;
            },
          });
      },
    });

    const root = new FakeElement('div');
    const app = createFakeApp(Host);
    app.mount(root);
    unmountApp = () => app.unmount();
    await flushUi();

    const panBtn = root.querySelector('#btn-toolbar-pan');
    const rectBtn = root.querySelector('[data-tool="rect"]');
    const stage = root.querySelector('.annot-canvas-stage')!;
    const canvas = root.querySelector('canvas.annot-canvas-el')!;
    expect(panBtn !== null).toBe(true);
    expect(canvasCompRef.value?.isPanMode()).toBe(false);

    // Click hand/pan button -> enters pan mode, cursor becomes grab, rect button no longer active
    panBtn!.dispatchEvent({ type: 'click' });
    await flushUi();
    expect(canvasCompRef.value?.isPanMode()).toBe(true);
    expect(panBtn!.classList.contains('active')).toBe(true);
    expect(rectBtn!.classList.contains('active')).toBe(false);
    expect(canvas.style.cursor).toBe('grab');

    // Left-drag on canvas pans the image to desired offset and creates 0 ops
    canvas.dispatchEvent({ type: 'pointerdown', button: 0, clientX: 200, clientY: 150, pointerId: 11 });
    stage.dispatchEvent({ type: 'pointerdown', button: 0, clientX: 200, clientY: 150, pointerId: 11 });
    await flushUi();
    expect(canvas.style.cursor).toBe('grabbing');

    stage.dispatchEvent({ type: 'pointermove', button: 0, clientX: 340, clientY: 230, pointerId: 11 });
    stage.dispatchEvent({ type: 'pointerup', button: 0, clientX: 340, clientY: 230, pointerId: 11 });
    await flushUi();

    expect(panX.value).toBe(140);
    expect(panY.value).toBe(80);
    expect(canvasCompRef.value?.getOpsCount()).toBe(0);
    expect(canvas.style.cursor).toBe('grab');

    // Clicking a drawing tool exits pan mode cleanly
    rectBtn!.dispatchEvent({ type: 'click' });
    await flushUi();
    expect(canvasCompRef.value?.isPanMode()).toBe(false);
    expect(panBtn!.classList.contains('active')).toBe(false);
    expect(rectBtn!.classList.contains('active')).toBe(true);
    expect(canvas.style.cursor).toBe('crosshair');

    // Pressing 'H' toggles pan mode on and off
    env.dispatchWindowEvent('keydown', { key: 'h' });
    await flushUi();
    expect(canvasCompRef.value?.isPanMode()).toBe(true);
    env.dispatchWindowEvent('keydown', { key: 'H' });
    await flushUi();
    expect(canvasCompRef.value?.isPanMode()).toBe(false);
  });
});
