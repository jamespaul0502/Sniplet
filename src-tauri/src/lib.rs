pub mod annotate;
pub mod capture;
pub mod commands;
pub mod history;
pub mod lifecycle;
pub mod pin;
pub mod scroll;
pub mod settings;
pub mod types;

pub use crate::types::{
    ActionHotkeyStatus, AppSettings, HotkeyAction, ShortcutsConfig, UpdateSettingsResponse,
};

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tauri::{Emitter, Manager, RunEvent, WindowEvent};

use crate::commands::AppState;
use crate::lifecycle::{
    create_tray_icon_with_shortcuts, AppLifecycleState, HotkeyManager, SingleInstanceGuard,
    DEFAULT_SINGLE_INSTANCE_MUTEX,
};
use crate::settings::parse_shortcuts_bindings;
use crate::types::{CaptureSourceKind, RectI32, RgbaImageData};

fn write_atomic_report(path: &str, json: &str) -> std::io::Result<()> {
    let tmp = format!("{path}.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn run() {
    capture::ensure_per_monitor_v2_dpi();

    let args: Vec<String> = std::env::args().collect();
    let smoke_test_exit = args.iter().any(|a| a == "--smoke-test-exit");
    let smoke_pin_test = args.iter().any(|a| a == "--smoke-pin-test");
    let report_file = args
        .windows(2)
        .find(|w| w[0] == "--report-file")
        .map(|w| w[1].clone());

    let lifecycle = Arc::new(AppLifecycleState::new());

    let mutex_name = if smoke_test_exit {
        format!("Local\\Sniplet_Smoke_{}", std::process::id())
    } else if smoke_pin_test {
        format!("Local\\Sniplet_SmokePin_{}", std::process::id())
    } else {
        DEFAULT_SINGLE_INSTANCE_MUTEX.to_string()
    };

    match SingleInstanceGuard::acquire(&mutex_name) {
        Ok(guard) => lifecycle.set_single_instance(guard),
        Err(err) => {
            eprintln!("Sniplet failed to acquire single-instance guard: {err}");
            std::process::exit(1);
        }
    }

    let app_state = AppState::new(Arc::clone(&lifecycle))
        .expect("failed to initialize Sniplet application state");

    let lifecycle_setup = Arc::clone(&lifecycle);
    let lifecycle_win = Arc::clone(&lifecycle);
    let lifecycle_run = Arc::clone(&lifecycle);
    let state_setup = app_state.clone();
    let state_win = app_state.clone();
    let state_run = app_state.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app_state.clone())
        .invoke_handler(tauri::generate_handler![
            commands::start_capture_session,
            commands::get_active_capture_session,
            commands::capture_region_now,
            commands::enumerate_windows_cmd,
            commands::capture_window_cmd,
            commands::export_annotated_image,
            commands::save_image_dialog_or_path,
            commands::copy_annotated_to_clipboard,
            commands::read_clipboard_image_data_url,
            commands::pin_annotated_image,
            commands::get_pin_data,
            commands::move_pin_window,
            commands::resize_pin_window,
            commands::close_pin_window,
            commands::copy_pin_image,
            commands::save_pin_image,
            commands::start_scroll_capture,
            commands::stop_scroll_capture,
            commands::get_scroll_capture_status,
            commands::export_scroll_result,
            commands::list_history,
            commands::get_history_image_data_url,
            commands::get_history_thumbnail_data_url,
            commands::copy_history_item,
            commands::save_history_item,
            commands::pin_history_item,
            commands::open_history_for_annotation,
            commands::open_history_preview_window,
            commands::open_history_editor_window,
            commands::export_history_annotated_cmd,
            commands::delete_history_item,
            commands::open_scroll_capture_mode,
            commands::trigger_region_capture_cmd,
            commands::trigger_fullscreen_capture_cmd,
            commands::show_overlay_ready_cmd,
            commands::hide_overlay_cmd,
            commands::close_scroll_hud_cmd,
            commands::get_lifecycle_state,
            commands::exit_app,
            commands::get_settings,
            commands::update_settings,
            commands::reset_settings,
            commands::pick_directory,
        ])
        .setup(move |app| {
            let app_handle = app.handle().clone();
            if let Some(main_win) = app_handle.get_webview_window("main") {
                commands::apply_win11_rounded_corners(&main_win);
            }
            let lc_hotkey = Arc::clone(&lifecycle_setup);
            let handle_for_hotkey = app_handle.clone();

            let initial_settings = state_setup.settings.get();
            let bindings =
                parse_shortcuts_bindings(&initial_settings.shortcuts).unwrap_or_default();

            let (hotkey_mgr, _statuses) = HotkeyManager::start_multi(bindings, move |action| {
                if lc_hotkey.is_shutting_down() {
                    return;
                }
                let h = handle_for_hotkey.clone();
                match action {
                    HotkeyAction::CaptureRegion => {
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = commands::trigger_capture_and_open_overlay(
                                &h,
                                CaptureSourceKind::Region,
                                None,
                            );
                        });
                    }
                    HotkeyAction::CaptureFullscreen => {
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = commands::trigger_capture_and_open_overlay(
                                &h,
                                CaptureSourceKind::Fullscreen,
                                Some("annotate"),
                            );
                        });
                    }
                    HotkeyAction::CaptureScroll => {
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = commands::trigger_capture_and_open_overlay(
                                &h,
                                CaptureSourceKind::Scroll,
                                Some("scroll"),
                            );
                        });
                    }
                    HotkeyAction::OpenHistory => {
                        if let Some(main_win) = h.get_webview_window("main") {
                            commands::show_main_window_clean(&main_win);
                        }
                    }
                }
            })
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

            lifecycle_setup.set_hotkey_manager(hotkey_mgr);

            let lc_tray = Arc::clone(&lifecycle_setup);
            let state_tray = state_setup.clone();
            let tray_handles = create_tray_icon_with_shortcuts(
                &app_handle,
                &lifecycle_setup,
                &initial_settings.shortcuts.capture_region,
                &initial_settings.shortcuts.open_history,
                move |handle, action| match action {
                    "capture_region" => {
                        let h = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = commands::trigger_capture_and_open_overlay(
                                &h,
                                CaptureSourceKind::Region,
                                None,
                            );
                        });
                    }
                    "capture_fullscreen" => {
                        let h = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = commands::trigger_capture_and_open_overlay(
                                &h,
                                CaptureSourceKind::Fullscreen,
                                Some("annotate"),
                            );
                        });
                    }
                    "scroll_capture" => {
                        let h = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = commands::trigger_capture_and_open_overlay(
                                &h,
                                CaptureSourceKind::Scroll,
                                Some("scroll"),
                            );
                        });
                    }
                    "open_history" => {
                        if let Some(main_win) = handle.get_webview_window("main") {
                            commands::show_main_window_clean(&main_win);
                        }
                    }
                    "open_settings" => {
                        if let Some(main_win) = handle.get_webview_window("main") {
                            commands::show_main_window_clean(&main_win);
                        }
                        let _ = handle.emit_to("main", "sniplet://open-settings", ());
                    }
                    "exit_app" => {
                        let h = handle.clone();
                        let lc = Arc::clone(&lc_tray);
                        let pins = Arc::clone(&state_tray.pins);
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = pin::close_all_pins(&h, &pins);
                            lc.cleanup(Some(&h));
                            h.exit(0);
                        });
                    }
                    _ => {}
                },
            )?;

            *state_setup.tray_capture_item.lock() = Some(tray_handles.capture_region_item);
            *state_setup.tray_history_item.lock() = Some(tray_handles.open_history_item);

            if smoke_test_exit {
                let status = lifecycle_setup.status_dto();
                lifecycle_setup.cleanup(Some(&app_handle));
                let after = lifecycle_setup.status_dto();
                let report = serde_json::json!({
                    "tray_created": status.tray_created,
                    "hotkey_registered": status.hotkey_registered,
                    "hotkey_error": status.hotkey_error,
                    "cleaned_up": after.cleaned_up,
                    "exit_code": 0
                });
                let json = report.to_string();
                if let Some(path) = report_file.as_ref() {
                    write_atomic_report(path, &json)?;
                }
                println!("{json}");
                app_handle.exit(0);
                return Ok(());
            }

            if smoke_pin_test {
                let h = app_handle.clone();
                let lc = Arc::clone(&lifecycle_setup);
                let pins = Arc::clone(&app_state.pins);
                let rfile = report_file.clone();
                std::thread::Builder::new()
                    .name("sniplet-smoke-pin-test".into())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(200));
                        let exit_code = run_smoke_pin_sequence(&h, &lc, &pins, rfile.as_deref());
                        let _ = pin::close_all_pins(&h, &pins);
                        lc.cleanup(Some(&h));
                        h.exit(exit_code);
                    })
                    .map_err(|e| {
                        std::io::Error::new(
                            std::io::ErrorKind::Other,
                            format!("failed to spawn smoke-pin thread: {e}"),
                        )
                    })?;
            }

            Ok(())
        })
        .on_window_event(move |window, event| {
            let label = window.label().to_string();
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    if !lifecycle_win.is_shutting_down() {
                        if label == "main" {
                            api.prevent_close();
                            let _ = window.hide();
                        } else if label == "overlay" {
                            api.prevent_close();
                            let _ = window.hide();
                            *state_win.active_session.lock() = None;
                        } else if label == "scroll" {
                            api.prevent_close();
                            state_win.scroll.stop_if_active();
                            let _ = window.hide();
                        } else if let Some(pin_id) = label.strip_prefix("pin-") {
                            state_win.pins.pins.lock().remove(pin_id);
                        }
                    }
                }
                WindowEvent::Destroyed => {
                    if label == "overlay" {
                        state_win.overlay_ready.store(false, Ordering::SeqCst);
                    } else if label == "scroll" {
                        state_win.scroll_hud_ready.store(false, Ordering::SeqCst);
                    }
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Sniplet Tauri application");

    app.run(move |app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            if !lifecycle_run.is_shutting_down() {
                api.prevent_exit();
            } else if !lifecycle_run.is_cleaned_up() {
                let _ = pin::close_all_pins(app_handle, &state_run.pins);
                lifecycle_run.cleanup(Some(app_handle));
            }
        }
    });
}

fn run_smoke_pin_sequence(
    app: &tauri::AppHandle,
    lifecycle: &AppLifecycleState,
    pins: &pin::PinManager,
    report_file: Option<&str>,
) -> i32 {
    let w = 160u32;
    let h = 120u32;
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            pixels.push((x % 255) as u8);
            pixels.push((y % 255) as u8);
            pixels.push(180);
            pixels.push(255);
        }
    }
    let img = match RgbaImageData::new(w, h, pixels) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("smoke-pin-test image build failed: {e}");
            return 1;
        }
    };

    let init_bounds = RectI32 {
        x: 100,
        y: 100,
        width: w,
        height: h,
    };

    let info = match pin::create_pin_window(app, pins, img, init_bounds) {
        Ok(info) => info,
        Err(e) => {
            eprintln!("smoke-pin-test create_pin_window failed: {e}");
            return 1;
        }
    };

    std::thread::sleep(Duration::from_millis(150));

    let hwnd_opt = pins.pins.lock().get(&info.pin_id).and_then(|s| s.hwnd);
    let hwnd = match hwnd_opt {
        Some(h) if h != 0 => h,
        _ => {
            eprintln!("smoke-pin-test missing HWND for pin window");
            return 1;
        }
    };

    let initial_attrs = match pin::inspect_hwnd_attributes(hwnd) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("smoke-pin-test initial inspect failed: {e}");
            return 1;
        }
    };

    if let Err(e) = pin::move_pin_window(
        app,
        pins,
        &info.pin_id,
        initial_attrs.rect.x + 20,
        initial_attrs.rect.y + 20,
    ) {
        eprintln!("smoke-pin-test move failed: {e}");
        return 1;
    }
    std::thread::sleep(Duration::from_millis(80));
    let moved_attrs = match pin::inspect_hwnd_attributes(hwnd) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("smoke-pin-test moved inspect failed: {e}");
            return 1;
        }
    };

    if let Err(e) = pin::resize_pin_window(app, pins, &info.pin_id, 240, 180) {
        eprintln!("smoke-pin-test resize failed: {e}");
        return 1;
    }
    std::thread::sleep(Duration::from_millis(80));
    let resized_attrs = match pin::inspect_hwnd_attributes(hwnd) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("smoke-pin-test resized inspect failed: {e}");
            return 1;
        }
    };

    if let Err(e) = pin::close_pin_window(app, pins, &info.pin_id) {
        eprintln!("smoke-pin-test close failed: {e}");
        return 1;
    }

    let mut pin_closed_cleanly = false;
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(25));
        if pin::inspect_hwnd_attributes(hwnd).is_err() && pins.list().is_empty() {
            pin_closed_cleanly = true;
            break;
        }
    }

    let main_still_alive =
        !lifecycle.is_shutting_down() && app.get_webview_window("main").is_some();

    let report = serde_json::json!({
        "main_pid": std::process::id(),
        "pin_hwnd": hwnd,
        "ex_style_topmost": initial_attrs.is_topmost,
        "has_caption": initial_attrs.has_caption,
        "initial_rect": initial_attrs.rect,
        "moved_rect": moved_attrs.rect,
        "resized_rect": resized_attrs.rect,
        "pin_closed_cleanly": pin_closed_cleanly,
        "main_still_alive": main_still_alive,
    });
    let json = report.to_string();
    if let Some(path) = report_file {
        if let Err(e) = write_atomic_report(path, &json) {
            eprintln!("smoke-pin-test write_atomic_report failed: {e}");
            return 1;
        }
    }
    println!("{json}");
    0
}
