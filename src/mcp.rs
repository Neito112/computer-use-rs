use crate::config::Settings;
use crate::coords::{get_monitors, CoordinateMapper, ViewportState};
use crate::input;
use crate::orchestrator::{ActionLog, LeaseManager, LoopGuard};
use crate::overlay::CursorOverlayManager;
use crate::uia::{scan_window_elements, ElementRegistry};
use crate::vision::{
    capture_rect_bgra, capture_window_bg, compute_dhash, downscale_if_needed,
    draw_cursor_crosshair, draw_som_annotations, encode_image, hamming_distance,
};
use crate::windows_mgr;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::sync::{Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

pub struct AppState {
    pub settings: Settings,
    pub mapper: RwLock<CoordinateMapper>,
    pub registry: Mutex<ElementRegistry>,
    pub overlay: CursorOverlayManager,
    pub leases: LeaseManager,
    pub loop_guard: LoopGuard,
    pub log: ActionLog,
    pub input_lock: Mutex<()>,
}

impl AppState {
    pub fn new(settings: Settings) -> Self {
        let overlay = CursorOverlayManager::new(
            settings.overlay_enabled && !settings.dry_run,
            settings.cursor_linger_s,
            settings.cursor_fade_s,
        );
        Self {
            settings,
            mapper: RwLock::new(CoordinateMapper::new(ViewportState::default())),
            registry: Mutex::new(ElementRegistry::default()),
            overlay,
            leases: LeaseManager::default(),
            loop_guard: LoopGuard::default(),
            log: ActionLog::new(100),
            input_lock: Mutex::new(()),
        }
    }

    fn check_failsafe(&self) -> Result<(), String> {
        if !self.settings.failsafe || self.settings.dry_run {
            return Ok(());
        }
        let (x, y) = input::get_cursor_pos();
        if x <= 2 && y <= 2 {
            return Err("FAILSAFE triggered: cursor is at top-left (0, 0). Move cursor away to resume.".to_string());
        }
        Ok(())
    }

    fn capture_viewport_dhash(&self) -> u64 {
        let vp = self.mapper.read().unwrap().viewport.clone();
        if let Ok(img) = capture_rect_bgra(vp.screen_left, vp.screen_top, vp.screen_width, vp.screen_height) {
            compute_dhash(&img)
        } else {
            0
        }
    }
}

fn tool_def(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required
        }
    })
}

pub fn list_tools_json() -> Value {
    json!([
        tool_def("observe_ui", "Capture screen + scan Windows UI Automation tree + draw Set-of-Mark [1][2][3] boxes + dHash. Best first tool for weak/local models.", json!({
            "monitor": {"type": "integer", "default": 1},
            "target_hwnd": {"type": "integer"},
            "max_elements": {"type": "integer", "default": 60},
            "agent_id": {"type": "string", "default": "default"},
            "thought": {"type": "string"}
        }), &[]),
        tool_def("click_element", "Click a UI element by its Set-of-Mark [id] from observe_ui, with automatic dHash change & loop detection.", json!({
            "id": {"type": "integer"},
            "button": {"type": "string", "enum": ["left", "right", "middle"], "default": "left"},
            "clicks": {"type": "integer", "default": 1},
            "agent_id": {"type": "string", "default": "default"}
        }), &["id"]),
        tool_def("type_element", "Click UI element [id], optionally clear existing text, type Unicode text, and optionally press Enter.", json!({
            "id": {"type": "integer"},
            "text": {"type": "string"},
            "clear_first": {"type": "boolean", "default": false},
            "press_enter": {"type": "boolean", "default": false},
            "agent_id": {"type": "string", "default": "default"}
        }), &["id", "text"]),
        tool_def("computer_screenshot", "Capture monitor, region, or background target_hwnd.", json!({
            "monitor": {"type": "integer", "default": 1},
            "target_hwnd": {"type": "integer"},
            "max_dimension": {"type": "integer"},
            "format": {"type": "string", "enum": ["jpeg", "png"], "default": "jpeg"},
            "draw_cursor": {"type": "boolean", "default": true},
            "agent_id": {"type": "string", "default": "default"},
            "thought": {"type": "string"}
        }), &[]),
        tool_def("computer_click", "Click at (x, y) in space ('image', 'normalized', 'screen').", json!({
            "x": {"type": "number"},
            "y": {"type": "number"},
            "button": {"type": "string", "enum": ["left", "right", "middle"], "default": "left"},
            "clicks": {"type": "integer", "default": 1},
            "space": {"type": "string", "enum": ["image", "normalized", "screen"], "default": "image"},
            "agent_id": {"type": "string", "default": "default"},
            "target_hwnd": {"type": "integer"}
        }), &["x", "y"]),
        tool_def("computer_move", "Smoothly move cursor to (x, y).", json!({
            "x": {"type": "number"},
            "y": {"type": "number"},
            "space": {"type": "string", "enum": ["image", "normalized", "screen"], "default": "image"},
            "agent_id": {"type": "string", "default": "default"}
        }), &["x", "y"]),
        tool_def("computer_drag", "Click and drag from (start_x, start_y) to (end_x, end_y).", json!({
            "start_x": {"type": "number"},
            "start_y": {"type": "number"},
            "end_x": {"type": "number"},
            "end_y": {"type": "number"},
            "button": {"type": "string", "enum": ["left", "right", "middle"], "default": "left"},
            "duration_ms": {"type": "integer", "default": 300},
            "space": {"type": "string", "enum": ["image", "normalized", "screen"], "default": "image"},
            "agent_id": {"type": "string", "default": "default"}
        }), &["start_x", "start_y", "end_x", "end_y"]),
        tool_def("computer_scroll", "Scroll vertically/horizontally.", json!({
            "delta_y": {"type": "integer", "default": 0},
            "delta_x": {"type": "integer", "default": 0},
            "x": {"type": "number"},
            "y": {"type": "number"},
            "space": {"type": "string", "enum": ["image", "normalized", "screen"], "default": "image"},
            "agent_id": {"type": "string", "default": "default"}
        }), &[]),
        tool_def("computer_type", "Type Unicode text ('unicode' or 'clipboard' mode).", json!({
            "text": {"type": "string"},
            "mode": {"type": "string", "enum": ["unicode", "clipboard"], "default": "unicode"},
            "press_enter": {"type": "boolean", "default": false},
            "agent_id": {"type": "string", "default": "default"},
            "target_hwnd": {"type": "integer"}
        }), &["text"]),
        tool_def("computer_key", "Press a key or shortcut (e.g. 'ctrl+c', 'win+r', 'enter').", json!({
            "key": {"type": "string"},
            "action": {"type": "string", "enum": ["press", "down", "up"], "default": "press"},
            "repeat": {"type": "integer", "default": 1},
            "agent_id": {"type": "string", "default": "default"},
            "target_hwnd": {"type": "integer"}
        }), &["key"]),
        tool_def("computer_open_app", "Atomic macro: open app via Win+R, wait for its window, focus it, and return hwnd.", json!({
            "command": {"type": "string"},
            "title_contains": {"type": "string"},
            "wait_ms": {"type": "integer", "default": 2000},
            "agent_id": {"type": "string", "default": "default"}
        }), &["command"]),
        tool_def("computer_wait", "Wait for `seconds` or until screen dHash changes (`until_changed=true`).", json!({
            "seconds": {"type": "number", "default": 1.0},
            "until_changed": {"type": "boolean", "default": false},
            "timeout_ms": {"type": "integer", "default": 5000}
        }), &[]),
        tool_def("computer_windows", "List, inspect active, focus, minimize, maximize, restore, close, or move/resize windows.", json!({
            "action": {"type": "string", "enum": ["list", "active", "focus", "minimize", "maximize", "restore", "close", "move_resize"], "default": "list"},
            "hwnd": {"type": "integer"},
            "title_contains": {"type": "string"},
            "x": {"type": "integer"},
            "y": {"type": "integer"},
            "width": {"type": "integer"},
            "height": {"type": "integer"}
        }), &[]),
        tool_def("computer_clipboard", "Get or set Unicode clipboard text.", json!({
            "action": {"type": "string", "enum": ["get", "set"], "default": "get"},
            "text": {"type": "string"}
        }), &[]),
        tool_def("computer_cursors", "Manage live multi-cursor desktop overlays (list, show, move, pulse, think, remove, clear).", json!({
            "action": {"type": "string", "enum": ["list", "show", "move", "pulse", "think", "remove", "clear"], "default": "list"},
            "agent_id": {"type": "string", "default": "default"},
            "label": {"type": "string"},
            "x": {"type": "number"},
            "y": {"type": "number"},
            "space": {"type": "string", "enum": ["image", "normalized", "screen"], "default": "image"},
            "status": {"type": "string"},
            "duration_ms": {"type": "integer"}
        }), &[]),
        tool_def("computer_lease", "Multi-agent lease broker & audit log (acquire, release, status, log).", json!({
            "action": {"type": "string", "enum": ["acquire", "release", "status", "log"], "default": "status"},
            "scope": {"type": "string", "default": "desktop"},
            "agent_id": {"type": "string", "default": "default"},
            "ttl_ms": {"type": "integer"},
            "limit": {"type": "integer", "default": 20}
        }), &[]),
        tool_def("computer_mouse_relative", "Move mouse by relative (dx, dy) deltas for 3D FPS/TPS cameras and Pointer-Lock simulators.", json!({
            "dx": {"type": "integer"},
            "dy": {"type": "integer"},
            "duration_ms": {"type": "integer", "default": 180},
            "steps": {"type": "integer", "default": 18},
            "agent_id": {"type": "string", "default": "default"}
        }), &["dx", "dy"]),
        tool_def("computer_hold_key", "Hold one or more keys (with Hardware ScanCode) for duration_ms, then release.", json!({
            "keys": {"type": "array", "items": {"type": "string"}},
            "duration_ms": {"type": "integer", "default": 500},
            "agent_id": {"type": "string", "default": "default"}
        }), &["keys"]),
        tool_def("computer_game_step", "Synchronized game/simulator step: hold keys + relative mouse pan + optional click.", json!({
            "hold_keys": {"type": "array", "items": {"type": "string"}, "default": []},
            "mouse_dx": {"type": "integer", "default": 0},
            "mouse_dy": {"type": "integer", "default": 0},
            "click_button": {"type": "string", "enum": ["left", "right", "middle"]},
            "duration_ms": {"type": "integer", "default": 300},
            "agent_id": {"type": "string", "default": "default"}
        }), &[])
    ])
}

fn text_res(val: Value) -> Value {
    json!({
        "content": [{"type": "text", "text": val.to_string()}],
        "isError": false
    })
}

fn err_res(msg: String) -> Value {
    json!({
        "content": [{"type": "text", "text": json!({"ok": false, "error": msg}).to_string()}],
        "isError": true
    })
}

pub fn call_tool(state: &AppState, name: &str, args: &Value) -> Value {
    match call_tool_inner(state, name, args) {
        Ok(v) => v,
        Err(e) => err_res(e),
    }
}

fn call_tool_inner(state: &AppState, name: &str, args: &Value) -> Result<Value, String> {
    let agent_id = args.get("agent_id").and_then(|v| v.as_str()).unwrap_or("default");

    match name {
        "observe_ui" => {
            let monitor = args.get("monitor").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
            let target_hwnd = args.get("target_hwnd").and_then(|v| v.as_i64()).map(|v| v as isize);
            let max_el = args.get("max_elements").and_then(|v| v.as_u64()).unwrap_or(60) as usize;
            let thought = args.get("thought").and_then(|v| v.as_str()).unwrap_or("Đang quan sát UI...");

            if !state.settings.dry_run && target_hwnd.is_none() {
                let (cx, cy) = input::get_cursor_pos();
                state.overlay.set_thinking(agent_id, thought, Some(cx as f64), Some(cy as f64));
            }

            let (raw_img, sl, st, sw, sh, uia_hwnd) = if let Some(hwnd) = target_hwnd {
                let (img, (l, t, w, h)) = capture_window_bg(hwnd)?;
                (img, l, t, w, h, hwnd)
            } else {
                let mons = get_monitors();
                let mon = mons.get(monitor).or_else(|| mons.first()).ok_or("No monitors found")?;
                let img = capture_rect_bgra(mon.left, mon.top, mon.width, mon.height)?;
                let fg = windows_mgr::get_active_window().map(|w| w.hwnd).unwrap_or(0);
                (img, mon.left, mon.top, mon.width, mon.height, fg)
            };

            let dhash = compute_dhash(&raw_img);
            let mut img = downscale_if_needed(raw_img, state.settings.max_dimension);
            let (iw, ih) = img.dimensions();
            let vp = ViewportState {
                monitor_index: monitor,
                screen_left: sl,
                screen_top: st,
                screen_width: sw,
                screen_height: sh,
                image_width: iw,
                image_height: ih,
            };
            *state.mapper.write().unwrap() = CoordinateMapper::new(vp.clone());

            let elements = if uia_hwnd != 0 {
                scan_window_elements(uia_hwnd, max_el)
            } else {
                Vec::new()
            };
            draw_som_annotations(&mut img, &elements, &vp);
            let mut reg = state.registry.lock().unwrap();
            reg.update(elements);
            let compact = reg.format_compact_list();
            let count = reg.elements.len();
            drop(reg);

            let (bytes, mime) = encode_image(&img, "jpeg", state.settings.jpeg_quality)?;
            state.log.push("observe_ui", agent_id, format!("elements={count} dhash={dhash}"));

            Ok(json!({
                "content": [
                    {"type": "image", "data": B64.encode(bytes), "mimeType": mime},
                    {"type": "text", "text": json!({
                        "dhash": dhash,
                        "element_count": count,
                        "elements_text": compact,
                        "viewport": vp
                    }).to_string()}
                ],
                "isError": false
            }))
        }

        "click_element" => {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("Missing `id`")? as usize;
            let button = args.get("button").and_then(|v| v.as_str()).unwrap_or("left");
            let clicks = args.get("clicks").and_then(|v| v.as_u64()).unwrap_or(1) as u32;

            let el = state
                .registry
                .lock()
                .unwrap()
                .get(id)
                .cloned()
                .ok_or_else(|| format!("Element [{id}] not found. Call observe_ui() first."))?;

            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;

            let before_hash = state.capture_viewport_dhash();
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                state.overlay.move_cursor(
                    agent_id,
                    el.center_x as f64,
                    el.center_y as f64,
                    state.settings.smooth_mouse,
                    state.settings.smooth_duration_ms,
                    Some(&format!("click [{id}]")),
                );
                input::click(
                    el.center_x,
                    el.center_y,
                    button,
                    clicks,
                    state.settings.smooth_mouse,
                    state.settings.smooth_duration_ms,
                    state.settings.human_like,
                )?;
                state.overlay.pulse_click(agent_id, Some(el.center_x as f64), Some(el.center_y as f64), button);
            }
            thread::sleep(Duration::from_millis(120));
            let after_hash = state.capture_viewport_dhash();
            let warning = state.loop_guard.record_and_check(
                agent_id,
                &format!("click_element:{id}"),
                before_hash,
                after_hash,
            );
            state.log.push("click_element", agent_id, format!("id={id} ({},{})", el.center_x, el.center_y));

            Ok(text_res(json!({
                "ok": true,
                "dry_run": state.settings.dry_run,
                "clicked": el,
                "screen_changed": hamming_distance(before_hash, after_hash) > 2,
                "loop_warning": warning
            })))
        }

        "type_element" => {
            let id = args.get("id").and_then(|v| v.as_u64()).ok_or("Missing `id`")? as usize;
            let text = args.get("text").and_then(|v| v.as_str()).ok_or("Missing `text`")?;
            let clear_first = args.get("clear_first").and_then(|v| v.as_bool()).unwrap_or(false);
            let press_enter = args.get("press_enter").and_then(|v| v.as_bool()).unwrap_or(false);

            let el = state
                .registry
                .lock()
                .unwrap()
                .get(id)
                .cloned()
                .ok_or_else(|| format!("Element [{id}] not found. Call observe_ui() first."))?;

            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;

            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                state.overlay.move_cursor(
                    agent_id,
                    el.center_x as f64,
                    el.center_y as f64,
                    state.settings.smooth_mouse,
                    state.settings.smooth_duration_ms,
                    Some(&format!("type [{id}]")),
                );
                input::click(el.center_x, el.center_y, "left", 1, state.settings.smooth_mouse, state.settings.smooth_duration_ms, state.settings.human_like)?;
                thread::sleep(Duration::from_millis(60));
                if clear_first {
                    input::press_key("ctrl+a", "press", 1)?;
                    input::press_key("backspace", "press", 1)?;
                }
                let mode = if text.chars().count() > 50 { "clipboard" } else { "unicode" };
                input::type_text(text, mode, 0, press_enter)?;
                state.overlay.set_status(agent_id, Some("Đã gõ xong"), false);
            }
            state.log.push("type_element", agent_id, format!("id={id} len={}", text.len()));
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run, "id": id, "length": text.len()})))
        }

        "computer_screenshot" => {
            let monitor = args.get("monitor").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
            let target_hwnd = args.get("target_hwnd").and_then(|v| v.as_i64()).map(|v| v as isize);
            let max_dim = args.get("max_dimension").and_then(|v| v.as_u64()).map(|v| v as u32).unwrap_or(state.settings.max_dimension);
            let fmt = args.get("format").and_then(|v| v.as_str()).unwrap_or("jpeg");
            let draw_cursor = args.get("draw_cursor").and_then(|v| v.as_bool()).unwrap_or(true);
            let thought = args.get("thought").and_then(|v| v.as_str()).unwrap_or("Đang suy nghĩ...");

            if !state.settings.dry_run && target_hwnd.is_none() {
                let (cx, cy) = input::get_cursor_pos();
                state.overlay.set_thinking(agent_id, thought, Some(cx as f64), Some(cy as f64));
            }

            let (raw_img, sl, st, sw, sh) = if let Some(hwnd) = target_hwnd {
                let (img, (l, t, w, h)) = capture_window_bg(hwnd)?;
                (img, l, t, w, h)
            } else {
                let mons = get_monitors();
                let mon = mons.get(monitor).or_else(|| mons.first()).ok_or("No monitors found")?;
                let img = capture_rect_bgra(mon.left, mon.top, mon.width, mon.height)?;
                (img, mon.left, mon.top, mon.width, mon.height)
            };

            let mut img = downscale_if_needed(raw_img, max_dim);
            let (iw, ih) = img.dimensions();
            let vp = ViewportState {
                monitor_index: monitor,
                screen_left: sl,
                screen_top: st,
                screen_width: sw,
                screen_height: sh,
                image_width: iw,
                image_height: ih,
            };
            let mapper = CoordinateMapper::new(vp.clone());
            if draw_cursor {
                let (cx, cy) = input::get_cursor_pos();
                let (ix, iy) = mapper.to_image(cx, cy);
                draw_cursor_crosshair(&mut img, ix, iy);
            }
            *state.mapper.write().unwrap() = mapper;
            let (bytes, mime) = encode_image(&img, fmt, state.settings.jpeg_quality)?;
            Ok(json!({
                "content": [
                    {"type": "image", "data": B64.encode(bytes), "mimeType": mime},
                    {"type": "text", "text": serde_json::to_string(&vp).unwrap()}
                ],
                "isError": false
            }))
        }

        "computer_click" => {
            let x = args.get("x").and_then(|v| v.as_f64()).ok_or("Missing `x`")?;
            let y = args.get("y").and_then(|v| v.as_f64()).ok_or("Missing `y`")?;
            let button = args.get("button").and_then(|v| v.as_str()).unwrap_or("left");
            let clicks = args.get("clicks").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
            let space = args.get("space").and_then(|v| v.as_str()).unwrap_or("image");
            let target_hwnd = args.get("target_hwnd").and_then(|v| v.as_i64()).map(|v| v as isize);

            let (sx, sy) = state.mapper.read().unwrap().to_screen(x, y, space)?;
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;

            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                if let Some(hwnd) = target_hwnd {
                    let vp = state.mapper.read().unwrap().viewport.clone();
                    input::background_click(hwnd, sx - vp.screen_left, sy - vp.screen_top, button, clicks)?;
                } else {
                    state.overlay.move_cursor(agent_id, sx as f64, sy as f64, state.settings.smooth_mouse, state.settings.smooth_duration_ms, None);
                    input::click(sx, sy, button, clicks, state.settings.smooth_mouse, state.settings.smooth_duration_ms, state.settings.human_like)?;
                    state.overlay.pulse_click(agent_id, Some(sx as f64), Some(sy as f64), button);
                }
            }
            state.log.push("computer_click", agent_id, format!("({sx},{sy}) {button}"));
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run, "x": sx, "y": sy})))
        }

        "computer_move" => {
            let x = args.get("x").and_then(|v| v.as_f64()).ok_or("Missing `x`")?;
            let y = args.get("y").and_then(|v| v.as_f64()).ok_or("Missing `y`")?;
            let space = args.get("space").and_then(|v| v.as_str()).unwrap_or("image");
            let (sx, sy) = state.mapper.read().unwrap().to_screen(x, y, space)?;
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                state.overlay.move_cursor(agent_id, sx as f64, sy as f64, state.settings.smooth_mouse, state.settings.smooth_duration_ms, None);
                input::move_mouse(sx, sy, state.settings.smooth_mouse, state.settings.smooth_duration_ms, state.settings.human_like)?;
            }
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run, "x": sx, "y": sy})))
        }

        "computer_drag" => {
            let x1 = args.get("start_x").and_then(|v| v.as_f64()).ok_or("Missing `start_x`")?;
            let y1 = args.get("start_y").and_then(|v| v.as_f64()).ok_or("Missing `start_y`")?;
            let x2 = args.get("end_x").and_then(|v| v.as_f64()).ok_or("Missing `end_x`")?;
            let y2 = args.get("end_y").and_then(|v| v.as_f64()).ok_or("Missing `end_y`")?;
            let button = args.get("button").and_then(|v| v.as_str()).unwrap_or("left");
            let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(300);
            let space = args.get("space").and_then(|v| v.as_str()).unwrap_or("image");
            let (sx1, sy1) = state.mapper.read().unwrap().to_screen(x1, y1, space)?;
            let (sx2, sy2) = state.mapper.read().unwrap().to_screen(x2, y2, space)?;
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                input::drag(sx1, sy1, sx2, sy2, button, dur)?;
            }
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run})))
        }

        "computer_scroll" => {
            let dy = args.get("delta_y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let dx = args.get("delta_x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let space = args.get("space").and_then(|v| v.as_str()).unwrap_or("image");
            let pos = match (args.get("x").and_then(|v| v.as_f64()), args.get("y").and_then(|v| v.as_f64())) {
                (Some(x), Some(y)) => {
                    let (sx, sy) = state.mapper.read().unwrap().to_screen(x, y, space)?;
                    (Some(sx), Some(sy))
                }
                _ => (None, None),
            };
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                input::scroll(dy, dx, pos.0, pos.1)?;
            }
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run})))
        }

        "computer_type" => {
            let text = args.get("text").and_then(|v| v.as_str()).ok_or("Missing `text`")?;
            let mode = args.get("mode").and_then(|v| v.as_str()).unwrap_or("unicode");
            let press_enter = args.get("press_enter").and_then(|v| v.as_bool()).unwrap_or(false);
            let target_hwnd = args.get("target_hwnd").and_then(|v| v.as_i64()).map(|v| v as isize);
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                if let Some(hwnd) = target_hwnd {
                    input::background_type(hwnd, text, press_enter)?;
                } else {
                    state.overlay.set_status(agent_id, Some("Đang gõ..."), true);
                    input::type_text(text, mode, 0, press_enter)?;
                    state.overlay.set_status(agent_id, Some("Đã gõ xong"), false);
                }
            }
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run, "length": text.len()})))
        }

        "computer_key" => {
            let key = args.get("key").and_then(|v| v.as_str()).ok_or("Missing `key`")?;
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("press");
            let repeat = args.get("repeat").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
            let target_hwnd = args.get("target_hwnd").and_then(|v| v.as_i64()).map(|v| v as isize);
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                if let Some(hwnd) = target_hwnd {
                    input::background_key(hwnd, key)?;
                } else {
                    state.overlay.set_status(agent_id, Some(&format!("Phím: {key}")), false);
                    input::press_key(key, action, repeat)?;
                }
            }
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run, "key": key})))
        }

        "computer_open_app" => {
            let cmd = args.get("command").and_then(|v| v.as_str()).ok_or("Missing `command`")?;
            let title = args.get("title_contains").and_then(|v| v.as_str()).unwrap_or(cmd);
            let wait_ms = args.get("wait_ms").and_then(|v| v.as_u64()).unwrap_or(2000);
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;

            if state.settings.dry_run {
                return Ok(text_res(json!({"ok": true, "dry_run": true, "command": cmd})));
            }
            {
                let _lock = state.input_lock.lock().unwrap();
                input::press_key("win+r", "press", 1)?;
                thread::sleep(Duration::from_millis(500));
                input::type_text(cmd, "unicode", 0, true)?;
            }
            let deadline = Instant::now() + Duration::from_millis(wait_ms);
            let mut found = None;
            while Instant::now() < deadline {
                let wins = windows_mgr::list_windows(Some(title));
                if let Some(w) = wins.into_iter().next() {
                    let _ = windows_mgr::manage_window("focus", Some(w.hwnd), None, None, None, None, None);
                    found = Some(w);
                    break;
                }
                thread::sleep(Duration::from_millis(150));
            }
            Ok(text_res(json!({"ok": true, "command": cmd, "window": found})))
        }

        "computer_wait" => {
            let until_changed = args.get("until_changed").and_then(|v| v.as_bool()).unwrap_or(false);
            if until_changed && !state.settings.dry_run {
                let timeout = args.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(5000);
                let base = state.capture_viewport_dhash();
                let deadline = Instant::now() + Duration::from_millis(timeout);
                let mut changed = false;
                while Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(150));
                    if hamming_distance(base, state.capture_viewport_dhash()) > 2 {
                        changed = true;
                        break;
                    }
                }
                return Ok(text_res(json!({"ok": true, "changed": changed})));
            }
            let secs = args.get("seconds").and_then(|v| v.as_f64()).unwrap_or(1.0).clamp(0.0, 30.0);
            if !state.settings.dry_run && secs > 0.0 {
                thread::sleep(Duration::from_secs_f64(secs));
            }
            Ok(text_res(json!({"ok": true, "waited_seconds": secs})))
        }

        "computer_windows" => {
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("list");
            let hwnd = args.get("hwnd").and_then(|v| v.as_i64()).map(|v| v as isize);
            let title = args.get("title_contains").and_then(|v| v.as_str());
            match action {
                "list" => Ok(text_res(json!({"windows": windows_mgr::list_windows(title)}))),
                "active" => Ok(text_res(json!({"active_window": windows_mgr::get_active_window()}))),
                _ => {
                    let x = args.get("x").and_then(|v| v.as_i64()).map(|v| v as i32);
                    let y = args.get("y").and_then(|v| v.as_i64()).map(|v| v as i32);
                    let w = args.get("width").and_then(|v| v.as_i64()).map(|v| v as i32);
                    let h = args.get("height").and_then(|v| v.as_i64()).map(|v| v as i32);
                    let win = windows_mgr::manage_window(action, hwnd, title, x, y, w, h)?;
                    Ok(text_res(json!({"ok": true, "window": win})))
                }
            }
        }

        "computer_clipboard" => {
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("get");
            if action == "get" {
                Ok(text_res(json!({"ok": true, "text": windows_mgr::get_clipboard_text()?})))
            } else {
                let text = args.get("text").and_then(|v| v.as_str()).ok_or("Missing `text`")?;
                if !state.settings.dry_run {
                    windows_mgr::set_clipboard_text(text)?;
                }
                Ok(text_res(json!({"ok": true, "length": text.len()})))
            }
        }

        "computer_cursors" => {
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("list");
            let label = args.get("label").and_then(|v| v.as_str());
            let status = args.get("status").and_then(|v| v.as_str());
            let space = args.get("space").and_then(|v| v.as_str()).unwrap_or("image");
            let pos = match (args.get("x").and_then(|v| v.as_f64()), args.get("y").and_then(|v| v.as_f64())) {
                (Some(x), Some(y)) => {
                    let (sx, sy) = state.mapper.read().unwrap().to_screen(x, y, space)?;
                    (Some(sx as f64), Some(sy as f64))
                }
                _ => (None, None),
            };
            match action {
                "list" => Ok(text_res(json!({"ok": true, "cursors": state.overlay.list_cursors()}))),
                "show" => Ok(text_res(json!({"ok": true, "cursor": state.overlay.ensure_cursor(agent_id, label, pos.0, pos.1)}))),
                "move" => {
                    let (Some(sx), Some(sy)) = pos else { return Err("x and y required for move".into()); };
                    let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(state.settings.smooth_duration_ms);
                    Ok(text_res(json!({"ok": true, "cursor": state.overlay.move_cursor(agent_id, sx, sy, dur > 0, dur, status)})))
                }
                "pulse" => Ok(text_res(json!({"ok": true, "cursor": state.overlay.pulse_click(agent_id, pos.0, pos.1, "left")}))),
                "think" => Ok(text_res(json!({"ok": true, "cursor": state.overlay.set_thinking(agent_id, status.unwrap_or("Đang suy nghĩ..."), pos.0, pos.1)}))),
                "remove" => Ok(text_res(json!({"ok": true, "removed": state.overlay.remove_cursor(agent_id)}))),
                "clear" => Ok(text_res(json!({"ok": true, "cleared": state.overlay.clear_cursors()}))),
                _ => Err(format!("Unsupported cursor action: {action}")),
            }
        }

        "computer_lease" => {
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("status");
            let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("desktop");
            match action {
                "acquire" => {
                    let ttl = args.get("ttl_ms").and_then(|v| v.as_u64()).unwrap_or(state.settings.lease_ttl_ms);
                    let info = state.leases.acquire(scope, agent_id, ttl)?;
                    Ok(text_res(json!({"ok": true, "lease": info})))
                }
                "release" => Ok(text_res(json!({"ok": true, "released": state.leases.release(scope, agent_id)}))),
                "log" => {
                    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                    Ok(text_res(json!({"ok": true, "actions": state.log.recent(limit)})))
                }
                _ => Ok(text_res(json!({"ok": true, "leases": state.leases.status()}))),
            }
        }

        "computer_mouse_relative" => {
            let dx = args.get("dx").and_then(|v| v.as_i64()).ok_or("Missing `dx`")? as i32;
            let dy = args.get("dy").and_then(|v| v.as_i64()).ok_or("Missing `dy`")? as i32;
            let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(180);
            let steps = args.get("steps").and_then(|v| v.as_u64()).unwrap_or(18) as usize;
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                input::move_mouse_relative(dx, dy, dur, steps)?;
            }
            state.log.push("computer_mouse_relative", agent_id, format!("dx={dx} dy={dy}"));
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run, "dx": dx, "dy": dy})))
        }

        "computer_hold_key" => {
            let keys: Vec<String> = args
                .get("keys")
                .and_then(|v| v.as_array())
                .ok_or("Missing `keys` array")?
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
            let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(500);
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                input::hold_keys(&keys, dur)?;
            }
            state.log.push("computer_hold_key", agent_id, format!("{keys:?} {dur}ms"));
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run, "keys": keys, "duration_ms": dur})))
        }

        "computer_game_step" => {
            let hold: Vec<String> = args
                .get("hold_keys")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let dx = args.get("mouse_dx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let dy = args.get("mouse_dy").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let click_btn = args.get("click_button").and_then(|v| v.as_str());
            let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(300);
            state.leases.check_access("desktop", agent_id)?;
            state.check_failsafe()?;
            if !state.settings.dry_run {
                let _lock = state.input_lock.lock().unwrap();
                input::execute_game_step(&hold, dx, dy, click_btn, dur)?;
            }
            state.log.push("computer_game_step", agent_id, format!("hold={hold:?} dx={dx} dy={dy}"));
            Ok(text_res(json!({"ok": true, "dry_run": state.settings.dry_run, "hold_keys": hold, "mouse_dx": dx, "mouse_dy": dy})))
        }

        _ => Err(format!("Unknown tool: {name}")),
    }
}

pub fn run_stdio_server(state: AppState) {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line in stdin.lock().lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let resp_result: Option<Result<Value, (i64, String)>> = match method {
            "initialize" => Some(Ok(json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "computer-use-rs", "version": "0.1.0"}
            }))),
            "notifications/initialized" => None,
            "ping" => Some(Ok(json!({}))),
            "tools/list" => Some(Ok(json!({"tools": list_tools_json()}))),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                Some(Ok(call_tool(&state, name, &args)))
            }
            _ => id.as_ref().map(|_| Err((-32601, format!("Method not found: {method}")))),
        };

        if let (Some(req_id), Some(res)) = (id, resp_result) {
            let msg = match res {
                Ok(result) => json!({"jsonrpc": "2.0", "id": req_id, "result": result}),
                Err((code, message)) => json!({"jsonrpc": "2.0", "id": req_id, "error": {"code": code, "message": message}}),
            };
            let _ = writeln!(out, "{}", msg);
            let _ = out.flush();
        }
    }
    state.overlay.stop();
}
