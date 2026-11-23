//! Win32 `ClipCursor` mouse capture, cursor centering, and window maximization.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ClipCursor, GetClientRect, GetCursorPos, SetCursorPos, ShowWindow, SW_MAXIMIZE,
};

pub struct Win32Capture {
    hwnd: HWND,
    grabbed: bool,
    center_x: i32,
    center_y: i32,
}

impl Win32Capture {
    pub fn new(window: &minifb::Window, width: i32, height: i32) -> Option<Win32Capture> {
        let window_handle = window.window_handle().ok()?;
        let hwnd = match window_handle.as_raw() {
            RawWindowHandle::Win32(h) => h.hwnd.get() as HWND,
            _ => return None,
        };

        Some(Win32Capture {
            hwnd,
            grabbed: false,
            center_x: width / 2,
            center_y: height / 2,
        })
    }

    pub fn set_captured(&mut self, captured: bool) {
        if captured == self.grabbed {
            return;
        }
        unsafe {
            if captured {
                let mut rect: RECT = std::mem::zeroed();
                if GetClientRect(self.hwnd, &mut rect) != 0 {
                    let mut pt_top_left = POINT { x: rect.left, y: rect.top };
                    let mut pt_bottom_right = POINT { x: rect.right, y: rect.bottom };
                    ClientToScreen(self.hwnd, &mut pt_top_left);
                    ClientToScreen(self.hwnd, &mut pt_bottom_right);
                    let screen_rect = RECT {
                        left: pt_top_left.x,
                        top: pt_top_left.y,
                        right: pt_bottom_right.x,
                        bottom: pt_bottom_right.y,
                    };
                    ClipCursor(&screen_rect);
                }
                self.warp_to_center();
            } else {
                ClipCursor(std::ptr::null());
            }
        }
        self.grabbed = captured;
    }

    #[allow(dead_code)]
    pub fn is_captured(&self) -> bool {
        self.grabbed
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        self.center_x = width / 2;
        self.center_y = height / 2;
    }

    fn warp_to_center(&self) {
        unsafe {
            let mut pt = POINT { x: self.center_x, y: self.center_y };
            ClientToScreen(self.hwnd, &mut pt);
            SetCursorPos(pt.x, pt.y);
        }
    }

    pub fn poll_delta_and_recenter(&self) -> (f32, f32) {
        if !self.grabbed {
            return (0.0, 0.0);
        }
        unsafe {
            let mut cur_pos: POINT = std::mem::zeroed();
            if GetCursorPos(&mut cur_pos) == 0 {
                return (0.0, 0.0);
            }
            let mut center_pt = POINT { x: self.center_x, y: self.center_y };
            ClientToScreen(self.hwnd, &mut center_pt);

            let dx = (cur_pos.x - center_pt.x) as f32;
            let dy = (cur_pos.y - center_pt.y) as f32;

            if cur_pos.x != center_pt.x || cur_pos.y != center_pt.y {
                self.warp_to_center();
            }

            (dx, dy)
        }
    }
}

impl Drop for Win32Capture {
    fn drop(&mut self) {
        if self.grabbed {
            unsafe {
                ClipCursor(std::ptr::null());
            }
        }
    }
}

pub fn maximize_win32(window: &minifb::Window) {
    if let Ok(window_handle) = window.window_handle() {
        if let RawWindowHandle::Win32(h) = window_handle.as_raw() {
            let hwnd = h.hwnd.get() as HWND;
            unsafe {
                ShowWindow(hwnd, SW_MAXIMIZE);
            }
        }
    }
}

static mut PREV_PLACEMENT: windows_sys::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT =
    unsafe { std::mem::zeroed() };
static mut IS_FULLSCREEN: bool = false;

pub fn toggle_fullscreen_win32(window: &minifb::Window) {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, GetWindowPlacement, SetWindowLongW, SetWindowPlacement, SetWindowPos,
        WINDOWPLACEMENT, GWL_STYLE, HWND_TOP, SWP_FRAMECHANGED, SWP_NOOWNERZORDER, SWP_SHOWWINDOW, SW_RESTORE,
        WS_OVERLAPPEDWINDOW, WS_POPUP,
    };

    if let Ok(window_handle) = window.window_handle() {
        if let RawWindowHandle::Win32(h) = window_handle.as_raw() {
            let hwnd = h.hwnd.get() as HWND;
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                if !IS_FULLSCREEN {
                    let mut mi: MONITORINFO = std::mem::zeroed();
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    if GetMonitorInfoW(monitor, &mut mi) != 0 {
                        let placement_ptr = std::ptr::addr_of_mut!(PREV_PLACEMENT);
                        (*placement_ptr).length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
                        GetWindowPlacement(hwnd, placement_ptr);
                        SetWindowLongW(hwnd, GWL_STYLE, (style & !WS_OVERLAPPEDWINDOW | WS_POPUP) as i32);
                        SetWindowPos(
                            hwnd,
                            HWND_TOP,
                            mi.rcMonitor.left,
                            mi.rcMonitor.top,
                            mi.rcMonitor.right - mi.rcMonitor.left,
                            mi.rcMonitor.bottom - mi.rcMonitor.top,
                            SWP_NOOWNERZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                        );
                        IS_FULLSCREEN = true;
                    }
                } else {
                    SetWindowLongW(hwnd, GWL_STYLE, (style & !WS_POPUP | WS_OVERLAPPEDWINDOW) as i32);
                    let placement_ptr = std::ptr::addr_of!(PREV_PLACEMENT);
                    SetWindowPlacement(hwnd, placement_ptr);
                    SetWindowPos(
                        hwnd,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW | 0x0001 /* SWP_NOSIZE */ | 0x0002 /* SWP_NOMOVE */,
                    );
                    ShowWindow(hwnd, SW_RESTORE);
                    IS_FULLSCREEN = false;
                }
            }
        }
    }
}

