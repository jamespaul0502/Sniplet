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

export interface RectOp {
  kind: 'rect';
  x: number;
  y: number;
  width: number;
  height: number;
  color: ColorInput;
  stroke_width: number;
  filled: boolean;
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
}

export interface TextOp {
  kind: 'text';
  x: number;
  y: number;
  text: string;
  color: ColorInput;
  font_size: number;
}

export interface MosaicOp {
  kind: 'mosaic';
  x: number;
  y: number;
  width: number;
  height: number;
  block_size: number;
}

export interface BlurOp {
  kind: 'blur';
  x: number;
  y: number;
  width: number;
  height: number;
  radius: number;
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

export interface CaptureSessionPayload {
  session_id: string;
  width: number;
  height: number;
  virtual_bounds: Rect;
  image_data_url: string;
  windows: WindowInfo[];
  initial_crop?: Rect | null;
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

export type ScrollExportAction = 'copy' | 'save' | 'pin';

export interface TauriErrorLike {
  code?: string;
  message?: string;
}
