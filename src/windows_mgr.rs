use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{BOOL, CloseHandle, HGLOBAL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, MoveWindow, PostMessageW,
    SetForegroundWindow, ShowWindow, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, WM_CLOSE,
};

const CF_UNICODETEXT: u32 = 13;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub process: String,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_active: bool,
    pub is_minimized: bool,
    pub is_maximized: bool,
}

fn get_process_name(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok {
            let full = String::from_utf16_lossy(&buf[..size as usize]);
            full.rsplit('\\').next().unwrap_or("").to_string()
        } else {
            String::new()
        }
    }
}

fn window_info(hwnd: HWND, fg: HWND) -> Option<WindowInfo> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return None;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let read = GetWindowTextW(hwnd, &mut buf);
        let title = String::from_utf16_lossy(&buf[..read as usize]).trim().to_string();
        if title.is_empty() {
            return None;
        }
        let mut rect = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        Some(WindowInfo {
            hwnd: hwnd.0 as isize,
            title,
            process: get_process_name(pid),
            pid,
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
            is_active: hwnd == fg,
            is_minimized: IsIconic(hwnd).as_bool(),
            is_maximized: IsZoomed(hwnd).as_bool(),
        })
    }
}

unsafe extern "system" fn enum_win_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut (Vec<WindowInfo>, HWND, Option<String>));
    if let Some(info) = window_info(hwnd, state.1) {
        if let Some(ref f) = state.2 {
            if !info.title.to_ascii_lowercase().contains(&f.to_ascii_lowercase()) {
                return BOOL(1);
            }
        }
        state.0.push(info);
    }
    BOOL(1)
}

pub fn list_windows(title_filter: Option<&str>) -> Vec<WindowInfo> {
    unsafe {
        let fg = GetForegroundWindow();
        let mut state = (Vec::new(), fg, title_filter.map(|s| s.to_string()));
        let _ = EnumWindows(
            Some(enum_win_cb),
            LPARAM(&mut state as *mut (Vec<WindowInfo>, HWND, Option<String>) as isize),
        );
        state.0
    }
}

pub fn get_active_window() -> Option<WindowInfo> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            None
        } else {
            window_info(fg, fg)
        }
    }
}

pub fn manage_window(
    action: &str,
    hwnd: Option<isize>,
    title_contains: Option<&str>,
    x: Option<i32>,
    y: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
) -> Result<WindowInfo, String> {
    let target = if let Some(h) = hwnd {
        unsafe {
            let fg = GetForegroundWindow();
            window_info(HWND(h as _), fg).ok_or_else(|| format!("Window {h} not found"))?
        }
    } else if let Some(needle) = title_contains {
        list_windows(Some(needle))
            .into_iter()
            .next()
            .ok_or_else(|| format!("No window matching {needle:?}"))?
    } else {
        return Err("Provide either hwnd or title_contains".to_string());
    };

    let h = HWND(target.hwnd as _);
    unsafe {
        match action {
            "focus" => {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
            "minimize" => {
                let _ = ShowWindow(h, SW_MINIMIZE);
            }
            "maximize" => {
                let _ = ShowWindow(h, SW_MAXIMIZE);
            }
            "restore" => {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            "close" => {
                let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            "move_resize" => {
                let nx = x.unwrap_or(target.x);
                let ny = y.unwrap_or(target.y);
                let nw = width.unwrap_or(target.width).max(1);
                let nh = height.unwrap_or(target.height).max(1);
                let _ = MoveWindow(h, nx, ny, nw, nh, true);
            }
            _ => return Err(format!("Unsupported window action: {action}")),
        }
    }
    Ok(target)
}

pub fn get_clipboard_text() -> Result<String, String> {
    unsafe {
        OpenClipboard(HWND::default()).map_err(|e| format!("OpenClipboard failed: {e}"))?;
        let res = (|| {
            let Ok(handle) = GetClipboardData(CF_UNICODETEXT) else {
                return Ok(String::new());
            };
            let ptr = GlobalLock(HGLOBAL(handle.0 as _)) as *const u16;
            if ptr.is_null() {
                return Ok(String::new());
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(HGLOBAL(handle.0 as _));
            Ok(s)
        })();
        let _ = CloseClipboard();
        res
    }
}

pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    let mut utf16: Vec<u16> = text.encode_utf16().collect();
    utf16.push(0);
    let byte_len = utf16.len() * 2;
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len).map_err(|e| format!("GlobalAlloc failed: {e}"))?;
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            return Err("GlobalLock failed".to_string());
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        let _ = GlobalUnlock(hmem);

        OpenClipboard(HWND::default()).map_err(|e| format!("OpenClipboard failed: {e}"))?;
        let _ = EmptyClipboard();
        let res = SetClipboardData(CF_UNICODETEXT, windows::Win32::Foundation::HANDLE(hmem.0 as _));
        let _ = CloseClipboard();
        res.map(|_| ()).map_err(|e| format!("SetClipboardData failed: {e}"))
    }
}
