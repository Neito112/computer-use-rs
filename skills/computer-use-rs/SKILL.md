---
name: computer-use-rs
description: Fast, accurate Windows desktop automation via the single-binary Rust computer-use-rs MCP server (UIA Set-of-Mark [1][2][3], dHash loop breaker, multi-agent lease broker, and live multi-cursor overlay).
---

# `computer-use-rs` Skill

1. Call `observe_ui(thought="...")` first to receive Set-of-Mark `[1][2][3]` element IDs.
2. Prefer `click_element(id=...)`, `type_element(id=..., text=...)`, and `computer_open_app(command=...)` over raw pixel coordinates.
3. If `loop_warning` is returned, focus the target window (`computer_windows`), scroll, or re-run `observe_ui()`.
4. Use `computer_lease(action="acquire"|"release")` when coordinating multiple agents.
5. For 3D games/simulators (Borderless Fullscreen), use `computer_mouse_relative`, `computer_hold_key`, and `computer_game_step`.
