use std::collections::HashMap;
use std::ffi::c_void;

use parking_lot::Mutex;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Position, Size, WebviewUrl, WebviewWindowBuilder};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, GetWindowRect, IsWindow, IsWindowVisible, SetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, WS_CAPTION, WS_EX_TOPMOST,
};

use crate::capture::encode_png_data_url;
use crate::types::{PinHwndAttributes, PinWindowInfo, RectI32, RgbaImageData, SnipletError};

#[derive(Debug, Clone)]
pub struct PinState {
    pub info: PinWindowInfo,
    pub image: RgbaImageData,
    pub data_url: String,
    pub hwnd: Option<isize>,
}

#[derive(Debug, Default)]
pub struct PinManager {
    pub pins: Mutex<HashMap<String, PinState>>,
}

impl PinManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_data_url(&self, pin_id: &str) -> Result<String, SnipletError> {
        self.pins
            .lock()
            .get(pin_id)
            .map(|s| s.data_url.clone())
            .ok_or_else(|| SnipletError::NotFound(format!("pin '{pin_id}' not found")))
    }

    pub fn get_info(&self, pin_id: &str) -> Result<PinWindowInfo, SnipletError> {
        self.pins
            .lock()
            .get(pin_id)
            .map(|s| s.info.clone())
            .ok_or_else(|| SnipletError::NotFound(format!("pin '{pin_id}' not found")))
    }

    pub fn get_image(&self, pin_id: &str) -> Result<RgbaImageData, SnipletError> {
        self.pins
            .lock()
            .get(pin_id)
            .map(|s| s.image.clone())
            .ok_or_else(|| SnipletError::NotFound(format!("pin '{pin_id}' not found")))
    }

    pub fn list(&self) -> Vec<PinWindowInfo> {
        self.pins.lock().values().map(|s| s.info.clone()).collect()
    }
}

fn strip_caption_and_set_topmost(
    raw_hwnd: isize,
    bounds: Option<RectI32>,
    show: bool,
) -> Result<(), SnipletError> {
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let stripped_style = style & !(WS_CAPTION.0 as isize);
        if stripped_style != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, stripped_style);
        }

        let (x, y, cx, cy, mut flags) = match bounds {
            Some(b) => (
                b.x,
                b.y,
                b.width as i32,
                b.height as i32,
                SWP_FRAMECHANGED | SWP_NOACTIVATE,
            ),
            None => (
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            ),
        };
        if show {
            flags |= SWP_SHOWWINDOW;
        }

        SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, cx, cy, flags)
            .map_err(|e| SnipletError::Win32Error(format!("SetWindowPos failed: {e}")))?;
    }
    Ok(())
}

pub fn create_pin_window(
    app: &AppHandle,
    manager: &PinManager,
    img: RgbaImageData,
    bounds: RectI32,
) -> Result<PinWindowInfo, SnipletError> {
    create_pin_window_with_opacity(app, manager, img, bounds, 100)
}

pub fn create_pin_window_with_opacity(
    app: &AppHandle,
    manager: &PinManager,
    img: RgbaImageData,
    bounds: RectI32,
    default_opacity: u8,
) -> Result<PinWindowInfo, SnipletError> {
    if bounds.width == 0 || bounds.height == 0 {
        return Err(SnipletError::InvalidArgument(
            "pin window bounds width and height must be > 0".into(),
        ));
    }
    if img.width == 0 || img.height == 0 {
        return Err(SnipletError::InvalidArgument(
            "pin image width and height must be > 0".into(),
        ));
    }
    let expected_len = (img.width as usize)
        .checked_mul(img.height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::InvalidArgument("pin image dimensions overflow".into()))?;
    if img.pixels.len() != expected_len {
        return Err(SnipletError::InvalidArgument(format!(
            "pin image pixel buffer length {} does not match {}x{}x4",
            img.pixels.len(),
            img.width,
            img.height
        )));
    }

    let opacity = default_opacity.clamp(30, 100);
    let data_url = encode_png_data_url(&img)?;
    let pin_id = uuid::Uuid::new_v4().to_string();
    let label = format!("pin-{pin_id}");
    let url = WebviewUrl::App(format!("pin.html?id={pin_id}&opacity={opacity}").into());

    let window = WebviewWindowBuilder::new(app, &label, url)
        .title("Sniplet Pin")
        .visible(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(true)
        .build()?;

    window.set_position(Position::Physical(PhysicalPosition::new(
        bounds.x, bounds.y,
    )))?;
    window.set_size(Size::Physical(PhysicalSize::new(
        bounds.width,
        bounds.height,
    )))?;

    let hwnd_isize = window.hwnd().ok().map(|h| h.0 as isize);
    crate::commands::apply_win11_rounded_corners(&window);

    let info = PinWindowInfo {
        pin_id: pin_id.clone(),
        label: label.clone(),
        bounds,
        width: img.width,
        height: img.height,
    };

    // Insert before showing so the pin webview can fetch its image immediately on load.
    {
        let mut pins = manager.pins.lock();
        pins.insert(
            pin_id.clone(),
            PinState {
                info: info.clone(),
                image: img,
                data_url,
                hwnd: hwnd_isize,
            },
        );
    }

    if let Some(raw_hwnd) = hwnd_isize {
        strip_caption_and_set_topmost(raw_hwnd, Some(bounds), true)?;
    }
    window.show()?;
    if let Some(raw_hwnd) = hwnd_isize {
        let _ = strip_caption_and_set_topmost(raw_hwnd, Some(bounds), true);
        crate::commands::apply_win11_rounded_corners_hwnd(raw_hwnd);
        let _ = app.run_on_main_thread(move || {
            let _ = strip_caption_and_set_topmost(raw_hwnd, Some(bounds), true);
            crate::commands::apply_win11_rounded_corners_hwnd(raw_hwnd);
        });
    }

    Ok(info)
}

pub fn move_pin_window(
    app: &AppHandle,
    manager: &PinManager,
    pin_id: &str,
    x: i32,
    y: i32,
) -> Result<(), SnipletError> {
    let (label, hwnd_opt) = {
        let pins = manager.pins.lock();
        let state = pins
            .get(pin_id)
            .ok_or_else(|| SnipletError::NotFound(format!("pin '{pin_id}' not found")))?;
        (state.info.label.clone(), state.hwnd)
    };

    if let Some(window) = app.get_webview_window(&label) {
        window.set_position(Position::Physical(PhysicalPosition::new(x, y)))?;
        if let Some(raw_hwnd) = hwnd_opt.or_else(|| window.hwnd().ok().map(|h| h.0 as isize)) {
            let hwnd = HWND(raw_hwnd as *mut c_void);
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                )
                .map_err(|e| SnipletError::Win32Error(format!("SetWindowPos move failed: {e}")))?;
            }
        }
    } else if let Some(raw_hwnd) = hwnd_opt {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            )
            .map_err(|e| SnipletError::Win32Error(format!("SetWindowPos move failed: {e}")))?;
        }
    } else {
        return Err(SnipletError::WindowError(format!(
            "webview window '{label}' not found"
        )));
    }

    let mut pins = manager.pins.lock();
    if let Some(state) = pins.get_mut(pin_id) {
        state.info.bounds.x = x;
        state.info.bounds.y = y;
    }
    Ok(())
}

pub fn resize_pin_window(
    app: &AppHandle,
    manager: &PinManager,
    pin_id: &str,
    width: u32,
    height: u32,
) -> Result<(), SnipletError> {
    if width == 0 || height == 0 {
        return Err(SnipletError::InvalidArgument(
            "pin window resize dimensions must be > 0".into(),
        ));
    }

    let (label, hwnd_opt) = {
        let pins = manager.pins.lock();
        let state = pins
            .get(pin_id)
            .ok_or_else(|| SnipletError::NotFound(format!("pin '{pin_id}' not found")))?;
        (state.info.label.clone(), state.hwnd)
    };

    if let Some(window) = app.get_webview_window(&label) {
        window.set_size(Size::Physical(PhysicalSize::new(width, height)))?;
        if let Some(raw_hwnd) = hwnd_opt.or_else(|| window.hwnd().ok().map(|h| h.0 as isize)) {
            let hwnd = HWND(raw_hwnd as *mut c_void);
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    width as i32,
                    height as i32,
                    SWP_NOMOVE | SWP_NOACTIVATE,
                )
                .map_err(|e| {
                    SnipletError::Win32Error(format!("SetWindowPos resize failed: {e}"))
                })?;
            }
        }
    } else if let Some(raw_hwnd) = hwnd_opt {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                width as i32,
                height as i32,
                SWP_NOMOVE | SWP_NOACTIVATE,
            )
            .map_err(|e| SnipletError::Win32Error(format!("SetWindowPos resize failed: {e}")))?;
        }
    } else {
        return Err(SnipletError::WindowError(format!(
            "webview window '{label}' not found"
        )));
    }

    let mut pins = manager.pins.lock();
    if let Some(state) = pins.get_mut(pin_id) {
        state.info.bounds.width = width;
        state.info.bounds.height = height;
    }
    Ok(())
}

pub fn close_pin_window(
    app: &AppHandle,
    manager: &PinManager,
    pin_id: &str,
) -> Result<(), SnipletError> {
    let state = manager
        .pins
        .lock()
        .remove(pin_id)
        .ok_or_else(|| SnipletError::NotFound(format!("pin '{pin_id}' not found")))?;

    if let Some(window) = app.get_webview_window(&state.info.label) {
        window.close()?;
    }
    Ok(())
}

pub fn get_pin_data_url(manager: &PinManager, pin_id: &str) -> Result<String, SnipletError> {
    manager.get_data_url(pin_id)
}

pub fn list_pins(manager: &PinManager) -> Vec<PinWindowInfo> {
    manager.list()
}

pub fn close_all_pins(app: &AppHandle, manager: &PinManager) -> Result<(), SnipletError> {
    let drained: Vec<PinState> = {
        let mut pins = manager.pins.lock();
        pins.drain().map(|(_, v)| v).collect()
    };

    for state in drained {
        if let Some(window) = app.get_webview_window(&state.info.label) {
            let _ = window.close();
        }
    }
    Ok(())
}

pub fn inspect_hwnd_attributes(hwnd: isize) -> Result<PinHwndAttributes, SnipletError> {
    if hwnd == 0 {
        return Err(SnipletError::InvalidArgument("hwnd cannot be 0".into()));
    }
    let handle = HWND(hwnd as *mut c_void);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return Err(SnipletError::NotFound(format!(
                "HWND 0x{hwnd:X} is not a valid window"
            )));
        }

        let ex_style = GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32;
        let style = GetWindowLongPtrW(handle, GWL_STYLE) as u32;
        let is_visible = IsWindowVisible(handle).as_bool();

        let mut rect = RECT::default();
        GetWindowRect(handle, &mut rect)
            .map_err(|e| SnipletError::Win32Error(format!("GetWindowRect failed: {e}")))?;

        let is_topmost = (ex_style & WS_EX_TOPMOST.0) != 0;
        let has_caption = (style & WS_CAPTION.0) == WS_CAPTION.0;

        Ok(PinHwndAttributes {
            hwnd,
            is_topmost,
            has_caption,
            is_visible,
            rect: RectI32 {
                x: rect.left,
                y: rect.top,
                width: (rect.right - rect.left).max(0) as u32,
                height: (rect.bottom - rect.top).max(0) as u32,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    #[test]
    fn pin_manager_tracks_and_queries_state() {
        let mgr = PinManager::new();
        assert!(list_pins(&mgr).is_empty());

        let img = RgbaImageData::new(2, 2, vec![255; 16]).unwrap();
        let info = PinWindowInfo {
            pin_id: "p1".into(),
            label: "pin-p1".into(),
            bounds: RectI32 {
                x: 10,
                y: 20,
                width: 2,
                height: 2,
            },
            width: 2,
            height: 2,
        };
        mgr.pins.lock().insert(
            "p1".into(),
            PinState {
                info: info.clone(),
                image: img,
                data_url: "data:image/png;base64,AA==".into(),
                hwnd: None,
            },
        );

        assert_eq!(list_pins(&mgr).len(), 1);
        assert_eq!(
            get_pin_data_url(&mgr, "p1").unwrap(),
            "data:image/png;base64,AA=="
        );
        assert!(matches!(
            get_pin_data_url(&mgr, "missing"),
            Err(SnipletError::NotFound(_))
        ));
    }

    #[test]
    fn inspect_hwnd_attributes_reads_topmost_borderless_window() {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap();
            let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let title: Vec<u16> = "SnipletPinTest\0".encode_utf16().collect();
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR(title.as_ptr()),
                WS_POPUP,
                50,
                60,
                120,
                80,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .expect("CreateWindowExW should succeed");

            let attrs = inspect_hwnd_attributes(hwnd.0 as isize).expect("inspect should succeed");
            assert!(attrs.is_topmost);
            assert!(!attrs.has_caption);
            assert!(!attrs.is_visible);
            assert_eq!(attrs.rect.x, 50);
            assert_eq!(attrs.rect.y, 60);
            assert_eq!(attrs.rect.width, 120);
            assert_eq!(attrs.rect.height, 80);

            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn inspect_hwnd_attributes_rejects_zero() {
        assert!(matches!(
            inspect_hwnd_attributes(0),
            Err(SnipletError::InvalidArgument(_))
        ));
    }
}
