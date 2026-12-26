use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use parking_lot::Mutex;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Position, Size, State, WebviewUrl,
    WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmSetWindowAttribute, DWMWCP_ROUND, DWMWA_TRANSITIONS_FORCEDISABLED,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetForegroundWindow, SetWindowDisplayAffinity, SetWindowPos, ShowWindow, HWND_NOTOPMOST,
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
    WDA_EXCLUDEFROMCAPTURE,
};

use crate::annotate;
use crate::capture;
use crate::history::HistoryStore;
use crate::lifecycle::AppLifecycleState;
use crate::pin::{self, PinManager};
use crate::scroll::ScrollCaptureManager;
use crate::settings::{
    self, parse_shortcuts_bindings, SettingsStore, StartupManager,
};
use crate::types::{
    default_history_dir_path, AnnotationOp, AppSettings, CaptureSessionPayload, CaptureSourceKind,
    HistoryEntryMeta, ImageFormat, LifecycleStatusDto, MonitorInfo, PinWindowInfo, RectI32,
    RgbaImageData, ScrollCaptureStatus, SnipletError, UpdateSettingsResponse, WindowInfo,
};

#[derive(Debug, Clone)]
pub struct ActiveCaptureSession {
    pub session_id: String,
    pub image: RgbaImageData,
    pub virtual_bounds: RectI32,
    pub source: CaptureSourceKind,
    pub windows: Vec<WindowInfo>,
    pub initial_crop: Option<RectI32>,
    pub is_history: bool,
    pub monitors: Vec<MonitorInfo>,
    pub cursor_pos: Option<[i32; 2]>,
    pub cursor_monitor_index: Option<usize>,
    pub recorded: bool,
    pub cached_data_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LastStitchedResult {
    pub image: RgbaImageData,
    pub frames_captured: u32,
    pub recorded: bool,
    pub recorded_entry_id: Option<String>,
}

#[derive(Clone)]
pub struct AppState {
    pub lifecycle: Arc<AppLifecycleState>,
    pub settings: Arc<SettingsStore>,
    pub history: Arc<HistoryStore>,
    pub pins: Arc<PinManager>,
    pub scroll: Arc<ScrollCaptureManager>,
    pub active_session: Arc<Mutex<Option<ActiveCaptureSession>>>,
    pub last_stitched: Arc<Mutex<Option<LastStitchedResult>>>,
    pub capture_in_flight: Arc<Mutex<()>>,
    pub overlay_ready: Arc<AtomicBool>,
    pub overlay_bounds: Arc<Mutex<Option<RectI32>>>,
    pub scroll_hud_ready: Arc<AtomicBool>,
}

impl AppState {
    pub fn new(lifecycle: Arc<AppLifecycleState>) -> Result<Self, SnipletError> {
        let settings_store = Arc::new(SettingsStore::new(SettingsStore::default_path())?);
        let initial_settings = settings_store.get();
        let history_dir = PathBuf::from(&initial_settings.history_dir);
        let history = Arc::new(HistoryStore::new(history_dir)?);
        let _ = history.set_max_items(initial_settings.history_max_items as usize);

        let scroll = Arc::new(ScrollCaptureManager::new());
        lifecycle.set_scroll_manager(Arc::clone(&scroll));

        Ok(Self {
            lifecycle,
            settings: settings_store,
            history,
            pins: Arc::new(PinManager::new()),
            scroll,
            active_session: Arc::new(Mutex::new(None)),
            last_stitched: Arc::new(Mutex::new(None)),
            capture_in_flight: Arc::new(Mutex::new(())),
            overlay_ready: Arc::new(AtomicBool::new(false)),
            overlay_bounds: Arc::new(Mutex::new(None)),
            scroll_hud_ready: Arc::new(AtomicBool::new(false)),
        })
    }
}

pub fn default_history_dir() -> PathBuf {
    default_history_dir_path()
}

struct TopmostRestorer {
    hwnd: isize,
}

impl TopmostRestorer {
    fn lower(hwnd: isize) -> Option<Self> {
        if hwnd == 0 {
            return None;
        }
        unsafe {
            let _ = SetWindowPos(
                HWND(hwnd as *mut c_void),
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        Some(Self { hwnd })
    }
}

impl Drop for TopmostRestorer {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            unsafe {
                let _ = SetWindowPos(
                    HWND(self.hwnd as *mut c_void),
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

pub(crate) fn apply_win11_rounded_corners_hwnd(raw_hwnd: isize) {
    if raw_hwnd == 0 {
        return;
    }
    let preference: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            HWND(raw_hwnd as *mut c_void),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const DWM_WINDOW_CORNER_PREFERENCE as *const c_void,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
    }
}

pub(crate) fn apply_win11_rounded_corners(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        apply_win11_rounded_corners_hwnd(hwnd.0 as isize);
    }
}

pub(crate) fn set_dwm_transitions_disabled(window: &tauri::WebviewWindow, disabled: bool) {
    if let Ok(hwnd) = window.hwnd() {
        let val: i32 = if disabled { 1 } else { 0 };
        unsafe {
            let _ = DwmSetWindowAttribute(
                HWND(hwnd.0 as *mut c_void),
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &val as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

pub(crate) fn show_main_window_clean(window: &tauri::WebviewWindow) {
    set_dwm_transitions_disabled(window, false);
    let _ = window.unminimize();
    let _ = window.show();
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let _ = SetForegroundWindow(HWND(hwnd.0 as *mut c_void));
        }
    }
    let _ = window.set_focus();
}

fn exclude_window_from_capture(window: &tauri::WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let _ = SetWindowDisplayAffinity(
                HWND(hwnd.0 as *mut c_void),
                WDA_EXCLUDEFROMCAPTURE,
            );
        }
    }
}

fn build_session_payload_from_parts(
    session_id: String,
    virtual_bounds: RectI32,
    width: u32,
    height: u32,
    image_data_url: String,
    windows: Vec<WindowInfo>,
    initial_crop: Option<RectI32>,
    is_history: bool,
    monitors: Vec<MonitorInfo>,
    cursor_pos: Option<[i32; 2]>,
    cursor_monitor_index: Option<usize>,
) -> CaptureSessionPayload {
    CaptureSessionPayload {
        session_id,
        virtual_bounds,
        width,
        height,
        image_data_url,
        windows,
        initial_crop,
        is_history,
        monitors,
        cursor_pos,
        cursor_monitor_index,
    }
}

fn encode_and_get_active_payload(
    state: &AppState,
    expected_session_id: Option<&str>,
) -> Result<Option<CaptureSessionPayload>, SnipletError> {
    enum SessionExtract {
        Empty,
        Cached(CaptureSessionPayload),
        NeedsEncode {
            session_id: String,
            image: RgbaImageData,
            virtual_bounds: RectI32,
            windows: Vec<WindowInfo>,
            initial_crop: Option<RectI32>,
            is_history: bool,
            monitors: Vec<MonitorInfo>,
            cursor_pos: Option<[i32; 2]>,
            cursor_monitor_index: Option<usize>,
        },
    }

    let extracted = {
        let guard = state.active_session.lock();
        match &*guard {
            None => SessionExtract::Empty,
            Some(s) => {
                if let Some(exp) = expected_session_id {
                    if s.session_id != exp {
                        return Err(SnipletError::NotFound(format!(
                            "capture session '{exp}' is no longer active"
                        )));
                    }
                }
                if let Some(ref cached) = s.cached_data_url {
                    SessionExtract::Cached(build_session_payload_from_parts(
                        s.session_id.clone(),
                        s.virtual_bounds,
                        s.image.width,
                        s.image.height,
                        cached.clone(),
                        s.windows.clone(),
                        s.initial_crop,
                        s.is_history,
                        s.monitors.clone(),
                        s.cursor_pos,
                        s.cursor_monitor_index,
                    ))
                } else {
                    SessionExtract::NeedsEncode {
                        session_id: s.session_id.clone(),
                        image: s.image.clone(),
                        virtual_bounds: s.virtual_bounds,
                        windows: s.windows.clone(),
                        initial_crop: s.initial_crop,
                        is_history: s.is_history,
                        monitors: s.monitors.clone(),
                        cursor_pos: s.cursor_pos,
                        cursor_monitor_index: s.cursor_monitor_index,
                    }
                }
            }
        }
    };

    match extracted {
        SessionExtract::Empty => Ok(None),
        SessionExtract::Cached(payload) => Ok(Some(payload)),
        SessionExtract::NeedsEncode {
            session_id,
            image,
            virtual_bounds,
            windows,
            initial_crop,
            is_history,
            monitors,
            cursor_pos,
            cursor_monitor_index,
        } => {
            let width = image.width;
            let height = image.height;
            let data_url = capture::encode_png_data_url_fast(&image)?;

            {
                let mut guard = state.active_session.lock();
                if let Some(ref mut s) = *guard {
                    if s.session_id == session_id && s.cached_data_url.is_none() {
                        s.cached_data_url = Some(data_url.clone());
                    }
                }
            }

            Ok(Some(build_session_payload_from_parts(
                session_id,
                virtual_bounds,
                width,
                height,
                data_url,
                windows,
                initial_crop,
                is_history,
                monitors,
                cursor_pos,
                cursor_monitor_index,
            )))
        }
    }
}

fn hide_overlay_if_open(app: &AppHandle) -> bool {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let was_visible = overlay.is_visible().unwrap_or(false);
        set_dwm_transitions_disabled(&overlay, true);
        let _ = overlay.hide();
        return was_visible;
    }
    false
}

fn position_overlay_on_monitor(
    window: &tauri::WebviewWindow,
    bounds: RectI32,
    show_and_activate: bool,
) -> Result<(), SnipletError> {
    let w = bounds.width.max(1);
    let h = bounds.height.max(1);

    set_dwm_transitions_disabled(window, true);
    let _ = window.unminimize();

    if let Ok(hwnd_raw) = window.hwnd() {
        let hwnd = HWND(hwnd_raw.0 as *mut c_void);
        unsafe {
            // Pass 1: Move origin onto target monitor while keeping size so any WM_DPICHANGED
            // for cross-DPI monitor transitions settles while hidden.
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                bounds.x,
                bounds.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(
            bounds.x, bounds.y,
        )));
        let _ = window.set_size(Size::Physical(PhysicalSize::new(w, h)));
        unsafe {
            // Pass 2: Enforce exact physical bounds on the target monitor after DPI settles.
            let flags = if show_and_activate {
                SWP_SHOWWINDOW
            } else {
                SWP_NOACTIVATE
            };
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                bounds.x,
                bounds.y,
                w as i32,
                h as i32,
                flags,
            );
        }
        if show_and_activate {
            let _ = window.show();
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
            let _ = window.set_focus();
        }
    } else {
        window.set_position(Position::Physical(PhysicalPosition::new(
            bounds.x, bounds.y,
        )))?;
        window.set_size(Size::Physical(PhysicalSize::new(w, h)))?;
        if show_and_activate {
            window.show()?;
            let _ = window.set_focus();
        }
    }
    Ok(())
}

fn show_overlay_if_open(app: &AppHandle) {
    if let Some(overlay) = app.get_webview_window("overlay") {
        let bounds = *app.state::<AppState>().overlay_bounds.lock();
        if let Some(b) = bounds {
            let _ = position_overlay_on_monitor(&overlay, b, true);
            return;
        }
        set_dwm_transitions_disabled(&overlay, true);
        if let Ok(hwnd) = overlay.hwnd() {
            unsafe {
                let _ = SetWindowPos(
                    HWND(hwnd.0 as *mut c_void),
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
            }
        }
        let _ = overlay.show();
        if let Ok(hwnd) = overlay.hwnd() {
            unsafe {
                let _ = SetForegroundWindow(HWND(hwnd.0 as *mut c_void));
            }
        }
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
    let clamped_bounds = RectI32 {
        x: bounds.x,
        y: bounds.y,
        width,
        height,
    };
    *app.state::<AppState>().overlay_bounds.lock() = Some(clamped_bounds);

    if let Some(window) = app.get_webview_window("overlay") {
        set_dwm_transitions_disabled(&window, true);
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
        }
        let is_ready = app.state::<AppState>().overlay_ready.load(Ordering::SeqCst);

        position_overlay_on_monitor(&window, clamped_bounds, false)?;

        if is_ready {
            app.emit_to(
                "overlay",
                "sniplet://overlay-session-ready",
                serde_json::json!({ "mode": mode_query }),
            )?;
            return Ok(());
        }

        let target_js = format!(
            "window.location.replace({});",
            serde_json::to_string(&url_str)?
        );
        window.eval(&target_js)?;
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

    position_overlay_on_monitor(&window, clamped_bounds, false)?;
    Ok(())
}

fn compute_scroll_hud_bounds_for_work_area(
    region: RectI32,
    work: RectI32,
    scale_factor: f64,
) -> RectI32 {
    let scale = scale_factor.clamp(0.75, 4.0);
    let margin = (12.0 * scale).round().max(8.0) as i32;
    let margin_double = (margin as u32).saturating_mul(2);

    let desired_w = (380.0 * scale).round() as u32;
    let desired_h = (150.0 * scale).round() as u32;

    let max_w = work.width.saturating_sub(margin_double).max(work.width.min(280));
    let max_h = work.height.saturating_sub(margin_double).max(work.height.min(130));

    let hud_w = desired_w.min(max_w).max(1);
    let hud_h = desired_h.min(max_h).max(1);

    let work_left = work.x + margin;
    let work_top = work.y + margin;
    let work_right = work.x + work.width as i32 - margin;
    let work_bottom = work.y + work.height as i32 - margin;

    let max_x = (work_right - hud_w as i32).max(work_left);
    let max_y = (work_bottom - hud_h as i32).max(work_top);
    let gap = (12.0 * scale).round() as i32;

    let preferred_x = (region.x + (region.width as i32 - hud_w as i32) / 2)
        .clamp(work_left, max_x);
    let below_y = region.y + region.height as i32 + gap;
    let above_y = region.y - hud_h as i32 - gap;
    let right_x = region.x + region.width as i32 + gap;
    let left_x = region.x - hud_w as i32 - gap;

    let (chosen_x, chosen_y) = if below_y + hud_h as i32 <= work_bottom {
        (preferred_x, below_y.clamp(work_top, max_y))
    } else if above_y >= work_top {
        (preferred_x, above_y.clamp(work_top, max_y))
    } else if right_x + hud_w as i32 <= work_right {
        (
            right_x.clamp(work_left, max_x),
            region.y.clamp(work_top, max_y),
        )
    } else if left_x >= work_left {
        (
            left_x.clamp(work_left, max_x),
            region.y.clamp(work_top, max_y),
        )
    } else {
        let fallback_y = max_y;
        let center_x = region.x + (region.width as i32) / 2;
        let fallback_x = if preferred_x <= center_x && preferred_x + hud_w as i32 >= center_x {
            let offset = (40.0 * scale).round() as i32;
            let right_try = center_x + offset;
            if right_try + hud_w as i32 <= work_right {
                right_try.clamp(work_left, max_x)
            } else {
                (center_x - hud_w as i32 - offset).clamp(work_left, max_x)
            }
        } else {
            preferred_x
        };
        (fallback_x, fallback_y)
    };

    RectI32 {
        x: chosen_x,
        y: chosen_y,
        width: hud_w,
        height: hud_h,
    }
}

fn compute_scroll_hud_bounds(region: RectI32) -> RectI32 {
    let (work, scale) = match capture::monitor_for_rect(region) {
        Some(mon) if mon.work_area.width > 0 && mon.work_area.height > 0 => {
            (mon.work_area, mon.scale_factor)
        }
        Some(mon) if mon.rect.width > 0 && mon.rect.height > 0 => {
            (mon.rect, mon.scale_factor)
        }
        _ => {
            let fallback = capture::virtual_screen_rect().unwrap_or(RectI32 {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            });
            let safe = if fallback.width == 0 || fallback.height == 0 {
                RectI32 {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                }
            } else {
                fallback
            };
            (safe, 1.0)
        }
    };

    compute_scroll_hud_bounds_for_work_area(region, work, scale)
}

fn show_scroll_hud_noactivate(window: &tauri::WebviewWindow, bounds: RectI32) {
    set_dwm_transitions_disabled(window, true);
    apply_win11_rounded_corners(window);
    exclude_window_from_capture(window);
    if let Ok(hwnd) = window.hwnd() {
        let hwnd = HWND(hwnd.0 as *mut c_void);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

pub fn open_scroll_hud(app: &AppHandle, region: Option<RectI32>) -> Result<(), SnipletError> {
    let bounds = match region {
        Some(r) => compute_scroll_hud_bounds(r),
        None => {
            let monitors = capture::enumerate_monitors();
            let target_mon = capture::current_cursor_pos()
                .and_then(|pt| capture::monitor_index_for_point(&monitors, pt))
                .and_then(|idx| monitors.get(idx).copied())
                .or_else(|| monitors.iter().find(|m| m.is_primary).copied())
                .or_else(|| monitors.first().copied());
            match target_mon {
                Some(mon) => {
                    let scale = mon.scale_factor.clamp(0.75, 4.0);
                    let w = ((380.0 * scale).round() as u32)
                        .min(mon.work_area.width.saturating_sub(24).max(280));
                    let h = ((150.0 * scale).round() as u32)
                        .min(mon.work_area.height.saturating_sub(24).max(130));
                    RectI32 {
                        x: mon.work_area.x + ((mon.work_area.width as i32 - w as i32) / 2).max(12),
                        y: mon.work_area.y + 80,
                        width: w,
                        height: h,
                    }
                }
                None => RectI32 {
                    x: 120,
                    y: 120,
                    width: 380,
                    height: 150,
                },
            }
        }
    };

    let url_str = match region {
        Some(r) => format!(
            "scroll.html?x={}&y={}&w={}&h={}",
            r.x, r.y, r.width, r.height
        ),
        None => "scroll.html".to_string(),
    };

    if let Some(window) = app.get_webview_window("scroll") {
        let is_ready = app.state::<AppState>().scroll_hud_ready.load(Ordering::SeqCst);
        exclude_window_from_capture(&window);
        window.set_position(Position::Physical(PhysicalPosition::new(bounds.x, bounds.y)))?;
        window.set_size(Size::Physical(PhysicalSize::new(
            bounds.width,
            bounds.height,
        )))?;
        window.set_ignore_cursor_events(false)?;

        if is_ready {
            show_scroll_hud_noactivate(&window, bounds);
            if let Some(r) = region {
                let _ = app.emit_to("scroll", "sniplet://scroll-hud-region", r);
            }
            return Ok(());
        }

        let _ = window.hide();
        let target_js = format!(
            "window.location.replace({});",
            serde_json::to_string(&url_str)?
        );
        window.eval(&target_js)?;
        std::thread::sleep(Duration::from_millis(35));
        show_scroll_hud_noactivate(&window, bounds);
        return Ok(());
    }

    let window = WebviewWindowBuilder::new(app, "scroll", WebviewUrl::App(url_str.into()))
        .title("Sniplet Scroll Capture")
        .visible(false)
        .focused(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(true)
        .build()?;

    exclude_window_from_capture(&window);
    apply_win11_rounded_corners(&window);
    window.set_position(Position::Physical(PhysicalPosition::new(bounds.x, bounds.y)))?;
    window.set_size(Size::Physical(PhysicalSize::new(
        bounds.width,
        bounds.height,
    )))?;
    show_scroll_hud_noactivate(&window, bounds);
    Ok(())
}

fn select_capture_monitor(
    monitors: &[MonitorInfo],
    cursor_pos: Option<[i32; 2]>,
) -> Option<MonitorInfo> {
    if monitors.is_empty() {
        return None;
    }
    let idx = cursor_pos
        .and_then(|pt| capture::monitor_index_for_point(monitors, pt))
        .or_else(|| monitors.iter().position(|m| m.is_primary))
        .unwrap_or(0);
    monitors.get(idx).copied()
}

fn rects_intersect(a: RectI32, b: RectI32) -> bool {
    if a.width == 0 || a.height == 0 || b.width == 0 || b.height == 0 {
        return false;
    }
    let ax1 = a.x as i64 + a.width as i64;
    let ay1 = a.y as i64 + a.height as i64;
    let bx1 = b.x as i64 + b.width as i64;
    let by1 = b.y as i64 + b.height as i64;
    (a.x as i64) < bx1 && ax1 > (b.x as i64) && (a.y as i64) < by1 && ay1 > (b.y as i64)
}

fn filter_windows_for_bounds(windows: Vec<WindowInfo>, bounds: RectI32) -> Vec<WindowInfo> {
    windows
        .into_iter()
        .filter(|w| rects_intersect(w.rect, bounds))
        .collect()
}

fn create_capture_session_raw(
    app: &AppHandle,
    state: &AppState,
    mode: CaptureSourceKind,
) -> Result<(String, RectI32), SnipletError> {
    capture::ensure_per_monitor_v2_dpi();

    let hide_main = state.settings.get().hide_main_on_capture;
    let mut hid_main = false;
    let mut hidden_main_win: Option<tauri::WebviewWindow> = None;
    if hide_main {
        if let Some(main_win) = app.get_webview_window("main") {
            if main_win.is_visible().unwrap_or(false) {
                set_dwm_transitions_disabled(&main_win, true);
                let _ = main_win.hide();
                hid_main = true;
                hidden_main_win = Some(main_win);
            }
        }
    }

    let hid_overlay = hide_overlay_if_open(app);
    if hid_main {
        unsafe {
            let _ = DwmFlush();
            let _ = DwmFlush();
        }
        std::thread::sleep(Duration::from_millis(40));
    } else if hid_overlay {
        unsafe {
            let _ = DwmFlush();
            let _ = DwmFlush();
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    let monitors = capture::enumerate_monitors();
    let cursor_pos = capture::current_cursor_pos();
    let target_monitor = select_capture_monitor(&monitors, cursor_pos);

    let capture_result = if let Some(mon) = target_monitor {
        match capture::capture_monitor(&mon) {
            Ok((bounds, img)) => Ok((bounds, img, vec![mon], Some(0))),
            Err(_) => {
                let fallback_idx = cursor_pos
                    .and_then(|pt| capture::monitor_index_for_point(&monitors, pt))
                    .or_else(|| monitors.iter().position(|m| m.is_primary))
                    .or(Some(0));
                capture::capture_fullscreen()
                    .map(|(bounds, img)| (bounds, img, monitors.clone(), fallback_idx))
            }
        }
    } else {
        capture::capture_fullscreen().map(|(bounds, img)| (bounds, img, monitors.clone(), None))
    };

    if let Some(main_win) = hidden_main_win {
        set_dwm_transitions_disabled(&main_win, false);
    }

    let (virtual_bounds, image, session_monitors, session_cursor_monitor_index) = capture_result?;
    let windows = match mode {
        CaptureSourceKind::Region | CaptureSourceKind::Window | CaptureSourceKind::Scroll => {
            filter_windows_for_bounds(
                capture::enumerate_windows(Some(std::process::id())),
                virtual_bounds,
            )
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

    let session_id = uuid::Uuid::new_v4().to_string();
    let session = ActiveCaptureSession {
        session_id: session_id.clone(),
        image,
        virtual_bounds,
        source: mode,
        windows,
        initial_crop,
        is_history: false,
        monitors: session_monitors,
        cursor_pos,
        cursor_monitor_index: session_cursor_monitor_index,
        recorded: false,
        cached_data_url: None,
    };

    *state.active_session.lock() = Some(session);
    Ok((session_id, virtual_bounds))
}

pub fn create_capture_session_internal(
    app: &AppHandle,
    state: &AppState,
    mode: CaptureSourceKind,
) -> Result<CaptureSessionPayload, SnipletError> {
    let (session_id, _) = create_capture_session_raw(app, state, mode)?;
    encode_and_get_active_payload(state, Some(&session_id))?
        .ok_or_else(|| SnipletError::NotFound("no active capture session".into()))
}

pub fn trigger_capture_and_open_overlay(
    app: &AppHandle,
    mode: CaptureSourceKind,
    mode_query: Option<&str>,
) -> Result<(), SnipletError> {
    let state = app.state::<AppState>();
    let Some(_in_flight_guard) = state.capture_in_flight.try_lock() else {
        return Ok(());
    };
    if let Some(overlay) = app.get_webview_window("overlay") {
        if overlay.is_visible().unwrap_or(false) {
            return Ok(());
        }
    }
    let (_session_id, virtual_bounds) = create_capture_session_raw(app, &state, mode)?;
    open_overlay_window(app, virtual_bounds, mode_query)
}

fn render_session_image(
    state: &AppState,
    session_id: &str,
    crop_rect: RectI32,
    ops: &[AnnotationOp],
) -> Result<(RgbaImageData, CaptureSourceKind, RectI32), SnipletError> {
    let (base_img, source, virtual_bounds) = {
        let guard = state.active_session.lock();
        let session = guard
            .as_ref()
            .ok_or_else(|| SnipletError::NotFound("no active capture session".into()))?;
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

fn emit_history_updated(app: &AppHandle) {
    let _ = app.emit("sniplet://history-updated", ());
}

fn record_session_once(
    app: &AppHandle,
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
        emit_history_updated(app);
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

fn save_image_with_quality(
    img: &RgbaImageData,
    path: &Path,
    fmt: ImageFormat,
    jpeg_quality: u8,
) -> Result<(), SnipletError> {
    match fmt {
        ImageFormat::Jpeg => capture::save_jpeg_wic_with_quality(path, img, jpeg_quality),
        _ => capture::save_image(img, path, fmt),
    }
}

fn default_timestamp_stem() -> String {
    format!("Sniplet_{}", chrono::Local::now().format("%Y%m%d_%H%M%S"))
}

fn unique_quick_save_path(dir: &Path, fmt: ImageFormat) -> Result<PathBuf, SnipletError> {
    std::fs::create_dir_all(dir)?;
    let (ext, _) = format_extension_and_filter(fmt);
    let stem = default_timestamp_stem();
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return Ok(first);
    }
    for idx in 1..=10_000u32 {
        let candidate = dir.join(format!("{stem}-{idx}.{ext}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Ok(dir.join(format!("{stem}-{}.{ext}", uuid::Uuid::new_v4())))
}

async fn pick_save_path(
    app: &AppHandle,
    format: ImageFormat,
    default_name: &str,
    initial_dir: Option<&Path>,
) -> Result<Option<PathBuf>, SnipletError> {
    let (ext, filter_name) = format_extension_and_filter(format);
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app
        .dialog()
        .file()
        .add_filter(filter_name, &[ext])
        .set_file_name(format!("{default_name}.{ext}"));

    if let Some(dir) = initial_dir {
        if !dir.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(dir);
            if dir.is_dir() {
                builder = builder.set_directory(dir);
            }
        }
    }

    builder.save_file(move |file_path| {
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

fn ensure_writable_dir(dir: &Path) -> Result<(), SnipletError> {
    std::fs::create_dir_all(dir)?;
    let probe = dir.join(format!(".sniplet_write_probe_{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&probe, b"ok")?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

fn update_tray_labels_for_settings(app: &AppHandle, settings: &AppSettings) {
    if app.get_webview_window("tray-menu").is_some() {
        let _ = app.emit_to(
            "tray-menu",
            "sniplet://tray-menu-refresh",
            serde_json::json!({
                "capture_region": settings.shortcuts.capture_region,
                "open_history": settings.shortcuts.open_history,
            }),
        );
    }
}

fn compute_tray_menu_bounds_for_monitor(
    click_x: i32,
    click_y: i32,
    mon: MonitorInfo,
) -> RectI32 {
    let scale = mon.scale_factor.clamp(0.75, 4.0);
    let w = (216.0 * scale).round() as u32;
    let h = (182.0 * scale).round() as u32;
    let pad = (8.0 * scale).round().max(8.0) as i32;

    let mon_left = mon.rect.x + pad;
    let mon_right = mon.rect.x + mon.rect.width as i32 - pad;
    let mon_top = mon.rect.y + pad;
    let mon_bottom = mon.rect.y + mon.rect.height as i32 - pad;

    let max_x = (mon_right - w as i32).max(mon_left);
    let max_y = (mon_bottom - h as i32).max(mon_top);

    let x = (click_x - (w as i32) / 2).clamp(mon_left, max_x);
    let above_y = click_y - h as i32 - pad;
    let y = if above_y >= mon_top {
        above_y.clamp(mon_top, max_y)
    } else {
        (click_y + pad).clamp(mon_top, max_y)
    };

    RectI32 {
        x,
        y,
        width: w.max(1),
        height: h.max(1),
    }
}

pub fn ensure_tray_menu_window(app: &AppHandle) -> Result<tauri::WebviewWindow, SnipletError> {
    if let Some(window) = app.get_webview_window("tray-menu") {
        apply_win11_rounded_corners(&window);
        return Ok(window);
    }

    let window =
        WebviewWindowBuilder::new(app, "tray-menu", WebviewUrl::App("tray-menu.html".into()))
            .title("Sniplet Menu")
            .visible(false)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .inner_size(216.0, 182.0)
            .build()?;

    set_dwm_transitions_disabled(&window, true);
    apply_win11_rounded_corners(&window);
    Ok(window)
}

pub fn hide_tray_menu_if_open(app: &AppHandle) -> bool {
    if let Some(window) = app.get_webview_window("tray-menu") {
        let was_visible = window.is_visible().unwrap_or(false);
        set_dwm_transitions_disabled(&window, true);
        let _ = window.hide();
        return was_visible;
    }
    false
}

pub fn open_tray_menu_window(
    app: &AppHandle,
    click_x: i32,
    click_y: i32,
) -> Result<(), SnipletError> {
    capture::ensure_per_monitor_v2_dpi();
    let (cx, cy) = if click_x == 0 && click_y == 0 {
        capture::current_cursor_pos()
            .map(|p| (p[0], p[1]))
            .unwrap_or((click_x, click_y))
    } else {
        (click_x, click_y)
    };

    let monitors = capture::enumerate_monitors();
    let mon = capture::monitor_index_for_point(&monitors, [cx, cy])
        .and_then(|idx| monitors.get(idx).copied())
        .or_else(|| monitors.iter().find(|m| m.is_primary).copied())
        .or_else(|| monitors.first().copied())
        .unwrap_or(MonitorInfo {
            rect: RectI32 {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            work_area: RectI32 {
                x: 0,
                y: 0,
                width: 1920,
                height: 1040,
            },
            scale_factor: 1.0,
            is_primary: true,
        });

    let bounds = compute_tray_menu_bounds_for_monitor(cx, cy, mon);
    let window = ensure_tray_menu_window(app)?;

    let cfg = app.state::<AppState>().settings.get();
    let _ = app.emit_to(
        "tray-menu",
        "sniplet://tray-menu-refresh",
        serde_json::json!({
            "capture_region": cfg.shortcuts.capture_region,
            "open_history": cfg.shortcuts.open_history,
        }),
    );

    position_overlay_on_monitor(&window, bounds, true)?;
    apply_win11_rounded_corners(&window);
    Ok(())
}

fn apply_settings_change_blocking(
    app: &AppHandle,
    state: &AppState,
    new_settings: AppSettings,
) -> Result<UpdateSettingsResponse, SnipletError> {
    settings::validate_settings(&new_settings)?;

    let save_dir = PathBuf::from(new_settings.default_save_dir.trim());
    ensure_writable_dir(&save_dir)?;

    let new_history_dir = PathBuf::from(new_settings.history_dir.trim());
    ensure_writable_dir(&new_history_dir)?;

    state.history.switch_base_dir(new_history_dir)?;
    state
        .history
        .set_max_items(new_settings.history_max_items as usize)?;

    let saved_settings = state.settings.save(&new_settings)?;

    StartupManager::default().set_enabled(saved_settings.launch_at_startup)?;

    let bindings = parse_shortcuts_bindings(&saved_settings.shortcuts)?;
    let hotkey_statuses = state.lifecycle.update_hotkeys(bindings)?;

    update_tray_labels_for_settings(app, &saved_settings);

    let mut warnings = Vec::new();
    for st in &hotkey_statuses {
        if !st.registered && !st.shortcut.is_empty() {
            warnings.push(format!(
                "{:?} ({}) registration failed{}",
                st.action,
                st.shortcut,
                st.error
                    .as_ref()
                    .map(|e| format!(": {e}"))
                    .unwrap_or_default()
            ));
        }
    }
    let warning = if warnings.is_empty() {
        None
    } else {
        Some(warnings.join("; "))
    };

    let _ = app.emit("sniplet://settings-updated", &saved_settings);

    Ok(UpdateSettingsResponse {
        settings: saved_settings,
        hotkey_statuses,
        warning,
        warnings,
    })
}

#[tauri::command]
pub async fn start_capture_session(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: CaptureSourceKind,
) -> Result<CaptureSessionPayload, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        create_capture_session_internal(&app, &state, mode)
    })
    .await?
}

#[tauri::command]
pub async fn get_active_capture_session(
    state: State<'_, AppState>,
) -> Result<Option<CaptureSessionPayload>, SnipletError> {
    let state = state.inner().clone();
    state.overlay_ready.store(true, Ordering::SeqCst);
    tauri::async_runtime::spawn_blocking(move || encode_and_get_active_payload(&state, None))
        .await?
}

#[tauri::command]
pub async fn capture_region_now(rect: RectI32) -> Result<String, SnipletError> {
    tauri::async_runtime::spawn_blocking(move || {
        capture::ensure_per_monitor_v2_dpi();
        let img = capture::capture_region(rect)?;
        capture::encode_png_data_url_fast(&img)
    })
    .await?
}

#[tauri::command]
pub async fn enumerate_windows_cmd() -> Result<Vec<WindowInfo>, SnipletError> {
    tauri::async_runtime::spawn_blocking(move || {
        capture::ensure_per_monitor_v2_dpi();
        Ok(capture::enumerate_windows(Some(std::process::id())))
    })
    .await?
}

#[tauri::command]
pub async fn capture_window_cmd(hwnd: isize) -> Result<String, SnipletError> {
    tauri::async_runtime::spawn_blocking(move || {
        capture::ensure_per_monitor_v2_dpi();
        let img = capture::capture_window(hwnd)?;
        capture::encode_png_data_url_fast(&img)
    })
    .await?
}

#[tauri::command]
pub async fn export_annotated_image(
    state: State<'_, AppState>,
    session_id: String,
    crop_rect: RectI32,
    ops: Vec<AnnotationOp>,
) -> Result<String, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (img, _, _) = render_session_image(&state, &session_id, crop_rect, &ops)?;
        capture::encode_png_data_url_fast(&img)
    })
    .await?
}

#[tauri::command]
pub async fn save_image_dialog_or_path(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    crop_rect: RectI32,
    ops: Vec<AnnotationOp>,
    path: Option<String>,
    format: Option<ImageFormat>,
) -> Result<String, SnipletError> {
    let state_clone = state.inner().clone();
    let cfg = state_clone.settings.get();
    let fmt = format.unwrap_or(cfg.default_export_format);

    let (img, source, _) = tauri::async_runtime::spawn_blocking({
        let st = state_clone.clone();
        let sid = session_id.clone();
        move || render_session_image(&st, &sid, crop_rect, &ops)
    })
    .await??;

    let target_path = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ if cfg.quick_save_without_dialog => {
            unique_quick_save_path(Path::new(&cfg.default_save_dir), fmt)?
        }
        _ => {
            let was_overlay_visible = hide_overlay_if_open(&app);
            let stem = default_timestamp_stem();
            let picked = pick_save_path(
                &app,
                fmt,
                &stem,
                Some(Path::new(&cfg.default_save_dir)),
            )
            .await?;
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

    let saved_str = target_path.to_string_lossy().into_owned();
    let app_clone = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), SnipletError> {
        save_image_with_quality(&img, &target_path, fmt, cfg.jpeg_quality)?;
        record_session_once(&app_clone, &state_clone, &session_id, &img, source)?;
        let _ = hide_overlay_if_open(&app_clone);
        *state_clone.active_session.lock() = None;
        Ok(())
    })
    .await??;

    Ok(saved_str)
}

#[tauri::command]
pub async fn copy_annotated_to_clipboard(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    crop_rect: RectI32,
    ops: Vec<AnnotationOp>,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (img, source, _) = render_session_image(&state, &session_id, crop_rect, &ops)?;
        capture::copy_image_to_clipboard(&img)?;
        record_session_once(&app, &state, &session_id, &img, source)?;
        let _ = hide_overlay_if_open(&app);
        *state.active_session.lock() = None;
        Ok(())
    })
    .await?
}

#[tauri::command]
pub async fn read_clipboard_image_data_url() -> Result<String, SnipletError> {
    tauri::async_runtime::spawn_blocking(move || {
        let img = capture::read_image_from_clipboard()?;
        capture::encode_png_data_url_fast(&img)
    })
    .await?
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
    let state = state.inner().clone();
    let default_opacity = state.settings.get().pin_default_opacity;
    tauri::async_runtime::spawn_blocking(move || {
        let (img, source, virtual_bounds) =
            render_session_image(&state, &session_id, crop_rect, &ops)?;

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

        let info = pin::create_pin_window_with_opacity(
            &app,
            &state.pins,
            img.clone(),
            bounds,
            default_opacity,
        )?;
        record_session_once(&app, &state, &session_id, &img, source)?;
        let _ = hide_overlay_if_open(&app);
        *state.active_session.lock() = None;
        Ok(info)
    })
    .await?
}

#[tauri::command]
pub async fn get_pin_data(
    state: State<'_, AppState>,
    pin_id: String,
) -> Result<String, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || pin::get_pin_data_url(&state.pins, &pin_id))
        .await?
}

#[tauri::command]
pub async fn move_pin_window(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
    x: i32,
    y: i32,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        pin::move_pin_window(&app, &state.pins, &pin_id, x, y)
    })
    .await?
}

#[tauri::command]
pub async fn resize_pin_window(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
    width: u32,
    height: u32,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        pin::resize_pin_window(&app, &state.pins, &pin_id, width, height)
    })
    .await?
}

#[tauri::command]
pub async fn close_pin_window(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        pin::close_pin_window(&app, &state.pins, &pin_id)
    })
    .await?
}

#[tauri::command]
pub async fn copy_pin_image(
    state: State<'_, AppState>,
    pin_id: String,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let img = state.pins.get_image(&pin_id)?;
        capture::copy_image_to_clipboard(&img)
    })
    .await?
}

#[tauri::command]
pub async fn save_pin_image(
    app: AppHandle,
    state: State<'_, AppState>,
    pin_id: String,
    path: Option<String>,
    format: Option<ImageFormat>,
) -> Result<String, SnipletError> {
    let state_clone = state.inner().clone();
    let cfg = state_clone.settings.get();
    let fmt = format.unwrap_or(cfg.default_export_format);

    let (img, pin_hwnd) = tauri::async_runtime::spawn_blocking({
        let st = state_clone.clone();
        let pid = pin_id.clone();
        move || -> Result<(RgbaImageData, Option<isize>), SnipletError> {
            let img = st.pins.get_image(&pid)?;
            let hwnd = st.pins.pins.lock().get(&pid).and_then(|p| p.hwnd);
            Ok((img, hwnd))
        }
    })
    .await??;

    let target_path = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ if cfg.quick_save_without_dialog => {
            unique_quick_save_path(Path::new(&cfg.default_save_dir), fmt)?
        }
        _ => {
            let _topmost_guard = pin_hwnd.and_then(TopmostRestorer::lower);
            let stem = default_timestamp_stem();
            pick_save_path(
                &app,
                fmt,
                &stem,
                Some(Path::new(&cfg.default_save_dir)),
            )
            .await?
            .ok_or_else(|| SnipletError::Cancelled("save cancelled".into()))?
        }
    };

    let saved_str = target_path.to_string_lossy().into_owned();
    tauri::async_runtime::spawn_blocking(move || {
        save_image_with_quality(&img, &target_path, fmt, cfg.jpeg_quality)
    })
    .await??;

    Ok(saved_str)
}

#[tauri::command]
pub async fn start_scroll_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    region: RectI32,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        capture::ensure_per_monitor_v2_dpi();
        let hid_overlay = hide_overlay_if_open(&app);
        if hid_overlay {
            unsafe {
                let _ = DwmFlush();
            }
        }
        *state.active_session.lock() = None;
        *state.last_stitched.lock() = None;
        open_scroll_hud(&app, Some(region))?;
        std::thread::sleep(Duration::from_millis(60));
        let cfg = state.settings.get();
        let _ = state.scroll.start_with_options(
            region,
            cfg.scroll_frame_delay_ms,
            cfg.scroll_max_frames as usize,
        )?;
        Ok(())
    })
    .await?
}

#[tauri::command]
pub async fn stop_scroll_capture(
    state: State<'_, AppState>,
) -> Result<ScrollCaptureStatus, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || match state.scroll.stop() {
        Ok((stitched_img, stitch_res)) => {
            let preview_data_url = capture::encode_png_data_url_fast(&stitched_img).ok();
            let frames_captured = (stitch_res.frame_shifts.len() as u32).saturating_add(1);
            *state.last_stitched.lock() = Some(LastStitchedResult {
                image: stitched_img,
                frames_captured,
                recorded: false,
                recorded_entry_id: None,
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
        Err(SnipletError::NotFound(msg)) => {
            let cached = state.last_stitched.lock().clone();
            if let Some(stitched) = cached {
                let preview_data_url = capture::encode_png_data_url_fast(&stitched.image).ok();
                Ok(ScrollCaptureStatus {
                    active: false,
                    frames_captured: stitched.frames_captured,
                    stitched_width: Some(stitched.image.width),
                    stitched_height: Some(stitched.image.height),
                    preview_data_url,
                    finished: true,
                    error: None,
                })
            } else {
                Err(SnipletError::NotFound(msg))
            }
        }
        Err(other) => Err(other),
    })
    .await?
}

#[tauri::command]
pub async fn get_scroll_capture_status(
    state: State<'_, AppState>,
) -> Result<ScrollCaptureStatus, SnipletError> {
    let state = state.inner().clone();
    state.scroll_hud_ready.store(true, Ordering::SeqCst);
    tauri::async_runtime::spawn_blocking(move || {
        let mut status = state.scroll.status();
        if status.finished && status.preview_data_url.is_none() {
            let cached = state.last_stitched.lock().clone();
            if let Some(stitched) = cached {
                status.stitched_width = Some(stitched.image.width);
                status.stitched_height = Some(stitched.image.height);
                status.preview_data_url = capture::encode_png_data_url_fast(&stitched.image).ok();
            }
        }
        Ok(status)
    })
    .await?
}

#[tauri::command]
pub async fn export_scroll_result(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
    path: Option<String>,
    format: Option<ImageFormat>,
) -> Result<Option<String>, SnipletError> {
    let state_clone = state.inner().clone();
    let cfg = state_clone.settings.get();

    let img = tauri::async_runtime::spawn_blocking({
        let st = state_clone.clone();
        move || -> Result<RgbaImageData, SnipletError> {
            let has_cached = st.last_stitched.lock().is_some();
            if !has_cached {
                let status = st.scroll.status();
                if status.active || status.finished {
                    let (stitched_img, stitch_res) = st.scroll.stop()?;
                    let frames_captured = (stitch_res.frame_shifts.len() as u32).saturating_add(1);
                    *st.last_stitched.lock() = Some(LastStitchedResult {
                        image: stitched_img,
                        frames_captured,
                        recorded: false,
                        recorded_entry_id: None,
                    });
                }
            }
            let guard = st.last_stitched.lock();
            guard
                .as_ref()
                .map(|r| r.image.clone())
                .ok_or_else(|| SnipletError::NotFound("no stitched scroll result available".into()))
        }
    })
    .await??;

    let record_scroll_once =
        |app_h: &AppHandle, st: &AppState, image: &RgbaImageData| -> Result<String, SnipletError> {
            let existing = {
                let guard = st.last_stitched.lock();
                guard.as_ref().and_then(|r| r.recorded_entry_id.clone())
            };
            if let Some(id) = existing {
                return Ok(id);
            }
            let meta = st.history.record(image, CaptureSourceKind::Scroll)?;
            {
                let mut guard = st.last_stitched.lock();
                if let Some(ref mut r) = *guard {
                    r.recorded = true;
                    r.recorded_entry_id = Some(meta.id.clone());
                }
            }
            emit_history_updated(app_h);
            Ok(meta.id)
        };

    match action.as_str() {
        "annotate" => {
            tauri::async_runtime::spawn_blocking(move || {
                let entry_id = record_scroll_once(&app, &state_clone, &img)?;
                if let Some(w) = app.get_webview_window("scroll") {
                    let _ = w.hide();
                }
                open_or_focus_unified_history_window(
                    &app,
                    &state_clone,
                    &entry_id,
                    Some("annotate"),
                )?;
                Ok(Some(entry_id))
            })
            .await?
        }
        "copy" => {
            tauri::async_runtime::spawn_blocking(move || {
                capture::copy_image_to_clipboard(&img)?;
                let _ = record_scroll_once(&app, &state_clone, &img)?;
                Ok(None)
            })
            .await?
        }
        "save" => {
            let fmt = format.unwrap_or(cfg.default_export_format);
            let target_path = match path {
                Some(p) if !p.trim().is_empty() => PathBuf::from(p),
                _ if cfg.quick_save_without_dialog => {
                    unique_quick_save_path(Path::new(&cfg.default_save_dir), fmt)?
                }
                _ => {
                    let stem = default_timestamp_stem();
                    pick_save_path(
                        &app,
                        fmt,
                        &stem,
                        Some(Path::new(&cfg.default_save_dir)),
                    )
                    .await?
                    .ok_or_else(|| SnipletError::Cancelled("save cancelled".into()))?
                }
            };
            let saved_str = target_path.to_string_lossy().into_owned();
            tauri::async_runtime::spawn_blocking(move || {
                save_image_with_quality(&img, &target_path, fmt, cfg.jpeg_quality)?;
                let _ = record_scroll_once(&app, &state_clone, &img)?;
                Ok(Some(saved_str))
            })
            .await?
        }
        "pin" => {
            tauri::async_runtime::spawn_blocking(move || {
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
                let info = pin::create_pin_window_with_opacity(
                    &app,
                    &state_clone.pins,
                    img.clone(),
                    bounds,
                    cfg.pin_default_opacity,
                )?;
                let _ = record_scroll_once(&app, &state_clone, &img)?;
                Ok(Some(info.pin_id))
            })
            .await?
        }
        other => Err(SnipletError::InvalidArgument(format!(
            "unsupported scroll export action '{other}'"
        ))),
    }
}

#[tauri::command]
pub async fn list_history(
    state: State<'_, AppState>,
) -> Result<Vec<HistoryEntryMeta>, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || Ok(state.history.list())).await?
}

#[tauri::command]
pub async fn get_history_image_data_url(
    state: State<'_, AppState>,
    id: String,
) -> Result<String, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(raw_png) = state.history.read_raw_png_bytes(&id)? {
            let b64 = BASE64_STANDARD.encode(&raw_png);
            return Ok(format!("data:image/png;base64,{b64}"));
        }
        let img = state.history.get_image(&id)?;
        capture::encode_png_data_url_fast(&img)
    })
    .await?
}

#[tauri::command]
pub async fn get_history_thumbnail_data_url(
    state: State<'_, AppState>,
    id: String,
    max_width: u32,
    max_height: u32,
) -> Result<String, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mw = max_width.clamp(1, 2048);
        let mh = max_height.clamp(1, 2048);
        let img = state.history.get_image(&id)?;
        let thumb = capture::downsample_rgba_fit(&img, mw, mh);
        capture::encode_png_data_url_fast(&thumb)
    })
    .await?
}

#[tauri::command]
pub async fn copy_history_item(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let img = state.history.get_image(&id)?;
        capture::copy_image_to_clipboard(&img)
    })
    .await?
}

#[tauri::command]
pub async fn save_history_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    path: Option<String>,
    format: Option<ImageFormat>,
) -> Result<String, SnipletError> {
    let state_clone = state.inner().clone();
    let cfg = state_clone.settings.get();
    let fmt = format.unwrap_or(cfg.default_export_format);

    let img = tauri::async_runtime::spawn_blocking({
        let st = state_clone.clone();
        let hid = id.clone();
        move || st.history.get_image(&hid)
    })
    .await??;

    let target_path = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ if cfg.quick_save_without_dialog => {
            unique_quick_save_path(Path::new(&cfg.default_save_dir), fmt)?
        }
        _ => {
            let stem = default_timestamp_stem();
            pick_save_path(
                &app,
                fmt,
                &stem,
                Some(Path::new(&cfg.default_save_dir)),
            )
            .await?
            .ok_or_else(|| SnipletError::Cancelled("save cancelled".into()))?
        }
    };

    let saved_str = target_path.to_string_lossy().into_owned();
    tauri::async_runtime::spawn_blocking(move || {
        save_image_with_quality(&img, &target_path, fmt, cfg.jpeg_quality)
    })
    .await??;

    Ok(saved_str)
}

#[tauri::command]
pub async fn pin_history_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<PinWindowInfo, SnipletError> {
    let state = state.inner().clone();
    let default_opacity = state.settings.get().pin_default_opacity;
    tauri::async_runtime::spawn_blocking(move || {
        let img = state.history.get_image(&id)?;
        let bounds = RectI32 {
            x: 160,
            y: 120,
            width: img.width.max(40),
            height: img.height.max(40),
        };
        pin::create_pin_window_with_opacity(&app, &state.pins, img, bounds, default_opacity)
    })
    .await?
}

#[tauri::command]
pub async fn open_history_for_annotation(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<CaptureSessionPayload, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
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

        let monitors = capture::enumerate_monitors();
        let cursor_pos = capture::current_cursor_pos();
        let cursor_monitor_index = cursor_pos
            .and_then(|pt| capture::monitor_index_for_point(&monitors, pt))
            .or_else(|| monitors.iter().position(|m| m.is_primary))
            .or_else(|| if !monitors.is_empty() { Some(0) } else { None });

        let session_id = uuid::Uuid::new_v4().to_string();
        let session = ActiveCaptureSession {
            session_id: session_id.clone(),
            image: img,
            virtual_bounds,
            source: CaptureSourceKind::Region,
            windows: Vec::new(),
            initial_crop: Some(full_rect),
            is_history: true,
            monitors,
            cursor_pos,
            cursor_monitor_index,
            recorded: false,
            cached_data_url: None,
        };

        *state.active_session.lock() = Some(session);
        let payload = encode_and_get_active_payload(&state, Some(&session_id))?
            .ok_or_else(|| SnipletError::NotFound("no active capture session".into()))?;

        open_overlay_window(&app, screen_bounds, Some("annotate"))?;
        Ok(payload)
    })
    .await?
}

fn active_monitor_for_app(app: &AppHandle) -> MonitorInfo {
    let monitors = capture::enumerate_monitors();
    if let Some(pt) = capture::current_cursor_pos() {
        if let Some(idx) = capture::monitor_index_for_point(&monitors, pt) {
            if let Some(mon) = monitors.get(idx).copied() {
                return mon;
            }
        }
    }
    if let Some(main_win) = app.get_webview_window("main") {
        if let (Ok(pos), Ok(size)) = (main_win.outer_position(), main_win.outer_size()) {
            let main_rect = RectI32 {
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height,
            };
            if let Some(mon) = capture::monitor_for_rect(main_rect) {
                return mon;
            }
        }
    }
    monitors
        .iter()
        .find(|m| m.is_primary)
        .copied()
        .or_else(|| monitors.first().copied())
        .unwrap_or(MonitorInfo {
            rect: RectI32 {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            work_area: RectI32 {
                x: 0,
                y: 0,
                width: 1920,
                height: 1040,
            },
            scale_factor: 1.0,
            is_primary: true,
        })
}

fn compute_independent_window_bounds(
    img_w: u32,
    img_h: u32,
    chrome_logical_w: f64,
    chrome_logical_h: f64,
    min_logical_w: f64,
    min_logical_h: f64,
    max_work_ratio: f64,
    work_area: RectI32,
    scale_factor: f64,
) -> RectI32 {
    let scale = scale_factor.clamp(0.75, 4.0);
    let safe_work_w = work_area.width.max(320) as f64;
    let safe_work_h = work_area.height.max(240) as f64;

    let max_w = (safe_work_w * max_work_ratio)
        .round()
        .max(320.0)
        .min(safe_work_w);
    let max_h = (safe_work_h * max_work_ratio)
        .round()
        .max(240.0)
        .min(safe_work_h);

    let min_w = (min_logical_w * scale).round().min(max_w);
    let min_h = (min_logical_h * scale).round().min(max_h);

    let chrome_w = (chrome_logical_w * scale).round();
    let chrome_h = (chrome_logical_h * scale).round();

    let desired_w = (img_w.max(1) as f64) + chrome_w;
    let desired_h = (img_h.max(1) as f64) + chrome_h;

    let avail_img_w = (max_w - chrome_w).max(120.0);
    let avail_img_h = (max_h - chrome_h).max(120.0);
    let fit_scale = (avail_img_w / (img_w.max(1) as f64))
        .min(avail_img_h / (img_h.max(1) as f64))
        .min(1.0);

    let (fitted_w, fitted_h) = if desired_w > max_w || desired_h > max_h {
        (
            ((img_w.max(1) as f64) * fit_scale + chrome_w).round(),
            ((img_h.max(1) as f64) * fit_scale + chrome_h).round(),
        )
    } else {
        (desired_w.round(), desired_h.round())
    };

    let width = fitted_w.clamp(min_w, max_w).round() as u32;
    let height = fitted_h.clamp(min_h, max_h).round() as u32;

    let x = work_area.x + ((work_area.width as i32 - width as i32) / 2).max(0);
    let y = work_area.y + ((work_area.height as i32 - height as i32) / 2).max(0);

    RectI32 {
        x,
        y,
        width: width.max(1),
        height: height.max(1),
    }
}

fn validate_history_entry_dimensions(
    state: &AppState,
    id: &str,
) -> Result<(u32, u32), SnipletError> {
    if let Some(meta) = state.history.list().into_iter().find(|e| e.id == id) {
        if meta.width > 0 && meta.height > 0 && Path::new(&meta.file_path).exists() {
            return Ok((meta.width, meta.height));
        }
    }
    let img = state.history.get_image(id)?;
    Ok((img.width, img.height))
}

fn normalize_history_preview_mode(mode: Option<&str>) -> &'static str {
    match mode {
        Some("annotate") => "annotate",
        _ => "preview",
    }
}

fn open_or_focus_unified_history_window(
    app: &AppHandle,
    state: &AppState,
    id: &str,
    mode: Option<&str>,
) -> Result<(), SnipletError> {
    capture::ensure_per_monitor_v2_dpi();
    let (img_w, img_h) = validate_history_entry_dimensions(state, id)?;
    let resolved_mode = normalize_history_preview_mode(mode);

    const LABEL: &str = "history-preview";
    const MIN_INNER_W: f64 = 680.0;
    const MIN_INNER_H: f64 = 500.0;

    if let Some(window) = app.get_webview_window(LABEL) {
        apply_win11_rounded_corners(&window);
        let _ = window.unminimize();
        let _ = window.show();
        if let Ok(hwnd) = window.hwnd() {
            unsafe {
                let _ = SetForegroundWindow(HWND(hwnd.0 as *mut c_void));
            }
        }
        let _ = window.set_focus();
        app.emit_to(
            LABEL,
            "sniplet://history-preview-load",
            serde_json::json!({ "id": id, "mode": resolved_mode }),
        )?;
        return Ok(());
    }

    let monitor = active_monitor_for_app(app);
    let work = if monitor.work_area.width > 0 && monitor.work_area.height > 0 {
        monitor.work_area
    } else {
        monitor.rect
    };
    let scale = monitor.scale_factor.clamp(0.75, 4.0);
    let bounds = compute_independent_window_bounds(
        img_w, img_h, 56.0, 120.0, 720.0, 520.0, 0.85, work, scale,
    );

    let logical_w = (bounds.width as f64 / scale).max(MIN_INNER_W);
    let logical_h = (bounds.height as f64 / scale).max(MIN_INNER_H);
    let url = format!("preview.html?id={id}&mode={resolved_mode}");

    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(url.into()))
        .title("Sniplet 预览与标注")
        .decorations(false)
        .resizable(true)
        .inner_size(logical_w, logical_h)
        .min_inner_size(MIN_INNER_W, MIN_INNER_H)
        .center()
        .visible(true)
        .build()?;

    apply_win11_rounded_corners(&window);
    let _ = window.set_size(Size::Physical(PhysicalSize::new(
        bounds.width,
        bounds.height,
    )));
    let _ = window.set_position(Position::Physical(PhysicalPosition::new(
        bounds.x, bounds.y,
    )));
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let _ = SetForegroundWindow(HWND(hwnd.0 as *mut c_void));
        }
    }
    let _ = window.set_focus();
    Ok(())
}

#[tauri::command]
pub async fn open_history_preview_window(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    mode: Option<String>,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        open_or_focus_unified_history_window(&app, &state, &id, mode.as_deref())
    })
    .await?
}

#[tauri::command]
pub async fn open_history_editor_window(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), SnipletError> {
    open_history_preview_window(app, state, id, Some("annotate".to_string())).await
}

#[tauri::command]
pub async fn delete_history_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        state.history.delete(&id)?;
        emit_history_updated(&app);
        Ok(())
    })
    .await?
}

#[tauri::command]
pub async fn open_scroll_capture_mode(app: AppHandle) -> Result<(), SnipletError> {
    tauri::async_runtime::spawn_blocking(move || {
        trigger_capture_and_open_overlay(&app, CaptureSourceKind::Scroll, Some("scroll"))
    })
    .await?
}

#[tauri::command]
pub async fn trigger_region_capture_cmd(app: AppHandle) -> Result<(), SnipletError> {
    tauri::async_runtime::spawn_blocking(move || {
        trigger_capture_and_open_overlay(&app, CaptureSourceKind::Region, None)
    })
    .await?
}

#[tauri::command]
pub async fn trigger_fullscreen_capture_cmd(app: AppHandle) -> Result<(), SnipletError> {
    tauri::async_runtime::spawn_blocking(move || {
        trigger_capture_and_open_overlay(&app, CaptureSourceKind::Fullscreen, Some("annotate"))
    })
    .await?
}

#[tauri::command]
pub async fn export_history_annotated_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    ops: Vec<AnnotationOp>,
    action: String,
    path: Option<String>,
    format: Option<ImageFormat>,
) -> Result<Option<String>, SnipletError> {
    let state_clone = state.inner().clone();
    let cfg = state_clone.settings.get();

    let (annotated, source) = tauri::async_runtime::spawn_blocking({
        let st = state_clone.clone();
        let hid = id.clone();
        move || -> Result<(RgbaImageData, CaptureSourceKind), SnipletError> {
            let base = st.history.get_image(&hid)?;
            let src = st
                .history
                .list()
                .into_iter()
                .find(|entry| entry.id == hid)
                .map(|entry| entry.source)
                .unwrap_or(CaptureSourceKind::Region);
            let rasterized = annotate::rasterize(&base, &ops);
            Ok((rasterized, src))
        }
    })
    .await??;

    match action.as_str() {
        "copy" => {
            tauri::async_runtime::spawn_blocking(move || {
                capture::copy_image_to_clipboard(&annotated)?;
                state_clone.history.record(&annotated, source)?;
                emit_history_updated(&app);
                Ok(None)
            })
            .await?
        }
        "save" => {
            let fmt = format.unwrap_or(cfg.default_export_format);
            let target_path = match path {
                Some(p) if !p.trim().is_empty() => PathBuf::from(p),
                _ if cfg.quick_save_without_dialog => {
                    unique_quick_save_path(Path::new(&cfg.default_save_dir), fmt)?
                }
                _ => {
                    let stem = default_timestamp_stem();
                    pick_save_path(
                        &app,
                        fmt,
                        &stem,
                        Some(Path::new(&cfg.default_save_dir)),
                    )
                    .await?
                    .ok_or_else(|| SnipletError::Cancelled("save cancelled".into()))?
                }
            };
            let saved_str = target_path.to_string_lossy().into_owned();
            tauri::async_runtime::spawn_blocking(move || {
                save_image_with_quality(&annotated, &target_path, fmt, cfg.jpeg_quality)?;
                state_clone.history.record(&annotated, source)?;
                emit_history_updated(&app);
                Ok(Some(saved_str))
            })
            .await?
        }
        "pin" => {
            tauri::async_runtime::spawn_blocking(move || {
                let monitors = capture::enumerate_monitors();
                let target_mon = capture::current_cursor_pos()
                    .and_then(|pt| capture::monitor_index_for_point(&monitors, pt))
                    .and_then(|idx| monitors.get(idx).copied())
                    .or_else(|| monitors.iter().find(|m| m.is_primary).copied());
                let (x, y) = match target_mon {
                    Some(mon) => (mon.work_area.x + 120, mon.work_area.y + 100),
                    None => (160, 120),
                };
                let bounds = RectI32 {
                    x,
                    y,
                    width: annotated.width.max(40),
                    height: annotated.height.max(40),
                };
                let info = pin::create_pin_window_with_opacity(
                    &app,
                    &state_clone.pins,
                    annotated.clone(),
                    bounds,
                    cfg.pin_default_opacity,
                )?;
                state_clone.history.record(&annotated, source)?;
                emit_history_updated(&app);
                Ok(Some(info.pin_id))
            })
            .await?
        }
        other => Err(SnipletError::InvalidArgument(format!(
            "unsupported history annotated export action '{other}'"
        ))),
    }
}

#[tauri::command]
pub async fn show_overlay_ready_cmd(app: AppHandle) -> Result<(), SnipletError> {
    let state = app.state::<AppState>();
    let has_session = state.active_session.lock().is_some();
    if !has_session {
        return Ok(());
    }
    let bounds = *state.overlay_bounds.lock();
    if let Some(window) = app.get_webview_window("overlay") {
        if let Some(b) = bounds {
            position_overlay_on_monitor(&window, b, true)?;
        } else {
            set_dwm_transitions_disabled(&window, true);
            let _ = window.unminimize();
            if let Ok(hwnd) = window.hwnd() {
                unsafe {
                    let _ = SetWindowPos(
                        HWND(hwnd.0 as *mut c_void),
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
                }
            }
            let _ = window.show();
            if let Ok(hwnd) = window.hwnd() {
                unsafe {
                    let _ = SetForegroundWindow(HWND(hwnd.0 as *mut c_void));
                }
            }
            let _ = window.set_focus();
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn hide_tray_menu_cmd(app: AppHandle) -> Result<(), SnipletError> {
    let _ = hide_tray_menu_if_open(&app);
    Ok(())
}

#[tauri::command]
pub async fn tray_menu_action_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), SnipletError> {
        let was_visible = hide_tray_menu_if_open(&app);
        match action.as_str() {
            "capture_region" => {
                if was_visible {
                    unsafe {
                        let _ = DwmFlush();
                        let _ = DwmFlush();
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                trigger_capture_and_open_overlay(&app, CaptureSourceKind::Region, None)?;
            }
            "open_history" => {
                if let Some(main_win) = app.get_webview_window("main") {
                    show_main_window_clean(&main_win);
                }
            }
            "open_settings" => {
                if let Some(main_win) = app.get_webview_window("main") {
                    show_main_window_clean(&main_win);
                }
                let _ = app.emit_to("main", "sniplet://open-settings", ());
            }
            "exit_app" => {
                let _ = pin::close_all_pins(&app, &state.pins);
                state.lifecycle.cleanup(Some(&app));
                app.exit(0);
            }
            other => {
                return Err(SnipletError::InvalidArgument(format!(
                    "unsupported tray menu action '{other}'"
                )));
            }
        }
        Ok(())
    })
    .await?
}

#[tauri::command]
pub async fn hide_overlay_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), SnipletError> {
    let _ = hide_overlay_if_open(&app);
    *state.active_session.lock() = None;
    Ok(())
}

#[tauri::command]
pub async fn close_scroll_hud_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        state.scroll.stop_if_active();
        if let Some(w) = app.get_webview_window("scroll") {
            let _ = w.hide();
        }
        Ok(())
    })
    .await?
}

#[tauri::command]
pub fn get_lifecycle_state(state: State<'_, AppState>) -> Result<LifecycleStatusDto, SnipletError> {
    Ok(state.lifecycle.status_dto())
}

#[tauri::command]
pub async fn exit_app(app: AppHandle, state: State<'_, AppState>) -> Result<(), SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _ = pin::close_all_pins(&app, &state.pins);
        state.lifecycle.cleanup(Some(&app));
        app.exit(0);
        Ok(())
    })
    .await?
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, SnipletError> {
    Ok(state.settings.get())
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<UpdateSettingsResponse, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        apply_settings_change_blocking(&app, &state, settings)
    })
    .await?
}

#[tauri::command]
pub async fn reset_settings(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<UpdateSettingsResponse, SnipletError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        apply_settings_change_blocking(&app, &state, AppSettings::default())
    })
    .await?
}

#[tauri::command]
pub async fn pick_directory(
    app: AppHandle,
    initial_dir: Option<String>,
) -> Result<Option<String>, SnipletError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app.dialog().file();

    if let Some(dir_str) = initial_dir {
        let trimmed = dir_str.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_dir() {
                builder = builder.set_directory(p);
            }
        }
    }

    builder.pick_folder(move |folder| {
        let _ = tx.send(folder);
    });

    match rx.await {
        Ok(Some(fp)) => {
            let pb = fp.into_path().map_err(|e| {
                SnipletError::IoError(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!("invalid dialog folder path: {e}"),
                ))
            })?;
            Ok(Some(pb.to_string_lossy().into_owned()))
        }
        Ok(None) => Ok(None),
        Err(_) => Err(SnipletError::Cancelled("folder picker failed".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_hud_bounds_respects_secondary_monitor_dpi_and_work_area() {
        let work = RectI32 {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let region = RectI32 {
            x: -1500,
            y: 80,
            width: 800,
            height: 400,
        };
        let hud = compute_scroll_hud_bounds_for_work_area(region, work, 1.5);
        assert_eq!(hud.width, 570);
        assert_eq!(hud.height, 225);
        assert!(hud.x >= work.x + 18);
        assert!(hud.y >= work.y + 18);
        assert!(hud.x + hud.width as i32 <= work.x + work.width as i32 - 18);
        assert!(hud.y + hud.height as i32 <= work.y + work.height as i32 - 18);
    }

    #[test]
    fn scroll_hud_bounds_clamps_on_small_high_dpi_monitor() {
        let work = RectI32 {
            x: 2560,
            y: 120,
            width: 800,
            height: 600,
        };
        let region = RectI32 {
            x: 2600,
            y: 140,
            width: 720,
            height: 540,
        };
        let hud = compute_scroll_hud_bounds_for_work_area(region, work, 1.5);
        assert!(hud.width <= work.width - 36);
        assert!(hud.height <= work.height - 36);
        assert!(hud.x >= work.x + 18);
        assert!(hud.y >= work.y + 18);
        assert!(hud.x + hud.width as i32 <= work.x + work.width as i32 - 18);
        assert!(hud.y + hud.height as i32 <= work.y + work.height as i32 - 18);
    }

    #[test]
    fn independent_window_bounds_fits_large_and_small_images_centered_on_secondary_monitor() {
        let work = RectI32 {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1040,
        };
        // Large 4K screenshot clamped within 82% of secondary monitor work area
        let preview = compute_independent_window_bounds(
            3840, 2160, 48.0, 100.0, 640.0, 480.0, 0.82, work, 1.0,
        );
        assert!(preview.width <= (1920.0_f64 * 0.82).round() as u32);
        assert!(preview.height <= (1040.0_f64 * 0.82).round() as u32);
        assert!(preview.x >= work.x);
        assert!(preview.y >= work.y);
        assert!(preview.x + preview.width as i32 <= work.x + work.width as i32);
        assert!(preview.y + preview.height as i32 <= work.y + work.height as i32);

        // Small image respects minimum logical size * DPI scale for editor
        let editor = compute_independent_window_bounds(
            200, 150, 64.0, 140.0, 720.0, 520.0, 0.86, work, 1.5,
        );
        assert_eq!(editor.width, 1080);
        assert_eq!(editor.height, 780);
        assert!(editor.x >= work.x);
        assert!(editor.y >= work.y);
    }

    #[test]
    fn select_capture_monitor_picks_secondary_monitor_and_filters_windows() {
        let primary = MonitorInfo {
            rect: RectI32 {
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
            },
            work_area: RectI32 {
                x: 0,
                y: 0,
                width: 2560,
                height: 1400,
            },
            scale_factor: 1.5,
            is_primary: true,
        };
        let secondary = MonitorInfo {
            rect: RectI32 {
                x: 2560,
                y: 0,
                width: 1920,
                height: 1080,
            },
            work_area: RectI32 {
                x: 2560,
                y: 0,
                width: 1920,
                height: 1040,
            },
            scale_factor: 1.0,
            is_primary: false,
        };
        let monitors = [primary, secondary];

        // Cursor on secondary monitor -> selects secondary monitor
        let chosen = select_capture_monitor(&monitors, Some([3000, 500])).unwrap();
        assert_eq!(chosen.rect, secondary.rect);
        assert!(!chosen.is_primary);

        // Cursor on primary monitor -> selects primary monitor
        let chosen_primary = select_capture_monitor(&monitors, Some([500, 500])).unwrap();
        assert_eq!(chosen_primary.rect, primary.rect);

        // No cursor position -> falls back to primary
        let fallback = select_capture_monitor(&monitors, None).unwrap();
        assert_eq!(fallback.rect, primary.rect);

        // Window filtering keeps only windows intersecting the target secondary monitor
        let wins = vec![
            WindowInfo {
                hwnd: 1,
                title: "Primary Only".into(),
                rect: RectI32 {
                    x: 100,
                    y: 100,
                    width: 800,
                    height: 600,
                },
                z_order: 0,
                pid: 10,
            },
            WindowInfo {
                hwnd: 2,
                title: "Secondary Window".into(),
                rect: RectI32 {
                    x: 2700,
                    y: 120,
                    width: 900,
                    height: 700,
                },
                z_order: 1,
                pid: 20,
            },
            WindowInfo {
                hwnd: 3,
                title: "Spanning Window".into(),
                rect: RectI32 {
                    x: 2400,
                    y: 200,
                    width: 500,
                    height: 400,
                },
                z_order: 2,
                pid: 30,
            },
        ];
        let filtered = filter_windows_for_bounds(wins, secondary.rect);
        let hwnds: Vec<isize> = filtered.iter().map(|w| w.hwnd).collect();
        assert_eq!(hwnds, vec![2, 3]);
    }

    #[test]
    fn normalize_history_preview_mode_defaults_to_preview() {
        assert_eq!(normalize_history_preview_mode(Some("annotate")), "annotate");
        assert_eq!(normalize_history_preview_mode(Some("preview")), "preview");
        assert_eq!(normalize_history_preview_mode(Some("other")), "preview");
        assert_eq!(normalize_history_preview_mode(None), "preview");
    }

    #[test]
    fn tray_menu_bounds_clamps_above_taskbar_and_scales_on_high_dpi_secondary_monitor() {
        let mon = MonitorInfo {
            rect: RectI32 {
                x: 2560,
                y: 0,
                width: 1920,
                height: 1080,
            },
            work_area: RectI32 {
                x: 2560,
                y: 0,
                width: 1920,
                height: 1040,
            },
            scale_factor: 1.5,
            is_primary: false,
        };
        // Bottom-right taskbar tray click on secondary monitor
        let bounds = compute_tray_menu_bounds_for_monitor(4450, 1060, mon);
        assert_eq!(bounds.width, 324);
        assert_eq!(bounds.height, 273);
        assert!(bounds.x >= mon.rect.x + 12);
        assert!(bounds.x + bounds.width as i32 <= mon.rect.x + mon.rect.width as i32 - 12);
        assert!(bounds.y < 1060, "menu should open above bottom taskbar");
        assert!(bounds.y >= mon.rect.y + 12);

        // Top taskbar click -> opens below click
        let top_bounds = compute_tray_menu_bounds_for_monitor(3000, 20, mon);
        assert!(top_bounds.y > 20);
        assert!(top_bounds.y + top_bounds.height as i32 <= mon.rect.y + mon.rect.height as i32 - 12);
    }
}
