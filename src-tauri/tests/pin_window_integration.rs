use std::process::Command;

use sniplet_lib::pin::inspect_hwnd_attributes;
use sniplet_lib::types::{RectI32, SnipletError};
use windows::core::PCWSTR;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

#[test]
fn inspect_hwnd_attributes_validates_handles() {
    assert!(matches!(
        inspect_hwnd_attributes(0),
        Err(SnipletError::InvalidArgument(_))
    ));

    unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let title: Vec<u16> = "SnipletPinAttrProbe\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            40,
            50,
            100,
            80,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .expect("CreateWindowExW probe should succeed");

        let attrs = inspect_hwnd_attributes(hwnd.0 as isize).expect("inspect probe");
        assert!(attrs.is_topmost);
        assert!(!attrs.has_caption);
        assert_eq!(attrs.rect.x, 40);
        assert_eq!(attrs.rect.y, 50);
        assert_eq!(attrs.rect.width, 100);
        assert_eq!(attrs.rect.height, 80);

        let raw = hwnd.0 as isize;
        let _ = DestroyWindow(hwnd);
        assert!(matches!(
            inspect_hwnd_attributes(raw),
            Err(SnipletError::NotFound(_))
        ));
    }
}

#[test]
fn smoke_pin_test_verifies_topmost_borderless_move_resize_and_independent_close() {
    let exe = env!("CARGO_BIN_EXE_sniplet");
    let tmp = tempfile::tempdir().expect("tempdir");
    let report_path = tmp.path().join("pin-report.json");

    let output = Command::new(exe)
        .arg("--smoke-pin-test")
        .arg("--report-file")
        .arg(&report_path)
        .output()
        .expect("failed to execute sniplet.exe --smoke-pin-test");

    assert!(
        output.status.success(),
        "sniplet --smoke-pin-test exited with {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let report_raw =
        std::fs::read_to_string(&report_path).expect("smoke-pin-test must write JSON report file");
    let report: serde_json::Value =
        serde_json::from_str(&report_raw).expect("pin report must be valid JSON");

    assert!(report["main_pid"].as_u64().unwrap_or(0) > 0);
    assert!(report["pin_hwnd"].as_i64().unwrap_or(0) != 0);
    assert_eq!(report["ex_style_topmost"].as_bool(), Some(true));
    assert_eq!(report["has_caption"].as_bool(), Some(false));
    assert_eq!(report["pin_closed_cleanly"].as_bool(), Some(true));
    assert_eq!(report["main_still_alive"].as_bool(), Some(true));

    let initial_rect: RectI32 = serde_json::from_value(report["initial_rect"].clone())
        .expect("initial_rect must deserialize as RectI32");
    let moved_rect: RectI32 = serde_json::from_value(report["moved_rect"].clone())
        .expect("moved_rect must deserialize as RectI32");
    let resized_rect: RectI32 = serde_json::from_value(report["resized_rect"].clone())
        .expect("resized_rect must deserialize as RectI32");

    assert_eq!(moved_rect.x, initial_rect.x + 20);
    assert_eq!(moved_rect.y, initial_rect.y + 20);
    assert_eq!(resized_rect.width, 240);
    assert_eq!(resized_rect.height, 180);
}
