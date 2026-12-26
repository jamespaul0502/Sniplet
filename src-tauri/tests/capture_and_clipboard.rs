use std::sync::mpsc;
use std::thread;

use sniplet_lib::capture::{
    capture_fullscreen, capture_region, capture_window, copy_image_to_clipboard, crop_rgba,
    encode_png_data_url, enumerate_windows, load_image, read_image_from_clipboard, save_image,
};
use sniplet_lib::types::{ImageFormat, RectI32, RgbaImageData, SnipletError};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, HANDLE, HWND, LPARAM, LRESULT, RECT, WAIT_ABANDONED, WAIT_OBJECT_0,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, UpdateWindow,
    HBRUSH, HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, ReleaseMutex, WaitForSingleObject, INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, PostMessageW,
    PostQuitMessage, RegisterClassW, SetWindowPos, ShowWindow, TranslateMessage, HWND_TOPMOST, MSG,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOW, WM_CLOSE, WM_DESTROY, WM_PAINT, WNDCLASSW,
    WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

struct ClipboardProcessLock(HANDLE);

impl ClipboardProcessLock {
    fn acquire() -> Self {
        let name: Vec<u16> = "Local\\Sniplet_Test_Clipboard_Mutex\0"
            .encode_utf16()
            .collect();
        unsafe {
            let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()))
                .expect("CreateMutexW for clipboard test mutex");
            let wait = WaitForSingleObject(handle, INFINITE);
            assert!(wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED);
            Self(handle)
        }
    }
}

impl Drop for ClipboardProcessLock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

fn is_sandbox_access_denied(msg: &str) -> bool {
    msg.contains("0x80070005") || msg.contains("E_ACCESSDENIED") || msg.contains("拒绝访问")
}

fn make_pattern_image(width: u32, height: u32) -> RgbaImageData {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            // Smooth blocks so even lossy JPEG preserves close color values.
            let bx = (x / 8) * 37;
            let by = (y / 8) * 53;
            pixels.push(((bx + 40) % 256) as u8);
            pixels.push(((by + 80) % 256) as u8);
            pixels.push(((bx ^ by) % 256) as u8);
            pixels.push(255);
        }
    }
    RgbaImageData::new(width, height, pixels).unwrap()
}

unsafe extern "system" fn capture_test_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let brush: HBRUSH = CreateSolidBrush(COLORREF(0x0040_80C0));
            let _ = FillRect(hdc, &ps.rcPaint, brush);
            let _ = DeleteObject(HGDIOBJ(brush.0));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[test]
fn fullscreen_region_and_crop_capture_return_consistent_dimensions() {
    let (vrect, full) = capture_fullscreen().expect("capture_fullscreen should succeed");
    assert!(vrect.width > 0 && vrect.height > 0);
    assert_eq!(full.width, vrect.width);
    assert_eq!(full.height, vrect.height);
    assert_eq!(
        full.pixels.len(),
        (vrect.width as usize) * (vrect.height as usize) * 4
    );

    let crop_w = vrect.width.min(64);
    let crop_h = vrect.height.min(48);
    let local_rect = RectI32 {
        x: 0,
        y: 0,
        width: crop_w,
        height: crop_h,
    };
    let cropped = crop_rgba(&full, local_rect).expect("crop_rgba should succeed");
    assert_eq!(cropped.width, crop_w);
    assert_eq!(cropped.height, crop_h);
    assert_eq!(cropped.pixels.len(), (crop_w as usize) * (crop_h as usize) * 4);

    // First row of crop at (0, 0) must equal first row of full image.
    let row_bytes = (crop_w as usize) * 4;
    assert_eq!(&cropped.pixels[..row_bytes], &full.pixels[..row_bytes]);

    let region = capture_region(RectI32 {
        x: vrect.x,
        y: vrect.y,
        width: crop_w,
        height: crop_h,
    })
    .expect("capture_region should succeed");
    assert_eq!(region.width, crop_w);
    assert_eq!(region.height, crop_h);
    assert_eq!(region.pixels.len(), (crop_w as usize) * (crop_h as usize) * 4);

    // Reject invalid region parameters
    assert!(capture_region(RectI32 {
        x: 0,
        y: 0,
        width: 0,
        height: 16
    })
    .is_err());
    assert!(crop_rgba(
        &full,
        RectI32 {
            x: 0,
            y: 0,
            width: full.width + 10,
            height: 10
        }
    )
    .is_err());
}

#[test]
fn enumerate_and_capture_win32_window() {
    let (ready_tx, ready_rx) = mpsc::sync_channel::<isize>(1);
    let class_name_str = format!("SnipletCaptureWin_{}\0", uuid::Uuid::new_v4());

    let handle = thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let class_w: Vec<u16> = class_name_str.encode_utf16().collect();
        let title_w: Vec<u16> = "SnipletCaptureTargetWindow\0".encode_utf16().collect();

        let wc = WNDCLASSW {
            lpfnWndProc: Some(capture_test_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            220,
            160,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .expect("CreateWindowExW for capture test window");

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            100,
            100,
            220,
            160,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(hwnd), None::<*const RECT>, false);
        let _ = UpdateWindow(hwnd);

        let _ = ready_tx.send(hwnd.0 as isize);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });

    let raw_hwnd = ready_rx.recv().expect("receive test window HWND");
    std::thread::sleep(std::time::Duration::from_millis(80));

    let all_windows = enumerate_windows(None);
    let found = all_windows
        .iter()
        .find(|w| w.hwnd == raw_hwnd)
        .expect("visible test window must appear in enumerate_windows(None)");
    assert_eq!(found.title, "SnipletCaptureTargetWindow");
    assert!(found.rect.width > 0 && found.rect.height > 0);

    let captured = capture_window(raw_hwnd).expect("capture_window should succeed");
    assert!(captured.width > 0 && captured.height > 0);
    assert_eq!(
        captured.pixels.len(),
        (captured.width as usize) * (captured.height as usize) * 4
    );

    assert!(capture_window(0).is_err());

    unsafe {
        let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    let _ = handle.join();
}

#[test]
fn save_and_load_image_formats_and_clipboard_roundtrip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let img = make_pattern_image(48, 32);

    // PNG lossless round-trip
    let png_path = dir.path().join("out.png");
    save_image(&img, &png_path, ImageFormat::Png).expect("save PNG");
    let png_loaded = load_image(&png_path).expect("load PNG");
    assert_eq!(png_loaded, img);

    // Data URL encoding
    let data_url = encode_png_data_url(&img).expect("encode_png_data_url");
    assert!(data_url.starts_with("data:image/png;base64,"));

    // BMP lossless round-trip
    let bmp_path = dir.path().join("out.bmp");
    save_image(&img, &bmp_path, ImageFormat::Bmp).expect("save BMP");
    let bmp_loaded = load_image(&bmp_path).expect("load BMP");
    assert_eq!(bmp_loaded, img);

    // JPEG round-trip via WIC
    let jpg_path = dir.path().join("out.jpg");
    save_image(&img, &jpg_path, ImageFormat::Jpeg).expect("save JPEG");
    let jpg_loaded = load_image(&jpg_path).expect("load JPEG");
    assert_eq!(jpg_loaded.width, img.width);
    assert_eq!(jpg_loaded.height, img.height);
    assert_eq!(jpg_loaded.pixels.len(), img.pixels.len());

    let mut total_rgb_abs_diff = 0u64;
    let mut rgb_samples = 0u64;
    for y in 0..img.height {
        for x in 0..img.width {
            let idx = ((y * img.width + x) * 4) as usize;
            assert_eq!(jpg_loaded.pixels[idx + 3], 255);
            for c in 0..3 {
                let d = jpg_loaded.pixels[idx + c].abs_diff(img.pixels[idx + c]);
                total_rgb_abs_diff += d as u64;
                rgb_samples += 1;
                // Away from 8x8 block boundaries, lossy JPEG error stays tightly bounded.
                if (x % 8) >= 2 && (x % 8) < 6 && (y % 8) >= 2 && (y % 8) < 6 {
                    assert!(
                        d <= 35,
                        "JPEG interior block pixel ({x},{y}) channel {c} delta {d} exceeded 35"
                    );
                }
            }
        }
    }
    let mean_abs_delta = total_rgb_abs_diff as f64 / rgb_samples as f64;
    assert!(
        mean_abs_delta <= 20.0,
        "JPEG mean absolute channel delta {mean_abs_delta:.2} exceeded 20.0"
    );

    // Clipboard round-trip protected by cross-process named Win32 mutex
    let _clip_lock = ClipboardProcessLock::acquire();
    match copy_image_to_clipboard(&img) {
        Ok(()) => {
            let clip_back =
                read_image_from_clipboard().expect("read_image_from_clipboard after copy");
            assert_eq!(clip_back.width, img.width);
            assert_eq!(clip_back.height, img.height);
            assert_eq!(clip_back.pixels, img.pixels);
        }
        Err(SnipletError::ClipboardError(msg)) if is_sandbox_access_denied(&msg) => {
            eprintln!("skipping live clipboard assertion in UI-restricted sandbox: {msg}");
        }
        Err(err) => panic!("unexpected clipboard error: {err:?}"),
    }
}
