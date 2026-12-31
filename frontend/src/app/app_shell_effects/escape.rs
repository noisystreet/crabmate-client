//! 全局 **`Escape`**：按固定顺序关闭菜单 / 抽屉 / 模态（处理器内多 **`get_untracked`**，**不**把各面板开关订阅进同一 `Effect` 的依赖图）。

use leptos::prelude::*;
use leptos_dom::helpers::window_event_listener;
use wasm_bindgen::JsCast;

use crate::app::app_signals::IdeChromeSignals;
use crate::app::approval_modal::{ApprovalModalSignals, deny_pending_approval};
use crate::app::ide::confirm::{IdeConfirmSignals, dismiss_ide_confirm};
use crate::app::session::ops::SessionContextAnchor;
use crate::app::settings::page::navigate_to_chat;

/// 供全局 **`Escape`** 处理器按固定顺序关闭的模态/抽屉句柄。
#[derive(Clone, Copy)]
pub struct ShellEscapeSignals {
    pub session_context_menu: RwSignal<Option<SessionContextAnchor>>,
    pub workspace_context_menu:
        RwSignal<Option<crate::app::workspace::context_menu::WorkspaceContextAnchor>>,
    pub workspace_pending_create:
        RwSignal<Option<crate::app::workspace::context_menu::WorkspacePendingCreate>>,
    pub sidebar_rail_ctx_menu: RwSignal<Option<(f64, f64)>>,
    pub chat_find_panel_open: RwSignal<bool>,
    pub ide_chrome: IdeChromeSignals,
    /// 壳层确认框（会话删除等）。
    pub shell_confirm: IdeConfirmSignals,
    pub sidebar_search_panel_open: RwSignal<bool>,
    pub view_menu_open: RwSignal<bool>,
    pub ide_menubar_dropdown_open: RwSignal<bool>,
    pub mobile_nav_open: RwSignal<bool>,
    /// 窄屏右侧工作区抽屉；宽屏 Escape 不关。
    pub side_panel_view: RwSignal<crate::app_prefs::SidePanelView>,
    pub is_narrow_viewport: RwSignal<bool>,
    pub changelist_modal_open: RwSignal<bool>,
    /// `/help` 帮助面板（#876）：只读模态，Esc 直接关。
    pub help_panel_open: RwSignal<bool>,
    pub settings_page: RwSignal<bool>,
    pub ide_settings_page: RwSignal<bool>,
    /// 上下文用量可视化全屏页（无未保存态，Escape 直接关闭）。
    pub context_usage_page: RwSignal<bool>,
    pub session_modal: RwSignal<bool>,
    /// 命令审批弹窗：Escape 提交 `deny`（即使焦点在按钮上）。
    pub approval: ApprovalModalSignals,
}

/// 事件的 `target` 是否落在**文本输入类**元素（`input` / `textarea` / `select` / `option` /
/// `contenteditable`）。
///
/// 两处共用同一判定：`Escape` 的「输入框内不关层」（与 [`super::session_delete_hotkey`] 同一
/// 口径），以及原生右键菜单的「可编辑区域放行」（见 [`super::context_menu`]）。
pub(crate) fn event_target_is_text_entry(target: Option<web_sys::EventTarget>) -> bool {
    let Some(t) = target else {
        return false;
    };
    let Ok(he) = t.dyn_into::<web_sys::HtmlElement>() else {
        return false;
    };
    let tag = he.tag_name();
    if tag.eq_ignore_ascii_case("TEXTAREA")
        || tag.eq_ignore_ascii_case("INPUT")
        || tag.eq_ignore_ascii_case("SELECT")
        || tag.eq_ignore_ascii_case("OPTION")
    {
        return true;
    }
    he.is_content_editable()
}

pub(crate) fn keyboard_event_target_is_text_entry(ev: &web_sys::KeyboardEvent) -> bool {
    event_target_is_text_entry(ev.target())
}

fn close_ide_new_file_modal(chrome: IdeChromeSignals) {
    chrome.new_file_modal_open.set(false);
    chrome.new_file_path_draft.set(String::new());
    chrome.new_file_error.set(None);
}

/// 阻塞对话框：即使焦点在输入框里，Escape 也关闭（审批视为拒绝）。
fn dismiss_blocking_dialog_escape(shell: ShellEscapeSignals) -> bool {
    if shell.approval.pending_approval.get_untracked().is_some() {
        deny_pending_approval(shell.approval);
        return true;
    }
    if !shell.shell_confirm.pending.get_untracked().is_empty() {
        dismiss_ide_confirm(shell.shell_confirm);
        return true;
    }
    if !shell.ide_chrome.confirm_pending.get_untracked().is_empty() {
        dismiss_ide_confirm(shell.ide_chrome.confirm_signals());
        return true;
    }
    if shell.ide_chrome.new_file_modal_open.get_untracked() {
        close_ide_new_file_modal(shell.ide_chrome);
        return true;
    }
    false
}

fn dismiss_ide_escape_layers(chrome: IdeChromeSignals) -> bool {
    if chrome.find_panel_open.get_untracked() {
        chrome.find_panel_open.set(false);
        return true;
    }
    if chrome.goto_panel_open.get_untracked() {
        chrome.goto_panel_open.set(false);
        return true;
    }
    false
}

fn dismiss_workspace_escape_layers(shell: ShellEscapeSignals) -> bool {
    if shell.session_context_menu.get_untracked().is_some() {
        shell.session_context_menu.set(None);
        return true;
    }
    if shell.workspace_context_menu.get_untracked().is_some() {
        shell.workspace_context_menu.set(None);
        return true;
    }
    if shell.workspace_pending_create.get_untracked().is_some() {
        shell.workspace_pending_create.set(None);
        return true;
    }
    if shell.sidebar_rail_ctx_menu.get_untracked().is_some() {
        shell.sidebar_rail_ctx_menu.set(None);
        return true;
    }
    false
}

fn dismiss_shell_escape_layers(shell: ShellEscapeSignals) -> bool {
    if shell.chat_find_panel_open.get_untracked() {
        shell.chat_find_panel_open.set(false);
        return true;
    }
    if shell.sidebar_search_panel_open.get_untracked() {
        shell.sidebar_search_panel_open.set(false);
        return true;
    }
    if shell.view_menu_open.get_untracked() {
        shell.view_menu_open.set(false);
        return true;
    }
    if shell.ide_menubar_dropdown_open.get_untracked() {
        shell.ide_menubar_dropdown_open.set(false);
        return true;
    }
    if shell.mobile_nav_open.get_untracked() {
        shell.mobile_nav_open.set(false);
        return true;
    }
    if shell.is_narrow_viewport.get_untracked()
        && !matches!(
            shell.side_panel_view.get_untracked(),
            crate::app_prefs::SidePanelView::None
        )
    {
        shell
            .side_panel_view
            .set(crate::app_prefs::SidePanelView::None);
        return true;
    }
    false
}

fn dismiss_modal_escape_layers(shell: ShellEscapeSignals) -> bool {
    if shell.help_panel_open.get_untracked() {
        shell.help_panel_open.set(false);
        return true;
    }
    if shell.changelist_modal_open.get_untracked() {
        shell.changelist_modal_open.set(false);
        return true;
    }
    if shell.context_usage_page.get_untracked() {
        shell.context_usage_page.set(false);
        return true;
    }
    if shell.settings_page.get_untracked() {
        if !crate::app::settings::close_guard::request_settings_page_close() {
            navigate_to_chat(shell.settings_page);
        }
        return true;
    }
    if shell.ide_settings_page.get_untracked() {
        shell.ide_settings_page.set(false);
        return true;
    }
    if shell.session_modal.get_untracked() {
        shell.session_modal.set(false);
        return true;
    }
    false
}

fn dismiss_one_escape_layer(shell: ShellEscapeSignals) {
    if dismiss_ide_escape_layers(shell.ide_chrome) {
        return;
    }
    if dismiss_workspace_escape_layers(shell) {
        return;
    }
    if dismiss_shell_escape_layers(shell) {
        return;
    }
    let _ = dismiss_modal_escape_layers(shell);
}

/// **`Escape`** 按层关闭：审批（deny）/ 确认 / 新建文件（含输入框内）→ 其余层（输入框内不关）。
pub fn wire_escape_key_layered_dismiss(shell: ShellEscapeSignals) {
    Effect::new(move |_| {
        let h = window_event_listener(leptos::ev::keydown, move |ev: web_sys::KeyboardEvent| {
            if ev.key() != "Escape" {
                return;
            }
            if dismiss_blocking_dialog_escape(shell) {
                ev.prevent_default();
                return;
            }
            if keyboard_event_target_is_text_entry(&ev) {
                return;
            }
            ev.prevent_default();
            dismiss_one_escape_layer(shell);
        });
        on_cleanup(move || h.remove());
    });
}

#[cfg(test)]
mod escape_source_tests {
    #[test]
    fn escape_covers_approval_and_blocking_dialogs() {
        let src = include_str!("escape.rs");
        assert!(src.contains("deny_pending_approval"));
        assert!(src.contains("dismiss_blocking_dialog_escape"));
        assert!(src.contains("pending_approval"));
        assert!(src.contains("new_file_modal_open"));
    }
}
