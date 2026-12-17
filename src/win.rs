//! Win32 glue: re-parenting ffplay's window into ours, console attach.

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub type Hwnd = isize;

    struct Search {
        pid: u32,
        best: (i64, HWND),
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let s = &mut *(lparam as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != s.pid || IsWindowVisible(hwnd) == 0 || !GetParent(hwnd).is_null() {
            return 1;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut r) != 0 {
            let area = (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
            if area > 200 && area > s.best.0 {
                s.best = (area, hwnd);
            }
        }
        1
    }

    /// Largest visible top-level window of `pid` (ffplay retitles its window
    /// while playing, so size is a steadier key than the title).
    pub fn find_main_window(pid: u32) -> Option<Hwnd> {
        let mut s = Search { pid, best: (0, std::ptr::null_mut()) };
        unsafe { EnumWindows(Some(enum_cb), &mut s as *mut Search as LPARAM) };
        (!s.best.1.is_null()).then_some(s.best.1 as Hwnd)
    }

    /// Makes `child` a borderless child of `parent` at the given client rect.
    /// Input is disabled on it so clicks and wheel reach our window.
    pub fn embed(child: Hwnd, parent: Hwnd, x: i32, y: i32, w: i32, h: i32) -> bool {
        let (c, p) = (child as HWND, parent as HWND);
        unsafe {
            let mut style = GetWindowLongPtrW(c, GWL_STYLE) as u32;
            style &= !(WS_OVERLAPPEDWINDOW | WS_POPUP | WS_CAPTION | WS_BORDER | WS_DLGFRAME
                | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX);
            style |= WS_CHILD | WS_VISIBLE;
            SetWindowLongPtrW(c, GWL_STYLE, style as isize);
            SetParent(c, p);
            let ok = SetWindowPos(c, std::ptr::null_mut(), x, y, w.max(1), h.max(1),
                SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW) != 0;
            EnableWindow(c, 0);
            ok && GetParent(c) == p
        }
    }

    /// Moves/resizes the embedded window and tells SDL to re-layout.
    pub fn place(hwnd: Hwnd, x: i32, y: i32, w: i32, h: i32) {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            MoveWindow(hwnd as HWND, x, y, w, h, 1);
            let lparam = (((h as u32) & 0xffff) << 16 | ((w as u32) & 0xffff)) as LPARAM;
            SendMessageW(hwnd as HWND, WM_SIZE, SIZE_RESTORED as usize, lparam);
        }
    }

    pub fn is_window(hwnd: Hwnd) -> bool {
        unsafe { IsWindow(hwnd as HWND) != 0 }
    }

    /// Lets a GUI-subsystem exe print to the terminal it was started from.
    pub fn attach_parent_console() {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

#[cfg(not(windows))]
mod imp {
    pub type Hwnd = isize;
    pub fn find_main_window(_pid: u32) -> Option<Hwnd> {
        None
    }
    pub fn embed(_c: Hwnd, _p: Hwnd, _x: i32, _y: i32, _w: i32, _h: i32) -> bool {
        false
    }
    pub fn place(_h: Hwnd, _x: i32, _y: i32, _w: i32, _h2: i32) {}
    pub fn is_window(_h: Hwnd) -> bool {
        false
    }
    pub fn attach_parent_console() {}
}

pub use imp::*;
