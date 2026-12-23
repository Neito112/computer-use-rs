use crate::windows_mgr::{get_clipboard_text, set_clipboard_text};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE,
    MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    MOUSEINPUT, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChildWindowFromPointEx, EnumChildWindows, GetClassNameW, GetCursorPos, GetSystemMetrics,
    IsWindowVisible, PostMessageW, CWP_SKIPDISABLED, CWP_SKIPINVISIBLE, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_CHAR, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_RBUTTONDOWN, WM_RBUTTONUP,
};

const WHEEL_DELTA: i32 = 120;

pub fn get_cursor_pos() -> (i32, i32) {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            (pt.x, pt.y)
        } else {
            (0, 0)
        }
    }
}

fn send_inputs(inputs: &[INPUT]) -> Result<(), String> {
    if inputs.is_empty() {
        return Ok(());
    }
    unsafe {
        let sent = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
        if sent as usize != inputs.len() {
            return Err(format!("SendInput sent {sent}/{} events", inputs.len()));
        }
    }
    Ok(())
}

fn to_abs_virtual(x: i32, y: i32) -> (i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        let ax = (((x - vx) as i64 * 65535) / (vw - 1).max(1) as i64).clamp(0, 65535) as i32;
        let ay = (((y - vy) as i64 * 65535) / (vh - 1).max(1) as i64).clamp(0, 65535) as i32;
        (ax, ay)
    }
}

fn ease_in_out_cubic(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        let p = -2.0 * t + 2.0;
        1.0 - (p * p * p) / 2.0
    }
}

pub fn bezier_point(sx: f64, sy: f64, cx: f64, cy: f64, tx: f64, ty: f64, t: f64) -> (i32, i32) {
    let u = 1.0 - t;
    let x = u * u * sx + 2.0 * u * t * cx + t * t * tx;
    let y = u * u * sy + 2.0 * u * t * cy + t * t * ty;
    (x.round() as i32, y.round() as i32)
}

pub fn human_move_mouse(x: i32, y: i32, duration_ms: u64) -> Result<(), String> {
    let (sx, sy) = get_cursor_pos();
    let dx = (x - sx) as f64;
    let dy = (y - sy) as f64;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < 4.0 || duration_ms == 0 {
        return move_mouse_raw(x, y);
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().subsec_nanos();
    let sign = if nanos % 2 == 0 { 1.0 } else { -1.0 };
    let arc = (dist * 0.08).min(28.0) * sign;
    let nx = -dy / dist;
    let ny = dx / dist;
    let cx = sx as f64 + dx * 0.5 + nx * arc;
    let cy = sy as f64 + dy * 0.5 + ny * arc;

    let steps = 20usize;
    let delay = Duration::from_millis((duration_ms / steps as u64).max(1));
    for i in 1..=steps {
        let e = ease_in_out_cubic(i as f64 / steps as f64);
        let (ix, iy) = bezier_point(sx as f64, sy as f64, cx, cy, x as f64, y as f64, e);
        move_mouse_raw(ix, iy)?;
        if i < steps {
            thread::sleep(delay);
        }
    }
    Ok(())
}

fn move_mouse_raw(x: i32, y: i32) -> Result<(), String> {
    let (ax, ay) = to_abs_virtual(x, y);
    let inp = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: ax,
                dy: ay,
                mouseData: 0,
                dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_inputs(&[inp])
}

pub fn move_mouse(x: i32, y: i32, smooth: bool, duration_ms: u64, human_like: bool) -> Result<(), String> {
    if smooth && duration_ms > 0 {
        if human_like {
            return human_move_mouse(x, y, duration_ms);
        }
        let (sx, sy) = get_cursor_pos();
        let dist = (((x - sx).pow(2) + (y - sy).pow(2)) as f64).sqrt();
        if dist >= 4.0 {
            let steps = 18usize;
            let delay = Duration::from_millis((duration_ms / steps as u64).max(1));
            for i in 1..=steps {
                let e = ease_in_out_cubic(i as f64 / steps as f64);
                let ix = sx + ((x - sx) as f64 * e).round() as i32;
                let iy = sy + ((y - sy) as f64 * e).round() as i32;
                move_mouse_raw(ix, iy)?;
                if i < steps {
                    thread::sleep(delay);
                }
            }
            return Ok(());
        }
    }
    move_mouse_raw(x, y)
}

pub fn distribute_delta(total: i32, steps: usize) -> Vec<i32> {
    let n = steps.max(1);
    let base = total / n as i32;
    let rem = total % n as i32;
    let mut out = vec![base; n];
    for i in 0..rem.unsigned_abs() as usize {
        out[i] += if rem >= 0 { 1 } else { -1 };
    }
    out
}

pub fn move_mouse_relative(dx: i32, dy: i32, duration_ms: u64, steps: usize) -> Result<(), String> {
    let n = steps.max(1);
    let xs = distribute_delta(dx, n);
    let ys = distribute_delta(dy, n);
    let delay = Duration::from_millis((duration_ms / n as u64).max(1));
    for i in 0..n {
        if xs[i] != 0 || ys[i] != 0 {
            let inp = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: xs[i],
                        dy: ys[i],
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            send_inputs(&[inp])?;
        }
        if i + 1 < n && duration_ms > 0 {
            thread::sleep(delay);
        }
    }
    Ok(())
}

pub fn mouse_button(button: &str, action: &str) -> Result<(), String> {
    let flag = match (button, action) {
        ("left", "down") => MOUSEEVENTF_LEFTDOWN,
        ("left", "up") => MOUSEEVENTF_LEFTUP,
        ("right", "down") => MOUSEEVENTF_RIGHTDOWN,
        ("right", "up") => MOUSEEVENTF_RIGHTUP,
        ("middle", "down") => MOUSEEVENTF_MIDDLEDOWN,
        ("middle", "up") => MOUSEEVENTF_MIDDLEUP,
        _ => return Err(format!("Unsupported button/action: {button}/{action}")),
    };
    let inp = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flag,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_inputs(&[inp])
}

pub fn click(
    x: i32,
    y: i32,
    button: &str,
    clicks: u32,
    smooth: bool,
    duration_ms: u64,
    human_like: bool,
) -> Result<(), String> {
    move_mouse(x, y, smooth, duration_ms, human_like)?;
    thread::sleep(Duration::from_millis(10));
    let dwell = if human_like { 45 } else { 15 };
    for i in 0..clicks.max(1) {
        mouse_button(button, "down")?;
        thread::sleep(Duration::from_millis(dwell));
        mouse_button(button, "up")?;
        if i + 1 < clicks {
            thread::sleep(Duration::from_millis(55));
        }
    }
    Ok(())
}

pub fn drag(
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    button: &str,
    duration_ms: u64,
) -> Result<(), String> {
    move_mouse(x1, y1, false, 0, false)?;
    thread::sleep(Duration::from_millis(20));
    mouse_button(button, "down")?;
    let steps = 15usize;
    let delay = Duration::from_millis((duration_ms / steps as u64).max(1));
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let ix = x1 + ((x2 - x1) as f64 * t).round() as i32;
        let iy = y1 + ((y2 - y1) as f64 * t).round() as i32;
        let _ = move_mouse(ix, iy, false, 0, false);
        thread::sleep(delay);
    }
    mouse_button(button, "up")
}

pub fn scroll(delta_y: i32, delta_x: i32, x: Option<i32>, y: Option<i32>) -> Result<(), String> {
    if let (Some(sx), Some(sy)) = (x, y) {
        move_mouse(sx, sy, false, 0, false)?;
        thread::sleep(Duration::from_millis(10));
    }
    let mut events = Vec::new();
    if delta_y != 0 {
        events.push(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: (delta_y * WHEEL_DELTA) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    if delta_x != 0 {
        events.push(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: (delta_x * WHEEL_DELTA) as u32,
                    dwFlags: MOUSEEVENTF_HWHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    send_inputs(&events)
}

pub fn resolve_vk(name: &str) -> Result<u16, String> {
    let k = name.trim().to_ascii_lowercase();
    if k.len() == 1 {
        let b = k.as_bytes()[0];
        if b.is_ascii_lowercase() {
            return Ok((b - b'a' + b'A') as u16);
        }
        if b.is_ascii_digit() {
            return Ok(b as u16);
        }
    }
    if let Some(rest) = k.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u16>() {
            if (1..=24).contains(&n) {
                return Ok(0x6F + n);
            }
        }
    }
    match k.as_str() {
        "ctrl" | "control" => Ok(0x11),
        "shift" => Ok(0x10),
        "alt" => Ok(0x12),
        "win" | "meta" | "super" | "cmd" => Ok(0x5B),
        "enter" | "return" => Ok(0x0D),
        "tab" => Ok(0x09),
        "esc" | "escape" => Ok(0x1B),
        "space" => Ok(0x20),
        "backspace" => Ok(0x08),
        "delete" | "del" => Ok(0x2E),
        "insert" | "ins" => Ok(0x2D),
        "home" => Ok(0x24),
        "end" => Ok(0x23),
        "pageup" | "pgup" => Ok(0x21),
        "pagedown" | "pgdn" => Ok(0x22),
        "left" => Ok(0x25),
        "up" => Ok(0x26),
        "right" => Ok(0x27),
        "down" => Ok(0x28),
        "-" | "minus" => Ok(0xBD),
        "=" | "equal" => Ok(0xBB),
        "[" => Ok(0xDB),
        "]" => Ok(0xDD),
        "\\" => Ok(0xDC),
        ";" => Ok(0xBA),
        "'" => Ok(0xDE),
        "," => Ok(0xBC),
        "." => Ok(0xBE),
        "/" => Ok(0xBF),
        "`" => Ok(0xC0),
        _ => Err(format!("Unknown key name: {name}")),
    }
}

fn is_extended_vk(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5C | 0x5D)
}

fn key_event(vk: u16, down: bool) -> Result<(), String> {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
    let mut flags = if down { Default::default() } else { KEYEVENTF_KEYUP };
    if scan != 0 {
        flags |= KEYEVENTF_SCANCODE;
    }
    if is_extended_vk(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let inp = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_inputs(&[inp])
}

pub fn hold_keys(keys: &[String], duration_ms: u64) -> Result<(), String> {
    if keys.is_empty() {
        return Err("keys cannot be empty".to_string());
    }
    let mut vks = Vec::with_capacity(keys.len());
    for k in keys {
        vks.push(resolve_vk(k)?);
    }
    for &vk in &vks {
        key_event(vk, true)?;
    }
    thread::sleep(Duration::from_millis(duration_ms.min(15_000)));
    for &vk in vks.iter().rev() {
        let _ = key_event(vk, false);
    }
    Ok(())
}

pub fn execute_game_step(
    hold: &[String],
    mouse_dx: i32,
    mouse_dy: i32,
    click_button: Option<&str>,
    duration_ms: u64,
) -> Result<(), String> {
    let mut vks = Vec::with_capacity(hold.len());
    for k in hold {
        vks.push(resolve_vk(k)?);
    }
    for &vk in &vks {
        key_event(vk, true)?;
    }
    let res = (|| -> Result<(), String> {
        if mouse_dx != 0 || mouse_dy != 0 {
            move_mouse_relative(mouse_dx, mouse_dy, duration_ms, 18)?;
        } else if duration_ms > 0 {
            thread::sleep(Duration::from_millis(duration_ms.min(15_000)));
        }
        if let Some(btn) = click_button {
            mouse_button(btn, "down")?;
            thread::sleep(Duration::from_millis(45));
            mouse_button(btn, "up")?;
        }
        Ok(())
    })();
    for &vk in vks.iter().rev() {
        let _ = key_event(vk, false);
    }
    res
}

pub fn press_key(combo: &str, action: &str, repeat: u32) -> Result<(), String> {
    let parts: Vec<&str> = combo.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return Err("key cannot be empty".to_string());
    }
    let mut vks = Vec::with_capacity(parts.len());
    for p in parts {
        vks.push(resolve_vk(p)?);
    }
    match action {
        "down" => {
            for &vk in &vks {
                key_event(vk, true)?;
            }
        }
        "up" => {
            for &vk in vks.iter().rev() {
                key_event(vk, false)?;
            }
        }
        _ => {
            for i in 0..repeat.max(1) {
                for &vk in &vks {
                    key_event(vk, true)?;
                }
                thread::sleep(Duration::from_millis(10));
                for &vk in vks.iter().rev() {
                    key_event(vk, false)?;
                }
                if i + 1 < repeat {
                    thread::sleep(Duration::from_millis(30));
                }
            }
        }
    }
    Ok(())
}

pub fn type_text(
    text: &str,
    mode: &str,
    interval_ms: u64,
    press_enter: bool,
) -> Result<(), String> {
    if mode == "clipboard" {
        let prev = get_clipboard_text().ok();
        set_clipboard_text(text)?;
        thread::sleep(Duration::from_millis(20));
        press_key("ctrl+v", "press", 1)?;
        thread::sleep(Duration::from_millis(50));
        if let Some(old) = prev {
            let _ = set_clipboard_text(&old);
        }
    } else {
        for ch in text.chars() {
            if ch == '\n' {
                press_key("enter", "press", 1)?;
            } else if ch == '\t' {
                press_key("tab", "press", 1)?;
            } else {
                let mut buf = [0u16; 2];
                for &code in ch.encode_utf16(&mut buf).iter() {
                    let down = INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0),
                                wScan: code,
                                dwFlags: KEYEVENTF_UNICODE,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    };
                    let up = INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0),
                                wScan: code,
                                dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    };
                    send_inputs(&[down, up])?;
                }
            }
            if interval_ms > 0 {
                thread::sleep(Duration::from_millis(interval_ms));
            }
        }
    }
    if press_enter {
        press_key("enter", "press", 1)?;
    }
    Ok(())
}

fn make_lparam(x: i32, y: i32) -> LPARAM {
    LPARAM((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize)
}

pub fn background_click(
    hwnd: isize,
    client_x: i32,
    client_y: i32,
    button: &str,
    clicks: u32,
) -> Result<(), String> {
    unsafe {
        let mut cur = HWND(hwnd as _);
        let mut pt = POINT { x: client_x, y: client_y };
        for _ in 0..10 {
            let child = ChildWindowFromPointEx(cur, pt, CWP_SKIPINVISIBLE | CWP_SKIPDISABLED);
            if child.0.is_null() || child == cur {
                break;
            }
            MapWindowPoints(cur, child, std::slice::from_mut(&mut pt));
            cur = child;
        }
        let lp = make_lparam(pt.x, pt.y);
        let (down_msg, up_msg, wp) = match button {
            "left" => (WM_LBUTTONDOWN, WM_LBUTTONUP, WPARAM(1)),
            "right" => (WM_RBUTTONDOWN, WM_RBUTTONUP, WPARAM(2)),
            "middle" => (WM_MBUTTONDOWN, WM_MBUTTONUP, WPARAM(0x10)),
            _ => return Err(format!("Unsupported button: {button}")),
        };
        for i in 0..clicks.max(1) {
            let msg = if i == 1 && button == "left" { WM_LBUTTONDBLCLK } else { down_msg };
            let _ = PostMessageW(cur, msg, wp, lp);
            let _ = PostMessageW(cur, up_msg, WPARAM(0), lp);
        }
        Ok(())
    }
}

unsafe extern "system" fn find_edit_cb(child: HWND, lparam: LPARAM) -> windows::Win32::Foundation::BOOL {
    if !IsWindowVisible(child).as_bool() {
        return windows::Win32::Foundation::BOOL(1);
    }
    let mut buf = [0u16; 64];
    let len = GetClassNameW(child, &mut buf);
    let name = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
    if name.contains("edit") || name.contains("richedit") || name.contains("scintilla") {
        let out = &mut *(lparam.0 as *mut Option<HWND>);
        if out.is_none() {
            *out = Some(child);
        }
    }
    windows::Win32::Foundation::BOOL(1)
}

fn find_text_target(hwnd: isize) -> HWND {
    unsafe {
        let mut found: Option<HWND> = None;
        let _ = EnumChildWindows(
            HWND(hwnd as _),
            Some(find_edit_cb),
            LPARAM(&mut found as *mut Option<HWND> as isize),
        );
        found.unwrap_or(HWND(hwnd as _))
    }
}

pub fn background_type(hwnd: isize, text: &str, press_enter: bool) -> Result<(), String> {
    unsafe {
        let target = find_text_target(hwnd);
        for ch in text.chars() {
            if ch == '\n' {
                let _ = PostMessageW(target, WM_KEYDOWN, WPARAM(0x0D), LPARAM(0));
                let _ = PostMessageW(target, WM_KEYUP, WPARAM(0x0D), LPARAM(0));
            } else {
                let _ = PostMessageW(target, WM_CHAR, WPARAM(ch as usize), LPARAM(0));
            }
        }
        if press_enter {
            let _ = PostMessageW(target, WM_KEYDOWN, WPARAM(0x0D), LPARAM(0));
            let _ = PostMessageW(target, WM_KEYUP, WPARAM(0x0D), LPARAM(0));
        }
        Ok(())
    }
}

pub fn background_key(hwnd: isize, key: &str) -> Result<(), String> {
    let last = key.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()).last().ok_or("Empty key")?;
    let vk = resolve_vk(last)?;
    unsafe {
        let target = find_text_target(hwnd);
        let _ = PostMessageW(target, WM_KEYDOWN, WPARAM(vk as usize), LPARAM(0));
        let _ = PostMessageW(target, WM_KEYUP, WPARAM(vk as usize), LPARAM(0));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_vk() {
        assert_eq!(resolve_vk("ctrl").unwrap(), 0x11);
        assert_eq!(resolve_vk("enter").unwrap(), 0x0D);
        assert_eq!(resolve_vk("f5").unwrap(), 0x74);
        assert_eq!(resolve_vk("a").unwrap(), b'A' as u16);
        assert!(resolve_vk("nonexistent_key").is_err());
    }

    #[test]
    fn test_distribute_delta_exact_sum() {
        for total in [0, 1, -1, 100, -137, 500] {
            let parts = distribute_delta(total, 18);
            assert_eq!(parts.len(), 18);
            assert_eq!(parts.iter().sum::<i32>(), total);
        }
    }

    #[test]
    fn test_bezier_point_endpoints() {
        assert_eq!(bezier_point(10.0, 20.0, 50.0, 80.0, 200.0, 300.0, 0.0), (10, 20));
        assert_eq!(bezier_point(10.0, 20.0, 50.0, 80.0, 200.0, 300.0, 1.0), (200, 300));
    }
}
