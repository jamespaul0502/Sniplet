import { readonly, ref } from 'vue';
import { getSettings, listenEvent } from './tauri-bridge';
import { normalizeThemeMode } from './settings-model';
import type { AppSettings, ThemeMode } from '../types/sniplet';

export const THEME_STORAGE_KEY = 'sniplet_theme_mode';

const themeMode = ref<ThemeMode>('system');
const resolvedTheme = ref<'light' | 'dark'>('light');

let initialized = false;
let unlistenSettings: (() => void) | null = null;
let mediaQuery: MediaQueryList | null = null;

function systemPrefersDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  return window.matchMedia('(prefers-color-scheme: dark)').matches;
}

export function resolveThemeMode(mode: ThemeMode): 'light' | 'dark' {
  if (mode === 'dark') return 'dark';
  if (mode === 'light') return 'light';
  return systemPrefersDark() ? 'dark' : 'light';
}

function readCachedThemeMode(): ThemeMode {
  try {
    if (typeof localStorage !== 'undefined') {
      return normalizeThemeMode(localStorage.getItem(THEME_STORAGE_KEY));
    }
  } catch {
    // Ignore storage access errors
  }
  return 'system';
}

function writeCachedThemeMode(mode: ThemeMode): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(THEME_STORAGE_KEY, mode);
    }
  } catch {
    // Ignore storage access errors
  }
}

export function applyThemeMode(mode: ThemeMode): 'light' | 'dark' {
  const normalized = normalizeThemeMode(mode);
  const resolved = resolveThemeMode(normalized);
  themeMode.value = normalized;
  resolvedTheme.value = resolved;

  if (typeof document !== 'undefined' && document.documentElement) {
    const root = document.documentElement;
    root.dataset.theme = resolved;
    root.classList.toggle('dark', resolved === 'dark');
    root.style.colorScheme = resolved;
  }

  writeCachedThemeMode(normalized);
  return resolved;
}

export function nextThemeMode(current: ThemeMode): ThemeMode {
  if (current === 'system') return 'light';
  if (current === 'light') return 'dark';
  return 'system';
}

export function initThemeSync(): void {
  // Always apply cached mode synchronously first for zero-flash startup
  applyThemeMode(readCachedThemeMode());

  if (initialized) return;
  initialized = true;

  if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
    mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
    const onSystemThemeChange = () => {
      if (themeMode.value === 'system') {
        applyThemeMode('system');
      }
    };
    if (typeof mediaQuery.addEventListener === 'function') {
      mediaQuery.addEventListener('change', onSystemThemeChange);
    } else if (typeof mediaQuery.addListener === 'function') {
      mediaQuery.addListener(onSystemThemeChange);
    }
  }

  if (typeof window !== 'undefined') {
    window.addEventListener('storage', (e) => {
      if (e.key === THEME_STORAGE_KEY && e.newValue) {
        applyThemeMode(normalizeThemeMode(e.newValue));
      }
    });
  }

  // Sync with backend persisted settings and live updates across all windows
  getSettings()
    .then((settings) => {
      if (settings && 'theme' in settings) {
        applyThemeMode(normalizeThemeMode(settings.theme));
      }
    })
    .catch(() => {
      // Running outside Tauri host
    });

  listenEvent<AppSettings>('sniplet://settings-updated', (updated) => {
    if (updated && 'theme' in updated) {
      applyThemeMode(normalizeThemeMode(updated.theme));
    }
  })
    .then((unlisten) => {
      unlistenSettings = unlisten;
    })
    .catch(() => {
      // Ignore outside Tauri host
    });
}

export function disposeThemeSync(): void {
  if (unlistenSettings) {
    unlistenSettings();
    unlistenSettings = null;
  }
}

export function useTheme() {
  return {
    themeMode: readonly(themeMode),
    resolvedTheme: readonly(resolvedTheme),
    applyThemeMode,
    nextThemeMode,
  };
}
