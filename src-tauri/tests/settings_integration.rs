use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use sniplet_lib::history::HistoryStore;
use sniplet_lib::lifecycle::HotkeyManager;
use sniplet_lib::settings::{
    format_hotkey_spec, parse_hotkey_str, parse_shortcuts_bindings, validate_settings,
    validate_shortcuts, SettingsStore, StartupManager,
};
use sniplet_lib::types::{
    AppSettings, CaptureSourceKind, HotkeyAction, HotkeySpec, ImageFormat, RgbaImageData,
    ShortcutsConfig, ThemeMode,
};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

fn solid_rgba(width: u32, height: u32, rgba: [u8; 4]) -> RgbaImageData {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        pixels.extend_from_slice(&rgba);
    }
    RgbaImageData::new(width, height, pixels).expect("valid RgbaImageData")
}

struct RegistrySubkeyGuard {
    subkey: String,
}

impl RegistrySubkeyGuard {
    fn new(subkey: String) -> Self {
        Self { subkey }
    }
}

impl Drop for RegistrySubkeyGuard {
    fn drop(&mut self) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(&self.subkey);
    }
}

#[test]
fn settings_defaults_store_roundtrip_clamp_and_validation() {
    let defaults = AppSettings::default();
    assert_eq!(defaults.shortcuts.capture_region, "F1");
    assert_eq!(defaults.shortcuts.capture_fullscreen, "Ctrl+Alt+F");
    assert_eq!(defaults.shortcuts.capture_scroll, "Ctrl+Alt+S");
    assert_eq!(defaults.shortcuts.open_history, "F2");
    assert_eq!(defaults.theme, ThemeMode::System);

    let spec_default = HotkeySpec::default();
    assert_eq!(spec_default.modifiers, 0x4000);
    assert_eq!(spec_default.vk, 0x70);
    assert_eq!(format_hotkey_spec(&spec_default), "F1");

    // Read-only initialization when path & parent directory do not exist.
    let tmp = tempfile::tempdir().expect("tempdir");
    let nested_path = tmp.path().join("nonexistent_dir").join("settings.json");
    let ro_store = SettingsStore::new(nested_path.clone()).expect("SettingsStore::new");
    assert!(
        !nested_path.exists(),
        "SettingsStore::new must not create missing settings.json"
    );
    assert!(
        !nested_path.parent().unwrap().exists(),
        "SettingsStore::new must not create missing parent directory"
    );
    assert_eq!(ro_store.get(), defaults);

    // Save + reload roundtrips all custom fields cleanly and normalizes shortcut strings.
    let custom_save_dir = tmp.path().join("exports").to_string_lossy().into_owned();
    let custom_history_dir = tmp.path().join("history").to_string_lossy().into_owned();
    let custom = AppSettings {
        shortcuts: ShortcutsConfig {
            capture_region: "f3".into(),
            capture_fullscreen: "shift+control+f".into(),
            capture_scroll: "alt+ctrl+s".into(),
            open_history: "printscreen".into(),
        },
        default_save_dir: custom_save_dir.clone(),
        history_dir: custom_history_dir.clone(),
        launch_at_startup: true,
        default_export_format: ImageFormat::Jpeg,
        jpeg_quality: 85,
        quick_save_without_dialog: true,
        hide_main_on_capture: false,
        history_max_items: 120,
        pin_default_opacity: 75,
        scroll_frame_delay_ms: 450,
        scroll_max_frames: 60,
        theme: ThemeMode::Dark,
    };

    let saved = ro_store.save(&custom).expect("save custom settings");
    assert!(nested_path.is_file());
    assert_eq!(saved.shortcuts.capture_region, "F3");
    assert_eq!(saved.shortcuts.capture_fullscreen, "Ctrl+Shift+F");
    assert_eq!(saved.shortcuts.capture_scroll, "Ctrl+Alt+S");
    assert_eq!(saved.shortcuts.open_history, "PrintScreen");
    assert_eq!(saved.theme, ThemeMode::Dark);

    let reloaded = SettingsStore::new(nested_path.clone()).expect("reload settings");
    assert_eq!(reloaded.get(), saved);

    // Switch to Light and back to System (reset) and verify persistence.
    let mut light_cfg = saved.clone();
    light_cfg.theme = ThemeMode::Light;
    let saved_light = ro_store.save(&light_cfg).expect("save light theme");
    assert_eq!(saved_light.theme, ThemeMode::Light);
    assert_eq!(
        SettingsStore::new(nested_path.clone()).expect("reload light").get().theme,
        ThemeMode::Light
    );
    let reset_saved = ro_store.save(&AppSettings::default()).expect("save default reset");
    assert_eq!(reset_saved.theme, ThemeMode::System);
    assert_eq!(
        SettingsStore::new(nested_path.clone()).expect("reload reset").get().theme,
        ThemeMode::System
    );

    // Corrupt JSON falls back cleanly to defaults.
    let corrupt_path = tmp.path().join("corrupt.json");
    std::fs::write(&corrupt_path, b"{not valid json!!!").expect("write corrupt json");
    let corrupt_store = SettingsStore::new(corrupt_path).expect("load corrupt settings");
    assert_eq!(corrupt_store.get(), AppSettings::default());

    // Out-of-range numeric values loaded from JSON are clamped cleanly; empty dirs fall back to defaults.
    let clamp_path = tmp.path().join("clamped.json");
    std::fs::write(
        &clamp_path,
        r#"{
            "default_save_dir": "  ",
            "history_dir": "",
            "jpeg_quality": 10,
            "history_max_items": 999,
            "pin_default_opacity": 5,
            "scroll_frame_delay_ms": 1,
            "scroll_max_frames": 999
        }"#,
    )
    .expect("write out-of-range json");
    let clamped = SettingsStore::new(clamp_path)
        .expect("load clamped settings")
        .get();
    assert_eq!(clamped.jpeg_quality, 50);
    assert_eq!(clamped.history_max_items, 200);
    assert_eq!(clamped.pin_default_opacity, 30);
    assert_eq!(clamped.scroll_frame_delay_ms, 100);
    assert_eq!(clamped.scroll_max_frames, 100);
    assert_eq!(clamped.default_save_dir, defaults.default_save_dir);
    assert_eq!(clamped.history_dir, defaults.history_dir);
    assert_eq!(clamped.theme, ThemeMode::System);

    // validate_settings rejects out-of-range numeric values and empty dirs.
    assert!(validate_settings(&defaults).is_ok());

    let invalid_cases: Vec<Box<dyn Fn(&mut AppSettings)>> = vec![
        Box::new(|s| s.jpeg_quality = 49),
        Box::new(|s| s.jpeg_quality = 101),
        Box::new(|s| s.history_max_items = 9),
        Box::new(|s| s.history_max_items = 201),
        Box::new(|s| s.pin_default_opacity = 29),
        Box::new(|s| s.pin_default_opacity = 101),
        Box::new(|s| s.scroll_frame_delay_ms = 99),
        Box::new(|s| s.scroll_frame_delay_ms = 1001),
        Box::new(|s| s.scroll_max_frames = 4),
        Box::new(|s| s.scroll_max_frames = 101),
        Box::new(|s| s.default_save_dir = "   ".into()),
        Box::new(|s| s.history_dir = String::new()),
    ];

    for mutate in invalid_cases {
        let mut s = defaults.clone();
        mutate(&mut s);
        assert!(
            validate_settings(&s).is_err(),
            "validate_settings must reject invalid config: {s:?}"
        );
    }
}

#[test]
fn parse_hotkey_str_and_validate_shortcuts_cover_valid_invalid_and_conflicts() {
    let valid = [
        ("F1", Some("F1")),
        ("F2", Some("F2")),
        ("Ctrl+Shift+A", Some("Ctrl+Shift+A")),
        ("Ctrl+Alt+S", Some("Ctrl+Alt+S")),
        ("PrintScreen", Some("PrintScreen")),
        ("", None),
        ("   ", None),
    ];

    for (raw, expected) in valid {
        let parsed = parse_hotkey_str(raw).unwrap_or_else(|e| panic!("failed to parse '{raw}': {e}"));
        let formatted = parsed.as_ref().map(format_hotkey_spec);
        assert_eq!(formatted.as_deref(), expected, "raw='{raw}'");
    }

    let invalid = [
        "Ctrl",
        "Shift",
        "Ctrl+Shift",
        "A",
        "Space",
        "Ctrl+UnknownKeyToken",
        "BogusMod+A",
        "Ctrl+Ctrl+A",
        "Ctrl++A",
        "F25",
    ];

    for raw in invalid {
        assert!(
            parse_hotkey_str(raw).is_err(),
            "parse_hotkey_str must reject '{raw}'"
        );
    }

    // Multiple empty shortcuts do not conflict.
    let all_empty = ShortcutsConfig {
        capture_region: String::new(),
        capture_fullscreen: String::new(),
        capture_scroll: String::new(),
        open_history: String::new(),
    };
    assert!(validate_shortcuts(&all_empty).is_ok());

    // Duplicate non-empty active bindings (capture_region vs open_history) must be rejected.
    let mut dup_exact = ShortcutsConfig::default();
    dup_exact.open_history = "F1".into();
    assert!(validate_shortcuts(&dup_exact).is_err());

    let mut dup_norm = ShortcutsConfig::default();
    dup_norm.capture_region = "Ctrl+Alt+F".into();
    dup_norm.open_history = "alt+control+f".into();
    assert!(validate_shortcuts(&dup_norm).is_err());

    // Legacy hidden fullscreen/scroll fields must not cause false conflicts with active hotkeys.
    let mut legacy_overlap = ShortcutsConfig::default();
    legacy_overlap.capture_fullscreen = "F1".into();
    legacy_overlap.capture_scroll = "F2".into();
    assert!(validate_shortcuts(&legacy_overlap).is_ok());
}

#[test]
fn hotkey_manager_live_update_hotkeys_and_shutdown() {
    let initial_cfg = ShortcutsConfig {
        capture_region: "Ctrl+Shift+Alt+F21".into(),
        capture_fullscreen: "Ctrl+Shift+Alt+F22".into(),
        capture_scroll: "Ctrl+Shift+Alt+F23".into(),
        open_history: "Ctrl+Shift+Alt+F24".into(),
    };
    let initial_bindings = parse_shortcuts_bindings(&initial_cfg).expect("initial bindings");

    let count = Arc::new(AtomicUsize::new(0));
    let count_c = Arc::clone(&count);
    let (mgr, initial_statuses) =
        HotkeyManager::start_multi(initial_bindings, move |_action| {
            count_c.fetch_add(1, Ordering::SeqCst);
        })
        .expect("HotkeyManager::start_multi");

    assert!(mgr.thread_alive());
    assert_eq!(initial_statuses.len(), 4);

    let updated_cfg = ShortcutsConfig {
        capture_region: "Ctrl+Shift+Alt+F19".into(),
        capture_fullscreen: String::new(),
        capture_scroll: "Ctrl+Shift+Alt+F20".into(),
        open_history: "Ctrl+Shift+Alt+F18".into(),
    };
    let updated_bindings = parse_shortcuts_bindings(&updated_cfg).expect("updated bindings");

    let statuses_after = mgr
        .update_hotkeys(updated_bindings)
        .expect("update_hotkeys should complete without deadlock");
    assert_eq!(statuses_after.len(), 4);

    let status_map: HashMap<HotkeyAction, (String, bool)> = statuses_after
        .iter()
        .map(|s| (s.action, (s.shortcut.clone(), s.registered)))
        .collect();
    assert_eq!(
        status_map.get(&HotkeyAction::CaptureRegion).map(|v| v.0.as_str()),
        Some("Ctrl+Shift+Alt+F19")
    );
    assert_eq!(
        status_map.get(&HotkeyAction::CaptureFullscreen),
        Some(&(String::new(), false))
    );
    assert_eq!(
        status_map.get(&HotkeyAction::CaptureScroll),
        Some(&(String::new(), false))
    );
    assert_eq!(
        status_map.get(&HotkeyAction::OpenHistory).map(|v| v.0.as_str()),
        Some("Ctrl+Shift+Alt+F18")
    );

    // Consecutive update also completes cleanly without deadlock.
    let second_bindings = parse_shortcuts_bindings(&ShortcutsConfig {
        capture_region: "Ctrl+Shift+Alt+F17".into(),
        capture_fullscreen: String::new(),
        capture_scroll: String::new(),
        open_history: String::new(),
    })
    .expect("second bindings");
    let second_statuses = mgr
        .update_hotkeys(second_bindings)
        .expect("second update_hotkeys");
    assert_eq!(second_statuses.len(), 4);

    // Simulate action callback works while running.
    mgr.simulate_action(HotkeyAction::OpenHistory);
    assert_eq!(count.load(Ordering::SeqCst), 1);

    mgr.shutdown();
    assert!(!mgr.thread_alive());
    assert!(!mgr.is_registered());
    assert!(mgr.update_hotkeys(HashMap::new()).is_err());
}

#[test]
fn history_store_set_max_items_and_switch_base_dir() {
    let dir_a_tmp = tempfile::tempdir().expect("tempdir a");
    let dir_b_tmp = tempfile::tempdir().expect("tempdir b");
    let dir_a = dir_a_tmp.path().join("hist_a");
    let dir_b = dir_b_tmp.path().join("hist_b");

    let store = HistoryStore::new(dir_a.clone()).expect("HistoryStore::new");
    let mut ids = Vec::new();
    let mut imgs = Vec::new();

    for i in 0..5u8 {
        let img = solid_rgba(10 + u32::from(i), 8 + u32::from(i), [i * 40, 100, 200, 255]);
        let meta = store
            .record(&img, CaptureSourceKind::Region)
            .expect("record entry");
        ids.push(meta.id);
        imgs.push(img);
    }
    assert_eq!(store.list().len(), 5);

    // Shrink max items to 3 -> oldest 2 entries (#0, #1) must be evicted from list and disk immediately.
    store.set_max_items(3).expect("set_max_items(3)");
    let after_shrink = store.list();
    assert_eq!(after_shrink.len(), 3);
    for evicted_id in &ids[0..2] {
        assert!(
            !dir_a.join(format!("{evicted_id}.png")).exists(),
            "evicted PNG for {evicted_id} must be deleted"
        );
    }
    let kept_ids: Vec<String> = ids[2..].to_vec();
    let listed_ids: HashSet<String> = after_shrink.iter().map(|e| e.id.clone()).collect();
    for kept in &kept_ids {
        assert!(listed_ids.contains(kept));
        assert!(dir_a.join(format!("{kept}.png")).is_file());
    }

    // Switch base_dir to dir_b -> entries & PNG files copied and readable from dir_b.
    store.switch_base_dir(dir_b.clone()).expect("switch_base_dir");
    assert_eq!(store.base_dir(), dir_b);

    let moved_list = store.list();
    assert_eq!(moved_list.len(), 3);
    for entry in &moved_list {
        let expected_png = dir_b.join(format!("{}.png", entry.id));
        assert!(expected_png.is_file(), "PNG must exist in dir_b: {expected_png:?}");
        assert_eq!(
            std::path::PathBuf::from(&entry.file_path),
            expected_png,
            "entry file_path must point into dir_b"
        );
        let raw_bytes = store
            .read_raw_png_bytes(&entry.id)
            .expect("read_raw_png_bytes")
            .expect("raw bytes present");
        assert!(raw_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    // Verify exact pixel round-trip after migration for newest entry (#4).
    assert_eq!(store.get_image(&ids[4]).expect("get_image in dir_b"), imgs[4]);

    // Calling switch_base_dir with canonical dir_b again is a clean no-op.
    let canon_b = std::fs::canonicalize(&dir_b).expect("canonicalize dir_b");
    store
        .switch_base_dir(canon_b)
        .expect("no-op switch_base_dir with canonical path");
    assert_eq!(store.list().len(), 3);
    assert_eq!(store.get_image(&ids[4]).expect("still readable"), imgs[4]);
}

#[test]
fn history_store_switch_base_dir_preserves_old_on_failure_and_leaves_no_orphans_on_truncation() {
    let root = tempfile::tempdir().expect("tempdir");
    let old_dir = root.path().join("old_dir");
    let blocking_file = root.path().join("not_a_directory.txt");
    std::fs::write(&blocking_file, b"regular file").expect("write blocking file");

    let store = HistoryStore::new(old_dir.clone()).expect("HistoryStore::new(old_dir)");
    store.set_max_items(3).expect("set_max_items(3)");

    let img1 = solid_rgba(8, 8, [10, 20, 30, 255]);
    let img2 = solid_rgba(8, 8, [40, 50, 60, 255]);
    let m1 = store.record(&img1, CaptureSourceKind::Region).expect("record 1");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let m2 = store.record(&img2, CaptureSourceKind::Region).expect("record 2");

    // 1. Failing switch_base_dir (target path is an existing regular file) must preserve old_dir & entries.
    assert!(store.switch_base_dir(blocking_file).is_err());
    assert_eq!(store.base_dir(), old_dir);
    assert_eq!(store.list().len(), 2);
    assert!(old_dir.join(format!("{}.png", m1.id)).is_file());
    assert!(old_dir.join(format!("{}.png", m2.id)).is_file());
    assert_eq!(store.get_image(&m1.id).expect("m1 readable"), img1);
    assert_eq!(store.get_image(&m2.id).expect("m2 readable"), img2);

    // 2. Merging old_dir (2 newer entries) + new_dir (2 older entries) with max_items=3 leaves no orphaned PNGs.
    let new_dir = root.path().join("new_dir_older");
    let old_older_dir = root.path().join("old_dir_older");

    let older_target_store = HistoryStore::new(new_dir.clone()).expect("HistoryStore::new(new_dir)");
    let b1 = older_target_store
        .record(&solid_rgba(6, 6, [1, 2, 3, 255]), CaptureSourceKind::Window)
        .expect("record b1");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let b2 = older_target_store
        .record(&solid_rgba(6, 6, [4, 5, 6, 255]), CaptureSourceKind::Window)
        .expect("record b2");
    drop(older_target_store);

    std::thread::sleep(std::time::Duration::from_millis(5));
    let newer_src_store = HistoryStore::new(old_older_dir).expect("HistoryStore::new(old_older_dir)");
    newer_src_store.set_max_items(3).expect("set_max_items(3)");
    let a1 = newer_src_store
        .record(&solid_rgba(6, 6, [7, 8, 9, 255]), CaptureSourceKind::Fullscreen)
        .expect("record a1");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let a2 = newer_src_store
        .record(&solid_rgba(6, 6, [10, 11, 12, 255]), CaptureSourceKind::Fullscreen)
        .expect("record a2");

    newer_src_store
        .switch_base_dir(new_dir.clone())
        .expect("switch_base_dir merges and truncates to 3");
    let merged = newer_src_store.list();
    assert_eq!(merged.len(), 3);
    let kept_ids: HashSet<String> = merged.iter().map(|e| e.id.clone()).collect();
    assert_eq!(
        kept_ids,
        HashSet::from([a2.id.clone(), a1.id.clone(), b2.id.clone()])
    );
    assert!(!new_dir.join(format!("{}.png", b1.id)).exists(), "evicted b1.png must not linger");

    let png_files_in_new: Vec<String> = std::fs::read_dir(&new_dir)
        .expect("read new_dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("png"))
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    assert_eq!(
        png_files_in_new.len(),
        3,
        "new_dir must contain no orphaned .png files: {png_files_in_new:?}"
    );
}

#[test]
fn startup_manager_isolated_hkcu_enable_disable_and_cleanup() {
    let subkey = format!("Software\\Sniplet_Test_Run_{}", uuid::Uuid::new_v4());
    let _guard = RegistrySubkeyGuard::new(subkey.clone());
    let mgr = StartupManager::with_subkey(subkey.clone());

    assert!(!mgr.is_enabled().expect("initial is_enabled"));
    assert_eq!(mgr.read_value().expect("initial read_value"), None);

    mgr.set_enabled(true).expect("enable startup");
    assert!(mgr.is_enabled().expect("is_enabled after enable"));
    let val = mgr
        .read_value()
        .expect("read_value after enable")
        .expect("registry value should exist");
    assert!(!val.is_empty());

    mgr.set_enabled(false).expect("disable startup");
    assert!(!mgr.is_enabled().expect("is_enabled after disable"));
    assert_eq!(mgr.read_value().expect("read_value after disable"), None);

    // Idempotent disable must succeed cleanly.
    mgr.set_enabled(false).expect("idempotent disable");
    assert!(!mgr.is_enabled().expect("still disabled"));

    drop(_guard);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    assert!(
        hkcu.open_subkey(&subkey).is_err(),
        "temporary HKCU test subkey must be removed after cleanup"
    );
}
