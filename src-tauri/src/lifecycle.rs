use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use parking_lot::Mutex;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, TranslateMessage, MSG,
    PM_NOREMOVE, WM_APP, WM_HOTKEY, WM_QUIT,
};

use crate::scroll::ScrollCaptureManager;
use crate::settings::format_hotkey_spec;
use crate::types::{
    ActionHotkeyStatus, HotkeyAction, HotkeySpec, LifecycleStatusDto, SnipletError,
};

pub const DEFAULT_SINGLE_INSTANCE_MUTEX: &str = "Local\\Sniplet_SingleInstance_Mutex";
pub const TRAY_ID: &str = "sniplet-tray";
const HOTKEY_ID: i32 = 1;
const VK_S: u32 = 0x53;
const VK_F1: u32 = 0x70;
const WM_UPDATE_HOTKEYS: u32 = WM_APP + 1;

pub struct SingleInstanceGuard {
    handle: HANDLE,
    mutex_name: String,
}

// Win32 kernel mutex HANDLE can be held across threads and closed via CloseHandle on Drop.
unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl SingleInstanceGuard {
    pub fn acquire(mutex_name: &str) -> Result<Self, SnipletError> {
        if mutex_name.is_empty() {
            return Err(SnipletError::InvalidArgument(
                "mutex_name cannot be empty".into(),
            ));
        }
        let wide: Vec<u16> = mutex_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let handle = CreateMutexW(None, false, PCWSTR(wide.as_ptr())).map_err(|e| {
                SnipletError::LifecycleError(format!("CreateMutexW({mutex_name}) failed: {e}"))
            })?;
            let err = GetLastError();
            if err == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                return Err(SnipletError::AlreadyRunning);
            }
            Ok(Self {
                handle,
                mutex_name: mutex_name.to_string(),
            })
        }
    }

    pub fn mutex_name(&self) -> &str {
        &self.mutex_name
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
            self.handle = HANDLE::default();
        }
    }
}

struct PendingHotkeyUpdate {
    bindings: HashMap<HotkeyAction, Option<HotkeySpec>>,
    reply_tx: mpsc::SyncSender<Vec<ActionHotkeyStatus>>,
}

pub struct HotkeyManager {
    thread_id: Arc<AtomicU32>,
    registered: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    active_spec: Arc<Mutex<Option<HotkeySpec>>>,
    error: Arc<Mutex<Option<String>>>,
    callback: Arc<dyn Fn(HotkeyAction) + Send + Sync>,
    pending_update: Arc<Mutex<Option<PendingHotkeyUpdate>>>,
    update_lock: Mutex<()>,
    join_handle: Mutex<Option<JoinHandle<()>>>,
}

unsafe fn apply_multi_bindings_on_thread(
    bindings: &HashMap<HotkeyAction, Option<HotkeySpec>>,
    registered_ids: &mut HashSet<i32>,
) -> (Vec<ActionHotkeyStatus>, bool, Option<HotkeySpec>, Option<String>) {
    for id in registered_ids.drain() {
        let _ = UnregisterHotKey(None, id);
    }

    let mut statuses = Vec::with_capacity(4);
    let mut region_registered = false;
    let mut region_spec: Option<HotkeySpec> = None;
    let mut region_error: Option<String> = None;
    let mut any_registered = false;
    let mut region_bound = false;

    for action in HotkeyAction::all() {
        let id = action.id();
        match bindings.get(&action).copied().flatten() {
            Some(mut spec) => {
                spec.modifiers |= MOD_NOREPEAT.0;
                let shortcut = format_hotkey_spec(&spec);
                let mods = HOT_KEY_MODIFIERS(spec.modifiers);
                match RegisterHotKey(None, id, mods, spec.vk) {
                    Ok(()) => {
                        registered_ids.insert(id);
                        any_registered = true;
                        if action == HotkeyAction::CaptureRegion {
                            region_bound = true;
                            region_registered = true;
                            region_spec = Some(spec);
                        }
                        statuses.push(ActionHotkeyStatus {
                            action,
                            shortcut,
                            registered: true,
                            error: None,
                        });
                    }
                    Err(e) => {
                        let msg = format!("RegisterHotKey({shortcut}) failed: {e}");
                        if action == HotkeyAction::CaptureRegion {
                            region_bound = true;
                            region_registered = false;
                            region_error = Some(msg.clone());
                        }
                        statuses.push(ActionHotkeyStatus {
                            action,
                            shortcut,
                            registered: false,
                            error: Some(msg),
                        });
                    }
                }
            }
            None => {
                statuses.push(ActionHotkeyStatus {
                    action,
                    shortcut: String::new(),
                    registered: false,
                    error: None,
                });
            }
        }
    }

    let summary_registered = if region_bound {
        region_registered
    } else {
        any_registered
    };
    (statuses, summary_registered, region_spec, region_error)
}

impl HotkeyManager {
    pub fn start<F>(hotkey: HotkeySpec, on_trigger: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        let thread_id = Arc::new(AtomicU32::new(0));
        let registered = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(false));
        let active_spec = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        let callback: Arc<dyn Fn(HotkeyAction) + Send + Sync> = Arc::new(move |action| {
            if action == HotkeyAction::CaptureRegion {
                on_trigger();
            }
        });
        let pending_update = Arc::new(Mutex::new(None));

        let tid_c = Arc::clone(&thread_id);
        let reg_c = Arc::clone(&registered);
        let alive_c = Arc::clone(&alive);
        let spec_c = Arc::clone(&active_spec);
        let err_c = Arc::clone(&error);
        let cb_c = Arc::clone(&callback);
        let pending_c = Arc::clone(&pending_update);

        let (ready_tx, ready_rx) = mpsc::sync_channel::<()>(1);

        let handle = thread::Builder::new()
            .name("sniplet-hotkey-loop".to_string())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                tid_c.store(tid, Ordering::SeqCst);

                let mut init_msg = MSG::default();
                let _ = PeekMessageW(&mut init_msg, None, 0, 0, PM_NOREMOVE);

                let mut registered_ids = HashSet::new();
                let candidates = build_hotkey_candidates(hotkey);
                let mut first_err: Option<String> = None;
                let mut chosen: Option<HotkeySpec> = None;

                for (idx, spec) in candidates.iter().enumerate() {
                    let mods = HOT_KEY_MODIFIERS(spec.modifiers);
                    match RegisterHotKey(None, HOTKEY_ID, mods, spec.vk) {
                        Ok(()) => {
                            registered_ids.insert(HOTKEY_ID);
                            chosen = Some(*spec);
                            if idx > 0 {
                                if let Some(ref primary_err) = first_err {
                                    *err_c.lock() = Some(format!(
                                        "{primary_err}; fallback hotkey (modifiers=0x{:X}, vk=0x{:X}) registered",
                                        spec.modifiers, spec.vk
                                    ));
                                }
                            }
                            break;
                        }
                        Err(e) => {
                            let msg = format!(
                                "RegisterHotKey(modifiers=0x{:X}, vk=0x{:X}) failed: {e}",
                                spec.modifiers, spec.vk
                            );
                            if first_err.is_none() {
                                first_err = Some(msg);
                            }
                        }
                    }
                }

                if let Some(spec) = chosen {
                    *spec_c.lock() = Some(spec);
                    reg_c.store(true, Ordering::SeqCst);
                } else {
                    *err_c.lock() = first_err.or_else(|| {
                        Some("RegisterHotKey failed for primary and fallback shortcuts".into())
                    });
                    reg_c.store(false, Ordering::SeqCst);
                }

                alive_c.store(true, Ordering::SeqCst);
                let _ = ready_tx.send(());

                Self::run_message_loop(
                    &registered_ids,
                    &reg_c,
                    &spec_c,
                    &err_c,
                    &cb_c,
                    &pending_c,
                );
                alive_c.store(false, Ordering::SeqCst);
            })
            .ok();

        if handle.is_some() {
            let _ = ready_rx.recv();
        } else {
            *error.lock() = Some("failed to spawn hotkey message loop thread".into());
        }

        Self {
            thread_id,
            registered,
            alive,
            active_spec,
            error,
            callback,
            pending_update,
            update_lock: Mutex::new(()),
            join_handle: Mutex::new(handle),
        }
    }

    pub fn start_multi<F>(
        bindings: HashMap<HotkeyAction, Option<HotkeySpec>>,
        on_action: F,
    ) -> Result<(Self, Vec<ActionHotkeyStatus>), SnipletError>
    where
        F: Fn(HotkeyAction) + Send + Sync + 'static,
    {
        let thread_id = Arc::new(AtomicU32::new(0));
        let registered = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(false));
        let active_spec = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        let callback: Arc<dyn Fn(HotkeyAction) + Send + Sync> = Arc::new(on_action);
        let pending_update = Arc::new(Mutex::new(None));

        let tid_c = Arc::clone(&thread_id);
        let reg_c = Arc::clone(&registered);
        let alive_c = Arc::clone(&alive);
        let spec_c = Arc::clone(&active_spec);
        let err_c = Arc::clone(&error);
        let cb_c = Arc::clone(&callback);
        let pending_c = Arc::clone(&pending_update);

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Vec<ActionHotkeyStatus>>(1);

        let handle = thread::Builder::new()
            .name("sniplet-hotkey-loop".to_string())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                tid_c.store(tid, Ordering::SeqCst);

                let mut init_msg = MSG::default();
                let _ = PeekMessageW(&mut init_msg, None, 0, 0, PM_NOREMOVE);

                let mut registered_ids = HashSet::new();
                let (statuses, summary_reg, region_spec, region_err) =
                    apply_multi_bindings_on_thread(&bindings, &mut registered_ids);

                *spec_c.lock() = region_spec;
                *err_c.lock() = region_err;
                reg_c.store(summary_reg, Ordering::SeqCst);
                alive_c.store(true, Ordering::SeqCst);
                let _ = ready_tx.send(statuses);

                Self::run_message_loop(
                    &registered_ids,
                    &reg_c,
                    &spec_c,
                    &err_c,
                    &cb_c,
                    &pending_c,
                );
                alive_c.store(false, Ordering::SeqCst);
            })
            .map_err(|e| {
                SnipletError::LifecycleError(format!("failed to spawn hotkey loop: {e}"))
            })?;

        let statuses = ready_rx.recv().map_err(|_| {
            SnipletError::LifecycleError("hotkey loop failed before reporting status".into())
        })?;

        Ok((
            Self {
                thread_id,
                registered,
                alive,
                active_spec,
                error,
                callback,
                pending_update,
                update_lock: Mutex::new(()),
                join_handle: Mutex::new(Some(handle)),
            },
            statuses,
        ))
    }

    unsafe fn run_message_loop(
        initial_registered_ids: &HashSet<i32>,
        reg_c: &Arc<AtomicBool>,
        spec_c: &Arc<Mutex<Option<HotkeySpec>>>,
        err_c: &Arc<Mutex<Option<String>>>,
        cb_c: &Arc<dyn Fn(HotkeyAction) + Send + Sync>,
        pending_c: &Arc<Mutex<Option<PendingHotkeyUpdate>>>,
    ) {
        let mut registered_ids = initial_registered_ids.clone();
        let mut msg = MSG::default();

        loop {
            let ret = GetMessageW(&mut msg, None, 0, 0);
            if ret.0 <= 0 {
                break;
            }
            if msg.message == WM_HOTKEY {
                let id = msg.wParam.0 as i32;
                if let Some(action) = HotkeyAction::from_id(id) {
                    (cb_c)(action);
                }
            } else if msg.message == WM_UPDATE_HOTKEYS {
                if let Some(req) = pending_c.lock().take() {
                    let (statuses, summary_reg, region_spec, region_err) =
                        apply_multi_bindings_on_thread(&req.bindings, &mut registered_ids);
                    *spec_c.lock() = region_spec;
                    *err_c.lock() = region_err;
                    reg_c.store(summary_reg, Ordering::SeqCst);
                    let _ = req.reply_tx.send(statuses);
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        for id in registered_ids.drain() {
            let _ = UnregisterHotKey(None, id);
        }
        reg_c.store(false, Ordering::SeqCst);
    }

    pub fn update_hotkeys(
        &self,
        bindings: HashMap<HotkeyAction, Option<HotkeySpec>>,
    ) -> Result<Vec<ActionHotkeyStatus>, SnipletError> {
        let _guard = self.update_lock.lock();
        let tid = self.thread_id.load(Ordering::SeqCst);
        if tid == 0 || !self.alive.load(Ordering::SeqCst) {
            return Err(SnipletError::LifecycleError(
                "hotkey message loop is not running".into(),
            ));
        }

        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        *self.pending_update.lock() = Some(PendingHotkeyUpdate { bindings, reply_tx });

        let post_res =
            unsafe { PostThreadMessageW(tid, WM_UPDATE_HOTKEYS, WPARAM(0), LPARAM(0)) };
        if let Err(e) = post_res {
            *self.pending_update.lock() = None;
            return Err(SnipletError::LifecycleError(format!(
                "PostThreadMessageW(WM_UPDATE_HOTKEYS) failed: {e}"
            )));
        }

        match reply_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(statuses) => Ok(statuses),
            Err(_) => {
                *self.pending_update.lock() = None;
                Err(SnipletError::LifecycleError(
                    "timed out waiting for hotkey update".into(),
                ))
            }
        }
    }

    pub fn is_registered(&self) -> bool {
        self.registered.load(Ordering::SeqCst)
    }

    pub fn thread_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().clone()
    }

    pub fn active_spec(&self) -> Option<HotkeySpec> {
        *self.active_spec.lock()
    }

    pub fn simulate_trigger(&self) {
        (self.callback)(HotkeyAction::CaptureRegion);
    }

    pub fn simulate_action(&self, action: HotkeyAction) {
        (self.callback)(action);
    }

    pub fn post_wm_hotkey(&self) -> bool {
        let tid = self.thread_id.load(Ordering::SeqCst);
        if tid != 0 && self.alive.load(Ordering::SeqCst) {
            unsafe {
                PostThreadMessageW(tid, WM_HOTKEY, WPARAM(HOTKEY_ID as usize), LPARAM(0)).is_ok()
            }
        } else {
            false
        }
    }

    pub fn shutdown(&self) {
        let tid = self.thread_id.load(Ordering::SeqCst);
        if tid != 0 && self.alive.load(Ordering::SeqCst) {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.join_handle.lock().take() {
            let _ = handle.join();
        }
        *self.pending_update.lock() = None;
        self.registered.store(false, Ordering::SeqCst);
        self.alive.store(false, Ordering::SeqCst);
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn build_hotkey_candidates(primary: HotkeySpec) -> Vec<HotkeySpec> {
    let mut out = vec![primary];
    let fallback_ctrl_shift_s = HotkeySpec {
        modifiers: MOD_CONTROL.0 | MOD_SHIFT.0 | MOD_NOREPEAT.0,
        vk: VK_S,
    };
    if !out.contains(&fallback_ctrl_shift_s) {
        out.push(fallback_ctrl_shift_s);
    }
    let fallback_f1 = HotkeySpec {
        modifiers: MOD_NOREPEAT.0,
        vk: VK_F1,
    };
    if !out.contains(&fallback_f1) {
        out.push(fallback_f1);
    }
    out
}

pub struct AppLifecycleState {
    pub tray_created: AtomicBool,
    pub hotkey_registered: AtomicBool,
    pub shutting_down: AtomicBool,
    pub cleaned_up: AtomicBool,
    pub hotkey_error: Mutex<Option<String>>,
    single_instance: Mutex<Option<SingleInstanceGuard>>,
    hotkey_manager: Mutex<Option<Arc<HotkeyManager>>>,
    scroll_manager: Mutex<Option<Arc<ScrollCaptureManager>>>,
}

impl Default for AppLifecycleState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLifecycleState {
    pub fn new() -> Self {
        Self {
            tray_created: AtomicBool::new(false),
            hotkey_registered: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            cleaned_up: AtomicBool::new(false),
            hotkey_error: Mutex::new(None),
            single_instance: Mutex::new(None),
            hotkey_manager: Mutex::new(None),
            scroll_manager: Mutex::new(None),
        }
    }

    pub fn set_single_instance(&self, guard: SingleInstanceGuard) {
        *self.single_instance.lock() = Some(guard);
    }

    pub fn set_scroll_manager(&self, scroll: Arc<ScrollCaptureManager>) {
        *self.scroll_manager.lock() = Some(scroll);
    }

    pub fn set_hotkey_manager(&self, mgr: HotkeyManager) {
        self.hotkey_registered
            .store(mgr.is_registered(), Ordering::SeqCst);
        *self.hotkey_error.lock() = mgr.error();
        *self.hotkey_manager.lock() = Some(Arc::new(mgr));
    }

    pub fn update_hotkeys(
        &self,
        bindings: HashMap<HotkeyAction, Option<HotkeySpec>>,
    ) -> Result<Vec<ActionHotkeyStatus>, SnipletError> {
        let mgr = self.hotkey_manager.lock().clone().ok_or_else(|| {
            SnipletError::LifecycleError("hotkey manager is not initialized".into())
        })?;
        let statuses = mgr.update_hotkeys(bindings)?;
        self.hotkey_registered
            .store(mgr.is_registered(), Ordering::SeqCst);
        *self.hotkey_error.lock() = mgr.error();
        Ok(statuses)
    }

    pub fn set_tray_created(&self, created: bool) {
        self.tray_created.store(created, Ordering::SeqCst);
    }

    pub fn set_hotkey_registered(&self, registered: bool) {
        self.hotkey_registered.store(registered, Ordering::SeqCst);
    }

    pub fn set_hotkey_error(&self, err: Option<String>) {
        *self.hotkey_error.lock() = err;
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    pub fn is_cleaned_up(&self) -> bool {
        self.cleaned_up.load(Ordering::SeqCst)
    }

    pub fn request_shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
    }

    pub fn simulate_hotkey_trigger(&self) -> bool {
        let mgr = self.hotkey_manager.lock().clone();
        if let Some(mgr) = mgr {
            mgr.simulate_trigger();
            true
        } else {
            false
        }
    }

    pub fn status_dto(&self) -> LifecycleStatusDto {
        LifecycleStatusDto {
            tray_created: self.tray_created.load(Ordering::SeqCst),
            hotkey_registered: self.hotkey_registered.load(Ordering::SeqCst),
            hotkey_error: self.hotkey_error.lock().clone(),
            shutting_down: self.shutting_down.load(Ordering::SeqCst),
            cleaned_up: self.cleaned_up.load(Ordering::SeqCst),
        }
    }

    pub fn cleanup(&self, app_handle: Option<&AppHandle>) {
        self.shutting_down.store(true, Ordering::SeqCst);

        if let Some(scroll) = self.scroll_manager.lock().take() {
            scroll.stop_if_active();
        }

        if let Some(mgr) = self.hotkey_manager.lock().take() {
            mgr.shutdown();
        }
        self.hotkey_registered.store(false, Ordering::SeqCst);

        if let Some(app) = app_handle {
            let _ = app.remove_tray_by_id(TRAY_ID);
            for (_label, window) in app.webview_windows() {
                let _ = window.close();
            }
        }

        *self.single_instance.lock() = None;
        self.cleaned_up.store(true, Ordering::SeqCst);
    }
}

pub fn load_embedded_tray_icon() -> Result<tauri::image::Image<'static>, SnipletError> {
    let png_bytes: &[u8] = include_bytes!("../icons/icon.png");
    let decoder = png::Decoder::new(Cursor::new(png_bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|e| SnipletError::DecodeError(format!("embedded icon decode header: {e}")))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| SnipletError::DecodeError("embedded icon buffer size unknown".into()))?;
    let mut raw = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut raw)
        .map_err(|e| SnipletError::DecodeError(format!("embedded icon decode frame: {e}")))?;
    raw.truncate(info.buffer_size());

    let rgba = match info.color_type {
        png::ColorType::Rgba => raw,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in raw.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        other => {
            return Err(SnipletError::DecodeError(format!(
                "unsupported embedded icon color type: {other:?}"
            )));
        }
    };

    Ok(tauri::image::Image::new_owned(rgba, info.width, info.height))
}

pub fn format_tray_capture_label(shortcut: &str) -> String {
    let s = shortcut.trim();
    if s.is_empty() {
        "区域 / 窗口截图 (未绑定)".to_string()
    } else {
        format!("区域 / 窗口截图 ({s})")
    }
}

pub fn format_tray_history_label(shortcut: &str) -> String {
    let s = shortcut.trim();
    if s.is_empty() {
        "打开截图历史 (未绑定)".to_string()
    } else {
        format!("打开截图历史 ({s})")
    }
}

pub struct TrayMenuHandles {
    pub capture_region_item: MenuItem<Wry>,
    pub open_history_item: MenuItem<Wry>,
}

pub fn create_tray_icon_with_shortcuts<F>(
    app: &AppHandle,
    state: &AppLifecycleState,
    capture_shortcut: &str,
    history_shortcut: &str,
    on_menu_action: F,
) -> Result<TrayMenuHandles, SnipletError>
where
    F: Fn(&AppHandle, &str) + Send + Sync + 'static,
{
    let item_region = MenuItem::with_id(
        app,
        "capture_region",
        format_tray_capture_label(capture_shortcut),
        true,
        None::<&str>,
    )?;
    let item_fullscreen =
        MenuItem::with_id(app, "capture_fullscreen", "全屏截图", true, None::<&str>)?;
    let item_scroll = MenuItem::with_id(app, "scroll_capture", "滚动长截图", true, None::<&str>)?;
    let item_history = MenuItem::with_id(
        app,
        "open_history",
        format_tray_history_label(history_shortcut),
        true,
        None::<&str>,
    )?;
    let item_settings = MenuItem::with_id(app, "open_settings", "设置...", true, None::<&str>)?;
    let item_exit = MenuItem::with_id(app, "exit_app", "退出 Sniplet", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &item_region,
            &item_fullscreen,
            &item_scroll,
            &item_history,
            &item_settings,
            &item_exit,
        ],
    )?;

    let icon = load_embedded_tray_icon()?;
    let action_cb = Arc::new(on_menu_action);
    let click_cb = Arc::clone(&action_cb);

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("Sniplet 截图")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app_handle, event| {
            action_cb(app_handle, event.id().as_ref());
        })
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                click_cb(tray.app_handle(), "open_history");
            }
        })
        .build(app)?;

    state.set_tray_created(true);
    Ok(TrayMenuHandles {
        capture_region_item: item_region,
        open_history_item: item_history,
    })
}

pub fn create_tray_icon<F>(
    app: &AppHandle,
    state: &AppLifecycleState,
    on_menu_action: F,
) -> Result<(), SnipletError>
where
    F: Fn(&AppHandle, &str) + Send + Sync + 'static,
{
    let _ = create_tray_icon_with_shortcuts(app, state, "F1", "F2", on_menu_action)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn single_instance_guard_enforces_exclusivity_and_releases_on_drop() {
        let name = format!(
            "Local\\Sniplet_UnitTest_Mutex_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        );
        let g1 = SingleInstanceGuard::acquire(&name).expect("first acquire should succeed");
        let err = SingleInstanceGuard::acquire(&name)
            .err()
            .expect("second acquire should fail");
        assert!(matches!(err, SnipletError::AlreadyRunning));
        drop(g1);

        let g2 = SingleInstanceGuard::acquire(&name).expect("acquire after drop should succeed");
        drop(g2);
    }

    #[test]
    fn hotkey_manager_triggers_and_shuts_down_cleanly() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = Arc::clone(&hits);
        let mgr = HotkeyManager::start(HotkeySpec::default(), move || {
            hits_c.fetch_add(1, Ordering::SeqCst);
        });
        assert!(mgr.thread_alive());
        mgr.simulate_trigger();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        mgr.shutdown();
        assert!(!mgr.thread_alive());
        assert!(!mgr.is_registered());
    }

    #[test]
    fn lifecycle_state_cleanup_updates_flags() {
        let state = AppLifecycleState::new();
        let name = format!("Local\\Sniplet_UnitTest_Lifecycle_{}", uuid::Uuid::new_v4());
        state.set_single_instance(SingleInstanceGuard::acquire(&name).unwrap());
        state.set_tray_created(true);
        let mgr = HotkeyManager::start(HotkeySpec::default(), || {});
        state.set_hotkey_manager(mgr);

        let before = state.status_dto();
        assert!(before.tray_created);
        assert!(!before.shutting_down);
        assert!(!before.cleaned_up);

        state.cleanup(None);
        let after = state.status_dto();
        assert!(after.shutting_down);
        assert!(after.cleaned_up);
        assert!(!after.hotkey_registered);
    }
}
