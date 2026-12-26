import type {
  AppSettings,
  BackendAnnotationOp,
  CaptureSessionPayload,
  ExportFormat,
  HistoryEntry,
  LifecycleStatus,
  PinWindowInfo,
  Rect,
  ScrollCaptureStatus,
  ScrollExportAction,
  UpdateSettingsResponse,
  WindowInfo,
} from '../types/sniplet';

export interface TauriWindowHandle {
  startDragging?: () => Promise<void>;
  startResizeDragging?: (direction: string) => Promise<void>;
  minimize?: () => Promise<void>;
  toggleMaximize?: () => Promise<void>;
  isMaximized?: () => Promise<boolean>;
  hide?: () => Promise<void>;
  close?: () => Promise<void>;
}

interface TauriGlobal {
  core?: {
    invoke: <T = unknown>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
  };
  event?: {
    listen?: <T = unknown>(
      event: string,
      handler: (event: { payload: T }) => void,
    ) => Promise<() => void>;
  };
  webviewWindow?: {
    getCurrentWebviewWindow?: () => TauriWindowHandle | null;
  };
  window?: {
    getCurrentWebviewWindow?: () => TauriWindowHandle | null;
    getCurrentWindow?: () => TauriWindowHandle | null;
  };
}

declare global {
  interface Window {
    __TAURI__?: TauriGlobal;
  }
}

function getTauriCore() {
  const tauri = typeof window !== 'undefined' ? window.__TAURI__ : undefined;
  if (!tauri?.core?.invoke) {
    throw new Error('Tauri IPC bridge (window.__TAURI__.core.invoke) is unavailable');
  }
  return tauri.core;
}

export function getCurrentWindowHandle(): TauriWindowHandle | null {
  try {
    const t = typeof window !== 'undefined' ? window.__TAURI__ : undefined;
    return (
      t?.webviewWindow?.getCurrentWebviewWindow?.() ??
      t?.window?.getCurrentWebviewWindow?.() ??
      t?.window?.getCurrentWindow?.() ??
      null
    );
  } catch {
    return null;
  }
}

export async function invokeCommand<T = unknown>(
  cmd: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  const core = getTauriCore();
  return core.invoke<T>(cmd, args);
}

export async function listenEvent<T = unknown>(
  eventName: string,
  handler: (payload: T) => void,
): Promise<() => void> {
  const tauri = typeof window !== 'undefined' ? window.__TAURI__ : undefined;
  const listen = tauri?.event?.listen;
  if (!listen) {
    return () => {};
  }
  return listen<T>(eventName, (event) => {
    handler(event.payload);
  });
}

// Capture
export const startCaptureSession = (mode: string) =>
  invokeCommand<CaptureSessionPayload>('start_capture_session', { mode });

export const getActiveCaptureSession = () =>
  invokeCommand<CaptureSessionPayload | null>('get_active_capture_session');

export const captureRegionNow = (rect: Rect) =>
  invokeCommand<string>('capture_region_now', { rect });

export const enumerateWindows = () =>
  invokeCommand<WindowInfo[]>('enumerate_windows_cmd');

export const captureWindow = (hwnd: number) =>
  invokeCommand<string>('capture_window_cmd', { hwnd });

export const triggerRegionCapture = () =>
  invokeCommand<void>('trigger_region_capture_cmd');

export const triggerFullscreenCapture = () =>
  invokeCommand<void>('trigger_fullscreen_capture_cmd');

export const openScrollCaptureMode = () =>
  invokeCommand<void>('open_scroll_capture_mode');

export const hideOverlay = () =>
  invokeCommand<void>('hide_overlay_cmd');

export const showOverlayReady = () =>
  invokeCommand<void>('show_overlay_ready_cmd');

// Annotate / Export
export const exportAnnotatedImage = (
  sessionId: string,
  cropRect: Rect,
  ops: BackendAnnotationOp[],
) => invokeCommand<string>('export_annotated_image', { sessionId, cropRect, ops });

export const saveImageDialogOrPath = (
  sessionId: string,
  cropRect: Rect,
  ops: BackendAnnotationOp[],
  path: string | null = null,
  format: ExportFormat | null = null,
) => invokeCommand<string | null>('save_image_dialog_or_path', { sessionId, cropRect, ops, path, format });

export const copyAnnotatedToClipboard = (
  sessionId: string,
  cropRect: Rect,
  ops: BackendAnnotationOp[],
) => invokeCommand<void>('copy_annotated_to_clipboard', { sessionId, cropRect, ops });

export const readClipboardImageDataUrl = () =>
  invokeCommand<string>('read_clipboard_image_data_url');

// Pin
export const pinAnnotatedImage = (
  sessionId: string,
  cropRect: Rect,
  ops: BackendAnnotationOp[],
  screenPos: Rect | null = null,
) => invokeCommand<PinWindowInfo>('pin_annotated_image', { sessionId, cropRect, ops, screenPos });

export const getPinData = (pinId: string) =>
  invokeCommand<string>('get_pin_data', { pinId });

export const movePinWindow = (pinId: string, x: number, y: number) =>
  invokeCommand<void>('move_pin_window', { pinId, x, y });

export const resizePinWindow = (pinId: string, width: number, height: number) =>
  invokeCommand<void>('resize_pin_window', { pinId, width, height });

export const closePinWindow = (pinId: string) =>
  invokeCommand<void>('close_pin_window', { pinId });

export const copyPinImage = (pinId: string) =>
  invokeCommand<void>('copy_pin_image', { pinId });

export const savePinImage = (
  pinId: string,
  path: string | null = null,
  format: ExportFormat | null = null,
) => invokeCommand<string | null>('save_pin_image', { pinId, path, format });

// Scroll
export const startScrollCapture = (region: Rect) =>
  invokeCommand<void>('start_scroll_capture', { region });

export const stopScrollCapture = () =>
  invokeCommand<ScrollCaptureStatus>('stop_scroll_capture');

export const getScrollCaptureStatus = () =>
  invokeCommand<ScrollCaptureStatus>('get_scroll_capture_status');

export const exportScrollResult = (
  action: ScrollExportAction,
  path: string | null = null,
  format: ExportFormat | null = null,
) => invokeCommand<string | null>('export_scroll_result', { action, path, format });

export const closeScrollHud = () =>
  invokeCommand<void>('close_scroll_hud_cmd');

// History
export const listHistory = () =>
  invokeCommand<HistoryEntry[]>('list_history');

export const getHistoryImageDataUrl = (id: string) =>
  invokeCommand<string>('get_history_image_data_url', { id });

export const getHistoryThumbnailDataUrl = (
  id: string,
  maxWidth = 480,
  maxHeight = 320,
) => invokeCommand<string>('get_history_thumbnail_data_url', { id, maxWidth, maxHeight });

export const copyHistoryItem = (id: string) =>
  invokeCommand<void>('copy_history_item', { id });

export const copyHistoryItems = (ids: string[]) =>
  invokeCommand<number>('copy_history_items', { ids });

export const saveHistoryItem = (
  id: string,
  path: string | null = null,
  format: ExportFormat | null = null,
) => invokeCommand<string | null>('save_history_item', { id, path, format });

export const pinHistoryItem = (id: string) =>
  invokeCommand<PinWindowInfo>('pin_history_item', { id });

export const openHistoryForAnnotation = (id: string) =>
  invokeCommand<CaptureSessionPayload>('open_history_for_annotation', { id });

export const openHistoryPreviewWindow = (
  id: string,
  mode: 'preview' | 'annotate' = 'preview',
) => invokeCommand<void>('open_history_preview_window', { id, mode });

export const openHistoryEditorWindow = (id: string) =>
  openHistoryPreviewWindow(id, 'annotate');

export const exportHistoryAnnotated = (
  id: string,
  ops: BackendAnnotationOp[],
  action: ScrollExportAction,
  path: string | null = null,
  format: ExportFormat | null = null,
) =>
  invokeCommand<string | null>('export_history_annotated_cmd', {
    id,
    ops,
    action,
    path,
    format,
  });

export const deleteHistoryItem = (id: string) =>
  invokeCommand<void>('delete_history_item', { id });

export const deleteHistoryItems = (ids: string[]) =>
  invokeCommand<number>('delete_history_items', { ids });

// Lifecycle & Tray Menu
export type TrayMenuAction = 'capture_region' | 'open_history' | 'open_settings' | 'exit_app';

export const getLifecycleState = () =>
  invokeCommand<LifecycleStatus>('get_lifecycle_state');

export const trayMenuAction = (action: TrayMenuAction) =>
  invokeCommand<void>('tray_menu_action_cmd', { action });

export const hideTrayMenu = () =>
  invokeCommand<void>('hide_tray_menu_cmd');

export const exitApp = () =>
  invokeCommand<void>('exit_app');

// Settings
export const getSettings = () =>
  invokeCommand<AppSettings>('get_settings');

export const updateSettings = (settings: AppSettings) =>
  invokeCommand<UpdateSettingsResponse>('update_settings', { settings });

export const resetSettings = () =>
  invokeCommand<UpdateSettingsResponse>('reset_settings');

export const pickDirectory = (initialDir: string | null = null) =>
  invokeCommand<string | null>('pick_directory', { initialDir });
