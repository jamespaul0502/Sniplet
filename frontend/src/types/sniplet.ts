export type RgbaColor = [number, number, number, number];

export type ColorInput = string | RgbaColor;

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Point {
  x: number;
  y: number;
}

export type ToolKind = 'rect' | 'arrow' | 'brush' | 'text' | 'mosaic' | 'blur';

export type EditorTool = ToolKind;

export type BrushTipShape = 'rect' | 'circle' | 'ellipse';

export type MaskShape = BrushTipShape | 'brush';

export interface RectOp {
  kind: 'rect';
  x: number;
  y: number;
  width: number;
  height: number;
  color: ColorInput;
  stroke_width: number;
  filled: boolean;
  rotation?: number;
}

export interface ArrowOp {
  kind: 'arrow';
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  color: ColorInput;
  stroke_width: number;
}

export interface BrushOp {
  kind: 'brush';
  points: Array<[number, number]>;
  color: ColorInput;
  stroke_width: number;
  rotation?: number;
}

export interface TextOp {
  kind: 'text';
  x: number;
  y: number;
  text: string;
  color: ColorInput;
  font_size: number;
  rotation?: number;
}

export interface MosaicOp {
  kind: 'mosaic';
  x: number;
  y: number;
  width: number;
  height: number;
  block_size: number;
  shape?: MaskShape;
  rotation?: number;
  points?: Array<[number, number]>;
  brush_size?: number;
}

export interface BlurOp {
  kind: 'blur';
  x: number;
  y: number;
  width: number;
  height: number;
  radius: number;
  shape?: MaskShape;
  rotation?: number;
  points?: Array<[number, number]>;
  brush_size?: number;
}

export type AnnotationOp = RectOp | ArrowOp | BrushOp | TextOp | MosaicOp | BlurOp;

export type BackendAnnotationOp =
  | (Omit<RectOp, 'color'> & { color: RgbaColor })
  | (Omit<ArrowOp, 'color'> & { color: RgbaColor })
  | (Omit<BrushOp, 'color'> & { color: RgbaColor })
  | (Omit<TextOp, 'color'> & { color: RgbaColor })
  | MosaicOp
  | BlurOp;

export interface WindowInfo {
  hwnd: number;
  title: string;
  rect: Rect;
}

export interface MonitorInfo {
  rect: Rect;
  work_area: Rect;
  scale_factor: number;
  is_primary: boolean;
}

export interface CaptureSessionPayload {
  session_id: string;
  width: number;
  height: number;
  virtual_bounds: Rect;
  image_data_url: string;
  windows: WindowInfo[];
  initial_crop?: Rect | null;
  is_history?: boolean;
  monitors?: MonitorInfo[];
  cursor_pos?: [number, number] | null;
  cursor_monitor_index?: number | null;
}

export interface PinWindowInfo {
  pin_id: string;
  label: string;
  bounds: Rect;
  width: number;
  height: number;
}

export type HistorySource = 'region' | 'window' | 'fullscreen' | 'scroll' | string;

export interface HistoryEntry {
  id: string;
  created_at_ms: number;
  width: number;
  height: number;
  source: HistorySource;
  file_path: string;
}

export interface LifecycleStatus {
  tray_created: boolean;
  hotkey_registered: boolean;
  hotkey_error?: string | null;
}

export interface ScrollCaptureStatus {
  active: boolean;
  frames_captured: number;
  finished: boolean;
  stitched_width?: number | null;
  stitched_height?: number | null;
  preview_data_url?: string | null;
  error?: string | null;
}

export type ExportFormat = 'png' | 'jpeg' | 'bmp';

export type ThemeMode = 'system' | 'light' | 'dark';

export type IconName =
  | 'select'
  | 'hand'
  | 'rect'
  | 'rect-filled'
  | 'circle'
  | 'ellipse'
  | 'arrow'
  | 'brush'
  | 'text'
  | 'mosaic'
  | 'blur'
  | 'undo'
  | 'redo'
  | 'pin'
  | 'save'
  | 'copy'
  | 'close'
  | 'trash'
  | 'crop'
  | 'fullscreen'
  | 'scroll'
  | 'refresh'
  | 'settings'
  | 'eye'
  | 'eye-off'
  | 'sun'
  | 'moon'
  | 'monitor'
  | 'minimize'
  | 'maximize'
  | 'restore'
  | 'zoom-in'
  | 'zoom-out'
  | 'fit'
  | 'chevron-left'
  | 'chevron-right'
  | 'check'
  | 'folder'
  | 'keyboard'
  | 'power';

export type ScrollExportAction = 'copy' | 'save' | 'pin' | 'annotate';

export interface TauriErrorLike {
  code?: string;
  message?: string;
}

export type HotkeyActionKey =
  | 'capture_region'
  | 'capture_fullscreen'
  | 'capture_scroll'
  | 'open_history';

export interface ShortcutsConfig {
  capture_region: string;
  capture_fullscreen: string;
  capture_scroll: string;
  open_history: string;
}

export interface AppSettings {
  theme: ThemeMode;
  shortcuts: ShortcutsConfig;
  default_save_dir: string;
  history_dir: string;
  launch_at_startup: boolean;
  default_export_format: ExportFormat;
  jpeg_quality: number;
  quick_save_without_dialog: boolean;
  hide_main_on_capture: boolean;
  history_max_items: number;
  pin_default_opacity: number;
  scroll_frame_delay_ms: number;
  scroll_max_frames: number;
}

export interface ActionHotkeyStatus {
  action: HotkeyActionKey | string;
  shortcut: string;
  registered: boolean;
  error?: string | null;
}

export interface UpdateSettingsResponse {
  settings: AppSettings;
  hotkey_statuses: ActionHotkeyStatus[];
  warning?: string | null;
  warnings?: string[];
}
