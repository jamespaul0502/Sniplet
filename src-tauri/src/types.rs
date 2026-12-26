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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub rect: RectI32,
    pub z_order: usize,
    pub pid: u32,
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
    },
    Text {
        x: i32,
        y: i32,
        text: String,
        color: [u8; 4],
        font_size: u32,
    },
    Mosaic {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        block_size: u32,
    },
    Blur {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        radius: u32,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeySpec {
    pub modifiers: u32,
    pub vk: u32,
}

impl Default for HotkeySpec {
    fn default() -> Self {
        // MOD_CONTROL (0x0002) | MOD_SHIFT (0x0004) | MOD_NOREPEAT (0x4000), VK 'A' (0x41)
        Self {
            modifiers: 0x0002 | 0x0004 | 0x4000,
            vk: 0x41,
        }
    }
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
