use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, UIA_ButtonControlTypeId,
    UIA_CheckBoxControlTypeId, UIA_ComboBoxControlTypeId, UIA_DataItemControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId, UIA_RadioButtonControlTypeId,
    UIA_SplitButtonControlTypeId, UIA_TabItemControlTypeId, UIA_TreeItemControlTypeId,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiElement {
    pub id: usize,
    pub name: String,
    pub role: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub center_x: i32,
    pub center_y: i32,
    pub hwnd: isize,
}

#[derive(Debug, Default)]
pub struct ElementRegistry {
    pub elements: Vec<UiElement>,
}

impl ElementRegistry {
    pub fn update(&mut self, elements: Vec<UiElement>) {
        self.elements = elements;
    }

    pub fn get(&self, id: usize) -> Option<&UiElement> {
        self.elements.iter().find(|e| e.id == id)
    }

    pub fn format_compact_list(&self) -> String {
        if self.elements.is_empty() {
            return "(no interactive UIA elements found)".to_string();
        }
        self.elements
            .iter()
            .map(|e| {
                let name = if e.name.is_empty() {
                    "(unnamed)".to_string()
                } else if e.name.chars().count() > 40 {
                    let s: String = e.name.chars().take(39).collect();
                    format!("{s}…")
                } else {
                    e.name.clone()
                };
                format!("[{}] {} {:?} ({},{})", e.id, e.role, name, e.center_x, e.center_y)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn role_name(ctrl_type: i32) -> Option<&'static str> {
    match ctrl_type {
        x if x == UIA_ButtonControlTypeId.0 => Some("Button"),
        x if x == UIA_EditControlTypeId.0 => Some("Edit"),
        x if x == UIA_DocumentControlTypeId.0 => Some("Document"),
        x if x == UIA_HyperlinkControlTypeId.0 => Some("Link"),
        x if x == UIA_MenuItemControlTypeId.0 => Some("MenuItem"),
        x if x == UIA_TabItemControlTypeId.0 => Some("Tab"),
        x if x == UIA_ListItemControlTypeId.0 => Some("ListItem"),
        x if x == UIA_CheckBoxControlTypeId.0 => Some("CheckBox"),
        x if x == UIA_RadioButtonControlTypeId.0 => Some("Radio"),
        x if x == UIA_ComboBoxControlTypeId.0 => Some("ComboBox"),
        x if x == UIA_TreeItemControlTypeId.0 => Some("TreeItem"),
        x if x == UIA_DataItemControlTypeId.0 => Some("DataItem"),
        x if x == UIA_SplitButtonControlTypeId.0 => Some("SplitButton"),
        _ => None,
    }
}

pub fn scan_window_elements(hwnd: isize, max_elements: usize) -> Vec<UiElement> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(automation) =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        else {
            return Vec::new();
        };
        let Ok(root) = automation.ElementFromHandle(HWND(hwnd as _)) else {
            return Vec::new();
        };
        let Ok(walker) = automation.ControlViewWalker() else {
            return Vec::new();
        };

        let mut results = Vec::new();
        let mut queue: VecDeque<IUIAutomationElement> = VecDeque::new();
        queue.push_back(root);
        let mut visited = 0usize;
        const MAX_VISITED: usize = 400;

        while let Some(el) = queue.pop_front() {
            visited += 1;
            if visited > MAX_VISITED || results.len() >= max_elements {
                break;
            }

            if let Ok(ctrl_type) = el.CurrentControlType() {
                if let Some(role) = role_name(ctrl_type.0) {
                    let offscreen = el.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false);
                    let enabled = el.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true);
                    if !offscreen && enabled {
                        if let Ok(rect) = el.CurrentBoundingRectangle() {
                            let w = rect.right - rect.left;
                            let h = rect.bottom - rect.top;
                            if w >= 4 && h >= 4 {
                                let name = el
                                    .CurrentName()
                                    .map(|b| b.to_string())
                                    .unwrap_or_default()
                                    .trim()
                                    .to_string();
                                results.push(UiElement {
                                    id: results.len() + 1,
                                    name,
                                    role: role.to_string(),
                                    left: rect.left,
                                    top: rect.top,
                                    width: w,
                                    height: h,
                                    center_x: rect.left + w / 2,
                                    center_y: rect.top + h / 2,
                                    hwnd,
                                });
                            }
                        }
                    }
                }
            }

            if let Ok(mut child) = walker.GetFirstChildElement(&el) {
                loop {
                    if visited + queue.len() >= MAX_VISITED {
                        break;
                    }
                    queue.push_back(child.clone());
                    match walker.GetNextSiblingElement(&child) {
                        Ok(next) => child = next,
                        Err(_) => break,
                    }
                }
            }
        }

        results
    }
}
