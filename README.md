# `computer-use-rs`

A **single-binary Rust Computer Use MCP Server** for Windows — engineered so **even small/weak/local models** (7B/14B, Flash, Mini) can control the desktop reliably, fast, and without coordinate guessing.

---

## Why Rust + UIA + Orchestrator?

```mermaid
flowchart LR
    Agent["Any MCP Agent<br/>(Weak/Local or Frontier)"] -->|JSON-RPC stdio| MCP["computer-use-rs.exe<br/>(16 Tools + Orchestrator)"]
    MCP -->|UI Automation| UIA["Set-of-Mark [1][2][3]<br/>Exact Element Bounds"]
    MCP -->|dHash| Loop["Loop Breaker<br/>Detects Stale Clicks"]
    MCP -->|Lease Broker| Lease["Multi-Agent Mutex<br/>TTL Auto-Expiry"]
    MCP -->|Win32 SendInput| Input["Smooth Mouse + Unicode<br/>+ Background target_hwnd"]
    MCP -->|UpdateLayeredWindow| Overlay["Live Multi-Cursor Overlay<br/>Thinking Halo + Linger"]
```

- **Zero Python / Zero Runtime**: Compiles to one standalone `.exe` (~3–6 MB), starts in `<20ms`.
- **Windows UI Automation + Set-of-Mark (`observe_ui`)**: Scans interactive controls (`Button`, `Edit`, `MenuItem`, `Tab`, `Link`, etc.), draws `[1][2][3]` tags on the screenshot, and lets the model call `click_element(id=3)` or `type_element(id=2, text="...")` instead of guessing `(x, y)` pixels.
- **dHash Loop Breaker**: Computes 64-bit perceptual difference hashes before & after actions; warns the agent immediately if a click produced no visual change twice in a row.
- **Multi-Agent Lease Broker (`computer_lease`)**: Prevents two agents from clobbering each other's mouse/focus with TTL-bounded leases.
- **Live Multi-Cursor Overlay**: Click-through Win32 layered cursors with thinking halo, click ripple, and configurable linger/fade-out.
- **Human-Like Game & 3D Simulator Control**: Hardware ScanCodes (`KEYEVENTF_SCANCODE`), organic Bezier mouse curves (`COMPUTER_USE_HUMAN_LIKE=1`), relative 3D camera pan (`computer_mouse_relative`), timed multi-key holds (`computer_hold_key`), and synchronized game steps (`computer_game_step`).
- **Background Mode (`target_hwnd`)**: `PrintWindow` + `PostMessageW` for occluded Win32 windows without stealing focus.

---

## Build & Run

```powershell
cargo build --release
.\target\release\computer-use-rs.exe
```

### MCP Client Config (`mcpServers`)
```json
{
  "mcpServers": {
    "computer-use": {
      "command": "D:/ni-oh/workspace/setup/computer-use-rs/target/release/computer-use-rs.exe",
      "args": []
    }
  }
}
```

---

## 19 MCP Tools

| Tool | Purpose |
|---|---|
| `observe_ui` | Screenshot + UIA tree scan + Set-of-Mark `[1][2][3]` + dHash + thinking cursor |
| `click_element` | Click UIA element `[id]` + automatic dHash change & loop check |
| `type_element` | Click UIA element `[id]`, optional `clear_first`, type Unicode, optional `press_enter` |
| `computer_open_app` | Atomic macro: `Win+R` → launch → wait for window → focus → return `hwnd` |
| `computer_wait` | Wait `seconds` OR `until_changed=true` (dHash polling) |
| `computer_screenshot` | Raw screenshot of monitor or background `target_hwnd` |
| `computer_click` | Click `(x, y)` in `image`/`normalized`/`screen` or background `target_hwnd` |
| `computer_move` | Smooth cubic ease-in-out cursor move |
| `computer_drag` | Click and drag |
| `computer_scroll` | Vertical/horizontal scroll |
| `computer_type` | Type Unicode (`unicode` or `clipboard` mode) |
| `computer_key` | Press key or shortcut (`ctrl+c`, `win+r`, `enter`) |
| `computer_windows` | `list`, `active`, `focus`, `minimize`, `maximize`, `restore`, `close`, `move_resize` |
| `computer_clipboard` | `get` / `set` Unicode clipboard |
| `computer_cursors` | `list`, `show`, `move`, `pulse`, `think`, `remove`, `clear` |
| `computer_lease` | `acquire`, `release`, `status`, `log` |
| `computer_mouse_relative` | Relative `(dx, dy)` mouse pan for 3D FPS/TPS cameras & Pointer-Lock simulators |
| `computer_hold_key` | Hold one or more keys (with Hardware ScanCode) for `duration_ms` |
| `computer_game_step` | Synchronized step: hold keys + relative mouse pan + optional click |

---

## Documentation
- **[AGENT_GUIDE.md](AGENT_GUIDE.md)**: Playbook for weak/small/local models + copy-paste System Prompt.
- **[skills/computer-use-rs/SKILL.md](skills/computer-use-rs/SKILL.md)**: Ready-to-use Agent Skill.
