use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Position, Size, State, WebviewUrl,
    WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
};

use crate::annotate;
use crate::capture;
use crate::history::HistoryStore;
use crate::lifecycle::AppLifecycleState;
use crate::pin::{self, PinManager};
use crate::scroll::ScrollCaptureManager;
use crate::types::{
    AnnotationOp, CaptureSessionPayload, CaptureSourceKind, HistoryEntryMeta, ImageFormat,
    LifecycleStatusDto, PinWindowInfo, RectI32, RgbaImageData, ScrollCaptureStatus, SnipletError,
    StitchConfig, WindowInfo,
};

#[derive(Debug, Clone)]
pub struct ActiveCaptureSession {
    pub session_id: String,
    pub image: RgbaImageData,
    pub virtual_bounds: RectI32,
    pub source: CaptureSourceKind,
    pub windows: Vec<WindowInfo>,
    pub initial_crop: Option<RectI32>,
    pub recorded: bool,
}

#[derive(Debug, Clone)]
pub struct LastStitchedResult {
    pub image: RgbaImageData,
    pub recorded: bool,
}

#[derive(Clone)]
pub struct AppState {
    pub lifecycle: Arc<AppLifecycleState>,
    pub history: Arc<HistoryStore>,
    pub pins: Arc<PinManager>,
    pub scroll: Arc<ScrollCaptureManager>,
    pub active_session: Arc<Mutex<Option<ActiveCaptureSession>>>,
    pub last_stitched: Arc<Mutex<Option<LastStitchedResult>>>,
}

impl AppState {
    pub fn new(lifecycle: Arc<AppLifecycleState>) -> Result<Self, SnipletError> {
        let history_dir = default_history_dir();
        let history = Arc::new(HistoryStore::new(history_dir)?);
        Ok(Self {
            lifecycle,
            history,
            pins: Arc::new(PinManager::new()),
            scroll: Arc::new(ScrollCaptureManager::new()),
            active_session: Arc::new(Mutex::new(None)),
            last_stitched: Arc::new(Mutex::new(None)),
        })
    }
}

pub fn default_history_dir() -> PathBuf {
    dirs::data_local_dir()
        .map(|p| p.join("Sniplet").join("history"))
        .unwrap_or_else(|| std::env::temp_dir().join("sniplet-history"))
}

fn to_session_payload(session: &ActiveCaptureSession) -> Result<CaptureSessionPayload, SnipletError> {
    let image_data_url = capture::encode_png_data_url(&session.image)?;
    Ok(CaptureSessionPayload {
        session_id: session.session_id.clone(),
        virtual_bounds: session.virtual_bounds,
        width: session.image.width,
        height: session.image.height,
        image_data_url,
        windows: session.windows.clone(),
        initial_crop: session.initial_crop,
    })
}

fn hide_overlay_if_open(app: &AppHandle) -> bool {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let was_visible = overlay.is_visible().unwrap_or(false);
        let _ = overlay.hide();
        return was_visible;
    }
    false
}

fn show_overlay_if_open(app: &AppHandle) {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let _ = overlay.show();
        let _ = overlay.set_focus();
    }
}

pub fn open_overlay_window(
    app: &AppHandle,
    bounds: RectI32,
    mode_query: Option<&str>,
) -> Result<(), SnipletError> {
    let url_str = match mode_query {
        Some(q) if !q.is_empty() => format!("overlay.html?mode={q}"),
        _ => "overlay.html".to_string(),
    };

    let width = bounds.width.max(1);
    let height = bounds.height.max(1);

    if let Some(window) = app.get_webview_window("overlay") {
        let _ = window.hide();
        window.set_position(Position::Physical(PhysicalPosition::new(bounds.x, bounds.y)))?;
        window.set_size(Size::Physical(PhysicalSize::new(width, height)))?;
        let target_js = format!(
            "window.location.replace({});",
            serde_json::to_string(&url_str)?
        );
        window.eval(&target_js)?;
        std::thread::sleep(Duration::from_millis(35));
        if let Ok(hwnd) = window.hwnd() {
            unsafe {
                let _ = SetWindowPos(
                    HWND(hwnd.0 as *mut c_void),
                    Some(HWND_TOPMOST),
                    bounds.x,
                    bounds.y,
                    width as i32,
                    height as i32,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }

    let window = WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App(url_str.into()))
        .title("Sniplet Overlay")
        .visible(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .build()?;

    window.set_position(Position::Physical(PhysicalPosition::new(bounds.x, bounds.y)))?;
    window.set_size(Size::Physical(PhysicalSize::new(width, height)))?;
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let _ = SetWindowPos(
                HWND(hwnd.0 as *mut c_void),
                Some(HWND_TOPMOST),
                bounds.x,
                bounds.y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
    window.show()?;
    window.set_focus()?;
    Ok(())
}

fn compute_scroll_hud_bounds(region: RectI32) -> RectI32 {
    let mut screen = capture::virtual_screen_rect().unwrap_or(RectI32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    });
    if screen.width == 0 || screen.height == 0 {
        screen = RectI32 {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
    }

    let hud_w: u32 = 560.min(screen.width.saturating_sub(16).max(320));
    let hud_h: u32 = 240.min(screen.height.saturating_sub(16).max(160));

    let screen_right = screen.x + screen.width as i32;
    let screen_bottom = screen.y + screen.height as i32;

    let preferred_x = (region.x + (region.width as i32 - hud_w as i32) / 2)
        .max(screen.x + 8)
        .min((screen_right - hud_w as i32 - 8).max(screen.x));

    let below_y = region.y + region.height as i32 + 10;
    let above_y = region.y - hud_h as i32 - 10;

    let chosen_y = if below_y + hud_h as i32 <= screen_bottom - 8 {
        below_y
    } else if above_y >= screen.y + 8 {
        above_y
    } else {
        // Region spans nearly the full screen height: place compact HUD in bottom-right away from center.
        (screen_bottom - hud_h as i32 - 16).max(screen.y + 8)
    };

    let chosen_x = if chosen_y >= region.y && chosen_y < region.y + region.height as i32 {
        // Ensure HUD doesn't cover the center point where SetCursorPos + SendInput wheel lands.
        let center_x = region.x + (region.width as i32) / 2;
        if preferred_x <= center_x && preferred_x + hud_w as i32 >= center_x {
            let right_try = center_x + 40;
            if right_try + hud_w as i32 <= screen_right - 8 {
                right_try
            } else {
                (center_x - hud_w as i32 - 40).max(screen.x + 8)
            }
        } else {
            preferred_x
        }
    } else {
        preferred_x
    };

    RectI32 {
        x: chosen_x,
        y: chosen_y,
        width: hud_w,
        height: hud_h,
    }
}

pub fn open_scroll_hud(app: &AppHandle, region: Option<RectI32>) -> Result<(), SnipletError> {
    let bounds = match region {
        Some(r) => compute_scroll_hud_bounds(r),
        None => RectI32 {
            x: 120,
            y: 120,
            width: 560,
            height: 280,
        },
    };

    let url_str = match region {
        Some(r) => format!(
            "scroll.html?x={}&y={}&w={}&h={}",
            r.x, r.y, r.width, r.height
        ),
        None => "scroll.html".to_string(),
    };

    if let Some(window) = app.get_webview_window("scroll") {
        let _ = window.hide();
        window.set_position(Position::Physical(PhysicalPosition::new(bounds.x, bounds.y)))?;
        window.set_size(Size::Physical(PhysicalSize::new(
            bounds.width,
            bounds.height,
        )))?;
        window.set_ignore_cursor_events(false)?;
        let target_js = format!(
            "window.location.replace({});",
            serde_json::to_string(&url_str)?
        );
        window.eval(&target_js)?;
        std::thread::sleep(Duration::from_millis(35));
        if let Ok(hwnd) = window.hwnd() {
            unsafe {
                let _ = SetWindowPos(
                    HWND(hwnd.0 as *mut c_void),
                    Some(HWND_TOPMOST),
                    bounds.x,
                    bounds.y,
                    bounds.width as i32,
                    bounds.height as i32,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }

    let window = WebviewWindowBuilder::new(app, "scroll", WebviewUrl::App(url_str.into()))
        .title("Sniplet Scroll Capture")
        .visible(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(true)
        .build()?;

    window.set_position(Position::Physical(PhysicalPosition::new(bounds.x, bounds.y)))?;
    window.set_size(Size::Physical(PhysicalSize::new(
        bounds.width,
        bounds.height,
    )))?;
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let _ = SetWindowPos(
                HWND(hwnd.0 as *mut c_void),
                Some(HWND_TOPMOST),
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
    window.show()?;
    window.set_focus()?;
    Ok(())
}

pub fn create_capture_session_internal(
    app: &AppHandle,
    state: &AppState,
    mode: CaptureSourceKind,
) -> Result<CaptureSessionPayload, SnipletError> {
    capture::ensure_per_monitor_v2_dpi();

    let hid_overlay = hide_overlay_if_open(app);
    if hid_overlay {
        std::thread::sleep(Duration::from_millis(60));
    }

    let (virtual_bounds, image) = capture::capture_fullscreen()?;
    let windows = match mode {
        CaptureSourceKind::Region | CaptureSourceKind::Window | CaptureSourceKind::Scroll => {
            capture::enumerate_windows(Some(std::process::id()))
        }
        CaptureSourceKind::Fullscreen => Vec::new(),
    };

    let initial_crop = match mode {
        CaptureSourceKind::Fullscreen => Some(RectI32 {
            x: 0,
            y: 0,
            width: image.width,
            height: image.height,
        }),
        _ => None,
    };

    let session = ActiveCaptureSession {
        session_id: uuid::Uuid::new_v4().to_string(),
        image,
        virtual_bounds,
        source: mode,
        windows,
        initial_crop,
        recorded: false,
    };

    let payload = to_session_payload(&session)?;
    *state.active_session.lock() = Some(session);
    Ok(payload)
}

pub fn trigger_capture_and_open_overlay(
    app: &AppHandle,
    mode: CaptureSourceKind,
    mode_query: Option<&str>,
) -> Result<(), SnipletError> {
    let state = app.state::<AppState>();
    let payload = create_capture_session_internal(app, &state, mode)?;
    open_overlay_window(app, payload.virtual_bounds, mode_query)
}

fn render_session_image(
    state: &AppState,
    session_id: &str,
    crop_rect: RectI32,
    ops: &[AnnotationOp],
) -> Result<(RgbaImageData, CaptureSourceKind, RectI32), SnipletError> {
    let (base_img, source, virtual_bounds) = {
        let guard = state.active_session.lock();
        let session = guard.as_ref().ok_or_else(|| {
            SnipletError::NotFound("no active capture session".into())
        })?;
        if session.session_id != session_id {
            return Err(SnipletError::NotFound(format!(
                "capture session '{session_id}' is no longer active"
            )));
        }
        (
            session.image.clone(),
            session.source,
            session.virtual_bounds,
        )
    };

    let cropped = capture::crop_rgba(&base_img, crop_rect)?;
    let rasterized = annotate::rasterize(&cropped, ops);
    Ok((rasterized, source, virtual_bounds))
}

fn record_session_once(
    state: &AppState,
    session_id: &str,
    img: &RgbaImageData,
    source: CaptureSourceKind,
) -> Result<(), SnipletError> {
    let should_record = {
        let mut guard = state.active_session.lock();
        if let Some(ref mut session) = *guard {
            if session.session_id == session_id && !session.recorded {
                session.recorded = true;
                true
            } else {
                false
            }
        } else {
            false
        }
    };
    if should_record {
        state.history.record(img, source)?;
    }
    Ok(())
}

fn format_extension_and_filter(format: ImageFormat) -> (&'static str, &'static str) {
    match format {
        ImageFormat::Png => ("png", "PNG Image"),
        ImageFormat::Jpeg => ("jpg", "JPEG Image"),
        ImageFormat::Bmp => ("bmp", "BMP Image"),
    }
}

async fn pick_save_path(
    app: &AppHandle,
    format: ImageFormat,
    default_name: &str,
) -> Result<Option<PathBuf>, SnipletError> {
    let (ext, filter_name) = format_extension_and_filter(format);
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter(filter_name, &[ext])
        .set_file_name(format!("{default_name}.{ext}"))
        .save_file(move |file_path| {
            let _ = tx.send(file_path);
        });

    match rx.await {
        Ok(Some(fp)) => {
            let pb = fp.into_path().map_err(|e| {
                SnipletError::IoError(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!("invalid dialog file path: {e}"),
                ))
            })?;
            Ok(Some(pb))
        }
        Ok(None) => Ok(None),
        Err(_) => Err(SnipletError::Cancelled("save dialog failed".into())),
    }
}

#[tauri::command]
pub async fn start_capture_session(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: CaptureSourceKind,
) -> Result<CaptureSessionPayload, SnipletError> {
    create_capture_session_internal(&app, &state, mode)
}

#[tauri::command]
pub async fn get_active_capture_session(
    state: State<'_, AppState>,
) -> Result<Option<CaptureSessionPayload>, SnipletError> {
    let guard = state.active_session.lock();
    match &*guard {
        Some(session) => Ok(Some(to_session_payload(session)?)),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn capture_region_now(rect: RectI32) -> Result<String, SnipletError> {
    capture::ensure_per_monitor_v2_dpi();
    let img = capture::capture_region(rect)?;
    capture::encode_png_data_url(&img)
}

#[tauri::command]
pub async fn enumerate_windows_cmd() -> Result<Vec<WindowInfo>, SnipletError> {
    capture::ensure_per_monitor_v2_dpi();
    Ok(capture::enumerate_windows(Some(std::process::id())))
}

#[tauri::command]
pub async fn capture_window_cmd(hwnd: isize) -> Result<String, SnipletError> {
    capture::ensure_per_monitor_v2_dpi();
    let img = capture::capture_window(hwnd)?;
    capture::encode_png_data_url(&img)
}

#[tauri::command]
pub async fn export_annotated_image(
    state: State<'_, AppState>,
    session_id: String,
    crop_rect: RectI32,
    ops: Vec<AnnotationOp>,
) -> Result<String, SnipletError> {
    let (img, _, _) = render_session_image(&state, &session_id, crop_rect, &ops)?;
    capture::encode_png_data_url(&img)
}

#[tauri::command]
pub async fn save_image_dialog_or_path(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    crop_rect: RectI32,
    ops: Vec<AnnotationOp>,
    path: Option<String>,
    format: ImageFormat,
) -> Result<String, SnipletError> {
    let (img, source, _) = render_session_image(&state, &session_id, crop_rect, &ops)?;

    let target_path = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ => {
            let was_overlay_visible = hide_overlay_if_open(&app);
            let picked = pick_save_path(&app, format, "sniplet-capture").await?;
            match picked {
                Some(p) => p,
                None => {
                    if was_overlay_visible {
                        show_overlay_if_open(&app);
                    }
                    return Err(SnipletError::Cancelled("save cancelled".into()));
                }
            }
        }
    };

    capture::save_image(&img, &target_path, format)?;
    record_session_once(&state, &session_id, &img, source)?;
    let _ = hide_overlay_if_open(&app);
    Ok(target_path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn copy_annotated_to_clipboard(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    crop_rect: RectI32,
    ops: Vec<AnnotationOp>,
) -> Result<(), SnipletError> {
    let (img, source, _) = render_session_image(&state, &session_id, crop_rect, &ops)?;
    capture::copy_image_to_clipboard(&img)?;
    record_session_once(&state, &session_id, &img, source)?;
    let _ = hide_overlay_if_open(&app);
    Ok(())
}

#[tauri::command]
pub async fn read_clipboard_image_data_url() -> Result<String, SnipletError> {
    let img = capture::read_image_from_clipboard()?;
    capture::encode_png_data_url(&img)
}

#[tauri::command]
pub async fn pin_annotated_image(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    crop_rect: RectI32,
    ops: Vec<AnnotationOp>,
    screen_pos: Option<RectI32>,
) -> Result<PinWindowInfo, SnipletError> {
    let (img, source, virtual_bounds) = render_session_image(&state, &session_id, crop_rect, &ops)?;

    let bounds = match screen_pos {
        Some(pos) if pos.width > 0 && pos.height > 0 => pos,
        Some(pos) => RectI32 {
            x: pos.x,
            y: pos.y,
            width: img.width,
            height: img.height,
        },
        None => RectI32 {
            x: virtual_bounds.x + crop_rect.x,
            y: virtual_bounds.y + crop_rect.y,
            width: img.width,
            height: img.height,
        },
    };

    let info = pin::create_pin_window(&app, &state.pins, img.clone(), bounds)?;
    record_session_once(&state, &session_id, &img, source)?;
    let _ = hide_overlay_if_open(&app);
    Ok(info)
}

#[tauri::command]
pub fn get_pin_data(state: State<'_, AppState>, pin_id: String) -> Result<String, SnipletError> {
    pin::get_pin_data_url(&state.pins, &pin_id)
}

#[tauri::command]
pub fn move_pin_window(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
    x: i32,
    y: i32,
) -> Result<(), SnipletError> {
    pin::move_pin_window(&app, &state.pins, &pin_id, x, y)
}

#[tauri::command]
pub fn resize_pin_window(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
    width: u32,
    height: u32,
) -> Result<(), SnipletError> {
    pin::resize_pin_window(&app, &state.pins, &pin_id, width, height)
}

#[tauri::command]
pub fn close_pin_window(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
) -> Result<(), SnipletError> {
    pin::close_pin_window(&app, &state.pins, &pin_id)
}

#[tauri::command]
pub fn copy_pin_image(state: State<'_, AppState>, pin_id: String) -> Result<(), SnipletError> {
    let img = state.pins.get_image(&pin_id)?;
    capture::copy_image_to_clipboard(&img)
}

#[tauri::command]
pub async fn save_pin_image(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
    path: Option<String>,
    format: ImageFormat,
) -> Result<String, SnipletError> {
    let img = state.pins.get_image(&pin_id)?;
    let target_path = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ => pick_save_path(&app, format, "sniplet-pin")
            .await?
            .ok_or_else(|| SnipletError::Cancelled("save cancelled".into()))?,
    };
    capture::save_image(&img, &target_path, format)?;
    Ok(target_path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn start_scroll_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    region: RectI32,
) -> Result<(), SnipletError> {
    capture::ensure_per_monitor_v2_dpi();
    let _ = hide_overlay_if_open(&app);
    *state.last_stitched.lock() = None;
    open_scroll_hud(&app, Some(region))?;
    // Allow brief time for overlay hide & HUD placement before capturing first frame.
    std::thread::sleep(Duration::from_millis(80));
    state.scroll.start(region, StitchConfig::default())
}

#[tauri::command]
pub async fn stop_scroll_capture(state: State<'_, AppState>) -> Result<ScrollCaptureStatus, SnipletError> {
    let (stitched_img, stitch_res) = state.scroll.stop()?;
    let preview_data_url = capture::encode_png_data_url(&stitched_img).ok();
    let frames_captured = (stitch_res.frame_shifts.len() as u32).saturating_add(1);
    *state.last_stitched.lock() = Some(LastStitchedResult {
        image: stitched_img,
        recorded: false,
    });
    Ok(ScrollCaptureStatus {
        active: false,
        frames_captured,
        stitched_width: Some(stitch_res.width),
        stitched_height: Some(stitch_res.height),
        preview_data_url,
        finished: true,
        error: None,
    })
}

#[tauri::command]
pub fn get_scroll_capture_status(state: State<'_, AppState>) -> Result<ScrollCaptureStatus, SnipletError> {
    let mut status = state.scroll.status();
    if status.finished && status.preview_data_url.is_none() {
        if let Some(ref stitched) = *state.last_stitched.lock() {
            status.stitched_width = Some(stitched.image.width);
            status.stitched_height = Some(stitched.image.height);
            status.preview_data_url = capture::encode_png_data_url(&stitched.image).ok();
        }
    }
    Ok(status)
}

#[tauri::command]
pub async fn export_scroll_result(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
    path: Option<String>,
    format: Option<ImageFormat>,
) -> Result<Option<String>, SnipletError> {
    let has_cached = state.last_stitched.lock().is_some();
    if !has_cached {
        let status = state.scroll.status();
        if status.active || status.finished {
            let (stitched_img, _) = state.scroll.stop()?;
            *state.last_stitched.lock() = Some(LastStitchedResult {
                image: stitched_img,
                recorded: false,
            });
        }
    }

    let img = {
        let guard = state.last_stitched.lock();
        guard
            .as_ref()
            .map(|r| r.image.clone())
            .ok_or_else(|| SnipletError::NotFound("no stitched scroll result available".into()))?
    };

    let record_scroll_once = || -> Result<(), SnipletError> {
        let should_record = {
            let mut guard = state.last_stitched.lock();
            if let Some(ref mut r) = *guard {
                if !r.recorded {
                    r.recorded = true;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if should_record {
            state.history.record(&img, CaptureSourceKind::Scroll)?;
        }
        Ok(())
    };

    match action.as_str() {
        "copy" => {
            capture::copy_image_to_clipboard(&img)?;
            record_scroll_once()?;
            Ok(None)
        }
        "save" => {
            let fmt = format.unwrap_or(ImageFormat::Png);
            let target_path = match path {
                Some(p) if !p.trim().is_empty() => PathBuf::from(p),
                _ => pick_save_path(&app, fmt, "sniplet-scroll")
                    .await?
                    .ok_or_else(|| SnipletError::Cancelled("save cancelled".into()))?,
            };
            capture::save_image(&img, &target_path, fmt)?;
            record_scroll_once()?;
            Ok(Some(target_path.to_string_lossy().into_owned()))
        }
        "pin" => {
            let w = img.width.min(900).max(120);
            let h = ((img.height as f64) * (w as f64 / img.width.max(1) as f64))
                .round()
                .max(80.0)
                .min(720.0) as u32;
            let bounds = RectI32 {
                x: 120,
                y: 120,
                width: w,
                height: h,
            };
            let info = pin::create_pin_window(&app, &state.pins, img.clone(), bounds)?;
            record_scroll_once()?;
            Ok(Some(info.pin_id))
        }
        other => Err(SnipletError::InvalidArgument(format!(
            "unsupported scroll export action '{other}'"
        ))),
    }
}

#[tauri::command]
pub fn list_history(state: State<'_, AppState>) -> Result<Vec<HistoryEntryMeta>, SnipletError> {
    Ok(state.history.list())
}

#[tauri::command]
pub async fn get_history_image_data_url(
    state: State<'_, AppState>,
    id: String,
) -> Result<String, SnipletError> {
    let img = state.history.get_image(&id)?;
    capture::encode_png_data_url(&img)
}

#[tauri::command]
pub fn copy_history_item(state: State<'_, AppState>, id: String) -> Result<(), SnipletError> {
    let img = state.history.get_image(&id)?;
    capture::copy_image_to_clipboard(&img)
}

#[tauri::command]
pub async fn save_history_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    path: Option<String>,
    format: ImageFormat,
) -> Result<String, SnipletError> {
    let img = state.history.get_image(&id)?;
    let target_path = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ => pick_save_path(&app, format, &format!("sniplet-{}", &id[..id.len().min(8)]))
            .await?
            .ok_or_else(|| SnipletError::Cancelled("save cancelled".into()))?,
    };
    capture::save_image(&img, &target_path, format)?;
    Ok(target_path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn pin_history_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<PinWindowInfo, SnipletError> {
    let img = state.history.get_image(&id)?;
    let bounds = RectI32 {
        x: 160,
        y: 120,
        width: img.width.max(40),
        height: img.height.max(40),
    };
    pin::create_pin_window(&app, &state.pins, img, bounds)
}

#[tauri::command]
pub async fn open_history_for_annotation(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<CaptureSessionPayload, SnipletError> {
    capture::ensure_per_monitor_v2_dpi();
    let img = state.history.get_image(&id)?;
    let screen_bounds = capture::virtual_screen_rect().unwrap_or(RectI32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    });

    let full_rect = RectI32 {
        x: 0,
        y: 0,
        width: img.width,
        height: img.height,
    };

    let virtual_bounds = RectI32 {
        x: screen_bounds.x + ((screen_bounds.width as i32 - img.width as i32) / 2).max(0),
        y: screen_bounds.y + ((screen_bounds.height as i32 - img.height as i32) / 2).max(0),
        width: img.width,
        height: img.height,
    };

    let session = ActiveCaptureSession {
        session_id: uuid::Uuid::new_v4().to_string(),
        image: img,
        virtual_bounds,
        source: CaptureSourceKind::Region,
        windows: Vec::new(),
        initial_crop: Some(full_rect),
        recorded: false,
    };

    let payload = to_session_payload(&session)?;
    *state.active_session.lock() = Some(session);

    open_overlay_window(&app, screen_bounds, Some("annotate"))?;
    Ok(payload)
}

#[tauri::command]
pub fn delete_history_item(state: State<'_, AppState>, id: String) -> Result<(), SnipletError> {
    state.history.delete(&id)
}

#[tauri::command]
pub async fn open_scroll_capture_mode(app: AppHandle) -> Result<(), SnipletError> {
    trigger_capture_and_open_overlay(&app, CaptureSourceKind::Scroll, Some("scroll"))
}

#[tauri::command]
pub async fn trigger_region_capture_cmd(app: AppHandle) -> Result<(), SnipletError> {
    trigger_capture_and_open_overlay(&app, CaptureSourceKind::Region, None)
}

#[tauri::command]
pub async fn trigger_fullscreen_capture_cmd(app: AppHandle) -> Result<(), SnipletError> {
    trigger_capture_and_open_overlay(&app, CaptureSourceKind::Fullscreen, Some("annotate"))
}

#[tauri::command]
pub fn hide_overlay_cmd(app: AppHandle) -> Result<(), SnipletError> {
    let _ = hide_overlay_if_open(&app);
    Ok(())
}

#[tauri::command]
pub fn close_scroll_hud_cmd(app: AppHandle) -> Result<(), SnipletError> {
    if let Some(w) = app.get_webview_window("scroll") {
        let _ = w.hide();
    }
    Ok(())
}

#[tauri::command]
pub fn get_lifecycle_state(state: State<'_, AppState>) -> Result<LifecycleStatusDto, SnipletError> {
    Ok(state.lifecycle.status_dto())
}

#[tauri::command]
pub async fn exit_app(app: AppHandle, state: State<'_, AppState>) -> Result<(), SnipletError> {
    let _ = pin::close_all_pins(&app, &state.pins);
    state.lifecycle.cleanup(Some(&app));
    app.exit(0);
    Ok(())
}
