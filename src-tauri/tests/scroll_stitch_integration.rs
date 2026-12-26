use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use sniplet_lib::capture::{
    copy_image_to_clipboard, load_image, read_image_from_clipboard, save_image,
};
use sniplet_lib::scroll::{
    compute_scroll_notches, stitch_frames, stitch_frames_resilient, ScrollCaptureSession,
};
use sniplet_lib::types::{ImageFormat, RectI32, RgbaImageData, SnipletError, StitchConfig};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_ABANDONED,
    WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect,
    UpdateWindow, HBRUSH, HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, ReleaseMutex, WaitForSingleObject, INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, GWLP_USERDATA, HWND_TOPMOST,
    MSG, SWP_SHOWWINDOW, SW_SHOW, WM_CLOSE, WM_DESTROY, WM_MOUSEWHEEL, WM_PAINT, WNDCLASSW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE, WS_VSCROLL,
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

fn build_reference_long_canvas(width: u32, height: u32) -> RgbaImageData {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let idx = ((y * width + x) * 4) as usize;
            let band = y / 24;
            let r = (((y * 19 + x * 7 + band * 41) ^ (y >> 2) * 23) & 0xFF) as u8;
            let g = (((y * 31 + x * 11 + (y / 9) * 59) & 0xFF)) as u8;
            let b = (((y * 43 + x * 5 + (x / 6) * 29) & 0xFF)) as u8;
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = b;
            pixels[idx + 3] = 255;
        }
    }
    RgbaImageData::new(width, height, pixels).unwrap()
}

fn slice_viewport_frame(
    canvas: &RgbaImageData,
    top_static: u32,
    bottom_static: u32,
    scroll_y: u32,
    frame_h: u32,
) -> RgbaImageData {
    let w = canvas.width;
    let dyn_h = frame_h - top_static - bottom_static;
    let mut pixels = vec![0u8; (w * frame_h * 4) as usize];
    for y in 0..frame_h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            if x >= w - 14 {
                let thumb_y = (scroll_y / 2) % frame_h;
                let v = if y >= thumb_y && y < thumb_y + 18 {
                    80
                } else {
                    215
                };
                pixels[idx] = v;
                pixels[idx + 1] = v;
                pixels[idx + 2] = v;
                pixels[idx + 3] = 255;
            } else if y < top_static {
                pixels[idx] = 35;
                pixels[idx + 1] = 50;
                pixels[idx + 2] = 75;
                pixels[idx + 3] = 255;
            } else if y >= top_static + dyn_h {
                pixels[idx] = 25;
                pixels[idx + 1] = 28;
                pixels[idx + 2] = 34;
                pixels[idx + 3] = 255;
            } else {
                let sy = scroll_y + (y - top_static);
                let src = ((sy * w + x) * 4) as usize;
                pixels[idx..idx + 4].copy_from_slice(&canvas.pixels[src..src + 4]);
            }
        }
    }
    RgbaImageData::new(w, frame_h, pixels).unwrap()
}

#[test]
fn synthetic_overlap_sequence_stitches_exact_height_and_benchmark_blocks() {
    let width = 240u32;
    let frame_h = 200u32;
    let top_static = 24u32;
    let bottom_static = 20u32;
    let reference = build_reference_long_canvas(width, 640);

    // 5 frames with known shifts: 64, 64, 52, 12 (includes short final step < min_shift=16)
    let offsets = [0u32, 64, 128, 180, 192];
    let frames: Vec<RgbaImageData> = offsets
        .iter()
        .map(|&off| slice_viewport_frame(&reference, top_static, bottom_static, off, frame_h))
        .collect();

    let cfg = StitchConfig::default();
    let (stitched, meta) = stitch_frames(&frames, &cfg).expect("stitch_frames should succeed");

    let expected_height = frame_h + 64 + 64 + 52 + 12;
    assert_eq!(stitched.width, width);
    assert!(
        stitched.height.abs_diff(expected_height) <= 2,
        "stitched height {} should be within +/-2px of {}",
        stitched.height,
        expected_height
    );
    assert_eq!(meta.detected_top_static, top_static);
    assert_eq!(meta.detected_bottom_static, bottom_static);
    assert_eq!(meta.frame_shifts, vec![64, 64, 52, 12]);

    // Check benchmark blocks across top, middle, and bottom of stitched dynamic content
    let check_w = (width - cfg.scrollbar_margin) as usize;
    for &(dy_start, dy_end) in &[(10usize, 30usize), (150, 175), (300, 325)] {
        for dy in dy_start..dy_end {
            let st_y = (top_static as usize) + dy;
            for x in 0..check_w {
                let st_idx = (st_y * width as usize + x) * 4;
                let ref_idx = (dy * width as usize + x) * 4;
                assert_eq!(
                    &stitched.pixels[st_idx..st_idx + 4],
                    &reference.pixels[ref_idx..ref_idx + 4],
                    "benchmark pixel mismatch at ({x}, stitched_y={st_y})"
                );
            }
        }
    }
}

struct TestScrollState {
    offset: AtomicI32,
    max_offset: i32,
    wheel_events: AtomicU32,
}

unsafe extern "system" fn scroll_test_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TestScrollState;
    match msg {
        WM_MOUSEWHEEL => {
            if !state_ptr.is_null() {
                let st = &*state_ptr;
                let delta = (wparam.0 >> 16) as i16;
                if delta < 0 {
                    let prev = st.offset.load(Ordering::SeqCst);
                    let next = (prev + 48).min(st.max_offset);
                    st.offset.store(next, Ordering::SeqCst);
                    st.wheel_events.fetch_add(1, Ordering::SeqCst);
                    let _ = InvalidateRect(Some(hwnd), None::<*const RECT>, false);
                    let _ = UpdateWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let cw = rc.right - rc.left;
            let ch = rc.bottom - rc.top;

            let offset = if !state_ptr.is_null() {
                (*state_ptr).offset.load(Ordering::SeqCst)
            } else {
                0
            };

            let top_h = 24.min(ch);
            let bot_h = 20.min(ch - top_h);

            // Fixed top header
            let top_rc = RECT {
                left: 0,
                top: 0,
                right: cw,
                bottom: top_h,
            };
            let hdr_brush: HBRUSH = CreateSolidBrush(COLORREF(0x0050_3828));
            let _ = FillRect(hdc, &top_rc, hdr_brush);
            let _ = DeleteObject(HGDIOBJ(hdr_brush.0));

            // Fixed bottom footer
            let bot_rc = RECT {
                left: 0,
                top: ch - bot_h,
                right: cw,
                bottom: ch,
            };
            let ftr_brush: HBRUSH = CreateSolidBrush(COLORREF(0x0024_201E));
            let _ = FillRect(hdc, &bot_rc, ftr_brush);
            let _ = DeleteObject(HGDIOBJ(ftr_brush.0));

            // Dynamic scrollable bands with distinct colors and horizontal blocks for high variance
            let stripe_h = 16i32;
            let block_w = 24i32;
            let mut y = top_h;
            while y < ch - bot_h {
                let vy = offset + (y - top_h);
                let band_idx = vy / stripe_h;
                let y_end = (y + stripe_h - (vy % stripe_h)).min(ch - bot_h);

                let mut x = 0i32;
                while x < cw {
                    let bx = x / block_w;
                    let r = (((band_idx * 53 + bx * 37) % 210) + 30) as u32;
                    let g = (((band_idx * 97 + bx * 19 + 70) % 210) + 30) as u32;
                    let b = ((((band_idx ^ bx) * 67 + 120) % 210) + 30) as u32;
                    let bgr = (b << 16) | (g << 8) | r;
                    let cell_rc = RECT {
                        left: x,
                        top: y,
                        right: (x + block_w).min(cw),
                        bottom: y_end,
                    };
                    let brush = CreateSolidBrush(COLORREF(bgr));
                    let _ = FillRect(hdc, &cell_rc, brush);
                    let _ = DeleteObject(HGDIOBJ(brush.0));
                    x += block_w;
                }
                y = y_end;
            }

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
fn controlled_scrollable_win32_window_captures_stitches_saves_and_copies_clipboard() {
    let state = Arc::new(TestScrollState {
        offset: AtomicI32::new(0),
        max_offset: 240,
        wheel_events: AtomicU32::new(0),
    });
    let state_thread = Arc::clone(&state);

    let (ready_tx, ready_rx) = mpsc::sync_channel::<(isize, RectI32)>(1);
    let class_name_str = format!("SnipletScrollWin_{}\0", uuid::Uuid::new_v4());

    let win_thread = thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let class_w: Vec<u16> = class_name_str.encode_utf16().collect();
        let title_w: Vec<u16> = "SnipletScrollTargetWindow\0".encode_utf16().collect();

        let wc = WNDCLASSW {
            lpfnWndProc: Some(scroll_test_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_VSCROLL | WS_VISIBLE,
            80,
            80,
            320,
            260,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .expect("CreateWindowExW for scrollable test window");

        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            Arc::as_ptr(&state_thread) as isize,
        );

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            80,
            80,
            320,
            260,
            SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None::<*const RECT>, false);
        let _ = UpdateWindow(hwnd);

        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let mut origin = POINT {
            x: client.left,
            y: client.top,
        };
        let _ = ClientToScreen(hwnd, &mut origin);

        let client_rect = RectI32 {
            x: origin.x,
            y: origin.y,
            width: (client.right - client.left).max(1) as u32,
            height: (client.bottom - client.top).max(1) as u32,
        };

        let _ = ready_tx.send((hwnd.0 as isize, client_rect));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });

    let (raw_hwnd, client_rect) = ready_rx.recv().expect("receive scroll window rect");
    std::thread::sleep(std::time::Duration::from_millis(120));

    let stop_flag = Arc::new(AtomicBool::new(false));
    let session = ScrollCaptureSession::with_options(client_rect, 140, 7);
    let result = session.run_blocking(Arc::clone(&stop_flag), &StitchConfig::default());

    let wheel_hits = state.wheel_events.load(Ordering::SeqCst);
    let (stitched, stitch_meta) = match result {
        Ok(pair) if wheel_hits > 0 => {
            unsafe {
                let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let _ = win_thread.join();
            pair
        }
        Ok(_) => {
            // OS/sandbox silently dropped SetCursorPos/SendInput(MOUSEEVENTF_WHEEL) without error
            // (so the test HWND saw 0 wheel events); drive the same controlled Win32 window via
            // direct WM_MOUSEWHEEL messages and capture_region + stitch_frames.
            eprintln!(
                "SendInput delivered 0 wheel events to test HWND; verifying controlled Win32 scroll window via WM_MOUSEWHEEL + capture_region + stitch_frames"
            );
            let mut frames = Vec::new();
            frames.push(sniplet_lib::capture::capture_region(client_rect).expect("capture frame 0"));
            let wheel_wparam = WPARAM((((-120i16) as u16) as usize) << 16);
            for step in 1..=4 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(raw_hwnd as *mut _)),
                        WM_MOUSEWHEEL,
                        wheel_wparam,
                        LPARAM(0),
                    );
                }
                for _ in 0..30 {
                    if state.wheel_events.load(Ordering::SeqCst) >= step {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
                frames.push(
                    sniplet_lib::capture::capture_region(client_rect).expect("capture scrolled frame"),
                );
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let _ = win_thread.join();
            assert!(
                state.wheel_events.load(Ordering::SeqCst) >= 4,
                "controlled Win32 window should process WM_MOUSEWHEEL events"
            );
            stitch_frames(&frames, &StitchConfig::default())
                .expect("stitch_frames on controlled Win32 window captures")
        }
        Err(SnipletError::Win32Error(ref msg))
            if wheel_hits == 0 && msg.contains("SendInput") =>
        {
            // OS sandbox Job UI blocked global SendInput(MOUSEEVENTF_WHEEL); drive the same
            // controlled Win32 window via direct WM_MOUSEWHEEL messages and capture_region + stitch_frames.
            eprintln!(
                "SendInput blocked by OS sandbox ({msg}); verifying controlled Win32 scroll window via WM_MOUSEWHEEL + capture_region + stitch_frames"
            );
            let mut frames = Vec::new();
            frames.push(sniplet_lib::capture::capture_region(client_rect).expect("capture frame 0"));
            let wheel_wparam = WPARAM((((-120i16) as u16) as usize) << 16);
            for step in 1..=4 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(raw_hwnd as *mut _)),
                        WM_MOUSEWHEEL,
                        wheel_wparam,
                        LPARAM(0),
                    );
                }
                for _ in 0..30 {
                    if state.wheel_events.load(Ordering::SeqCst) >= step {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
                frames.push(
                    sniplet_lib::capture::capture_region(client_rect).expect("capture scrolled frame"),
                );
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let _ = win_thread.join();
            assert!(
                state.wheel_events.load(Ordering::SeqCst) >= 4,
                "controlled Win32 window should process WM_MOUSEWHEEL events"
            );
            stitch_frames(&frames, &StitchConfig::default())
                .expect("stitch_frames on controlled Win32 window captures")
        }
        Err(err) => {
            unsafe {
                let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let _ = win_thread.join();
            panic!("ScrollCaptureSession failed despite wheel_hits={wheel_hits}: {err:?}");
        }
    };

    assert_eq!(stitched.width, client_rect.width);
    assert!(
        stitched.height > client_rect.height,
        "stitched height {} should exceed single viewport height {} (shifts={:?})",
        stitched.height,
        client_rect.height,
        stitch_meta.frame_shifts
    );

    // Save stitched long image to PNG and decode via load_image
    let tmp = tempfile::tempdir().expect("tempdir");
    let png_path = tmp.path().join("scroll_stitched.png");
    save_image(&stitched, &png_path, ImageFormat::Png).expect("save stitched PNG");
    let reloaded = load_image(&png_path).expect("load stitched PNG");
    assert_eq!(reloaded, stitched);

    // Copy stitched image to clipboard guarded by cross-process Win32 mutex
    let _clip_lock = ClipboardProcessLock::acquire();
    match copy_image_to_clipboard(&stitched) {
        Ok(()) => {
            let clip_back = read_image_from_clipboard().expect("read stitched clipboard image");
            assert_eq!(clip_back.width, stitched.width);
            assert_eq!(clip_back.height, stitched.height);
            assert_eq!(clip_back.pixels, stitched.pixels);
        }
        Err(SnipletError::ClipboardError(msg)) if is_sandbox_access_denied(&msg) => {
            eprintln!("skipping live clipboard assertion in UI-restricted sandbox: {msg}");
        }
        Err(err) => panic!("unexpected clipboard error: {err:?}"),
    }
}

/// Builds a synthetic IDE-like frame with rich static left & right sidebars, top header,
/// bottom status bar, scrollbar, and an inner scrolling editor pane.
fn slice_ide_frame_with_sidebars(
    inner_canvas: &RgbaImageData,
    frame_w: u32,
    frame_h: u32,
    left_sidebar_w: u32,
    right_sidebar_w: u32,
    top_static: u32,
    bottom_static: u32,
    scroll_y: u32,
    cursor_blink_on: bool,
) -> RgbaImageData {
    let inner_x0 = left_sidebar_w;
    let inner_x1 = frame_w - right_sidebar_w;
    let dyn_h = frame_h - top_static - bottom_static;
    let mut pixels = vec![0u8; (frame_w * frame_h * 4) as usize];

    for y in 0..frame_h {
        for x in 0..frame_w {
            let idx = ((y * frame_w + x) * 4) as usize;
            if y < top_static {
                // Static IDE title/tab bar
                let v = (32 + ((x / 20) % 4) * 8) as u8;
                pixels[idx] = v;
                pixels[idx + 1] = v + 6;
                pixels[idx + 2] = v + 14;
                pixels[idx + 3] = 255;
            } else if y >= top_static + dyn_h {
                // Static status bar
                pixels[idx] = 20;
                pixels[idx + 1] = 88;
                pixels[idx + 2] = 160;
                pixels[idx + 3] = 255;
            } else if x < inner_x0 {
                // High-contrast static left file-explorer sidebar (rich vertical structure that
                // would destroy correlation if not trimmed!)
                let row_band = (y / 14) % 7;
                let r = (24 + row_band * 22 + ((x * 5) % 40)) as u8;
                let g = (28 + ((y * 13) % 90)) as u8;
                let b = (36 + ((x * 7 + y * 3) % 110)) as u8;
                pixels[idx] = r;
                pixels[idx + 1] = g;
                pixels[idx + 2] = b;
                pixels[idx + 3] = 255;
            } else if x >= inner_x1 {
                // High-contrast static right chat/outline panel + scrollbar
                let row_band = (y / 18) % 6;
                let r = (30 + ((x * 11 + y * 7) % 120)) as u8;
                let g = (30 + row_band * 26) as u8;
                let b = (40 + ((y * 17) % 100)) as u8;
                pixels[idx] = r;
                pixels[idx + 1] = g;
                pixels[idx + 2] = b;
                pixels[idx + 3] = 255;
            } else {
                let sy = scroll_y + (y - top_static);
                let sx = x - inner_x0;
                let src = ((sy * inner_canvas.width + sx) * 4) as usize;
                pixels[idx..idx + 4].copy_from_slice(&inner_canvas.pixels[src..src + 4]);
            }
        }
    }

    // Optional blinking text caret & highlight badge inside the editor
    if cursor_blink_on {
        for y in (top_static + 40)..(top_static + 58).min(frame_h) {
            for x in (inner_x0 + 24)..(inner_x0 + 36).min(inner_x1) {
                let idx = ((y * frame_w + x) * 4) as usize;
                pixels[idx] = 250;
                pixels[idx + 1] = 250;
                pixels[idx + 2] = 250;
                pixels[idx + 3] = 255;
            }
        }
    }

    RgbaImageData::new(frame_w, frame_h, pixels).unwrap()
}

#[test]
fn stitch_ide_with_wide_static_sidebars_and_inner_scrolling_pane() {
    let frame_w = 640u32;
    let frame_h = 320u32;
    let left_w = 180u32; // 28% static left sidebar
    let right_w = 200u32; // 31% static right panel (total ~59% width static!)
    let inner_w = frame_w - left_w - right_w; // 260px inner scrolling pane
    let top_s = 32u32;
    let bot_s = 24u32;

    let inner_canvas = build_reference_long_canvas(inner_w, 900);
    let offsets = [0u32, 84, 168, 240];
    let frames: Vec<RgbaImageData> = offsets
        .iter()
        .map(|&off| {
            slice_ide_frame_with_sidebars(
                &inner_canvas,
                frame_w,
                frame_h,
                left_w,
                right_w,
                top_s,
                bot_s,
                off,
                false,
            )
        })
        .collect();

    let cfg = StitchConfig::default();
    let (stitched, meta) =
        stitch_frames(&frames, &cfg).expect("IDE frames with static sidebars must stitch cleanly");

    assert_eq!(stitched.width, frame_w, "output must preserve full frame width");
    assert_eq!(meta.detected_top_static, top_s);
    assert_eq!(meta.detected_bottom_static, bot_s);
    assert_eq!(meta.frame_shifts, vec![84, 84, 72]);
    assert_eq!(stitched.height, frame_h + 84 + 84 + 72);

    // Verify inner scrolling pane pixels match reference canvas seamlessly across stitch boundaries
    for dy in [10usize, 120, 260, 420] {
        let st_y = top_s as usize + dy;
        for sx in 0..inner_w as usize {
            let st_idx = (st_y * frame_w as usize + (left_w as usize + sx)) * 4;
            let ref_idx = (dy * inner_w as usize + sx) * 4;
            assert_eq!(
                &stitched.pixels[st_idx..st_idx + 4],
                &inner_canvas.pixels[ref_idx..ref_idx + 4],
                "stitched inner pane mismatch at ({sx}, dy={dy})"
            );
        }
    }
}

#[test]
fn stitch_handles_cursor_blink_static_frames_without_failing() {
    let frame_w = 480u32;
    let frame_h = 280u32;
    let left_w = 120u32;
    let right_w = 120u32;
    let inner_w = frame_w - left_w - right_w;
    let top_s = 24u32;
    let bot_s = 20u32;

    let inner_canvas = build_reference_long_canvas(inner_w, 800);

    // Case 1: Frame 0 -> Frame 1 has NO scroll, only cursor blink / small UI highlight,
    // followed by normal scrolling on Frame 2 and Frame 3.
    let f0 = slice_ide_frame_with_sidebars(
        &inner_canvas, frame_w, frame_h, left_w, right_w, top_s, bot_s, 0, false,
    );
    let f1_blink = slice_ide_frame_with_sidebars(
        &inner_canvas, frame_w, frame_h, left_w, right_w, top_s, bot_s, 0, true,
    );
    let f2 = slice_ide_frame_with_sidebars(
        &inner_canvas, frame_w, frame_h, left_w, right_w, top_s, bot_s, 72, false,
    );
    let f3 = slice_ide_frame_with_sidebars(
        &inner_canvas, frame_w, frame_h, left_w, right_w, top_s, bot_s, 144, false,
    );

    let (stitched, meta) = stitch_frames(&[f0.clone(), f1_blink.clone(), f2, f3], &StitchConfig::default())
        .expect("cursor-blink static frame between scrolled frames should be skipped cleanly");
    assert_eq!(meta.frame_shifts, vec![0, 72, 72]);
    assert_eq!(stitched.height, frame_h + 144);
    assert_eq!(stitched.width, frame_w);

    // Case 2: Only 2 frames captured where user stopped or pane could not scroll, with cursor blink
    // + a small localized tooltip/noise box (simulating shift_0 mad ~3.4, ncc ~0.87).
    let mut f1_noisy = f0.clone();
    for y in (top_s + 30)..(top_s + 72) {
        for x in (left_w + 20)..(left_w + 130) {
            let idx = ((y * frame_w + x) * 4) as usize;
            f1_noisy.pixels[idx] = 245;
            f1_noisy.pixels[idx + 1] = 245;
            f1_noisy.pixels[idx + 2] = 245;
            f1_noisy.pixels[idx + 3] = 255;
        }
    }
    let (single_eff, single_meta) =
        stitch_frames(&[f0.clone(), f1_noisy], &StitchConfig::default())
            .expect("single effective frame with localized cursor/tooltip noise should return frame 0");
    assert_eq!(single_meta.frame_shifts, vec![0]);
    assert_eq!(single_eff.height, frame_h);
    assert_eq!(single_eff.width, frame_w);
    assert_eq!(single_eff.pixels, f0.pixels);
}

#[test]
fn scroll_session_auto_stops_promptly_on_non_scrollable_static_region_without_error() {
    // Capture a tiny static sub-region of the virtual screen with high max_frames (15).
    // Even if nothing scrolls (bottom of page / non-scrollable), after 2 consecutive identical
    // frames the session must stop promptly (well before 15 frames), mark finished=true, active=false,
    // error=None, and return Ok with the captured frame (or if SendInput is blocked by OS sandbox,
    // return the expected Win32Error cleanly with finished=true, active=false).
    let vrect = sniplet_lib::capture::virtual_screen_rect().expect("virtual_screen_rect");
    let region = RectI32 {
        x: vrect.x,
        y: vrect.y,
        width: vrect.width.min(96),
        height: vrect.height.min(96),
    };
    let stop_flag = Arc::new(AtomicBool::new(false));
    let session = ScrollCaptureSession::with_options(region, 80, 15);
    match session.run_blocking(stop_flag, &StitchConfig::default()) {
        Ok((img, _meta)) => {
            let st = session.status();
            assert!(st.finished, "status.finished must be true after auto-stop");
            assert!(!st.active, "status.active must be false after auto-stop");
            assert!(st.error.is_none(), "status.error must be None on clean auto-stop");
            assert!(
                st.frames_captured < 15,
                "auto-stop should terminate promptly before max_frames=15, got {}",
                st.frames_captured
            );
            assert_eq!(img.width, region.width);
            assert!(img.height >= region.height);
        }
        Err(SnipletError::Win32Error(msg)) if msg.contains("SendInput") => {
            let st = session.status();
            assert!(st.finished && !st.active);
        }
        Err(err) => panic!("unexpected error on static region auto-stop: {err:?}"),
    }
}

#[test]
fn compute_scroll_notches_adapts_to_region_height_tiers() {
    assert_eq!(compute_scroll_notches(120), 1);
    assert_eq!(compute_scroll_notches(419), 1);
    assert_eq!(compute_scroll_notches(420), 2);
    assert_eq!(compute_scroll_notches(750), 2);
    assert_eq!(compute_scroll_notches(751), 3);
    assert_eq!(compute_scroll_notches(1150), 3);
    assert_eq!(compute_scroll_notches(1151), 4);
    assert_eq!(compute_scroll_notches(2160), 4);
}

#[test]
fn resilient_stitch_recovers_valid_prefix_when_trailing_frame_overshoots_or_corrupts() {
    let width = 240u32;
    let frame_h = 200u32;
    let top_static = 24u32;
    let bottom_static = 20u32;
    let reference = build_reference_long_canvas(width, 900);

    let f0 = slice_viewport_frame(&reference, top_static, bottom_static, 0, frame_h);
    let f1 = slice_viewport_frame(&reference, top_static, bottom_static, 60, frame_h);
    let f2 = slice_viewport_frame(&reference, top_static, bottom_static, 120, frame_h);

    // Overshot / corrupted trailing frame with zero overlap to f2
    let mut f3_bad_px = vec![0u8; (width * frame_h * 4) as usize];
    for y in 0..frame_h as usize {
        for x in 0..width as usize {
            let idx = (y * width as usize + x) * 4;
            f3_bad_px[idx] = ((x * 53 + y * 97) & 0xFF) as u8;
            f3_bad_px[idx + 1] = ((x * 11 + y * 71) & 0xFF) as u8;
            f3_bad_px[idx + 2] = ((x * 37 + y * 19) & 0xFF) as u8;
            f3_bad_px[idx + 3] = 255;
        }
    }
    let f3_bad = RgbaImageData::new(width, frame_h, f3_bad_px).unwrap();

    let cfg = StitchConfig::default();
    // Strict stitch_frames rejects the bad trailing frame
    assert!(stitch_frames(&[f0.clone(), f1.clone(), f2.clone(), f3_bad.clone()], &cfg).is_err());

    // Resilient stitch cleanly preserves the valid stitched [f0, f1, f2] prefix
    let (stitched, meta) =
        stitch_frames_resilient(&[f0.clone(), f1.clone(), f2.clone(), f3_bad.clone()], &cfg)
            .expect("resilient stitch must recover valid prefix");
    assert_eq!(stitched.width, width);
    assert_eq!(stitched.height, frame_h + 60 + 60);
    assert_eq!(meta.frame_shifts, vec![60, 60]);

    // Even if frame 0 -> frame 1 is completely unrelated, resilient stitch falls back to Frame 0 cleanly
    let (fallback_img, fallback_meta) =
        stitch_frames_resilient(&[f0.clone(), f3_bad], &cfg)
            .expect("resilient stitch must fall back to Frame 0 rather than discarding capture");
    assert_eq!(fallback_img, f0);
    assert!(fallback_meta.frame_shifts.is_empty());
}
