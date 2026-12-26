use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use sniplet_lib::lifecycle::{AppLifecycleState, HotkeyManager, SingleInstanceGuard};
use sniplet_lib::types::{HotkeySpec, SnipletError};

#[test]
fn single_instance_guard_enforces_exclusivity_and_releases() {
    let mutex_name = format!(
        "Local\\Sniplet_IntTest_Mutex_{}_{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    );

    let first = SingleInstanceGuard::acquire(&mutex_name)
        .expect("first acquire of unique mutex should succeed");
    assert_eq!(first.mutex_name(), mutex_name);

    let dup = SingleInstanceGuard::acquire(&mutex_name);
    assert!(
        matches!(dup, Err(SnipletError::AlreadyRunning)),
        "second acquire with same mutex name must return AlreadyRunning"
    );

    drop(first);

    let reacquired = SingleInstanceGuard::acquire(&mutex_name)
        .expect("acquire after dropping first guard should succeed");
    drop(reacquired);
}

#[test]
fn hotkey_manager_lifecycle_trigger_and_cleanup() {
    let trigger_count = Arc::new(AtomicUsize::new(0));
    let tc = Arc::clone(&trigger_count);

    let mgr = HotkeyManager::start(HotkeySpec::default(), move || {
        tc.fetch_add(1, Ordering::SeqCst);
    });
    assert!(mgr.thread_alive(), "hotkey message loop thread must be alive");

    // In UI-restricted sandboxes or when another app owns the hotkey, RegisterHotKey may
    // report an error cleanly without panicking; when registered, active_spec must be Some.
    if mgr.is_registered() {
        assert!(mgr.active_spec().is_some());
    } else {
        assert!(
            mgr.error().is_some(),
            "unregistered hotkey must record diagnostic error"
        );
    }

    mgr.simulate_trigger();
    assert_eq!(trigger_count.load(Ordering::SeqCst), 1);

    if mgr.post_wm_hotkey() {
        for _ in 0..40 {
            if trigger_count.load(Ordering::SeqCst) >= 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(trigger_count.load(Ordering::SeqCst), 2);
    }

    mgr.shutdown();
    assert!(!mgr.thread_alive(), "hotkey thread must exit after shutdown");
    assert!(
        !mgr.is_registered(),
        "hotkey must be unregistered after shutdown"
    );
}

#[test]
fn app_lifecycle_state_tracks_tray_hotkey_and_cleanup() {
    let state = AppLifecycleState::new();
    let mutex_name = format!(
        "Local\\Sniplet_IntTest_Lifecycle_{}",
        uuid::Uuid::new_v4()
    );
    state.set_single_instance(SingleInstanceGuard::acquire(&mutex_name).unwrap());
    state.set_tray_created(true);

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = Arc::clone(&hits);
    let mgr = HotkeyManager::start(HotkeySpec::default(), move || {
        hits_c.fetch_add(1, Ordering::SeqCst);
    });
    state.set_hotkey_manager(mgr);

    assert!(state.simulate_hotkey_trigger());
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let before = state.status_dto();
    assert!(before.tray_created);
    assert!(!before.shutting_down);
    assert!(!before.cleaned_up);

    state.cleanup(None);
    let after = state.status_dto();
    assert!(after.shutting_down);
    assert!(after.cleaned_up);
    assert!(!after.hotkey_registered);
    assert!(state.is_shutting_down());
    assert!(state.is_cleaned_up());

    // Mutex should be released during cleanup so acquiring it again succeeds.
    let reacquired = SingleInstanceGuard::acquire(&mutex_name)
        .expect("single-instance mutex should be released after cleanup");
    drop(reacquired);
}

#[test]
fn binary_smoke_test_exit_creates_tray_and_cleans_up_resources() {
    let exe = env!("CARGO_BIN_EXE_sniplet");
    let tmp = tempfile::tempdir().expect("tempdir");
    let report_path = tmp.path().join("lifecycle-report.json");

    let output = Command::new(exe)
        .arg("--smoke-test-exit")
        .arg("--report-file")
        .arg(&report_path)
        .output()
        .expect("failed to execute sniplet.exe --smoke-test-exit");

    assert!(
        output.status.success(),
        "sniplet --smoke-test-exit exited with {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let report_raw = std::fs::read_to_string(&report_path)
        .expect("smoke-test-exit must write JSON report file");
    let report: serde_json::Value =
        serde_json::from_str(&report_raw).expect("report must be valid JSON");

    assert_eq!(report["tray_created"].as_bool(), Some(true));
    assert_eq!(report["cleaned_up"].as_bool(), Some(true));
    assert_eq!(report["exit_code"].as_i64(), Some(0));

    let hotkey_registered = report["hotkey_registered"]
        .as_bool()
        .expect("hotkey_registered bool must be present");
    if !hotkey_registered {
        let err_msg = report["hotkey_error"].as_str().unwrap_or_default();
        assert!(
            !err_msg.is_empty(),
            "if hotkey_registered is false, hotkey_error must explain why"
        );
    }
}
