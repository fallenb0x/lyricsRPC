use crate::win_geom::Area;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorInfo {
    pub work: Area,
    pub dpi: u32,
    pub found: bool,
}

#[cfg(windows)]
mod native {
    use super::MonitorInfo;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct WinRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct WinPoint {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct WinMonitorInfo {
        size: u32,
        monitor: WinRect,
        work: WinRect,
        flags: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn MonitorFromPoint(pt: WinPoint, flags: u32) -> isize;
        fn GetMonitorInfoW(handle: isize, info: *mut WinMonitorInfo) -> i32;
        fn GetAsyncKeyState(vkey: i32) -> i16;
        fn GetCursorPos(pt: *mut WinPoint) -> i32;
        fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
        fn SetWindowPos(
            hwnd: isize,
            insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn SetWindowRgn(hwnd: isize, hrgn: isize, redraw: i32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> isize;
    }

    #[link(name = "shcore")]
    extern "system" {
        fn GetDpiForMonitor(handle: isize, dpi_type: i32, dpi_x: *mut u32, dpi_y: *mut u32) -> i32;
    }

    const MONITOR_DEFAULTTONULL: u32 = 0;
    const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    const VK_LBUTTON: i32 = 0x01;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_APPWINDOW: isize = 0x0004_0000;
    const HWND_TOPMOST: isize = -1;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;

    pub fn monitor_at(x: i32, y: i32, primary: bool) -> Option<MonitorInfo> {
        let pt = WinPoint { x, y };
        let initial_flag = if primary {
            MONITOR_DEFAULTTOPRIMARY
        } else {
            MONITOR_DEFAULTTONULL
        };
        // SAFETY: `pt` is a valid plain-old-data Win32 POINT and `info` is initialized with `size`.
        unsafe {
            let mut hmon = MonitorFromPoint(pt, initial_flag);
            let found = hmon != 0;
            if hmon == 0 {
                hmon = MonitorFromPoint(WinPoint { x, y }, MONITOR_DEFAULTTONEAREST);
            }
            if hmon == 0 {
                return None;
            }
            let mut info = WinMonitorInfo {
                size: std::mem::size_of::<WinMonitorInfo>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut info) == 0 {
                return None;
            }
            let mut dx = 0u32;
            let mut dy = 0u32;
            let dpi = if GetDpiForMonitor(hmon, 0, &mut dx, &mut dy) == 0 && dx > 0 {
                dx
            } else {
                96
            };
            Some(MonitorInfo {
                work: (info.work.left, info.work.top, info.work.right, info.work.bottom),
                dpi,
                found,
            })
        }
    }

    pub fn left_button_down() -> bool {
        // SAFETY: Win32 GetAsyncKeyState takes a virtual-key constant and has no pointer arguments.
        let state = unsafe { GetAsyncKeyState(VK_LBUTTON) } as u16;
        (state & 0x8000) != 0
    }

    pub fn cursor_pos() -> Option<(i32, i32)> {
        let mut pt = WinPoint { x: 0, y: 0 };
        // SAFETY: `pt` points to writable stack memory for the duration of the call.
        let ok = unsafe { GetCursorPos(&mut pt) };
        (ok != 0).then_some((pt.x, pt.y))
    }

    pub fn hide_from_switcher(hwnd: isize) {
        // SAFETY: Caller supplies a live window handle owned by this process.
        unsafe {
            let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let updated = (current | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
            if updated == current {
                return;
            }
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    pub fn raise_topmost(hwnd: isize) {
        // SAFETY: Caller supplies a live window handle owned by this process.
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn round_region(hwnd: isize, w: i32, h: i32) {
        // SAFETY: Windows takes ownership of the region handle on a non-zero return.
        unsafe {
            let rgn = CreateRoundRectRgn(-1, -1, w + 2, h + 2, h + 2, h + 2);
            if rgn != 0 {
                SetWindowRgn(hwnd, rgn, 1);
            }
        }
    }
}

pub fn monitor_at(x: i32, y: i32, primary: bool) -> Option<MonitorInfo> {
    #[cfg(windows)]
    {
        native::monitor_at(x, y, primary)
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y, primary);
        None
    }
}

pub fn cursor_pos() -> Option<(i32, i32)> {
    #[cfg(windows)]
    {
        native::cursor_pos()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn hide_from_switcher(hwnd: isize) {
    #[cfg(windows)]
    native::hide_from_switcher(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn raise_topmost(hwnd: isize) {
    #[cfg(windows)]
    native::raise_topmost(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn round_region(hwnd: isize, w: i32, h: i32) {
    #[cfg(windows)]
    native::round_region(hwnd, w, h);
    #[cfg(not(windows))]
    let _ = (hwnd, w, h);
}

pub fn left_button_down() -> bool {
    #[cfg(windows)]
    {
        native::left_button_down()
    }
    #[cfg(not(windows))]
    {
        false
    }
}
