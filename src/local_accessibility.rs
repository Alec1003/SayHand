//! Read-only Windows UI Automation lookup. Actual input still goes through the normal executor.
use crate::local_commands::{Prepared, label_matches, sensitive};
use crate::action::Action;
use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::core::Interface;

/// A COM apartment is kept entirely on the lookup worker, never across an async yield.
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize() }; }
}

struct Button {
    name: String,
    enabled: bool,
    visible: bool,
    rect: RECT,
}

fn unique(label: &str, buttons: &[Button]) -> Result<usize> {
    let mut matches = buttons.iter().enumerate().filter(|(_, b)| b.enabled && b.visible && b.rect.right > b.rect.left && b.rect.bottom > b.rect.top && label_matches(label, &b.name));
    let index = matches.next().context("当前窗口没有唯一可用的同名按钮")?.0;
    if matches.next().is_some() { bail!("当前窗口有多个同名按钮"); }
    Ok(index)
}

/// One enabled, visible button in this foreground window; ambiguous names never become guessed coordinates.
pub fn button(window: u64, label: &str) -> Result<Prepared> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        if let Ok(timeouts) = automation.cast::<IUIAutomation2>() {
            timeouts.SetConnectionTimeout(400)?;
            timeouts.SetTransactionTimeout(400)?;
        }
        let root = automation.ElementFromHandle(HWND(window as *mut _))?;
        let is_button = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
        let buttons = root.FindAll(TreeScope_Descendants, &is_button)?;
        let count = buttons.Length()?;
        if count > 1000 { bail!("当前窗口控件过多，交给普通流程处理"); }
        let (mut elements, mut candidates) = (vec![], vec![]);
        for i in 0..count {
            let element = buttons.GetElement(i)?;
            candidates.push(Button {
                name: String::from_utf16_lossy(&element.CurrentName()?),
                enabled: element.CurrentIsEnabled()?.as_bool(),
                visible: !element.CurrentIsOffscreen()?.as_bool(),
                rect: element.CurrentBoundingRectangle()?,
            });
            elements.push(element);
        }
        let index = unique(label, &candidates)?;
        let (element, rect) = (elements[index].clone(), candidates[index].rect);
        // Read the dialog around the control, rather than unrelated content elsewhere in the app.
        let walker = automation.ControlViewWalker()?;
        let mut context = format!("{} {}", String::from_utf16_lossy(&root.CurrentName()?), String::from_utf16_lossy(&element.CurrentName()?));
        let mut parent = element.clone();
        for _ in 0..3 {
            let Ok(next) = walker.GetParentElement(&parent) else { break };
            let kind = next.CurrentControlType()?;
            if kind == UIA_WindowControlTypeId || kind == UIA_PaneControlTypeId || kind == UIA_GroupControlTypeId {
                let all = automation.CreateTrueCondition()?;
                if let Ok(children) = next.FindAll(TreeScope_Children, &all) {
                    for i in 0..children.Length()?.min(80) {
                        let child = children.GetElement(i)?;
                        if !child.CurrentIsOffscreen()?.as_bool() {
                            context.push(' ');
                            context += &String::from_utf16_lossy(&child.CurrentName()?);
                        }
                    }
                }
                if kind == UIA_WindowControlTypeId { break; }
            }
            parent = next;
        }
        let mut point = POINT::default();
        if !element.GetClickablePoint(&mut point)?.as_bool() || point.x < rect.left || point.x >= rect.right || point.y < rect.top || point.y >= rect.bottom {
            bail!("该按钮没有可验证的点击位置");
        }
        if GetAncestor(WindowFromPoint(point), GA_ROOT) != HWND(window as *mut _) {
            bail!("按钮被其他窗口遮挡");
        }
        Ok(Prepared {
            actions: vec![Action::Click { x: point.x, y: point.y }],
            confirm: sensitive(&context).then(|| format!("点击“{label}”（当前对话框包含敏感操作）")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(name: &str, enabled: bool, visible: bool) -> Button {
        Button { name: name.into(), enabled, visible, rect: RECT { left: 10, top: 20, right: 100, bottom: 50 } }
    }

    #[test]
    fn only_a_unique_enabled_visible_button_can_be_clicked() {
        let buttons = [candidate("确定(&O)", true, true), candidate("取消", true, true), candidate("确认", false, true), candidate("确认", true, false)];
        assert_eq!(unique("确认", &buttons).unwrap(), 0);
        assert!(unique("删除", &buttons).is_err());
        assert!(unique("确认", &[candidate("确认", false, true)]).is_err());
        assert!(unique("确认", &[candidate("确认", true, false)]).is_err());
        assert!(unique("确认", &[candidate("确认", true, true), candidate("确定", true, true)]).is_err());
    }

    #[test]
    fn a_matching_control_with_no_clickable_area_is_rejected() {
        let mut b = candidate("确认", true, true);
        b.rect.right = b.rect.left;
        assert!(unique("确认", &[b]).is_err());
    }
}
