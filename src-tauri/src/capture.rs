use std::ffi::c_void;
use std::fs::File;
use std::io::{BufReader, BufWriter, Cursor, Read};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::thread;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    GlobalFree, GENERIC_READ, GENERIC_WRITE, HGLOBAL, HWND, LPARAM, POINT, RECT,
    RPC_E_CHANGED_MODE, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_BITFIELDS, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    HMONITOR, MONITORINFO, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppRGBA, IWICBitmapDecoder, IWICBitmapFrameDecode,
    IWICBitmapFrameEncode, IWICFormatConverter, IWICImagingFactory, IWICStream,
    WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::PROPBAG2;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP};
use windows::Win32::System::Variant::{
    VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_R4,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, GetCursorPos, GetSystemMetrics, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, MONITORINFOF_PRIMARY, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WINDOW_EX_STYLE, WINDOW_STYLE,
};

use crate::types::{ImageFormat, MonitorInfo, RectI32, RgbaImageData, SnipletError, WindowInfo};

static DPI_INIT: Once = Once::new();

pub fn ensure_per_monitor_v2_dpi() {
    DPI_INIT.call_once(|| unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });
}

struct ScreenDcGuard(Option<HDC>);

impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if let Some(hdc) = self.0.take() {
            unsafe {
                let _ = ReleaseDC(None, hdc);
            }
        }
    }
}

struct MemDcGuard(Option<HDC>);

impl Drop for MemDcGuard {
    fn drop(&mut self) {
        if let Some(hdc) = self.0.take() {
            unsafe {
                let _ = DeleteDC(hdc);
            }
        }
    }
}

struct BitmapGuard(Option<HBITMAP>);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if let Some(hbm) = self.0.take() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(hbm.0));
            }
        }
    }
}

struct SelectObjectGuard {
    hdc: HDC,
    prev: Option<HGDIOBJ>,
}

impl Drop for SelectObjectGuard {
    fn drop(&mut self) {
        if let Some(prev) = self.prev.take() {
            unsafe {
                let _ = SelectObject(self.hdc, prev);
            }
        }
    }
}

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

struct GlobalLockGuard {
    hglobal: HGLOBAL,
    ptr: *const c_void,
}

impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GlobalUnlock(self.hglobal);
            }
        }
    }
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init_apartment() -> Result<Self, SnipletError> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if hr == S_OK || hr == S_FALSE {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                Err(SnipletError::Win32Error(format!(
                    "CoInitializeEx failed: HRESULT(0x{:08X})",
                    hr.0 as u32
                )))
            }
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

pub fn virtual_screen_rect() -> Result<RectI32, SnipletError> {
    ensure_per_monitor_v2_dpi();
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let cx = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let cy = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if cx <= 0 || cy <= 0 {
            return Err(SnipletError::CaptureFailed(format!(
                "invalid virtual screen dimensions {cx}x{cy}"
            )));
        }
        Ok(RectI32 {
            x,
            y,
            width: cx as u32,
            height: cy as u32,
        })
    }
}

fn rect_from_win32(r: RECT) -> Option<RectI32> {
    let w = r.right.saturating_sub(r.left);
    let h = r.bottom.saturating_sub(r.top);
    if w <= 0 || h <= 0 {
        None
    } else {
        Some(RectI32 {
            x: r.left,
            y: r.top,
            width: w as u32,
            height: h as u32,
        })
    }
}

unsafe extern "system" fn enum_monitors_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _lprect: *mut RECT,
    lparam: LPARAM,
) -> windows::core::BOOL {
    let monitors = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(hmonitor, &mut mi).as_bool() {
        return true.into();
    }
    let Some(rect) = rect_from_win32(mi.rcMonitor) else {
        return true.into();
    };
    let work_area = rect_from_win32(mi.rcWork).unwrap_or(rect);

    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    let scale_factor = if GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
        .is_ok()
        && dpi_x > 0
    {
        (dpi_x as f64) / 96.0
    } else {
        1.0
    };

    let is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0;
    monitors.push(MonitorInfo {
        rect,
        work_area,
        scale_factor,
        is_primary,
    });
    true.into()
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    ensure_per_monitor_v2_dpi();
    let mut monitors: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitors_proc),
            LPARAM(&mut monitors as *mut Vec<MonitorInfo> as isize),
        );
    }
    monitors
}

pub fn current_cursor_pos() -> Option<[i32; 2]> {
    ensure_per_monitor_v2_dpi();
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            Some([pt.x, pt.y])
        } else {
            None
        }
    }
}

pub fn monitor_index_for_point(monitors: &[MonitorInfo], pt: [i32; 2]) -> Option<usize> {
    let px = pt[0] as i64;
    let py = pt[1] as i64;
    monitors.iter().position(|m| {
        let left = m.rect.x as i64;
        let top = m.rect.y as i64;
        let right = left + m.rect.width as i64;
        let bottom = top + m.rect.height as i64;
        px >= left && px < right && py >= top && py < bottom
    })
}

fn select_monitor_for_rect(monitors: &[MonitorInfo], rect: RectI32) -> Option<MonitorInfo> {
    if monitors.is_empty() {
        return None;
    }

    let mut best_overlap: Option<(u64, MonitorInfo)> = None;
    for &m in monitors {
        if let Some(inter) = intersect_rects(rect, m.rect) {
            let area = (inter.width as u64) * (inter.height as u64);
            if best_overlap.map_or(true, |(best_a, _)| area > best_a) {
                best_overlap = Some((area, m));
            }
        }
    }
    if let Some((_, m)) = best_overlap {
        return Some(m);
    }

    // Fallback: monitor nearest to rect center.
    let cx = rect.x as i64 + (rect.width as i64) / 2;
    let cy = rect.y as i64 + (rect.height as i64) / 2;
    monitors
        .iter()
        .copied()
        .min_by_key(|m| {
            let left = m.rect.x as i64;
            let top = m.rect.y as i64;
            let right = left + (m.rect.width as i64).saturating_sub(1);
            let bottom = top + (m.rect.height as i64).saturating_sub(1);
            let dx = if cx < left {
                left - cx
            } else if cx > right {
                cx - right
            } else {
                0
            };
            let dy = if cy < top {
                top - cy
            } else if cy > bottom {
                cy - bottom
            } else {
                0
            };
            (dx as i128) * (dx as i128) + (dy as i128) * (dy as i128)
        })
}

pub fn monitor_for_rect(rect: RectI32) -> Option<MonitorInfo> {
    let monitors = enumerate_monitors();
    select_monitor_for_rect(&monitors, rect)
}

pub fn capture_monitor(monitor: &MonitorInfo) -> Result<(RectI32, RgbaImageData), SnipletError> {
    ensure_per_monitor_v2_dpi();
    let vrect = virtual_screen_rect()?;
    let target = intersect_rects(monitor.rect, vrect).ok_or_else(|| {
        SnipletError::InvalidArgument(format!(
            "monitor rect ({}, {}, {}x{}) does not intersect virtual screen",
            monitor.rect.x, monitor.rect.y, monitor.rect.width, monitor.rect.height
        ))
    })?;
    let img = capture_region(target)?;
    Ok((target, img))
}

fn intersect_rects(a: RectI32, b: RectI32) -> Option<RectI32> {
    let a_left = a.x as i64;
    let a_top = a.y as i64;
    let a_right = a_left + a.width as i64;
    let a_bottom = a_top + a.height as i64;

    let b_left = b.x as i64;
    let b_top = b.y as i64;
    let b_right = b_left + b.width as i64;
    let b_bottom = b_top + b.height as i64;

    let left = a_left.max(b_left);
    let top = a_top.max(b_top);
    let right = a_right.min(b_right);
    let bottom = a_bottom.min(b_bottom);

    if right <= left || bottom <= top {
        None
    } else {
        Some(RectI32 {
            x: left as i32,
            y: top as i32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        })
    }
}

fn capture_screen_rect_exact(rect: RectI32) -> Result<RgbaImageData, SnipletError> {
    if rect.width == 0 || rect.height == 0 {
        return Err(SnipletError::InvalidArgument(
            "capture rect must have non-zero width and height".into(),
        ));
    }

    let w = i32::try_from(rect.width)
        .map_err(|_| SnipletError::InvalidArgument("capture width overflow".into()))?;
    let h = i32::try_from(rect.height)
        .map_err(|_| SnipletError::InvalidArgument("capture height overflow".into()))?;

    let byte_len = (rect.width as usize)
        .checked_mul(rect.height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::InvalidArgument("capture buffer size overflow".into()))?;

    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err(SnipletError::CaptureFailed("GetDC(None) failed".into()));
        }
        let screen_guard = ScreenDcGuard(Some(screen_dc));

        let mem_dc = CreateCompatibleDC(screen_guard.0);
        if mem_dc.is_invalid() {
            return Err(SnipletError::CaptureFailed(
                "CreateCompatibleDC failed".into(),
            ));
        }
        let _mem_guard = MemDcGuard(Some(mem_dc));

        let hbm = CreateCompatibleBitmap(screen_dc, w, h);
        if hbm.is_invalid() {
            return Err(SnipletError::CaptureFailed(
                "CreateCompatibleBitmap failed".into(),
            ));
        }
        let bm_guard = BitmapGuard(Some(hbm));

        let prev_obj = SelectObject(mem_dc, HGDIOBJ(hbm.0));
        if prev_obj.is_invalid() {
            return Err(SnipletError::CaptureFailed("SelectObject failed".into()));
        }
        let _select_guard = SelectObjectGuard {
            hdc: mem_dc,
            prev: Some(prev_obj),
        };

        BitBlt(
            mem_dc,
            0,
            0,
            w,
            h,
            Some(screen_dc),
            rect.x,
            rect.y,
            SRCCOPY | CAPTUREBLT,
        )
        .map_err(|e| SnipletError::CaptureFailed(format!("BitBlt failed: {e}")))?;

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // negative height -> top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let mut pixels = vec![0u8; byte_len];
        let lines = GetDIBits(
            mem_dc,
            bm_guard.0.unwrap(),
            0,
            rect.height,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if lines == 0 {
            return Err(SnipletError::CaptureFailed("GetDIBits returned 0 lines".into()));
        }

        // Convert BGRA -> RGBA with opaque alpha = 255
        for px in pixels.chunks_exact_mut(4) {
            let b = px[0];
            let g = px[1];
            let r = px[2];
            px[0] = r;
            px[1] = g;
            px[2] = b;
            px[3] = 255;
        }

        RgbaImageData::new(rect.width, rect.height, pixels)
    }
}

pub fn capture_fullscreen() -> Result<(RectI32, RgbaImageData), SnipletError> {
    ensure_per_monitor_v2_dpi();
    let vrect = virtual_screen_rect()?;
    let img = capture_screen_rect_exact(vrect)?;
    Ok((vrect, img))
}

pub fn crop_rgba(src: &RgbaImageData, rect: RectI32) -> Result<RgbaImageData, SnipletError> {
    if rect.width == 0 || rect.height == 0 {
        return Err(SnipletError::InvalidArgument(
            "crop rect must have non-zero width and height".into(),
        ));
    }
    let expected_src_len = (src.width as usize)
        .checked_mul(src.height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::InvalidArgument("source image dimensions overflow".into()))?;
    if src.pixels.len() != expected_src_len {
        return Err(SnipletError::InvalidArgument(
            "source image pixel buffer length mismatch".into(),
        ));
    }

    if rect.x < 0 || rect.y < 0 {
        return Err(SnipletError::InvalidArgument(format!(
            "crop rect ({}, {}) has negative origin",
            rect.x, rect.y
        )));
    }
    let rx = rect.x as u64;
    let ry = rect.y as u64;
    let rw = rect.width as u64;
    let rh = rect.height as u64;

    if rx + rw > src.width as u64 || ry + rh > src.height as u64 {
        return Err(SnipletError::InvalidArgument(format!(
            "crop rect ({}, {}, {}x{}) exceeds source bounds ({}x{})",
            rect.x, rect.y, rect.width, rect.height, src.width, src.height
        )));
    }

    let out_len = (rect.width as usize)
        .checked_mul(rect.height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::InvalidArgument("crop buffer overflow".into()))?;
    let mut out = Vec::with_capacity(out_len);

    let src_stride = (src.width as usize) * 4;
    let row_bytes = (rect.width as usize) * 4;
    let x_off = (rect.x as usize) * 4;
    for row in 0..(rect.height as usize) {
        let src_start = (rect.y as usize + row) * src_stride + x_off;
        out.extend_from_slice(&src.pixels[src_start..src_start + row_bytes]);
    }

    RgbaImageData::new(rect.width, rect.height, out)
}

pub fn capture_region(rect: RectI32) -> Result<RgbaImageData, SnipletError> {
    ensure_per_monitor_v2_dpi();
    if rect.width == 0 || rect.height == 0 {
        return Err(SnipletError::InvalidArgument(
            "capture_region requires non-zero width and height".into(),
        ));
    }
    let vrect = virtual_screen_rect()?;
    let target = intersect_rects(rect, vrect).ok_or_else(|| {
        SnipletError::InvalidArgument(format!(
            "capture_region ({}, {}, {}x{}) does not intersect virtual screen ({}, {}, {}x{})",
            rect.x, rect.y, rect.width, rect.height, vrect.x, vrect.y, vrect.width, vrect.height
        ))
    })?;
    capture_screen_rect_exact(target)
}

fn get_window_rect_physical(hwnd: HWND) -> Result<RectI32, SnipletError> {
    unsafe {
        let mut dwm_rect = RECT::default();
        let dwm_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut dwm_rect as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok();

        let rect = if dwm_ok {
            dwm_rect
        } else {
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r).map_err(|e| {
                SnipletError::WindowError(format!("GetWindowRect failed for hwnd {:?}: {e}", hwnd.0))
            })?;
            r
        };

        let w = rect.right.saturating_sub(rect.left);
        let h = rect.bottom.saturating_sub(rect.top);
        if w <= 0 || h <= 0 {
            return Err(SnipletError::WindowError(
                "window has zero or negative area".into(),
            ));
        }
        Ok(RectI32 {
            x: rect.left,
            y: rect.top,
            width: w as u32,
            height: h as u32,
        })
    }
}

struct EnumWindowsState {
    exclude_pid: Option<u32>,
    windows: Vec<WindowInfo>,
}

unsafe extern "system" fn enum_windows_proc(
    hwnd: HWND,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::core::BOOL {
    let state = &mut *(lparam.0 as *mut EnumWindowsState);

    if !IsWindowVisible(hwnd).as_bool() {
        return true.into();
    }
    if IsIconic(hwnd).as_bool() {
        return true.into();
    }

    let mut cloaked: u32 = 0;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut c_void,
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
    {
        return true.into();
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if let Some(ex) = state.exclude_pid {
        if pid == ex {
            return true.into();
        }
    }

    let rect = match get_window_rect_physical(hwnd) {
        Ok(r) => r,
        Err(_) => return true.into(),
    };

    let title_len = GetWindowTextLengthW(hwnd);
    let title = if title_len > 0 {
        let mut buf = vec![0u16; (title_len as usize) + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    } else {
        String::new()
    };

    let z_order = state.windows.len();
    state.windows.push(WindowInfo {
        hwnd: hwnd.0 as isize,
        title,
        rect,
        z_order,
        pid,
    });

    true.into()
}

pub fn enumerate_windows(exclude_pid: Option<u32>) -> Vec<WindowInfo> {
    ensure_per_monitor_v2_dpi();
    let mut state = EnumWindowsState {
        exclude_pid,
        windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            windows::Win32::Foundation::LPARAM(&mut state as *mut EnumWindowsState as isize),
        );
    }
    state.windows
}

pub fn capture_window(hwnd: isize) -> Result<RgbaImageData, SnipletError> {
    ensure_per_monitor_v2_dpi();
    if hwnd == 0 {
        return Err(SnipletError::InvalidArgument("hwnd cannot be 0".into()));
    }
    let handle = HWND(hwnd as *mut c_void);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return Err(SnipletError::NotFound(format!(
                "window handle {hwnd} does not exist"
            )));
        }
    }
    let rect = get_window_rect_physical(handle)?;
    let vrect = virtual_screen_rect()?;
    let clamped = intersect_rects(rect, vrect).ok_or_else(|| {
        SnipletError::CaptureFailed("window is completely outside the virtual screen".into())
    })?;
    capture_region(clamped)
}

fn validate_rgba_image(img: &RgbaImageData) -> Result<(), SnipletError> {
    if img.width == 0 || img.height == 0 {
        return Err(SnipletError::InvalidArgument(
            "image width and height must be non-zero".into(),
        ));
    }
    let expected = (img.width as usize)
        .checked_mul(img.height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::InvalidArgument("image dimensions overflow".into()))?;
    if img.pixels.len() != expected {
        return Err(SnipletError::InvalidArgument(format!(
            "pixel buffer length {} does not match {}x{}x4 ({expected})",
            img.pixels.len(),
            img.width,
            img.height
        )));
    }
    Ok(())
}

fn encode_png_to_writer<W: std::io::Write>(
    img: &RgbaImageData,
    writer: W,
    compression: png::Compression,
) -> Result<(), SnipletError> {
    validate_rgba_image(img)?;
    let mut encoder = png::Encoder::new(writer, img.width, img.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(compression);
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| SnipletError::EncodeError(format!("PNG header error: {e}")))?;
    png_writer
        .write_image_data(&img.pixels)
        .map_err(|e| SnipletError::EncodeError(format!("PNG write error: {e}")))?;
    Ok(())
}

pub fn encode_png_bytes(img: &RgbaImageData) -> Result<Vec<u8>, SnipletError> {
    let mut png_bytes = Vec::new();
    encode_png_to_writer(img, &mut png_bytes, png::Compression::Fast)?;
    Ok(png_bytes)
}

fn encode_bmp_bytes(img: &RgbaImageData) -> Result<Vec<u8>, SnipletError> {
    validate_rgba_image(img)?;
    let w = img.width as usize;
    let h = img.height as usize;
    let pixel_bytes = w
        .checked_mul(h)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::EncodeError("BMP pixel byte size overflow".into()))?;
    let total_size = 54usize
        .checked_add(pixel_bytes)
        .ok_or_else(|| SnipletError::EncodeError("BMP file size overflow".into()))?;
    let total_u32 = u32::try_from(total_size)
        .map_err(|_| SnipletError::EncodeError("BMP file exceeds 4GB".into()))?;
    let image_u32 = u32::try_from(pixel_bytes)
        .map_err(|_| SnipletError::EncodeError("BMP image exceeds 4GB".into()))?;

    let mut out = Vec::with_capacity(total_size);
    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&total_u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // bfReserved1
    out.extend_from_slice(&0u16.to_le_bytes()); // bfReserved2
    out.extend_from_slice(&54u32.to_le_bytes()); // bfOffBits

    // BITMAPINFOHEADER (40 bytes), positive height => bottom-up 32bpp BI_RGB BGRA
    out.extend_from_slice(&40u32.to_le_bytes()); // biSize
    out.extend_from_slice(&(img.width as i32).to_le_bytes());
    out.extend_from_slice(&(img.height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    out.extend_from_slice(&image_u32.to_le_bytes()); // biSizeImage
    out.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    out.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    let row_bytes = w * 4;
    for y in (0..h).rev() {
        let row = &img.pixels[y * row_bytes..(y + 1) * row_bytes];
        for px in row.chunks_exact(4) {
            out.push(px[2]); // B
            out.push(px[1]); // G
            out.push(px[0]); // R
            out.push(px[3]); // A
        }
    }

    Ok(out)
}

pub fn save_jpeg_wic(path: &Path, img: &RgbaImageData) -> Result<(), SnipletError> {
    save_jpeg_wic_with_quality(path, img, 92)
}

pub fn save_jpeg_wic_with_quality(
    path: &Path,
    img: &RgbaImageData,
    quality: u8,
) -> Result<(), SnipletError> {
    validate_rgba_image(img)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let _com = ComGuard::init_apartment()?;

    let clamped_quality = quality.clamp(50, 100);
    let quality_f32 = (clamped_quality as f32) / 100.0;

    let path_str = path.to_str().ok_or_else(|| {
        SnipletError::InvalidArgument("JPEG output path contains invalid UTF-8".into())
    })?;
    let wide_path: Vec<u16> = path_str.encode_utf16().chain(std::iter::once(0)).collect();

    let w = img.width as usize;
    let h = img.height as usize;
    let row_bytes = w * 3;
    let stride = ((row_bytes + 3) / 4) * 4;
    let mut bgr_buf = vec![0u8; stride * h];
    for y in 0..h {
        let src_row = &img.pixels[y * w * 4..(y + 1) * w * 4];
        let dst_row = &mut bgr_buf[y * stride..y * stride + row_bytes];
        for (x, px) in src_row.chunks_exact(4).enumerate() {
            dst_row[x * 3] = px[2];
            dst_row[x * 3 + 1] = px[1];
            dst_row[x * 3 + 2] = px[0];
        }
    }

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(
                |e| SnipletError::EncodeError(format!("WIC factory creation failed: {e}")),
            )?;

        let stream: IWICStream = factory
            .CreateStream()
            .map_err(|e| SnipletError::EncodeError(format!("WIC CreateStream failed: {e}")))?;

        stream
            .InitializeFromFilename(PCWSTR(wide_path.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| {
                SnipletError::EncodeError(format!(
                    "WIC InitializeFromFilename({}) failed: {e}",
                    path.display()
                ))
            })?;

        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .map_err(|e| SnipletError::EncodeError(format!("WIC CreateEncoder failed: {e}")))?;

        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| {
                SnipletError::EncodeError(format!("WIC encoder Initialize failed: {e}"))
            })?;

        let mut frame: Option<IWICBitmapFrameEncode> = None;
        let mut prop_bag = None;
        encoder
            .CreateNewFrame(&mut frame, &mut prop_bag)
            .map_err(|e| SnipletError::EncodeError(format!("WIC CreateNewFrame failed: {e}")))?;
        let frame = frame.ok_or_else(|| {
            SnipletError::EncodeError("WIC CreateNewFrame returned null frame".into())
        })?;

        if let Some(ref bag) = prop_bag {
            let mut prop_name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let prop = PROPBAG2 {
                pstrName: PWSTR(prop_name.as_mut_ptr()),
                ..Default::default()
            };
            let var = VARIANT {
                Anonymous: VARIANT_0 {
                    Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                        vt: VT_R4,
                        wReserved1: 0,
                        wReserved2: 0,
                        wReserved3: 0,
                        Anonymous: VARIANT_0_0_0 {
                            fltVal: quality_f32,
                        },
                    }),
                },
            };
            bag.Write(1, &prop, &var).map_err(|e| {
                SnipletError::EncodeError(format!("WIC ImageQuality Write failed: {e}"))
            })?;
        }

        frame
            .Initialize(prop_bag.as_ref())
            .map_err(|e| SnipletError::EncodeError(format!("WIC frame Initialize failed: {e}")))?;

        frame
            .SetSize(img.width, img.height)
            .map_err(|e| SnipletError::EncodeError(format!("WIC frame SetSize failed: {e}")))?;

        let mut pixel_format = GUID_WICPixelFormat24bppBGR;
        frame
            .SetPixelFormat(&mut pixel_format)
            .map_err(|e| {
                SnipletError::EncodeError(format!("WIC frame SetPixelFormat failed: {e}"))
            })?;

        frame
            .WritePixels(img.height, stride as u32, &bgr_buf)
            .map_err(|e| {
                SnipletError::EncodeError(format!("WIC frame WritePixels failed: {e}"))
            })?;

        frame
            .Commit()
            .map_err(|e| SnipletError::EncodeError(format!("WIC frame Commit failed: {e}")))?;

        encoder
            .Commit()
            .map_err(|e| SnipletError::EncodeError(format!("WIC encoder Commit failed: {e}")))?;
    }

    Ok(())
}

pub fn save_image(img: &RgbaImageData, path: &Path, fmt: ImageFormat) -> Result<(), SnipletError> {
    validate_rgba_image(img)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    match fmt {
        ImageFormat::Png => {
            let file = File::create(path)?;
            let mut writer = BufWriter::new(file);
            encode_png_to_writer(img, &mut writer, png::Compression::Fast)
        }
        ImageFormat::Bmp => {
            let bmp = encode_bmp_bytes(img)?;
            std::fs::write(path, bmp)?;
            Ok(())
        }
        ImageFormat::Jpeg => save_jpeg_wic(path, img),
    }
}

fn decode_png_bytes(bytes: &[u8]) -> Result<RgbaImageData, SnipletError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| SnipletError::DecodeError(format!("PNG header decode failed: {e}")))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| SnipletError::DecodeError("PNG output buffer size unknown".into()))?;
    let mut raw = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut raw)
        .map_err(|e| SnipletError::DecodeError(format!("PNG frame decode failed: {e}")))?;
    raw.truncate(info.buffer_size());

    let rgba = match info.color_type {
        png::ColorType::Rgba => raw,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for c in raw.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for &g in &raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for ga in raw.chunks_exact(2) {
                out.extend_from_slice(&[ga[0], ga[0], ga[0], ga[1]]);
            }
            out
        }
        other => {
            return Err(SnipletError::DecodeError(format!(
                "unsupported PNG color type: {other:?}"
            )));
        }
    };

    RgbaImageData::new(info.width, info.height, rgba)
}

fn read_u16_le(buf: &[u8], offset: usize) -> Result<u16, SnipletError> {
    let slice = buf
        .get(offset..offset + 2)
        .ok_or_else(|| SnipletError::DecodeError("unexpected EOF reading u16".into()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], offset: usize) -> Result<u32, SnipletError> {
    let slice = buf
        .get(offset..offset + 4)
        .ok_or_else(|| SnipletError::DecodeError("unexpected EOF reading u32".into()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32_le(buf: &[u8], offset: usize) -> Result<i32, SnipletError> {
    let slice = buf
        .get(offset..offset + 4)
        .ok_or_else(|| SnipletError::DecodeError("unexpected EOF reading i32".into()))?;
    Ok(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn extract_channel_from_mask(val: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    if max_val == 0 {
        return 0;
    }
    let raw = (val & mask) >> shift;
    ((raw as u64 * 255 + (max_val as u64 / 2)) / max_val as u64) as u8
}

fn decode_dib_slice(dib: &[u8], forced_pixel_offset: Option<usize>) -> Result<RgbaImageData, SnipletError> {
    if dib.len() < 40 {
        return Err(SnipletError::DecodeError(
            "DIB buffer smaller than BITMAPINFOHEADER (40 bytes)".into(),
        ));
    }

    let bi_size = read_u32_le(dib, 0)? as usize;
    if bi_size < 40 || bi_size > dib.len() {
        return Err(SnipletError::DecodeError(format!(
            "invalid DIB header size {bi_size}"
        )));
    }

    let width_i = read_i32_le(dib, 4)?;
    let height_i = read_i32_le(dib, 8)?;
    let planes = read_u16_le(dib, 12)?;
    let bit_count = read_u16_le(dib, 14)?;
    let compression = read_u32_le(dib, 16)?;

    if width_i <= 0 || height_i == 0 {
        return Err(SnipletError::DecodeError(format!(
            "invalid DIB dimensions {width_i}x{height_i}"
        )));
    }
    if planes != 1 {
        return Err(SnipletError::DecodeError(format!(
            "unsupported DIB planes {planes}"
        )));
    }
    if bit_count != 24 && bit_count != 32 {
        return Err(SnipletError::DecodeError(format!(
            "unsupported DIB bit count {bit_count} (only 24 and 32 supported)"
        )));
    }

    let width = width_i as u32;
    let top_down = height_i < 0;
    let height = height_i.unsigned_abs();

    let (r_mask, g_mask, b_mask, a_mask, extra_masks_bytes) = if compression == BI_RGB.0 {
        (0x00FF0000u32, 0x0000FF00u32, 0x000000FFu32, 0xFF000000u32, 0usize)
    } else if compression == BI_BITFIELDS.0 {
        if bi_size >= 56 {
            // BITMAPV4HEADER / BITMAPV5HEADER embed RGBA masks at bytes 40..56
            let rm = read_u32_le(dib, 40)?;
            let gm = read_u32_le(dib, 44)?;
            let bm = read_u32_le(dib, 48)?;
            let am = read_u32_le(dib, 52)?;
            (rm, gm, bm, am, 0usize)
        } else if bi_size == 40 {
            if dib.len() < 52 {
                return Err(SnipletError::DecodeError(
                    "DIB BI_BITFIELDS missing 12-byte color masks".into(),
                ));
            }
            let rm = read_u32_le(dib, 40)?;
            let gm = read_u32_le(dib, 44)?;
            let bm = read_u32_le(dib, 48)?;
            (rm, gm, bm, 0u32, 12usize)
        } else {
            return Err(SnipletError::DecodeError(format!(
                "unsupported DIB header size {bi_size} for BI_BITFIELDS"
            )));
        }
    } else {
        return Err(SnipletError::DecodeError(format!(
            "unsupported DIB compression {compression}"
        )));
    };

    let pixel_offset = match forced_pixel_offset {
        Some(off) => off,
        None => {
            let clr_used = read_u32_le(dib, 32)? as usize;
            let palette_bytes = if bit_count <= 8 {
                clr_used * 4
            } else if bi_size == 40 && compression == BI_BITFIELDS.0 {
                extra_masks_bytes
            } else {
                0
            };
            bi_size + palette_bytes
        }
    };

    let stride = ((width as usize * bit_count as usize + 31) / 32) * 4;
    let needed_pixel_bytes = stride
        .checked_mul(height as usize)
        .ok_or_else(|| SnipletError::DecodeError("DIB pixel size overflow".into()))?;
    let end_offset = pixel_offset
        .checked_add(needed_pixel_bytes)
        .ok_or_else(|| SnipletError::DecodeError("DIB offset overflow".into()))?;

    if end_offset > dib.len() {
        return Err(SnipletError::DecodeError(format!(
            "DIB buffer truncated: need {end_offset} bytes, got {}",
            dib.len()
        )));
    }

    let pixel_data = &dib[pixel_offset..end_offset];
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    let dst_row_bytes = (width as usize) * 4;

    for dst_y in 0..(height as usize) {
        let src_y = if top_down {
            dst_y
        } else {
            (height as usize) - 1 - dst_y
        };
        let src_row = &pixel_data[src_y * stride..src_y * stride + stride];
        let dst_row = &mut rgba[dst_y * dst_row_bytes..(dst_y + 1) * dst_row_bytes];

        if bit_count == 24 {
            for x in 0..(width as usize) {
                let s = x * 3;
                let d = x * 4;
                dst_row[d] = src_row[s + 2];
                dst_row[d + 1] = src_row[s + 1];
                dst_row[d + 2] = src_row[s];
                dst_row[d + 3] = 255;
            }
        } else if compression == BI_RGB.0 {
            for x in 0..(width as usize) {
                let s = x * 4;
                let d = x * 4;
                dst_row[d] = src_row[s + 2];
                dst_row[d + 1] = src_row[s + 1];
                dst_row[d + 2] = src_row[s];
                dst_row[d + 3] = src_row[s + 3];
            }
        } else {
            for x in 0..(width as usize) {
                let s = x * 4;
                let d = x * 4;
                let v = u32::from_le_bytes([
                    src_row[s],
                    src_row[s + 1],
                    src_row[s + 2],
                    src_row[s + 3],
                ]);
                dst_row[d] = extract_channel_from_mask(v, r_mask);
                dst_row[d + 1] = extract_channel_from_mask(v, g_mask);
                dst_row[d + 2] = extract_channel_from_mask(v, b_mask);
                dst_row[d + 3] = if a_mask != 0 {
                    extract_channel_from_mask(v, a_mask)
                } else {
                    255
                };
            }
        }
    }

    RgbaImageData::new(width, height, rgba)
}

fn decode_bmp_bytes(bytes: &[u8]) -> Result<RgbaImageData, SnipletError> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return Err(SnipletError::DecodeError("invalid BMP header".into()));
    }
    let bf_off_bits = read_u32_le(bytes, 10)? as usize;
    if bf_off_bits < 54 || bf_off_bits > bytes.len() {
        return Err(SnipletError::DecodeError(format!(
            "invalid BMP bfOffBits {bf_off_bits}"
        )));
    }
    decode_dib_slice(&bytes[14..], Some(bf_off_bits - 14))
}

fn load_jpeg_wic(path: &Path) -> Result<RgbaImageData, SnipletError> {
    let _com = ComGuard::init_apartment()?;
    let path_str = path.to_str().ok_or_else(|| {
        SnipletError::InvalidArgument("JPEG input path contains invalid UTF-8".into())
    })?;
    let wide_path: Vec<u16> = path_str.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(
                |e| SnipletError::DecodeError(format!("WIC factory creation failed: {e}")),
            )?;

        let decoder: IWICBitmapDecoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide_path.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| {
                SnipletError::DecodeError(format!(
                    "WIC CreateDecoderFromFilename({}) failed: {e}",
                    path.display()
                ))
            })?;

        let frame: IWICBitmapFrameDecode = decoder
            .GetFrame(0)
            .map_err(|e| SnipletError::DecodeError(format!("WIC GetFrame(0) failed: {e}")))?;

        let mut width: u32 = 0;
        let mut height: u32 = 0;
        frame
            .GetSize(&mut width, &mut height)
            .map_err(|e| SnipletError::DecodeError(format!("WIC GetSize failed: {e}")))?;

        if width == 0 || height == 0 {
            return Err(SnipletError::DecodeError(
                "decoded WIC image has zero dimensions".into(),
            ));
        }

        let stride = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| SnipletError::DecodeError("WIC stride overflow".into()))?;
        let buf_len = stride
            .checked_mul(height as usize)
            .ok_or_else(|| SnipletError::DecodeError("WIC pixel buffer overflow".into()))?;
        let mut pixels = vec![0u8; buf_len];

        let pix_fmt = frame
            .GetPixelFormat()
            .map_err(|e| SnipletError::DecodeError(format!("WIC GetPixelFormat failed: {e}")))?;

        if pix_fmt == GUID_WICPixelFormat32bppRGBA {
            frame
                .CopyPixels(std::ptr::null(), stride as u32, &mut pixels)
                .map_err(|e| SnipletError::DecodeError(format!("WIC CopyPixels failed: {e}")))?;
        } else {
            let converter: IWICFormatConverter = factory.CreateFormatConverter().map_err(|e| {
                SnipletError::DecodeError(format!("WIC CreateFormatConverter failed: {e}"))
            })?;
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(|e| {
                    SnipletError::DecodeError(format!("WIC converter Initialize failed: {e}"))
                })?;
            converter
                .CopyPixels(std::ptr::null(), stride as u32, &mut pixels)
                .map_err(|e| {
                    SnipletError::DecodeError(format!("WIC converter CopyPixels failed: {e}"))
                })?;
        }

        RgbaImageData::new(width, height, pixels)
    }
}

pub fn load_image(path: &Path) -> Result<RgbaImageData, SnipletError> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut header = [0u8; 8];
    let n = reader.read(&mut header)?;

    if n >= 8 && &header[..8] == b"\x89PNG\r\n\x1a\n" {
        let bytes = std::fs::read(path)?;
        return decode_png_bytes(&bytes);
    }
    if n >= 2 && &header[..2] == b"BM" {
        let bytes = std::fs::read(path)?;
        return decode_bmp_bytes(&bytes);
    }
    if n >= 3 && header[0] == 0xFF && header[1] == 0xD8 && header[2] == 0xFF {
        return load_jpeg_wic(path);
    }

    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => {
            let bytes = std::fs::read(path)?;
            decode_png_bytes(&bytes)
        }
        Some("bmp") => {
            let bytes = std::fs::read(path)?;
            decode_bmp_bytes(&bytes)
        }
        Some("jpg") | Some("jpeg") => load_jpeg_wic(path),
        _ => Err(SnipletError::DecodeError(format!(
            "unrecognized image format for {}",
            path.display()
        ))),
    }
}

pub fn encode_png_data_url_fast(img: &RgbaImageData) -> Result<String, SnipletError> {
    let png_bytes = encode_png_bytes(img)?;
    let b64 = BASE64_STANDARD.encode(&png_bytes);
    Ok(format!("data:image/png;base64,{b64}"))
}

pub fn encode_png_data_url(img: &RgbaImageData) -> Result<String, SnipletError> {
    encode_png_data_url_fast(img)
}

pub fn downsample_rgba_fit(img: &RgbaImageData, max_width: u32, max_height: u32) -> RgbaImageData {
    if img.width == 0 || img.height == 0 || max_width == 0 || max_height == 0 {
        return img.clone();
    }
    let expected = (img.width as usize)
        .saturating_mul(img.height as usize)
        .saturating_mul(4);
    if img.pixels.len() != expected {
        return img.clone();
    }
    if img.width <= max_width && img.height <= max_height {
        return img.clone();
    }

    let scale = (max_width as f64 / img.width as f64).min(max_height as f64 / img.height as f64);
    let dst_w = ((img.width as f64 * scale).round() as u32).clamp(1, max_width);
    let dst_h = ((img.height as f64 * scale).round() as u32).clamp(1, max_height);

    let src_w = img.width as usize;
    let src_h = img.height as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let mut out = vec![0u8; dw * dh * 4];

    for dy in 0..dh {
        let sy0 = dy * src_h / dh;
        let sy1 = ((dy + 1) * src_h / dh).max(sy0 + 1).min(src_h);
        for dx in 0..dw {
            let sx0 = dx * src_w / dw;
            let sx1 = ((dx + 1) * src_w / dw).max(sx0 + 1).min(src_w);
            let mut sum_r = 0u64;
            let mut sum_g = 0u64;
            let mut sum_b = 0u64;
            let mut sum_a = 0u64;
            let mut count = 0u64;
            for sy in sy0..sy1 {
                let row = sy * src_w;
                for sx in sx0..sx1 {
                    let idx = (row + sx) * 4;
                    sum_r += img.pixels[idx] as u64;
                    sum_g += img.pixels[idx + 1] as u64;
                    sum_b += img.pixels[idx + 2] as u64;
                    sum_a += img.pixels[idx + 3] as u64;
                    count += 1;
                }
            }
            let dst_idx = (dy * dw + dx) * 4;
            let half = count / 2;
            out[dst_idx] = ((sum_r + half) / count) as u8;
            out[dst_idx + 1] = ((sum_g + half) / count) as u8;
            out[dst_idx + 2] = ((sum_b + half) / count) as u8;
            out[dst_idx + 3] = ((sum_a + half) / count) as u8;
        }
    }

    RgbaImageData {
        width: dst_w,
        height: dst_h,
        pixels: out,
    }
}

struct ClipboardOwnerWindowGuard(Option<HWND>);

impl Drop for ClipboardOwnerWindowGuard {
    fn drop(&mut self) {
        if let Some(hwnd) = self.0.take() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

fn create_temp_clipboard_owner() -> Result<ClipboardOwnerWindowGuard, SnipletError> {
    let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let title: Vec<u16> = "SnipletClipboardOwner\0".encode_utf16().collect();
    unsafe {
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
        .map_err(|e| {
            SnipletError::ClipboardError(format!("CreateWindowExW clipboard owner failed: {e}"))
        })?;
        Ok(ClipboardOwnerWindowGuard(Some(hwnd)))
    }
}

fn open_clipboard_with_retry(owner: Option<HWND>) -> Result<ClipboardGuard, SnipletError> {
    const MAX_ATTEMPTS: usize = 10;
    const RETRY_DELAY: Duration = Duration::from_millis(15);

    for attempt in 0..MAX_ATTEMPTS {
        unsafe {
            if OpenClipboard(owner).is_ok() {
                return Ok(ClipboardGuard);
            }
        }
        if attempt + 1 < MAX_ATTEMPTS {
            thread::sleep(RETRY_DELAY);
        }
    }

    Err(SnipletError::ClipboardError(
        "OpenClipboard failed after retries".into(),
    ))
}

fn alloc_global_from_bytes(data: &[u8]) -> Result<HGLOBAL, SnipletError> {
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, data.len())
            .map_err(|e| SnipletError::ClipboardError(format!("GlobalAlloc failed: {e}")))?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            let _ = GlobalFree(Some(hglobal));
            return Err(SnipletError::ClipboardError("GlobalLock failed".into()));
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as *mut u8, data.len());
        let _ = GlobalUnlock(hglobal);
        Ok(hglobal)
    }
}

fn build_dibv5_bytes(img: &RgbaImageData) -> Result<Vec<u8>, SnipletError> {
    validate_rgba_image(img)?;
    let w = img.width as usize;
    let h = img.height as usize;
    let img_bytes = w
        .checked_mul(h)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::ClipboardError("clipboard image size overflow".into()))?;
    let image_u32 = u32::try_from(img_bytes)
        .map_err(|_| SnipletError::ClipboardError("clipboard image exceeds 4GB".into()))?;

    let mut out = Vec::with_capacity(124 + img_bytes);
    // BITMAPV5HEADER (124 bytes)
    out.extend_from_slice(&124u32.to_le_bytes()); // bV5Size
    out.extend_from_slice(&(img.width as i32).to_le_bytes()); // bV5Width
    out.extend_from_slice(&(img.height as i32).to_le_bytes()); // bV5Height (positive = bottom-up)
    out.extend_from_slice(&1u16.to_le_bytes()); // bV5Planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bV5BitCount
    out.extend_from_slice(&BI_BITFIELDS.0.to_le_bytes()); // bV5Compression
    out.extend_from_slice(&image_u32.to_le_bytes()); // bV5SizeImage
    out.extend_from_slice(&0i32.to_le_bytes()); // bV5XPelsPerMeter
    out.extend_from_slice(&0i32.to_le_bytes()); // bV5YPelsPerMeter
    out.extend_from_slice(&0u32.to_le_bytes()); // bV5ClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // bV5ClrImportant
    out.extend_from_slice(&0x00FF0000u32.to_le_bytes()); // bV5RedMask
    out.extend_from_slice(&0x0000FF00u32.to_le_bytes()); // bV5GreenMask
    out.extend_from_slice(&0x000000FFu32.to_le_bytes()); // bV5BlueMask
    out.extend_from_slice(&0xFF000000u32.to_le_bytes()); // bV5AlphaMask
    out.extend_from_slice(&0x73524742u32.to_le_bytes()); // bV5CSType = LCS_sRGB ("sRGB")
    out.extend_from_slice(&[0u8; 36]); // bV5Endpoints (CIEXYZTRIPLE)
    out.extend_from_slice(&0u32.to_le_bytes()); // bV5GammaRed
    out.extend_from_slice(&0u32.to_le_bytes()); // bV5GammaGreen
    out.extend_from_slice(&0u32.to_le_bytes()); // bV5GammaBlue
    out.extend_from_slice(&4u32.to_le_bytes()); // bV5Intent = LCS_GM_IMAGES
    out.extend_from_slice(&0u32.to_le_bytes()); // bV5ProfileData
    out.extend_from_slice(&0u32.to_le_bytes()); // bV5ProfileSize
    out.extend_from_slice(&0u32.to_le_bytes()); // bV5Reserved

    debug_assert_eq!(out.len(), 124);

    let row_bytes = w * 4;
    for y in (0..h).rev() {
        let row = &img.pixels[y * row_bytes..(y + 1) * row_bytes];
        for px in row.chunks_exact(4) {
            out.push(px[2]); // B
            out.push(px[1]); // G
            out.push(px[0]); // R
            out.push(px[3]); // A
        }
    }

    Ok(out)
}

fn build_dib_bytes(img: &RgbaImageData) -> Result<Vec<u8>, SnipletError> {
    validate_rgba_image(img)?;
    let w = img.width as usize;
    let h = img.height as usize;
    let img_bytes = w
        .checked_mul(h)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::ClipboardError("clipboard image size overflow".into()))?;
    let image_u32 = u32::try_from(img_bytes)
        .map_err(|_| SnipletError::ClipboardError("clipboard image exceeds 4GB".into()))?;

    let mut out = Vec::with_capacity(40 + img_bytes);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(img.width as i32).to_le_bytes());
    out.extend_from_slice(&(img.height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&BI_RGB.0.to_le_bytes());
    out.extend_from_slice(&image_u32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    let row_bytes = w * 4;
    for y in (0..h).rev() {
        let row = &img.pixels[y * row_bytes..(y + 1) * row_bytes];
        for px in row.chunks_exact(4) {
            out.push(px[2]);
            out.push(px[1]);
            out.push(px[0]);
            out.push(px[3]);
        }
    }

    Ok(out)
}

pub fn copy_image_to_clipboard(img: &RgbaImageData) -> Result<(), SnipletError> {
    validate_rgba_image(img)?;
    let dibv5_bytes = build_dibv5_bytes(img)?;
    let dib_bytes = build_dib_bytes(img)?;

    let hg_v5 = alloc_global_from_bytes(&dibv5_bytes)?;
    let hg_dib = match alloc_global_from_bytes(&dib_bytes) {
        Ok(hg) => hg,
        Err(e) => {
            unsafe {
                let _ = GlobalFree(Some(hg_v5));
            }
            return Err(e);
        }
    };

    let owner_guard = match create_temp_clipboard_owner() {
        Ok(g) => g,
        Err(e) => {
            unsafe {
                let _ = GlobalFree(Some(hg_v5));
                let _ = GlobalFree(Some(hg_dib));
            }
            return Err(e);
        }
    };

    let _guard = match open_clipboard_with_retry(owner_guard.0) {
        Ok(g) => g,
        Err(e) => {
            unsafe {
                let _ = GlobalFree(Some(hg_v5));
                let _ = GlobalFree(Some(hg_dib));
            }
            return Err(e);
        }
    };

    unsafe {
        if let Err(e) = EmptyClipboard() {
            let _ = GlobalFree(Some(hg_v5));
            let _ = GlobalFree(Some(hg_dib));
            return Err(SnipletError::ClipboardError(format!(
                "EmptyClipboard failed: {e}"
            )));
        }

        if let Err(e) = SetClipboardData(
            CF_DIBV5.0 as u32,
            Some(windows::Win32::Foundation::HANDLE(hg_v5.0)),
        ) {
            let _ = GlobalFree(Some(hg_v5));
            let _ = GlobalFree(Some(hg_dib));
            return Err(SnipletError::ClipboardError(format!(
                "SetClipboardData(CF_DIBV5) failed: {e}"
            )));
        }

        if let Err(e) = SetClipboardData(
            CF_DIB.0 as u32,
            Some(windows::Win32::Foundation::HANDLE(hg_dib.0)),
        ) {
            let _ = GlobalFree(Some(hg_dib));
            return Err(SnipletError::ClipboardError(format!(
                "SetClipboardData(CF_DIB) failed: {e}"
            )));
        }
    }

    Ok(())
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct DropFilesHeader {
    p_files: u32,
    pt_x: i32,
    pt_y: i32,
    f_nc: i32,
    f_wide: i32,
}

const _: () = assert!(std::mem::size_of::<DropFilesHeader>() == 20);

pub(crate) fn build_hdrop_bytes(paths: &[PathBuf]) -> Result<Vec<u8>, SnipletError> {
    if paths.is_empty() {
        return Err(SnipletError::InvalidArgument(
            "cannot build CF_HDROP payload from empty path list".into(),
        ));
    }

    let header = DropFilesHeader {
        p_files: std::mem::size_of::<DropFilesHeader>() as u32,
        pt_x: 0,
        pt_y: 0,
        f_nc: 0,
        f_wide: 1,
    };

    let estimated_utf16_bytes: usize = paths
        .iter()
        .map(|p| (p.as_os_str().len() + 1) * 2)
        .sum::<usize>()
        + 2;
    let mut out = Vec::with_capacity(std::mem::size_of::<DropFilesHeader>() + estimated_utf16_bytes);

    out.extend_from_slice(&header.p_files.to_le_bytes());
    out.extend_from_slice(&header.pt_x.to_le_bytes());
    out.extend_from_slice(&header.pt_y.to_le_bytes());
    out.extend_from_slice(&header.f_nc.to_le_bytes());
    out.extend_from_slice(&header.f_wide.to_le_bytes());

    for path in paths {
        if path.as_os_str().is_empty() {
            return Err(SnipletError::InvalidArgument(
                "CF_HDROP file path cannot be empty".into(),
            ));
        }
        for unit in path.as_os_str().encode_wide() {
            if unit == 0 {
                return Err(SnipletError::InvalidArgument(
                    "CF_HDROP file path cannot contain interior NUL".into(),
                ));
            }
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }

    // Final double-null UTF-16 terminator
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

pub fn copy_file_paths_to_clipboard(paths: &[PathBuf]) -> Result<(), SnipletError> {
    let hdrop_bytes = build_hdrop_bytes(paths)?;
    let hg_drop = alloc_global_from_bytes(&hdrop_bytes)?;

    let owner_guard = match create_temp_clipboard_owner() {
        Ok(g) => g,
        Err(e) => {
            unsafe {
                let _ = GlobalFree(Some(hg_drop));
            }
            return Err(e);
        }
    };

    let _guard = match open_clipboard_with_retry(owner_guard.0) {
        Ok(g) => g,
        Err(e) => {
            unsafe {
                let _ = GlobalFree(Some(hg_drop));
            }
            return Err(e);
        }
    };

    unsafe {
        if let Err(e) = EmptyClipboard() {
            let _ = GlobalFree(Some(hg_drop));
            return Err(SnipletError::ClipboardError(format!(
                "EmptyClipboard failed: {e}"
            )));
        }

        if let Err(e) = SetClipboardData(
            CF_HDROP.0 as u32,
            Some(windows::Win32::Foundation::HANDLE(hg_drop.0)),
        ) {
            let _ = GlobalFree(Some(hg_drop));
            return Err(SnipletError::ClipboardError(format!(
                "SetClipboardData(CF_HDROP) failed: {e}"
            )));
        }
    }

    Ok(())
}

pub fn read_image_from_clipboard() -> Result<RgbaImageData, SnipletError> {
    let _guard = open_clipboard_with_retry(None)?;

    unsafe {
        let format = if IsClipboardFormatAvailable(CF_DIBV5.0 as u32).is_ok() {
            CF_DIBV5.0 as u32
        } else if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok() {
            CF_DIB.0 as u32
        } else {
            return Err(SnipletError::ClipboardError(
                "no DIB image available on clipboard".into(),
            ));
        };

        let handle = GetClipboardData(format).map_err(|e| {
            SnipletError::ClipboardError(format!("GetClipboardData({format}) failed: {e}"))
        })?;
        if handle.is_invalid() {
            return Err(SnipletError::ClipboardError(
                "GetClipboardData returned null handle".into(),
            ));
        }

        let hglobal = HGLOBAL(handle.0);
        let total_size = GlobalSize(hglobal);
        if total_size < 40 {
            return Err(SnipletError::ClipboardError(format!(
                "clipboard DIB global size {total_size} is smaller than 40 bytes"
            )));
        }

        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return Err(SnipletError::ClipboardError(
                "GlobalLock on clipboard DIB failed".into(),
            ));
        }
        let _lock_guard = GlobalLockGuard { hglobal, ptr };

        // Read header first safely before validating full pixel slice length
        let hdr_slice = std::slice::from_raw_parts(ptr as *const u8, 40.min(total_size));
        let bi_size = read_u32_le(hdr_slice, 0)? as usize;
        let width_i = read_i32_le(hdr_slice, 4)?;
        let height_i = read_i32_le(hdr_slice, 8)?;
        let bit_count = read_u16_le(hdr_slice, 14)?;
        let compression = read_u32_le(hdr_slice, 16)?;
        let clr_used = read_u32_le(hdr_slice, 32)? as usize;

        if bi_size < 40 || bi_size > total_size || width_i <= 0 || height_i == 0 {
            return Err(SnipletError::ClipboardError(
                "invalid clipboard DIB header geometry".into(),
            ));
        }
        if bit_count != 24 && bit_count != 32 {
            return Err(SnipletError::ClipboardError(format!(
                "unsupported clipboard DIB bit count {bit_count}"
            )));
        }

        let extra_masks = if bi_size == 40 && compression == BI_BITFIELDS.0 {
            12usize
        } else {
            0usize
        };
        let palette_bytes = if bit_count <= 8 { clr_used * 4 } else { 0 };
        let stride = ((width_i as usize * bit_count as usize + 31) / 32) * 4;
        let pixel_bytes = stride
            .checked_mul(height_i.unsigned_abs() as usize)
            .ok_or_else(|| {
                SnipletError::ClipboardError("clipboard DIB pixel size overflow".into())
            })?;
        let min_expected = bi_size
            .checked_add(extra_masks)
            .and_then(|v| v.checked_add(palette_bytes))
            .and_then(|v| v.checked_add(pixel_bytes))
            .ok_or_else(|| SnipletError::ClipboardError("clipboard DIB size overflow".into()))?;

        if total_size < min_expected {
            return Err(SnipletError::ClipboardError(format!(
                "clipboard DIB buffer too small: GlobalSize={total_size}, expected>={min_expected}"
            )));
        }

        let full_slice = std::slice::from_raw_parts(ptr as *const u8, total_size);
        decode_dib_slice(full_slice, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rgba(w: u32, h: u32) -> RgbaImageData {
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 17 + y * 5) % 256) as u8;
                let g = ((x * 7 + y * 19) % 256) as u8;
                let b = ((x * 23 + y * 11) % 256) as u8;
                pixels.extend_from_slice(&[r, g, b, 255]);
            }
        }
        RgbaImageData::new(w, h, pixels).unwrap()
    }

    #[test]
    fn crop_rgba_extracts_exact_subrect_and_rejects_invalid() {
        let src = sample_rgba(8, 6);
        let cropped = crop_rgba(
            &src,
            RectI32 {
                x: 2,
                y: 1,
                width: 4,
                height: 3,
            },
        )
        .unwrap();
        assert_eq!(cropped.width, 4);
        assert_eq!(cropped.height, 3);
        for y in 0..3 {
            for x in 0..4 {
                let si = (((y + 1) * 8 + (x + 2)) * 4) as usize;
                let di = ((y * 4 + x) * 4) as usize;
                assert_eq!(&cropped.pixels[di..di + 4], &src.pixels[si..si + 4]);
            }
        }

        assert!(crop_rgba(
            &src,
            RectI32 {
                x: 0,
                y: 0,
                width: 0,
                height: 2
            }
        )
        .is_err());
        assert!(crop_rgba(
            &src,
            RectI32 {
                x: 6,
                y: 0,
                width: 4,
                height: 2
            }
        )
        .is_err());
    }

    #[test]
    fn save_and_load_png_bmp_jpeg_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let img = sample_rgba(32, 24);

        let png_path = dir.path().join("test.png");
        save_image(&img, &png_path, ImageFormat::Png).unwrap();
        let png_loaded = load_image(&png_path).unwrap();
        assert_eq!(png_loaded, img);

        let bmp_path = dir.path().join("test.bmp");
        save_image(&img, &bmp_path, ImageFormat::Bmp).unwrap();
        let bmp_loaded = load_image(&bmp_path).unwrap();
        assert_eq!(bmp_loaded, img);

        let jpg_path = dir.path().join("test.jpg");
        save_image(&img, &jpg_path, ImageFormat::Jpeg).unwrap();
        let jpg_loaded = load_image(&jpg_path).unwrap();
        assert_eq!(jpg_loaded.width, img.width);
        assert_eq!(jpg_loaded.height, img.height);
        assert_eq!(jpg_loaded.pixels.len(), img.pixels.len());

        let data_url = encode_png_data_url(&img).unwrap();
        assert!(data_url.starts_with("data:image/png;base64,"));
    }

    #[test]
    fn bmp_decoder_handles_24bpp_padded_and_top_down_32bpp() {
        // 3x2 24bpp BMP (row bytes = 9, padded stride = 12)
        let w = 3u32;
        let h = 2u32;
        let stride = 12usize;
        let mut bmp24 = Vec::with_capacity(54 + stride * 2);
        bmp24.extend_from_slice(b"BM");
        bmp24.extend_from_slice(&((54 + stride * 2) as u32).to_le_bytes());
        bmp24.extend_from_slice(&0u32.to_le_bytes());
        bmp24.extend_from_slice(&54u32.to_le_bytes());
        bmp24.extend_from_slice(&40u32.to_le_bytes());
        bmp24.extend_from_slice(&(w as i32).to_le_bytes());
        bmp24.extend_from_slice(&(h as i32).to_le_bytes());
        bmp24.extend_from_slice(&1u16.to_le_bytes());
        bmp24.extend_from_slice(&24u16.to_le_bytes());
        bmp24.extend_from_slice(&0u32.to_le_bytes());
        bmp24.extend_from_slice(&((stride * 2) as u32).to_le_bytes());
        bmp24.extend_from_slice(&[0u8; 16]);
        // bottom row (y=1): blue, green, red + 3 pad bytes
        bmp24.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0]);
        // top row (y=0): white, black, yellow + 3 pad bytes
        bmp24.extend_from_slice(&[255, 255, 255, 0, 0, 0, 0, 255, 255, 0, 0, 0]);

        let decoded = decode_bmp_bytes(&bmp24).unwrap();
        assert_eq!(decoded.width, 3);
        assert_eq!(decoded.height, 2);
        assert_eq!(&decoded.pixels[0..4], &[255, 255, 255, 255]); // white
        assert_eq!(&decoded.pixels[4..8], &[0, 0, 0, 255]); // black
        assert_eq!(&decoded.pixels[8..12], &[255, 255, 0, 255]); // yellow
        assert_eq!(&decoded.pixels[12..16], &[0, 0, 255, 255]); // blue
    }

    #[test]
    fn dibv5_and_dib_bytes_roundtrip_and_bitfields_header() {
        let img = sample_rgba(7, 5);
        let dibv5 = build_dibv5_bytes(&img).unwrap();
        let decoded_v5 = decode_dib_slice(&dibv5, None).unwrap();
        assert_eq!(decoded_v5, img);

        let dib = build_dib_bytes(&img).unwrap();
        let decoded_dib = decode_dib_slice(&dib, None).unwrap();
        assert_eq!(decoded_dib, img);

        // 40-byte BITMAPINFOHEADER + 12-byte BI_BITFIELDS masks + negative top-down height
        let mut bf = Vec::new();
        bf.extend_from_slice(&40u32.to_le_bytes());
        bf.extend_from_slice(&2i32.to_le_bytes());
        bf.extend_from_slice(&(-1i32).to_le_bytes()); // top-down
        bf.extend_from_slice(&1u16.to_le_bytes());
        bf.extend_from_slice(&32u16.to_le_bytes());
        bf.extend_from_slice(&BI_BITFIELDS.0.to_le_bytes());
        bf.extend_from_slice(&8u32.to_le_bytes());
        bf.extend_from_slice(&[0u8; 16]);
        // RGB masks (alpha_mask = 0 -> A=255)
        bf.extend_from_slice(&0x00FF0000u32.to_le_bytes());
        bf.extend_from_slice(&0x0000FF00u32.to_le_bytes());
        bf.extend_from_slice(&0x000000FFu32.to_le_bytes());
        // pixels: BGRA
        bf.extend_from_slice(&[10, 20, 30, 0, 40, 50, 60, 0]);
        let decoded_bf = decode_dib_slice(&bf, None).unwrap();
        assert_eq!(decoded_bf.width, 2);
        assert_eq!(decoded_bf.height, 1);
        assert_eq!(decoded_bf.pixels, vec![30, 20, 10, 255, 60, 50, 40, 255]);
    }

    #[test]
    fn clipboard_copy_and_read_roundtrip() {
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject, INFINITE};

        let name: Vec<u16> = "Local\\Sniplet_Test_Clipboard_Mutex\0"
            .encode_utf16()
            .collect();
        unsafe {
            let mtx = CreateMutexW(None, false, PCWSTR(name.as_ptr())).unwrap();
            let wait = WaitForSingleObject(mtx, INFINITE);
            assert!(wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED);

            let img = sample_rgba(16, 12);
            match copy_image_to_clipboard(&img) {
                Ok(()) => {
                    let back = read_image_from_clipboard().unwrap();
                    assert_eq!(back, img);
                }
                Err(SnipletError::ClipboardError(msg)) if msg.contains("0x80070005") => {
                    eprintln!("skipping live clipboard assertion in UI-restricted sandbox: {msg}");
                }
                Err(e) => panic!("unexpected clipboard error: {e:?}"),
            }

            let _ = ReleaseMutex(mtx);
            let _ = CloseHandle(mtx);
        }
    }

    #[test]
    fn capture_fullscreen_region_and_enumerate_windows_smoke() {
        let (vrect, full) = capture_fullscreen().unwrap();
        assert!(vrect.width > 0 && vrect.height > 0);
        assert_eq!(full.width, vrect.width);
        assert_eq!(full.height, vrect.height);

        let sub = capture_region(RectI32 {
            x: vrect.x,
            y: vrect.y,
            width: vrect.width.min(32),
            height: vrect.height.min(24),
        })
        .unwrap();
        assert_eq!(sub.width, vrect.width.min(32));
        assert_eq!(sub.height, vrect.height.min(24));

        assert!(capture_region(RectI32 {
            x: 0,
            y: 0,
            width: 0,
            height: 10
        })
        .is_err());

        let _wins = enumerate_windows(Some(std::process::id()));
    }

    #[test]
    fn downsample_rgba_fit_preserves_aspect_and_clones_when_smaller() {
        let small = sample_rgba(120, 80);
        let unchanged = downsample_rgba_fit(&small, 480, 320);
        assert_eq!(unchanged, small);

        let large = sample_rgba(1920, 1080);
        let fitted = downsample_rgba_fit(&large, 480, 320);
        assert!(fitted.width <= 480 && fitted.height <= 320);
        assert_eq!(fitted.width, 480);
        assert_eq!(fitted.height, 270);
        assert_eq!(fitted.pixels.len(), 480 * 270 * 4);
    }

    #[test]
    fn jpeg_quality_writes_valid_smaller_files_at_lower_quality() {
        let dir = tempfile::tempdir().unwrap();
        let img = sample_rgba(160, 120);
        let high_path = dir.path().join("q100.jpg");
        let low_path = dir.path().join("q50.jpg");
        save_jpeg_wic_with_quality(&high_path, &img, 100).unwrap();
        save_jpeg_wic_with_quality(&low_path, &img, 50).unwrap();
        let high_len = std::fs::metadata(&high_path).unwrap().len();
        let low_len = std::fs::metadata(&low_path).unwrap().len();
        assert!(high_len > low_len, "q100 ({high_len}) should exceed q50 ({low_len})");
        let loaded = load_image(&low_path).unwrap();
        assert_eq!((loaded.width, loaded.height), (160, 120));
    }

    #[test]
    fn monitor_point_and_rect_selection_handles_dual_monitors() {
        let monitors = vec![
            MonitorInfo {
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
            },
            MonitorInfo {
                rect: RectI32 {
                    x: 1920,
                    y: 0,
                    width: 2560,
                    height: 1440,
                },
                work_area: RectI32 {
                    x: 1920,
                    y: 0,
                    width: 2560,
                    height: 1400,
                },
                scale_factor: 1.25,
                is_primary: false,
            },
        ];

        assert_eq!(monitor_index_for_point(&monitors, [100, 100]), Some(0));
        assert_eq!(monitor_index_for_point(&monitors, [1919, 1079]), Some(0));
        assert_eq!(monitor_index_for_point(&monitors, [1920, 100]), Some(1));
        assert_eq!(monitor_index_for_point(&monitors, [4479, 1439]), Some(1));
        assert_eq!(monitor_index_for_point(&monitors, [-10, 50]), None);

        // Rect mostly on secondary monitor
        let m = select_monitor_for_rect(
            &monitors,
            RectI32 {
                x: 1900,
                y: 200,
                width: 400,
                height: 300,
            },
        )
        .unwrap();
        assert!(!m.is_primary);
        assert_eq!(m.rect.x, 1920);

        // Offscreen rect falls back to nearest monitor
        let nearest = select_monitor_for_rect(
            &monitors,
            RectI32 {
                x: -500,
                y: 100,
                width: 100,
                height: 100,
            },
        )
        .unwrap();
        assert!(nearest.is_primary);
    }

    #[test]
    fn enumerate_monitors_and_cursor_pos_smoke() {
        let monitors = enumerate_monitors();
        assert!(!monitors.is_empty(), "expected at least one display monitor");
        assert!(monitors.iter().all(|m| m.rect.width > 0 && m.rect.height > 0 && m.scale_factor > 0.0));
        let (rect, img) = capture_monitor(&monitors[0]).unwrap();
        assert_eq!(img.width, rect.width);
        assert_eq!(img.height, rect.height);
        let _ = current_cursor_pos();
    }

    #[test]
    fn build_hdrop_bytes_header_utf16_and_validation() {
        assert_eq!(std::mem::size_of::<DropFilesHeader>(), 20);
        assert_eq!(CF_HDROP.0 as u32, 15u32);

        // Empty list rejected
        assert!(matches!(
            build_hdrop_bytes(&[]),
            Err(SnipletError::InvalidArgument(_))
        ));
        // Empty path rejected
        assert!(matches!(
            build_hdrop_bytes(&[PathBuf::new()]),
            Err(SnipletError::InvalidArgument(_))
        ));

        let paths = vec![
            PathBuf::from(r"C:\Users\Test\截图_1.png"),
            PathBuf::from(r"D:\Sniplet\history\abc-123.png"),
        ];
        let bytes = build_hdrop_bytes(&paths).unwrap();
        assert!(bytes.len() > 20);

        // Verify 20-byte DROPFILES header
        let p_files = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let pt_x = i32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let pt_y = i32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let f_nc = i32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let f_wide = i32::from_le_bytes(bytes[16..20].try_into().unwrap());
        assert_eq!(p_files, 20);
        assert_eq!(pt_x, 0);
        assert_eq!(pt_y, 0);
        assert_eq!(f_nc, 0);
        assert_eq!(f_wide, 1);

        // Decode UTF-16LE payload after 20-byte header
        let payload = &bytes[20..];
        assert_eq!(payload.len() % 2, 0);
        let units: Vec<u16> = payload
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();

        // Must end with double UTF-16 null terminator (last path NUL + list NUL)
        assert!(units.len() >= 2);
        assert_eq!(units[units.len() - 2], 0);
        assert_eq!(units[units.len() - 1], 0);

        // Split NUL-terminated UTF-16 strings before final terminator
        let decoded: Vec<String> = units[..units.len() - 1]
            .split(|&u| u == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect();
        assert_eq!(
            decoded,
            vec![
                r"C:\Users\Test\截图_1.png".to_string(),
                r"D:\Sniplet\history\abc-123.png".to_string(),
            ]
        );
    }

    #[test]
    fn clipboard_hdrop_copy_roundtrip() {
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            CreateMutexW, ReleaseMutex, WaitForSingleObject, INFINITE,
        };

        let name: Vec<u16> = "Local\\Sniplet_Test_Clipboard_Mutex\0"
            .encode_utf16()
            .collect();
        unsafe {
            let mtx = CreateMutexW(None, false, PCWSTR(name.as_ptr())).unwrap();
            let wait = WaitForSingleObject(mtx, INFINITE);
            assert!(wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED);

            let paths = vec![
                PathBuf::from(r"C:\Temp\sniplet_a.png"),
                PathBuf::from(r"C:\Temp\sniplet_b.png"),
            ];
            let expected = build_hdrop_bytes(&paths).unwrap();
            match copy_file_paths_to_clipboard(&paths) {
                Ok(()) => {
                    let _guard = open_clipboard_with_retry(None).unwrap();
                    assert!(IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok());
                    let handle = GetClipboardData(CF_HDROP.0 as u32).unwrap();
                    let hglobal = HGLOBAL(handle.0);
                    let total_size = GlobalSize(hglobal);
                    assert!(total_size >= expected.len());
                    let ptr = GlobalLock(hglobal);
                    assert!(!ptr.is_null());
                    let _lock_guard = GlobalLockGuard { hglobal, ptr };
                    let slice = std::slice::from_raw_parts(ptr as *const u8, expected.len());
                    assert_eq!(slice, expected.as_slice());
                }
                Err(SnipletError::ClipboardError(msg)) if msg.contains("0x80070005") => {
                    eprintln!("skipping live CF_HDROP clipboard assertion in UI-restricted sandbox: {msg}");
                }
                Err(e) => panic!("unexpected CF_HDROP clipboard error: {e:?}"),
            }

            let _ = ReleaseMutex(mtx);
            let _ = CloseHandle(mtx);
        }
    }
}
