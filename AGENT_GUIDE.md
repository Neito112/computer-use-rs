# Agent Guide: Fast & Accurate Computer Use (`computer-use-rs`)

Playbook thiết kế riêng để **cả model yếu/nhỏ/local (7B/14B, Flash, Mini)** lẫn model mạnh đều điều khiển Windows **chính xác >95%**.

## 1. Quy tắc 3 bước (Không đoán tọa độ!)
1. **Luôn gọi `observe_ui(thought="Đang quan sát...")` trước**:
   - Bạn sẽ nhận được ảnh đã đánh số `[1]`, `[2]`, `[3]` kèm danh sách text gọn.
2. **Dùng `click_element(id=...)` và `type_element(id=..., text="...")`**:
   - Tuyệt đối ưu tiên `[id]` thay vì tự đoán `(x, y)`.
3. **Dùng `computer_open_app(command="notepad")` để mở app** thay vì tìm icon trên màn hình.

## 2. Xử lý khi gặp `LOOP_WARNING`
Nếu `click_element` trả về `loop_warning`, nghĩa là màn hình không đổi sau 2 lần click giống nhau:
- Thử `computer_windows(action="focus", title_contains="...")`
- Hoặc `computer_scroll(delta_y=-3)`
- Hoặc gọi lại `observe_ui()` để lấy danh sách `[id]` mới.

## 3. Multi-Agent an toàn với `computer_lease`
- Trước khi thực hiện chuỗi thao tác dài: `computer_lease(action="acquire", scope="desktop", agent_id="agent-1")`.
- Sau khi xong: `computer_lease(action="release", scope="desktop", agent_id="agent-1")`.

## 4. System Prompt mẫu (Copy-Paste)
```text
You control Windows via `computer-use-rs`.
1. Always start with `observe_ui(thought="...")` to get numbered `[id]` UI elements.
2. Use `click_element(id=...)` and `type_element(id=..., text=...)` instead of guessing `(x, y)` coordinates.
3. Use `computer_open_app(command="...")` to launch apps.
4. If `loop_warning` appears, focus the window or scroll and call `observe_ui()` again.
```
