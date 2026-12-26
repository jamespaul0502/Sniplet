use serde::{ser::SerializeStruct, Deserialize, Serialize, Serializer};

pub const MAX_HISTORY_ITEMS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectI32 {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImageData {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>, // length == width * height * 4, RGBA8 row-major top-down
}

impl RgbaImageData {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, SnipletError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(4))
            .ok_or_else(|| SnipletError::InvalidArgument("image dimensions overflow".into()))?;
        if pixels.len() != expected {
            return Err(SnipletError::InvalidArgument(format!(
                "pixel buffer length {} does not match {}x{}x4 ({})",
                pixels.len(),
                width,
                height,
                expected
            )));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpeg,
    Bmp,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub rect: RectI32,
    pub work_area: RectI32,
    pub scale_factor: f64,
    pub is_primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub rect: RectI32,
    pub z_order: usize,
    pub pid: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MaskShape {
    #[default]
    Rect,
    Circle,
    Ellipse,
    Brush,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationOp {
    Rect {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        color: [u8; 4],
        stroke_width: u32,
        filled: bool,
        #[serde(default)]
        rotation: f32,
    },
    Arrow {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        color: [u8; 4],
        stroke_width: u32,
    },
    Brush {
        points: Vec<(f32, f32)>,
        color: [u8; 4],
        stroke_width: u32,
        #[serde(default)]
        rotation: f32,
    },
    Text {
        x: i32,
        y: i32,
        text: String,
        color: [u8; 4],
        font_size: u32,
        #[serde(default)]
        rotation: f32,
    },
    Mosaic {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        block_size: u32,
        #[serde(default)]
        shape: MaskShape,
        #[serde(default)]
        rotation: f32,
        #[serde(default)]
        points: Vec<(f32, f32)>,
        #[serde(default)]
        brush_size: u32,
    },
    Blur {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        radius: u32,
        #[serde(default)]
        shape: MaskShape,
        #[serde(default)]
        rotation: f32,
        #[serde(default)]
        points: Vec<(f32, f32)>,
        #[serde(default)]
        brush_size: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureSourceKind {
    Fullscreen,
    Region,
    Window,
    Scroll,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntryMeta {
    pub id: String,
    pub created_at_ms: u64,
    pub width: u32,
    pub height: u32,
    pub source: CaptureSourceKind,
    pub file_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureSessionPayload {
    pub session_id: String,
    pub virtual_bounds: RectI32,
    pub width: u32,
    pub height: u32,
    pub image_data_url: String,
    pub windows: Vec<WindowInfo>,
    pub initial_crop: Option<RectI32>,
    #[serde(default)]
    pub is_history: bool,
    #[serde(default)]
    pub monitors: Vec<MonitorInfo>,
    #[serde(default)]
    pub cursor_pos: Option<[i32; 2]>,
    #[serde(default)]
    pub cursor_monitor_index: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeySpec {
    pub modifiers: u32,
    pub vk: u32,
}

impl Default for HotkeySpec {
    fn default() -> Self {
        // MOD_NOREPEAT (0x4000), VK_F1 (0x70)
        Self {
            modifiers: 0x4000,
            vk: 0x70,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    CaptureRegion,
    CaptureFullscreen,
    CaptureScroll,
    OpenHistory,
}

impl HotkeyAction {
    pub const fn id(self) -> i32 {
        match self {
            Self::CaptureRegion => 1,
            Self::CaptureFullscreen => 2,
            Self::CaptureScroll => 3,
            Self::OpenHistory => 4,
        }
    }

    pub const fn from_id(id: i32) -> Option<Self> {
        match id {
            1 => Some(Self::CaptureRegion),
            2 => Some(Self::CaptureFullscreen),
            3 => Some(Self::CaptureScroll),
            4 => Some(Self::OpenHistory),
            _ => None,
        }
    }

    pub const fn all() -> [Self; 4] {
        [
            Self::CaptureRegion,
            Self::CaptureFullscreen,
            Self::CaptureScroll,
            Self::OpenHistory,
        ]
    }
}

fn default_shortcut_capture_region() -> String {
    "F1".to_string()
}

fn default_shortcut_capture_fullscreen() -> String {
    "Ctrl+Alt+F".to_string()
}

fn default_shortcut_capture_scroll() -> String {
    "Ctrl+Alt+S".to_string()
}

fn default_shortcut_open_history() -> String {
    "F2".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsConfig {
    #[serde(default = "default_shortcut_capture_region")]
    pub capture_region: String,
    #[serde(default = "default_shortcut_capture_fullscreen")]
    pub capture_fullscreen: String,
    #[serde(default = "default_shortcut_capture_scroll")]
    pub capture_scroll: String,
    #[serde(default = "default_shortcut_open_history")]
    pub open_history: String,
}

impl Default for ShortcutsConfig {
    fn default() -> Self {
        Self {
            capture_region: default_shortcut_capture_region(),
            capture_fullscreen: default_shortcut_capture_fullscreen(),
            capture_scroll: default_shortcut_capture_scroll(),
            open_history: default_shortcut_open_history(),
        }
    }
}

pub fn default_save_dir_path() -> std::path::PathBuf {
    dirs::picture_dir()
        .or_else(dirs::home_dir)
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("Sniplet")
}

pub fn default_history_dir_path() -> std::path::PathBuf {
    dirs::data_local_dir()
        .map(|p| p.join("Sniplet").join("history"))
        .unwrap_or_else(|| std::env::temp_dir().join("sniplet-history"))
}

fn default_save_dir_string() -> String {
    default_save_dir_path().to_string_lossy().into_owned()
}

fn default_history_dir_string() -> String {
    default_history_dir_path().to_string_lossy().into_owned()
}

fn default_export_format() -> ImageFormat {
    ImageFormat::Png
}

fn default_jpeg_quality() -> u8 {
    92
}

fn default_hide_main_on_capture() -> bool {
    true
}

fn default_history_max_items() -> u32 {
    MAX_HISTORY_ITEMS as u32
}

fn default_pin_default_opacity() -> u8 {
    100
}

fn default_scroll_frame_delay_ms() -> u64 {
    220
}

fn default_scroll_max_frames() -> u32 {
    30
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    #[serde(default)]
    pub shortcuts: ShortcutsConfig,
    #[serde(default = "default_save_dir_string")]
    pub default_save_dir: String,
    #[serde(default = "default_history_dir_string")]
    pub history_dir: String,
    #[serde(default)]
    pub launch_at_startup: bool,
    #[serde(default = "default_export_format")]
    pub default_export_format: ImageFormat,
    #[serde(default = "default_jpeg_quality")]
    pub jpeg_quality: u8,
    #[serde(default)]
    pub quick_save_without_dialog: bool,
    #[serde(default = "default_hide_main_on_capture")]
    pub hide_main_on_capture: bool,
    #[serde(default = "default_history_max_items")]
    pub history_max_items: u32,
    #[serde(default = "default_pin_default_opacity")]
    pub pin_default_opacity: u8,
    #[serde(default = "default_scroll_frame_delay_ms")]
    pub scroll_frame_delay_ms: u64,
    #[serde(default = "default_scroll_max_frames")]
    pub scroll_max_frames: u32,
    #[serde(default)]
    pub theme: ThemeMode,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            shortcuts: ShortcutsConfig::default(),
            default_save_dir: default_save_dir_string(),
            history_dir: default_history_dir_string(),
            launch_at_startup: false,
            default_export_format: default_export_format(),
            jpeg_quality: default_jpeg_quality(),
            quick_save_without_dialog: false,
            hide_main_on_capture: default_hide_main_on_capture(),
            history_max_items: default_history_max_items(),
            pin_default_opacity: default_pin_default_opacity(),
            scroll_frame_delay_ms: default_scroll_frame_delay_ms(),
            scroll_max_frames: default_scroll_max_frames(),
            theme: ThemeMode::System,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionHotkeyStatus {
    pub action: HotkeyAction,
    pub shortcut: String,
    pub registered: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateSettingsResponse {
    pub settings: AppSettings,
    pub hotkey_statuses: Vec<ActionHotkeyStatus>,
    pub warning: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LifecycleStatusDto {
    pub tray_created: bool,
    pub hotkey_registered: bool,
    pub hotkey_error: Option<String>,
    pub shutting_down: bool,
    pub cleaned_up: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinWindowInfo {
    pub pin_id: String,
    pub label: String,
    pub bounds: RectI32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinHwndAttributes {
    pub hwnd: isize,
    pub is_topmost: bool,
    pub has_caption: bool,
    pub is_visible: bool,
    pub rect: RectI32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StitchConfig {
    pub min_shift: u32,
    pub min_overlap: u32,
    pub top_static_max: u32,
    pub bottom_static_max: u32,
    pub scrollbar_margin: u32,
    pub max_mad: f32,
    pub min_ncc: f32,
}

impl Default for StitchConfig {
    fn default() -> Self {
        Self {
            min_shift: 16,
            min_overlap: 32,
            top_static_max: 120,
            bottom_static_max: 120,
            scrollbar_margin: 32,
            max_mad: 10.0,
            min_ncc: 0.90,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StitchResult {
    pub width: u32,
    pub height: u32,
    pub frame_shifts: Vec<u32>,
    pub detected_top_static: u32,
    pub detected_bottom_static: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrollCaptureStatus {
    pub active: bool,
    pub frames_captured: u32,
    pub stitched_width: Option<u32>,
    pub stitched_height: Option<u32>,
    pub preview_data_url: Option<String>,
    pub finished: bool,
    pub error: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SnipletError {
    #[error("Sniplet is already running")]
    AlreadyRunning,
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("capture failed: {0}")]
    CaptureFailed(String),
    #[error("clipboard error: {0}")]
    ClipboardError(String),
    #[error("encode error: {0}")]
    EncodeError(String),
    #[error("decode error: {0}")]
    DecodeError(String),
    #[error("I/O error: {0}")]
    IoError(#[from] std::io::Error),
    #[error("window error: {0}")]
    WindowError(String),
    #[error("scroll stitch failed: {0}")]
    StitchFailed(String),
    #[error("lifecycle error: {0}")]
    LifecycleError(String),
    #[error("Win32 error: {0}")]
    Win32Error(String),
    #[error("operation cancelled: {0}")]
    Cancelled(String),
    #[error("not implemented")]
    NotImplemented,
}

impl SnipletError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::AlreadyRunning => "already_running",
            Self::InvalidArgument(_) => "invalid_argument",
            Self::NotFound(_) => "not_found",
            Self::CaptureFailed(_) => "capture_failed",
            Self::ClipboardError(_) => "clipboard_error",
            Self::EncodeError(_) => "encode_error",
            Self::DecodeError(_) => "decode_error",
            Self::IoError(_) => "io_error",
            Self::WindowError(_) => "window_error",
            Self::StitchFailed(_) => "stitch_failed",
            Self::LifecycleError(_) => "lifecycle_error",
            Self::Win32Error(_) => "win32_error",
            Self::Cancelled(_) => "cancelled",
            Self::NotImplemented => "not_implemented",
        }
    }
}

impl Serialize for SnipletError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut st = serializer.serialize_struct("SnipletError", 2)?;
        st.serialize_field("code", self.code())?;
        st.serialize_field("message", &self.to_string())?;
        st.end()
    }
}

impl From<tauri::Error> for SnipletError {
    fn from(err: tauri::Error) -> Self {
        Self::WindowError(err.to_string())
    }
}

impl From<serde_json::Error> for SnipletError {
    fn from(err: serde_json::Error) -> Self {
        Self::DecodeError(err.to_string())
    }
}
