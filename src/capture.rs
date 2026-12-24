//! Снимок всех мониторов и список окон, к которым прилипает рамка.
use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::{Dwm::*, Gdi::*};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, Result};

pub struct Shot {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// BGRA, строки сверху вниз.
    pub px: Vec<u8>,
}

pub fn grab() -> Result<Shot> {
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let mut bits: *mut c_void = std::ptr::null_mut();
        let got = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0).and_then(|dib| {
            let old = SelectObject(mem, dib.into());
            let ok = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
            let _ = GdiFlush();
            let px = ok.map(|_| {
                let mut px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
                px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
                px
            });
            SelectObject(mem, old);
            let _ = DeleteObject(dib.into());
            px
        });
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        Ok(Shot { x, y, w, h, px: got? })
    }
}

pub fn monitors() -> Vec<RECT> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> BOOL {
        unsafe { (*(out.0 as *mut Vec<RECT>)).push(*r) };
        true.into()
    }
    let mut out: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Видимые окна, верхние первыми.
pub fn windows() -> Vec<RECT> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
            if !IsWindowVisible(h).as_bool()
                || IsIconic(h).as_bool()
                || cloaked != 0
                || ex.contains(WS_EX_TRANSPARENT)
            {
                return true.into();
            }
            // Рабочий стол не считаем окном: вместо него подсветится весь монитор.
            let mut name = [0u16; 32];
            let n = GetClassNameW(h, &mut name) as usize;
            if matches!(String::from_utf16_lossy(&name[..n]).as_str(), "Progman" | "WorkerW") {
                return true.into();
            }
            let mut r = RECT::default();
            let size = size_of::<RECT>() as u32;
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size).is_ok()
                && r.right - r.left > 24
                && r.bottom - r.top > 24
            {
                (*(out.0 as *mut Vec<RECT>)).push(r);
            }
            true.into()
        }
    }
    let mut out: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

pub fn cursor() -> POINT {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

/// Рабочая область монитора под точкой и его масштаб.
pub fn work_area(at: POINT) -> Result<(RECT, f32)> {
    unsafe {
        let mon = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return Err(Error::from_thread());
        }
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Ok((mi.rcWork, dx as f32 / 96.0))
    }
}
