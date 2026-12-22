use serde::{Deserialize, Serialize};
use std::sync::Once;
use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

static DPI_INIT: Once = Once::new();

pub fn enable_dpi_awareness() {
    DPI_INIT.call_once(|| unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub is_virtual_desktop: bool,
    pub is_primary: bool,
}

unsafe extern "system" fn enum_mon_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let r = mi.rcMonitor;
        let is_primary = (mi.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY = 1
        list.push(MonitorInfo {
            index: list.len(),
            left: r.left,
            top: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            is_virtual_desktop: false,
            is_primary,
        });
    }
    BOOL(1)
}

pub fn get_monitors() -> Vec<MonitorInfo> {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);

        let mut list = vec![MonitorInfo {
            index: 0,
            left: vx,
            top: vy,
            width: vw,
            height: vh,
            is_virtual_desktop: true,
            is_primary: false,
        }];
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_mon_cb),
            LPARAM(&mut list as *mut Vec<MonitorInfo> as isize),
        );
        list
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewportState {
    pub monitor_index: usize,
    pub screen_left: i32,
    pub screen_top: i32,
    pub screen_width: i32,
    pub screen_height: i32,
    pub image_width: u32,
    pub image_height: u32,
}

impl Default for ViewportState {
    fn default() -> Self {
        let mons = get_monitors();
        let m = mons.iter().find(|m| m.is_primary).or_else(|| mons.first()).cloned().unwrap_or(
            MonitorInfo {
                index: 1,
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
                is_virtual_desktop: false,
                is_primary: true,
            },
        );
        Self {
            monitor_index: m.index,
            screen_left: m.left,
            screen_top: m.top,
            screen_width: m.width,
            screen_height: m.height,
            image_width: m.width.max(1) as u32,
            image_height: m.height.max(1) as u32,
        }
    }
}

#[derive(Debug, Default)]
pub struct CoordinateMapper {
    pub viewport: ViewportState,
}

impl CoordinateMapper {
    pub fn new(viewport: ViewportState) -> Self {
        Self { viewport }
    }

    pub fn to_screen(&self, x: f64, y: f64, space: &str) -> Result<(i32, i32), String> {
        match space {
            "screen" => Ok((x.round() as i32, y.round() as i32)),
            "image" => {
                let vp = &self.viewport;
                let iw = vp.image_width.max(1) as f64;
                let ih = vp.image_height.max(1) as f64;
                let sx = vp.screen_left + ((x * vp.screen_width as f64) / iw).round() as i32;
                let sy = vp.screen_top + ((y * vp.screen_height as f64) / ih).round() as i32;
                Ok((sx, sy))
            }
            "normalized" => {
                let vp = &self.viewport;
                let sx = vp.screen_left + (((x / 1000.0) * vp.screen_width as f64)).round() as i32;
                let sy = vp.screen_top + (((y / 1000.0) * vp.screen_height as f64)).round() as i32;
                Ok((sx, sy))
            }
            other => Err(format!("Unsupported coordinate space: {other}")),
        }
    }

    pub fn to_image(&self, sx: i32, sy: i32) -> (i32, i32) {
        let vp = &self.viewport;
        let sw = vp.screen_width.max(1) as f64;
        let sh = vp.screen_height.max(1) as f64;
        let ix = (((sx - vp.screen_left) as f64 * vp.image_width as f64) / sw).round() as i32;
        let iy = (((sy - vp.screen_top) as f64 * vp.image_height as f64) / sh).round() as i32;
        (ix, iy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_coordinate_spaces_and_negative_offset() {
        let vp = ViewportState {
            monitor_index: 2,
            screen_left: -1920,
            screen_top: 0,
            screen_width: 1920,
            screen_height: 1080,
            image_width: 1280,
            image_height: 720,
        };
        let mapper = CoordinateMapper::new(vp);
        assert_eq!(mapper.to_screen(640.0, 360.0, "image").unwrap(), (-960, 540));
        assert_eq!(mapper.to_screen(500.0, 500.0, "normalized").unwrap(), (-960, 540));
        assert_eq!(mapper.to_screen(100.0, 200.0, "screen").unwrap(), (100, 200));
        assert_eq!(mapper.to_image(-960, 540), (640, 360));
    }
}
