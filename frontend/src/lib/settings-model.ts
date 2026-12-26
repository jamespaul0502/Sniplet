import type { AppSettings, ExportFormat, HotkeyActionKey, ThemeMode } from '../types/sniplet';

export const HOTKEY_ACTION_ORDER: readonly HotkeyActionKey[] = [
  'capture_region',
  'capture_fullscreen',
  'capture_scroll',
  'open_history',
];

export const HOTKEY_ACTION_LABELS: Record<HotkeyActionKey, string> = {
  capture_region: '区域 / 窗口截图',
  capture_fullscreen: '全屏截图',
  capture_scroll: '滚动长截图',
  open_history: '打开主窗口 / 历史记录',
};

export const THEME_MODES: readonly ThemeMode[] = ['system', 'light', 'dark'];

export function normalizeThemeMode(raw: unknown): ThemeMode {
  if (raw === 'light' || raw === 'dark' || raw === 'system') {
    return raw;
  }
  return 'system';
}

export function createDefaultSettings(): AppSettings {
  return {
    theme: 'system',
    shortcuts: {
      capture_region: 'F1',
      capture_fullscreen: 'Ctrl+Alt+F',
      capture_scroll: 'Ctrl+Alt+S',
      open_history: 'F2',
    },
    default_save_dir: '',
    history_dir: '',
    launch_at_startup: false,
    default_export_format: 'png',
    jpeg_quality: 92,
    quick_save_without_dialog: false,
    hide_main_on_capture: true,
    history_max_items: 50,
    pin_default_opacity: 100,
    scroll_frame_delay_ms: 220,
    scroll_max_frames: 30,
  };
}

export const defaultSettings = createDefaultSettings;

function clampInt(val: unknown, fallback: number, min: number, max: number): number {
  const n = typeof val === 'number' ? val : Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.round(n)));
}

export function normalizeSettings(raw?: Partial<AppSettings> | null): AppSettings {
  const base = createDefaultSettings();
  if (!raw || typeof raw !== 'object') {
    return base;
  }
  const fmt = raw.default_export_format;
  const exportFormat: ExportFormat =
    fmt === 'png' || fmt === 'jpeg' || fmt === 'bmp' ? fmt : base.default_export_format;

  return {
    theme: normalizeThemeMode(raw.theme),
    shortcuts: {
      capture_region:
        typeof raw.shortcuts?.capture_region === 'string'
          ? raw.shortcuts.capture_region
          : base.shortcuts.capture_region,
      capture_fullscreen:
        typeof raw.shortcuts?.capture_fullscreen === 'string'
          ? raw.shortcuts.capture_fullscreen
          : base.shortcuts.capture_fullscreen,
      capture_scroll:
        typeof raw.shortcuts?.capture_scroll === 'string'
          ? raw.shortcuts.capture_scroll
          : base.shortcuts.capture_scroll,
      open_history:
        typeof raw.shortcuts?.open_history === 'string'
          ? raw.shortcuts.open_history
          : base.shortcuts.open_history,
    },
    default_save_dir:
      typeof raw.default_save_dir === 'string' ? raw.default_save_dir : base.default_save_dir,
    history_dir: typeof raw.history_dir === 'string' ? raw.history_dir : base.history_dir,
    launch_at_startup:
      typeof raw.launch_at_startup === 'boolean'
        ? raw.launch_at_startup
        : base.launch_at_startup,
    default_export_format: exportFormat,
    jpeg_quality: clampInt(raw.jpeg_quality, base.jpeg_quality, 50, 100),
    quick_save_without_dialog:
      typeof raw.quick_save_without_dialog === 'boolean'
        ? raw.quick_save_without_dialog
        : base.quick_save_without_dialog,
    hide_main_on_capture:
      typeof raw.hide_main_on_capture === 'boolean'
        ? raw.hide_main_on_capture
        : base.hide_main_on_capture,
    history_max_items: clampInt(raw.history_max_items, base.history_max_items, 10, 200),
    pin_default_opacity: clampInt(raw.pin_default_opacity, base.pin_default_opacity, 30, 100),
    scroll_frame_delay_ms: clampInt(
      raw.scroll_frame_delay_ms,
      base.scroll_frame_delay_ms,
      100,
      1000,
    ),
    scroll_max_frames: clampInt(raw.scroll_max_frames, base.scroll_max_frames, 5, 100),
  };
}

const MODIFIER_KEYS = new Set([
  'Control',
  'Shift',
  'Alt',
  'Meta',
  'OS',
  'Win',
  'ControlLeft',
  'ControlRight',
  'ShiftLeft',
  'ShiftRight',
  'AltLeft',
  'AltRight',
  'MetaLeft',
  'MetaRight',
]);

const CODE_TO_KEY: Record<string, string> = {
  Space: 'Space',
  Tab: 'Tab',
  Enter: 'Enter',
  NumpadEnter: 'Enter',
  Escape: 'Escape',
  Insert: 'Insert',
  Delete: 'Delete',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  PrintScreen: 'PrintScreen',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  Backquote: '`',
};

const KEY_TO_CANONICAL: Record<string, string> = {
  ' ': 'Space',
  space: 'Space',
  spacebar: 'Space',
  tab: 'Tab',
  enter: 'Enter',
  escape: 'Escape',
  esc: 'Escape',
  insert: 'Insert',
  delete: 'Delete',
  del: 'Delete',
  home: 'Home',
  end: 'End',
  pageup: 'PageUp',
  pgup: 'PageUp',
  pagedown: 'PageDown',
  pgdn: 'PageDown',
  arrowup: 'Up',
  up: 'Up',
  arrowdown: 'Down',
  down: 'Down',
  arrowleft: 'Left',
  left: 'Left',
  arrowright: 'Right',
  right: 'Right',
  printscreen: 'PrintScreen',
  prtsc: 'PrintScreen',
  snapshot: 'PrintScreen',
  '-': '-',
  '_': '-',
  '=': '=',
  '+': '=',
  '[': '[',
  '{': '[',
  ']': ']',
  '}': ']',
  '\\': '\\',
  '|': '\\',
  ';': ';',
  ':': ';',
  "'": "'",
  '"': "'",
  ',': ',',
  '<': ',',
  '.': '.',
  '>': '.',
  '/': '/',
  '?': '/',
  '`': '`',
  '~': '`',
};

const VALID_PUNCTUATION = new Set(['-', '=', '[', ']', '\\', ';', "'", ',', '.', '/', '`']);
const VALID_NAMED_KEYS = new Set([
  'PrintScreen',
  'Space',
  'Tab',
  'Enter',
  'Escape',
  'Insert',
  'Delete',
  'Home',
  'End',
  'PageUp',
  'PageDown',
  'Up',
  'Down',
  'Left',
  'Right',
]);

function isBareAllowedKey(canonicalKey: string): boolean {
  if (canonicalKey === 'PrintScreen') return true;
  const fMatch = /^F(\d+)$/.exec(canonicalKey);
  if (fMatch) {
    const num = Number(fMatch[1]);
    return num >= 1 && num <= 24;
  }
  return false;
}

function extractCanonicalKey(e: KeyboardEvent): string | null {
  const code = e.code || '';
  const key = e.key || '';

  if (MODIFIER_KEYS.has(key) || MODIFIER_KEYS.has(code)) {
    return null;
  }

  if (code in CODE_TO_KEY) {
    return CODE_TO_KEY[code];
  }

  const keyCodeMatch = /^Key([A-Z])$/.exec(code);
  if (keyCodeMatch) {
    return keyCodeMatch[1];
  }

  const digitCodeMatch = /^Digit([0-9])$/.exec(code);
  if (digitCodeMatch) {
    return digitCodeMatch[1];
  }

  const fCodeMatch = /^F([1-9]|1\d|2[0-4])$/i.exec(code);
  if (fCodeMatch) {
    return `F${fCodeMatch[1]}`;
  }

  if (/^[a-zA-Z]$/.test(key)) {
    return key.toUpperCase();
  }

  if (/^[0-9]$/.test(key)) {
    return key;
  }

  const fKeyMatch = /^F([1-9]|1\d|2[0-4])$/i.exec(key);
  if (fKeyMatch) {
    return `F${fKeyMatch[1]}`;
  }

  const lowerKey = key.toLowerCase();
  if (lowerKey in KEY_TO_CANONICAL) {
    return KEY_TO_CANONICAL[lowerKey];
  }

  return null;
}

export function keyboardEventToHotkeyString(e: KeyboardEvent): string | null {
  const mainKey = extractCanonicalKey(e);
  if (!mainKey) return null;

  const mods: string[] = [];
  if (e.ctrlKey) mods.push('Ctrl');
  if (e.shiftKey) mods.push('Shift');
  if (e.altKey) mods.push('Alt');
  if (e.metaKey) mods.push('Win');

  if (mods.length === 0 && !isBareAllowedKey(mainKey)) {
    return null;
  }

  return mods.length > 0 ? `${mods.join('+')}+${mainKey}` : mainKey;
}

export function normalizeHotkeyString(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return '';

  const tokens = trimmed
    .split('+')
    .map((t) => t.trim())
    .filter(Boolean);
  if (tokens.length === 0) return '';

  const modOrder: Record<string, number> = { Ctrl: 0, Shift: 1, Alt: 2, Win: 3 };
  const mods = new Set<string>();
  let mainKey: string | null = null;

  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    const lower = tok.toLowerCase();
    const isLast = i === tokens.length - 1;

    if (!isLast) {
      if (lower === 'ctrl' || lower === 'control') {
        if (mods.has('Ctrl')) return null;
        mods.add('Ctrl');
      } else if (lower === 'shift') {
        if (mods.has('Shift')) return null;
        mods.add('Shift');
      } else if (lower === 'alt') {
        if (mods.has('Alt')) return null;
        mods.add('Alt');
      } else if (lower === 'win' || lower === 'super' || lower === 'meta') {
        if (mods.has('Win')) return null;
        mods.add('Win');
      } else {
        return null;
      }
    } else {
      if (/^[a-zA-Z0-9]$/.test(tok)) {
        mainKey = tok.toUpperCase();
      } else {
        const fMatch = /^F([1-9]|1\d|2[0-4])$/i.exec(tok);
        if (fMatch) {
          mainKey = `F${fMatch[1]}`;
        } else if (VALID_PUNCTUATION.has(tok)) {
          mainKey = tok;
        } else if (lower in KEY_TO_CANONICAL) {
          mainKey = KEY_TO_CANONICAL[lower];
        } else if (VALID_NAMED_KEYS.has(tok)) {
          mainKey = tok;
        } else {
          return null;
        }
      }
    }
  }

  if (!mainKey) return null;
  if (mods.size === 0 && !isBareAllowedKey(mainKey)) return null;

  const sortedMods = Array.from(mods).sort((a, b) => modOrder[a] - modOrder[b]);
  return sortedMods.length > 0 ? `${sortedMods.join('+')}+${mainKey}` : mainKey;
}

function checkIntRange(value: number, min: number, max: number, label: string): string | null {
  if (typeof value !== 'number' || !Number.isFinite(value) || !Number.isInteger(value)) {
    return `${label}必须为整数`;
  }
  if (value < min || value > max) {
    return `${label}必须在 ${min} 到 ${max} 之间`;
  }
  return null;
}

export function validateSettingsDraft(settings: AppSettings): string | null {
  const seen = new Map<string, HotkeyActionKey>();

  for (const action of HOTKEY_ACTION_ORDER) {
    const raw = settings.shortcuts[action] ?? '';
    const trimmed = raw.trim();
    if (!trimmed) continue;

    const normalized = normalizeHotkeyString(trimmed);
    if (!normalized) {
      return `“${HOTKEY_ACTION_LABELS[action]}”的快捷键格式无效（需包含 Ctrl/Shift/Alt/Win 修饰键，或使用 F1-F24 / PrintScreen）`;
    }

    const existing = seen.get(normalized);
    if (existing) {
      return `快捷键 ${normalized} 冲突：“${HOTKEY_ACTION_LABELS[existing]}”与“${HOTKEY_ACTION_LABELS[action]}”不能重复`;
    }
    seen.set(normalized, action);
  }

  if (
    settings.theme !== 'system' &&
    settings.theme !== 'light' &&
    settings.theme !== 'dark'
  ) {
    return '外观主题无效';
  }

  if (
    settings.default_export_format !== 'png' &&
    settings.default_export_format !== 'jpeg' &&
    settings.default_export_format !== 'bmp'
  ) {
    return '默认导出格式无效';
  }

  return (
    checkIntRange(settings.jpeg_quality, 50, 100, 'JPEG 质量') ||
    checkIntRange(settings.history_max_items, 10, 200, '历史记录上限') ||
    checkIntRange(settings.pin_default_opacity, 30, 100, '贴图默认不透明度') ||
    checkIntRange(settings.scroll_frame_delay_ms, 100, 1000, '滚动截图帧间隔') ||
    checkIntRange(settings.scroll_max_frames, 5, 100, '滚动截图最大帧数')
  );
}
