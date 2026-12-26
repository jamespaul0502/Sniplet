import type { BrushTipShape } from '../types/sniplet';

export const TOOL_SETTINGS_STORAGE_KEY = 'sniplet_tool_settings_v1';

export interface PaletteColor {
  hex: string;
  label: string;
}

export const APPLE_PALETTE: readonly PaletteColor[] = Object.freeze([
  { hex: '#ff3b30', label: '红色' },
  { hex: '#ff9500', label: '橙色' },
  { hex: '#ffcc00', label: '黄色' },
  { hex: '#34c759', label: '绿色' },
  { hex: '#007aff', label: '蓝色' },
  { hex: '#af52de', label: '紫色' },
  { hex: '#1d1d1f', label: '深灰' },
  { hex: '#ffffff', label: '白色' },
]);

export const STROKE_PRESETS = Object.freeze([2, 4, 8] as const);
export const MASK_BRUSH_PRESETS = Object.freeze([16, 28, 46] as const);
export const FONT_SIZE_PRESETS = Object.freeze([14, 18, 24, 32, 48, 64] as const);

export interface RectToolSettings {
  color: string;
  strokeWidth: number;
  filled: boolean;
}

export interface ArrowToolSettings {
  color: string;
  strokeWidth: number;
}

export interface BrushToolSettings {
  color: string;
  strokeWidth: number;
}

export interface TextToolSettings {
  color: string;
  fontSize: number;
}

export interface MosaicToolSettings {
  shape: BrushTipShape;
  brushSize: number;
  blockSize: number;
}

export interface BlurToolSettings {
  shape: BrushTipShape;
  brushSize: number;
  radius: number;
}

export interface PerToolSettings {
  rect: RectToolSettings;
  arrow: ArrowToolSettings;
  brush: BrushToolSettings;
  text: TextToolSettings;
  mosaic: MosaicToolSettings;
  blur: BlurToolSettings;
}

function clampInt(val: unknown, fallback: number, min: number, max: number): number {
  const n = typeof val === 'number' ? val : Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.round(n)));
}

function normalizeColor(val: unknown, fallback: string): string {
  if (typeof val === 'string' && /^#[0-9a-fA-F]{3,8}$/.test(val.trim())) {
    return val.trim().toLowerCase();
  }
  return fallback;
}

export function normalizeBrushTipShape(val: unknown, fallback: BrushTipShape): BrushTipShape {
  if (val === 'rect' || val === 'circle' || val === 'ellipse') {
    return val;
  }
  if (val === 'brush') {
    return 'circle';
  }
  return fallback;
}

export function createDefaultToolSettings(): PerToolSettings {
  return {
    rect: { color: '#ff3b30', strokeWidth: 4, filled: false },
    arrow: { color: '#ff3b30', strokeWidth: 4 },
    brush: { color: '#ff3b30', strokeWidth: 4 },
    text: { color: '#ff3b30', fontSize: 24 },
    mosaic: { shape: 'circle', brushSize: 28, blockSize: 12 },
    blur: { shape: 'circle', brushSize: 28, radius: 8 },
  };
}

export function normalizeToolSettings(raw?: Partial<PerToolSettings> | null): PerToolSettings {
  const d = createDefaultToolSettings();
  if (!raw || typeof raw !== 'object') return d;
  return {
    rect: {
      color: normalizeColor(raw.rect?.color, d.rect.color),
      strokeWidth: clampInt(raw.rect?.strokeWidth, d.rect.strokeWidth, 1, 24),
      filled: typeof raw.rect?.filled === 'boolean' ? raw.rect.filled : d.rect.filled,
    },
    arrow: {
      color: normalizeColor(raw.arrow?.color, d.arrow.color),
      strokeWidth: clampInt(raw.arrow?.strokeWidth, d.arrow.strokeWidth, 1, 24),
    },
    brush: {
      color: normalizeColor(raw.brush?.color, d.brush.color),
      strokeWidth: clampInt(raw.brush?.strokeWidth, d.brush.strokeWidth, 1, 24),
    },
    text: {
      color: normalizeColor(raw.text?.color, d.text.color),
      fontSize: clampInt(raw.text?.fontSize, d.text.fontSize, 10, 120),
    },
    mosaic: {
      shape: normalizeBrushTipShape(raw.mosaic?.shape, d.mosaic.shape),
      brushSize: clampInt(raw.mosaic?.brushSize, d.mosaic.brushSize, 8, 96),
      blockSize: clampInt(raw.mosaic?.blockSize, d.mosaic.blockSize, 4, 32),
    },
    blur: {
      shape: normalizeBrushTipShape(raw.blur?.shape, d.blur.shape),
      brushSize: clampInt(raw.blur?.brushSize, d.blur.brushSize, 8, 96),
      radius: clampInt(raw.blur?.radius, d.blur.radius, 2, 24),
    },
  };
}

export function loadToolSettings(): PerToolSettings {
  try {
    if (typeof localStorage !== 'undefined') {
      const raw = localStorage.getItem(TOOL_SETTINGS_STORAGE_KEY);
      if (raw) {
        return normalizeToolSettings(JSON.parse(raw) as Partial<PerToolSettings>);
      }
    }
  } catch {
    // Ignore storage/parse errors
  }
  return createDefaultToolSettings();
}

export function saveToolSettings(settings: PerToolSettings): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(TOOL_SETTINGS_STORAGE_KEY, JSON.stringify(normalizeToolSettings(settings)));
    }
  } catch {
    // Ignore storage errors
  }
}
