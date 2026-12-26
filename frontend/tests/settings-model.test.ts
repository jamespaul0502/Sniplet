import { describe, expect, it } from 'vitest';
import {
  createDefaultSettings,
  keyboardEventToHotkeyString,
  normalizeHotkeyString,
  normalizeSettings,
  normalizeThemeMode,
  validateSettingsDraft,
} from '../src/lib/settings-model';
import type { AppSettings } from '../src/types/sniplet';

function makeKeyEvent(opts: {
  key: string;
  code?: string;
  ctrlKey?: boolean;
  shiftKey?: boolean;
  altKey?: boolean;
  metaKey?: boolean;
}): KeyboardEvent {
  return {
    key: opts.key,
    code: opts.code ?? '',
    ctrlKey: Boolean(opts.ctrlKey),
    shiftKey: Boolean(opts.shiftKey),
    altKey: Boolean(opts.altKey),
    metaKey: Boolean(opts.metaKey),
  } as unknown as KeyboardEvent;
}

describe('settings-model', () => {
  it('createDefaultSettings returns valid independent defaults', () => {
    const a = createDefaultSettings();
    const b = createDefaultSettings();

    expect(a).toEqual({
      theme: 'system',
      shortcuts: {
        capture_region: 'F1',
        capture_fullscreen: '',
        capture_scroll: '',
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
    });
    expect(validateSettingsDraft(a)).toBeNull();

    a.shortcuts.capture_region = 'F3';
    expect(b.shortcuts.capture_region).toBe('F1');
  });

  it('keyboardEventToHotkeyString formats modifier combos and bare F1-F24/PrintScreen', () => {
    const validCases: Array<{ opts: Parameters<typeof makeKeyEvent>[0]; expected: string }> = [
      { opts: { key: 'a', code: 'KeyA', ctrlKey: true, shiftKey: true }, expected: 'Ctrl+Shift+A' },
      { opts: { key: 'F', code: 'KeyF', ctrlKey: true, altKey: true }, expected: 'Ctrl+Alt+F' },
      { opts: { key: '1', code: 'Digit1', shiftKey: true, metaKey: true }, expected: 'Shift+Win+1' },
      { opts: { key: ' ', code: 'Space', ctrlKey: true }, expected: 'Ctrl+Space' },
      { opts: { key: 'ArrowUp', code: 'ArrowUp', ctrlKey: true, altKey: true }, expected: 'Ctrl+Alt+Up' },
      { opts: { key: '-', code: 'Minus', ctrlKey: true }, expected: 'Ctrl+-' },
      { opts: { key: 'F5', code: 'F5', ctrlKey: true }, expected: 'Ctrl+F5' },
      { opts: { key: 'F1', code: 'F1' }, expected: 'F1' },
      { opts: { key: 'F12', code: 'F12' }, expected: 'F12' },
      { opts: { key: 'F24', code: 'F24' }, expected: 'F24' },
      { opts: { key: 'PrintScreen', code: 'PrintScreen' }, expected: 'PrintScreen' },
    ];

    for (const tc of validCases) {
      expect(keyboardEventToHotkeyString(makeKeyEvent(tc.opts))).toBe(tc.expected);
    }
  });

  it('keyboardEventToHotkeyString rejects modifier-only and bare non-function keys', () => {
    const rejectedCases: Array<Parameters<typeof makeKeyEvent>[0]> = [
      { key: 'Control', code: 'ControlLeft', ctrlKey: true },
      { key: 'Shift', code: 'ShiftLeft', shiftKey: true },
      { key: 'Alt', code: 'AltRight', altKey: true },
      { key: 'Meta', code: 'MetaLeft', metaKey: true },
      { key: 'a', code: 'KeyA' },
      { key: 'Z', code: 'KeyZ' },
      { key: '5', code: 'Digit5' },
      { key: ' ', code: 'Space' },
      { key: 'Enter', code: 'Enter' },
      { key: 'Escape', code: 'Escape' },
      { key: 'F25', code: 'F25' },
    ];

    for (const opts of rejectedCases) {
      expect(keyboardEventToHotkeyString(makeKeyEvent(opts))).toBeNull();
    }
  });

  it('validateSettingsDraft detects duplicate shortcuts, invalid formats, and allows empty or unused fullscreen/scroll shortcuts', () => {
    const cleared = createDefaultSettings();
    cleared.shortcuts.open_history = '';
    cleared.shortcuts.capture_fullscreen = '';
    cleared.shortcuts.capture_scroll = '';
    expect(validateSettingsDraft(cleared)).toBeNull();

    // Legacy non-empty fullscreen/scroll fields are ignored without conflict errors
    const legacyUnused = createDefaultSettings();
    legacyUnused.shortcuts.capture_fullscreen = 'F1';
    legacyUnused.shortcuts.capture_scroll = 'F2';
    expect(validateSettingsDraft(legacyUnused)).toBeNull();

    const exactDup = createDefaultSettings();
    exactDup.shortcuts.open_history = 'F1';
    expect(validateSettingsDraft(exactDup)).toMatch(/冲突/);

    const normalizedDup = createDefaultSettings();
    normalizedDup.shortcuts.capture_region = 'Ctrl+Alt+F';
    normalizedDup.shortcuts.open_history = 'alt+control+f';
    expect(validateSettingsDraft(normalizedDup)).toMatch(/Ctrl\+Alt\+F/);

    const invalidFormats = ['A', 'Ctrl+Shift', 'Ctrl+BogusKey', 'Ctrl+Ctrl+A', 'F25'];
    for (const bad of invalidFormats) {
      const draft = createDefaultSettings();
      draft.shortcuts.capture_region = bad;
      expect(validateSettingsDraft(draft)).not.toBeNull();
    }

    const badFormat = createDefaultSettings();
    (badFormat as { default_export_format: string }).default_export_format = 'webp';
    expect(validateSettingsDraft(badFormat)).not.toBeNull();
  });

  it('normalizeHotkeyString normalizes PgUp and PgDn aliases', () => {
    expect(normalizeHotkeyString('Ctrl+PgUp')).toBe('Ctrl+PageUp');
    expect(normalizeHotkeyString('Alt+PgDn')).toBe('Alt+PageDown');
  });

  it('normalizeThemeMode, normalizeSettings, and validateSettingsDraft support system/light/dark themes', () => {
    expect(normalizeThemeMode('system')).toBe('system');
    expect(normalizeThemeMode('light')).toBe('light');
    expect(normalizeThemeMode('dark')).toBe('dark');
    expect(normalizeThemeMode('sepia')).toBe('system');
    expect(normalizeThemeMode(undefined)).toBe('system');

    // Legacy settings without `theme` normalize to `'system'`
    const legacyNormalized = normalizeSettings({
      jpeg_quality: 120,
      history_max_items: 2,
    });
    expect(legacyNormalized.theme).toBe('system');
    expect(legacyNormalized.jpeg_quality).toBe(100);
    expect(legacyNormalized.history_max_items).toBe(10);

    const darkNormalized = normalizeSettings({ theme: 'dark', default_export_format: 'jpeg' });
    expect(darkNormalized.theme).toBe('dark');
    expect(darkNormalized.default_export_format).toBe('jpeg');
    expect(validateSettingsDraft(darkNormalized)).toBeNull();

    for (const validTheme of ['system', 'light', 'dark'] as const) {
      const draft = createDefaultSettings();
      draft.theme = validTheme;
      expect(validateSettingsDraft(draft)).toBeNull();
    }

    const badTheme = createDefaultSettings();
    (badTheme as { theme: string }).theme = 'neon';
    expect(validateSettingsDraft(badTheme)).toMatch(/外观主题/);
  });

  it('validateSettingsDraft enforces numeric bounds and integer constraints', () => {
    const rangeCases: Array<{
      field: keyof Pick<
        AppSettings,
        | 'jpeg_quality'
        | 'history_max_items'
        | 'pin_default_opacity'
        | 'scroll_frame_delay_ms'
        | 'scroll_max_frames'
      >;
      min: number;
      max: number;
    }> = [
      { field: 'jpeg_quality', min: 50, max: 100 },
      { field: 'history_max_items', min: 10, max: 200 },
      { field: 'pin_default_opacity', min: 30, max: 100 },
      { field: 'scroll_frame_delay_ms', min: 100, max: 1000 },
      { field: 'scroll_max_frames', min: 5, max: 100 },
    ];

    for (const tc of rangeCases) {
      const atMin = createDefaultSettings();
      atMin[tc.field] = tc.min;
      expect(validateSettingsDraft(atMin)).toBeNull();

      const atMax = createDefaultSettings();
      atMax[tc.field] = tc.max;
      expect(validateSettingsDraft(atMax)).toBeNull();

      for (const badVal of [tc.min - 1, tc.max + 1, tc.min + 0.5, Number.NaN]) {
        const invalid = createDefaultSettings();
        invalid[tc.field] = badVal;
        expect(validateSettingsDraft(invalid)).not.toBeNull();
      }
    }
  });
});
