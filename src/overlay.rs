use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
    RegisterClassExW, ShowWindow, TranslateMessage, UpdateLayeredWindow, MSG, PM_REMOVE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const SPRITE_W: i32 = 220;
const SPRITE_H: i32 = 64;
const TIP_X: i32 = 20;
const TIP_Y: i32 = 20;

const PALETTE: [(u8, u8, u8); 6] = [
    (255, 59, 92),
    (0, 194, 255),
    (34, 197, 94),
    (245, 158, 11),
    (168, 85, 247),
    (236, 72, 153),
];

fn color_for_agent(agent_id: &str) -> (u8, u8, u8) {
    let sum: usize = agent_id.bytes().map(|b| b as usize).sum();
    PALETTE[sum % PALETTE.len()]
}

#[derive(Debug, Clone, Serialize)]
pub struct CursorSnapshot {
    pub agent_id: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub target_x: f64,
    pub target_y: f64,
    pub status: Option<String>,
    pub thinking: bool,
    pub alpha: u8,
}

struct CursorState {
    agent_id: String,
    label: String,
    color: (u8, u8, u8),
    x: f64,
    y: f64,
    target_x: f64,
    target_y: f64,
    start_x: f64,
    start_y: f64,
    move_start: Instant,
    move_duration: Duration,
    status: Option<String>,
    thinking: bool,
    ripple_start: Option<Instant>,
    last_active: Instant,
    alpha: u8,
    dirty: bool,
    hwnd: isize,
}

impl CursorState {
    fn snapshot(&self) -> CursorSnapshot {
        CursorSnapshot {
            agent_id: self.agent_id.clone(),
            label: self.label.clone(),
            x: (self.x * 10.0).round() / 10.0,
            y: (self.y * 10.0).round() / 10.0,
            target_x: (self.target_x * 10.0).round() / 10.0,
            target_y: (self.target_y * 10.0).round() / 10.0,
            status: self.status.clone(),
            thinking: self.thinking,
            alpha: self.alpha,
        }
    }
}

struct Inner {
    cursors: HashMap<String, CursorState>,
    pending_destroy: Vec<isize>,
}

pub struct CursorOverlayManager {
    enabled: bool,
    linger_s: f64,
    fade_s: f64,
    inner: Arc<Mutex<Inner>>,
    stop_flag: Arc<AtomicBool>,
    started: Mutex<bool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl CursorOverlayManager {
    pub fn new(enabled: bool, linger_s: f64, fade_s: f64) -> Self {
        Self {
            enabled,
            linger_s: linger_s.max(0.0),
            fade_s: fade_s.max(0.05),
            inner: Arc::new(Mutex::new(Inner {
                cursors: HashMap::new(),
                pending_destroy: Vec::new(),
            })),
            stop_flag: Arc::new(AtomicBool::new(false)),
            started: Mutex::new(false),
            thread: Mutex::new(None),
        }
    }

    pub fn start(&self) {
        if !self.enabled {
            return;
        }
        let mut started = self.started.lock().unwrap();
        if *started {
            return;
        }
        self.stop_flag.store(false, Ordering::SeqCst);
        let inner = Arc::clone(&self.inner);
        let stop_flag = Arc::clone(&self.stop_flag);
        let linger_s = self.linger_s;
        let fade_s = self.fade_s;
        let handle = thread::Builder::new()
            .name("cursor-overlay".into())
            .spawn(move || run_overlay_loop(inner, stop_flag, linger_s, fade_s))
            .ok();
        *self.thread.lock().unwrap() = handle;
        *started = true;
    }

    pub fn stop(&self) {
        let mut started = self.started.lock().unwrap();
        if !*started {
            return;
        }
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(h) = self.thread.lock().unwrap().take() {
            let _ = h.join();
        }
        *started = false;
    }

    pub fn ensure_cursor(
        &self,
        agent_id: &str,
        label: Option<&str>,
        x: Option<f64>,
        y: Option<f64>,
    ) -> CursorSnapshot {
        self.start();
        let mut guard = self.inner.lock().unwrap();
        let now = Instant::now();
        let cur = guard.cursors.entry(agent_id.to_string()).or_insert_with(|| {
            let ix = x.unwrap_or(100.0);
            let iy = y.unwrap_or(100.0);
            CursorState {
                agent_id: agent_id.to_string(),
                label: label.unwrap_or(agent_id).to_string(),
                color: color_for_agent(agent_id),
                x: ix,
                y: iy,
                target_x: ix,
                target_y: iy,
                start_x: ix,
                start_y: iy,
                move_start: now,
                move_duration: Duration::ZERO,
                status: None,
                thinking: false,
                ripple_start: None,
                last_active: now,
                alpha: 255,
                dirty: true,
                hwnd: 0,
            }
        });
        if let Some(lbl) = label {
            cur.label = lbl.to_string();
        }
        if let Some(nx) = x {
            cur.x = nx;
            cur.target_x = nx;
            cur.start_x = nx;
        }
        if let Some(ny) = y {
            cur.y = ny;
            cur.target_y = ny;
            cur.start_y = ny;
        }
        cur.last_active = now;
        cur.alpha = 255;
        cur.dirty = true;
        cur.snapshot()
    }

    pub fn move_cursor(
        &self,
        agent_id: &str,
        x: f64,
        y: f64,
        smooth: bool,
        duration_ms: u64,
        status: Option<&str>,
    ) -> CursorSnapshot {
        self.ensure_cursor(agent_id, None, None, None);
        let mut guard = self.inner.lock().unwrap();
        let cur = guard.cursors.get_mut(agent_id).unwrap();
        let now = Instant::now();
        if smooth && duration_ms > 0 {
            cur.start_x = cur.x;
            cur.start_y = cur.y;
            cur.target_x = x;
            cur.target_y = y;
            cur.move_start = now;
            cur.move_duration = Duration::from_millis(duration_ms);
        } else {
            cur.x = x;
            cur.y = y;
            cur.start_x = x;
            cur.start_y = y;
            cur.target_x = x;
            cur.target_y = y;
            cur.move_duration = Duration::ZERO;
        }
        if let Some(s) = status {
            cur.status = Some(s.to_string());
        }
        cur.thinking = false;
        cur.last_active = now;
        cur.alpha = 255;
        cur.dirty = true;
        cur.snapshot()
    }

    pub fn pulse_click(
        &self,
        agent_id: &str,
        x: Option<f64>,
        y: Option<f64>,
        button: &str,
    ) -> CursorSnapshot {
        self.ensure_cursor(agent_id, None, x, y);
        let mut guard = self.inner.lock().unwrap();
        let cur = guard.cursors.get_mut(agent_id).unwrap();
        let now = Instant::now();
        cur.ripple_start = Some(now);
        cur.status = Some(format!("click:{button}"));
        cur.thinking = false;
        cur.last_active = now;
        cur.alpha = 255;
        cur.dirty = true;
        cur.snapshot()
    }

    pub fn set_thinking(
        &self,
        agent_id: &str,
        status: &str,
        x: Option<f64>,
        y: Option<f64>,
    ) -> CursorSnapshot {
        self.ensure_cursor(agent_id, None, x, y);
        let mut guard = self.inner.lock().unwrap();
        let cur = guard.cursors.get_mut(agent_id).unwrap();
        cur.thinking = true;
        cur.status = Some(status.to_string());
        cur.last_active = Instant::now();
        cur.alpha = 255;
        cur.dirty = true;
        cur.snapshot()
    }

    pub fn set_status(&self, agent_id: &str, status: Option<&str>, thinking: bool) {
        let mut guard = self.inner.lock().unwrap();
        if let Some(cur) = guard.cursors.get_mut(agent_id) {
            cur.status = status.map(|s| s.to_string());
            cur.thinking = thinking;
            cur.last_active = Instant::now();
            cur.alpha = 255;
            cur.dirty = true;
        }
    }

    pub fn remove_cursor(&self, agent_id: &str) -> bool {
        let mut guard = self.inner.lock().unwrap();
        if let Some(cur) = guard.cursors.remove(agent_id) {
            if cur.hwnd != 0 {
                guard.pending_destroy.push(cur.hwnd);
            }
            true
        } else {
            false
        }
    }

    pub fn clear_cursors(&self) -> usize {
        let mut guard = self.inner.lock().unwrap();
        let n = guard.cursors.len();
        let hwnds: Vec<isize> = guard.cursors.values().map(|c| c.hwnd).filter(|&h| h != 0).collect();
        guard.pending_destroy.extend(hwnds);
        guard.cursors.clear();
        n
    }

    pub fn list_cursors(&self) -> Vec<CursorSnapshot> {
        let guard = self.inner.lock().unwrap();
        guard.cursors.values().map(|c| c.snapshot()).collect()
    }
}

unsafe extern "system" fn overlay_wndproc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn render_premultiplied_bgra(
    color: (u8, u8, u8),
    ripple_prog: Option<f64>,
    thinking_pulse: Option<f64>,
) -> Vec<u8> {
    let w = SPRITE_W as usize;
    let h = SPRITE_H as usize;
    let mut buf = vec![0u8; w * h * 4];

    let put_px = |buf: &mut [u8], x: i32, y: i32, r: u8, g: u8, b: u8, a: u8| {
        if x < 0 || y < 0 || x >= SPRITE_W || y >= SPRITE_H {
            return;
        }
        let idx = (y as usize * w + x as usize) * 4;
        let af = a as u16;
        buf[idx] = ((b as u16 * af) / 255) as u8;
        buf[idx + 1] = ((g as u16 * af) / 255) as u8;
        buf[idx + 2] = ((r as u16 * af) / 255) as u8;
        buf[idx + 3] = a;
    };

    if let Some(tp) = thinking_pulse {
        let rad = 8.0 + 7.0 * tp;
        let a = (70.0 + 130.0 * (1.0 - tp)).round() as u8;
        for deg in 0..360 {
            let rad_ang = (deg as f64).to_radians();
            let px = TIP_X + (rad * rad_ang.cos()).round() as i32;
            let py = TIP_Y + (rad * rad_ang.sin()).round() as i32;
            put_px(&mut buf, px, py, color.0, color.1, color.2, a);
        }
    }

    if let Some(rp) = ripple_prog {
        let rad = 6.0 + 16.0 * rp;
        let a = (220.0 * (1.0 - rp)).clamp(0.0, 255.0) as u8;
        for deg in 0..360 {
            let rad_ang = (deg as f64).to_radians();
            let px = TIP_X + (rad * rad_ang.cos()).round() as i32;
            let py = TIP_Y + (rad * rad_ang.sin()).round() as i32;
            put_px(&mut buf, px, py, color.0, color.1, color.2, a);
        }
    }

    // Crisp pointer triangle at (TIP_X, TIP_Y)
    for dy in 0..18 {
        let max_dx = (dy * 12) / 18;
        for dx in 0..=max_dx {
            let is_border = dx == 0 || dx == max_dx || dy == 17;
            if is_border {
                put_px(&mut buf, TIP_X + dx, TIP_Y + dy, 255, 255, 255, 255);
            } else {
                put_px(&mut buf, TIP_X + dx, TIP_Y + dy, color.0, color.1, color.2, 255);
            }
        }
    }

    buf
}

fn run_overlay_loop(
    inner: Arc<Mutex<Inner>>,
    stop_flag: Arc<AtomicBool>,
    linger_s: f64,
    fade_s: f64,
) {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class_name: Vec<u16> = "ComputerUseRsOverlay\0".encode_utf16().collect();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(overlay_wndproc),
            hInstance: hinst,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
        let mut msg = MSG::default();

        while !stop_flag.load(Ordering::SeqCst) {
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let now = Instant::now();
            let to_destroy: Vec<isize>;
            let mut updates: Vec<(isize, i32, i32, (u8, u8, u8), Option<f64>, Option<f64>, u8)> =
                Vec::new();

            {
                let mut guard = inner.lock().unwrap();
                to_destroy = std::mem::take(&mut guard.pending_destroy);

                for cur in guard.cursors.values_mut() {
                    if cur.move_duration > Duration::ZERO && (cur.x != cur.target_x || cur.y != cur.target_y) {
                        let t = (now.duration_since(cur.move_start).as_secs_f64()
                            / cur.move_duration.as_secs_f64())
                        .min(1.0);
                        let e = if t < 0.5 {
                            4.0 * t * t * t
                        } else {
                            let p = -2.0 * t + 2.0;
                            1.0 - (p * p * p) / 2.0
                        };
                        cur.x = cur.start_x + (cur.target_x - cur.start_x) * e;
                        cur.y = cur.start_y + (cur.target_y - cur.start_y) * e;
                        if t >= 1.0 {
                            cur.move_duration = Duration::ZERO;
                        }
                        cur.dirty = true;
                    }

                    let mut ripple_prog = None;
                    if let Some(rs) = cur.ripple_start {
                        let rp = now.duration_since(rs).as_secs_f64() / 0.35;
                        if rp < 1.0 {
                            ripple_prog = Some(rp);
                            cur.dirty = true;
                        } else {
                            cur.ripple_start = None;
                            cur.dirty = true;
                        }
                    }

                    let mut thinking_pulse = None;
                    if cur.thinking {
                        let secs = now.elapsed().as_secs_f64();
                        thinking_pulse = Some(0.5 + 0.5 * (secs * 4.5).sin());
                        cur.alpha = 255;
                        cur.dirty = true;
                    } else if linger_s > 0.0 {
                        let idle = now.duration_since(cur.last_active).as_secs_f64();
                        let new_alpha = if idle <= linger_s {
                            255
                        } else if idle < linger_s + fade_s {
                            (255.0 * (1.0 - (idle - linger_s) / fade_s)).round() as u8
                        } else {
                            0
                        };
                        if new_alpha != cur.alpha {
                            cur.alpha = new_alpha;
                            cur.dirty = true;
                        }
                    }

                    if cur.hwnd == 0 {
                        let ex = WS_EX_LAYERED
                            | WS_EX_TRANSPARENT
                            | WS_EX_TOPMOST
                            | WS_EX_NOACTIVATE
                            | WS_EX_TOOLWINDOW;
                        if let Ok(h) = CreateWindowExW(
                            ex,
                            PCWSTR(class_name.as_ptr()),
                            PCWSTR::null(),
                            WS_POPUP,
                            cur.x.round() as i32 - TIP_X,
                            cur.y.round() as i32 - TIP_Y,
                            SPRITE_W,
                            SPRITE_H,
                            HWND::default(),
                            None,
                            hinst,
                            None,
                        ) {
                            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                            cur.hwnd = h.0 as isize;
                            cur.dirty = true;
                        }
                    }

                    if cur.dirty && cur.hwnd != 0 {
                        updates.push((
                            cur.hwnd,
                            cur.x.round() as i32,
                            cur.y.round() as i32,
                            cur.color,
                            ripple_prog,
                            thinking_pulse,
                            cur.alpha,
                        ));
                        cur.dirty = false;
                    }
                }
            }

            for h in to_destroy {
                let _ = DestroyWindow(HWND(h as _));
            }

            for (hwnd, x, y, color, rp, tp, alpha) in updates {
                let bgra = render_premultiplied_bgra(color, rp, tp);
                let hdc_screen = GetDC(HWND::default());
                let hdc_mem = CreateCompatibleDC(hdc_screen);
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: SPRITE_W,
                        biHeight: -SPRITE_H,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
                if let Ok(hbmp) = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
                    if !bits_ptr.is_null() {
                        let old = SelectObject(hdc_mem, hbmp);
                        std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits_ptr as *mut u8, bgra.len());
                        let pt_dst = POINT { x: x - TIP_X, y: y - TIP_Y };
                        let sz = SIZE { cx: SPRITE_W, cy: SPRITE_H };
                        let pt_src = POINT { x: 0, y: 0 };
                        let blend = BLENDFUNCTION {
                            BlendOp: AC_SRC_OVER as u8,
                            BlendFlags: 0,
                            SourceConstantAlpha: alpha,
                            AlphaFormat: AC_SRC_ALPHA as u8,
                        };
                        let _ = UpdateLayeredWindow(
                            HWND(hwnd as _),
                            hdc_screen,
                            Some(&pt_dst),
                            Some(&sz),
                            hdc_mem,
                            Some(&pt_src),
                            COLORREF(0),
                            Some(&blend),
                            ULW_ALPHA,
                        );
                        SelectObject(hdc_mem, old);
                    }
                    let _ = DeleteObject(hbmp);
                }
                let _ = DeleteDC(hdc_mem);
                ReleaseDC(HWND::default(), hdc_screen);
            }

            thread::sleep(Duration::from_millis(33));
        }

        let mut guard = inner.lock().unwrap();
        for cur in guard.cursors.values_mut() {
            if cur.hwnd != 0 {
                let _ = DestroyWindow(HWND(cur.hwnd as _));
                cur.hwnd = 0;
            }
        }
        for h in guard.pending_destroy.drain(..) {
            let _ = DestroyWindow(HWND(h as _));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_in_memory_multicursor_state() {
        let mgr = CursorOverlayManager::new(false, 8.0, 1.2);
        mgr.ensure_cursor("a1", Some("Agent-1"), Some(100.0), Some(200.0));
        mgr.move_cursor("a1", 150.0, 250.0, false, 0, Some("acting"));
        let snap = mgr.set_thinking("a1", "thinking...", None, None);
        assert!(snap.thinking);
        assert_eq!(snap.alpha, 255);
        assert_eq!(mgr.list_cursors().len(), 1);
        assert!(mgr.remove_cursor("a1"));
        assert_eq!(mgr.clear_cursors(), 0);
    }
}
