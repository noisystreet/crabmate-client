//! Desktop `/help` 的帮助面板（#876）：**只读模态**，替代「往 transcript 插一条 `role:"system"`
//! 消息」那种形态 —— 后者既顶走对话，又不可重开、没有「查一眼就走」的模态语义。
//!
//! 与 TUI 的浮层（`crates/crabmate-tui/src/tui_mode/help.rs`）同构：`Esc` 关、不写会话、
//! 重开回顶部。回顶部是**免费**的：整棵子树挂在 `<Show>` 里，每次打开都是新挂载，滚动位置
//! 自然从 0 开始。
//!
//! 正文数据与 TUI 共用来源（[`super::slash_control::help_rows`]：共享条目表 + 左列补齐口径），
//! 这里只负责承载形态。滚动交回浏览器（`.modal-body` 本就 `overflow: auto`）：正文是 `<pre>`，
//! 列对齐靠等宽字体与 `white-space: pre` 保住，所以**不必再包 markdown 围栏**；焦点落在滚动
//! 容器上（`tabindex="0"` + `initial_focus_testid`），↑↓ / PgUp / PgDn / Home / End 走原生滚动 ——
//! 比 TUI 那套逐行算可见行少一份要维护的口径。

use leptos::prelude::*;

use crate::app::focusable_menu::{FocusableModalBackdrop, FocusableModalPanel};
use crate::app::shell::ctx::HelpPanelSignals;
use crate::app::shell::runtime_context::expect_chat_shell_ctx;
use crate::i18n;

use super::slash_control::help_rows;

/// 面板本体。`focusable_menu` 的 `FocusableModalPanel` 负责 `role` / `aria-modal` / 挂载聚焦 /
/// Tab 陷阱 / `Esc`，并在卸载时把焦点还给触发元素（输入框）。
#[component]
fn HelpPanel(help_panel_open: RwSignal<bool>) -> impl IntoView {
    let shell = expect_chat_shell_ctx();
    let locale = shell.locale;

    view! {
        <FocusableModalPanel
            class="modal"
            dialog_role="dialog"
            labelledby="help-panel-title"
            testid="help-panel"
            initial_focus_testid="help-panel-body"
            on_escape=Callback::new(move |_| help_panel_open.set(false))
        >
            <div class="modal-head">
                <h2 class="modal-title" id="help-panel-title">
                    {move || i18n::composer_help_panel_title(locale.get())}
                </h2>
                <span class="modal-head-spacer"></span>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    on:click=move |_| help_panel_open.set(false)
                >
                    {move || i18n::settings_close(locale.get())}
                </button>
            </div>
            <div class="modal-body" tabindex="0" data-testid="help-panel-body">
                <pre class="help-panel-text">
                    {move || help_rows(locale.get()).join("\n")}
                </pre>
                <p class="help-panel-hint">
                    {move || i18n::composer_help_footer(locale.get())}
                </p>
            </div>
        </FocusableModalPanel>
    }
}

/// 避免 `view!` 中 backdrop 子树闭包捕获移动导致 `FnOnce`（与 `session_list_modal` 同处理）。
#[component]
fn HelpPanelBackdrop(help_panel_open: RwSignal<bool>) -> impl IntoView {
    view! {
        <FocusableModalBackdrop on_dismiss=Callback::new(move |_| help_panel_open.set(false))>
            <HelpPanel help_panel_open=help_panel_open />
        </FocusableModalBackdrop>
    }
}

/// `/help` 面板视图：关着时整棵子树不挂载（顺带让「重开回顶部」成立）。
pub(crate) fn help_panel_view(signals: HelpPanelSignals) -> impl IntoView {
    let HelpPanelSignals { help_panel_open } = signals;
    view! {
        <Show when=move || help_panel_open.get()>
            <HelpPanelBackdrop help_panel_open=help_panel_open />
        </Show>
    }
}

#[cfg(test)]
mod help_panel_source_tests {
    /// 模态外壳只能走共享 shell：手写 `role="dialog"` / `aria-modal` 会被
    /// `scripts/check-modal-shell.sh` 拦下，这里再加一层源码夹，改坏了当轮就红。
    #[test]
    fn help_panel_uses_the_shared_modal_shell() {
        let src = include_str!("help_panel.rs");
        assert!(src.contains("FocusableModalPanel"));
        assert!(src.contains("initial_focus_testid=\"help-panel-body\""));
        // 滚交给 `.modal-body` 的 `overflow: auto`；容器必须可聚焦，否则方向键滚不动。
        assert!(src.contains("tabindex=\"0\""));
    }
}
