//! 视图切换（原 `app/layout_toggle_hotkey.rs`）：`Ctrl+T` 主区「对话 ⇄ 编辑器」。
//!
//! 与 TUI 的 `Ctrl+T`（`TopHotkey::ToggleView`）是表中同一条绑定；键位由
//! `hotkeys::dispatch` 查一次 `keymap` 得到，本文件只认领 [`Intent::ToggleView`]。
//!
//! 浏览器标签页里 `Ctrl+T` 是「新标签」且不归页面管（Chrome 不接受页面拦这类组合键）；
//! 桌面壳与 Android WebView 没有这层浏览器官能，`preventDefault` 生效。所以这里不假装
//! 两端一样：纯浏览器下它只是多按了一次浏览器快捷键，状态栈里的 `view` chip 仍然可用。

use crabmate_client_api::keymap::{Intent, IntentKind};

use crate::app::ide::layout_switch::{IdeLayoutToggleSignals, toggle_editor_layout};

/// 这个**动作**归不归 view 管（按 `IntentKind`；设置页的快捷键说明也用它）。
pub(super) fn owns_kind(kind: IntentKind) -> bool {
    kind == IntentKind::ToggleView
}

/// 这个意图归不归 view 管（**纯谓词**，守卫用例靠它遍历表）。
pub(super) fn owns(intent: Intent) -> bool {
    owns_kind(intent.kind())
}

/// 认领并翻转视图。`false` = 不归本 scope 管。
pub(super) fn apply(intent: Intent, layout_toggle: IdeLayoutToggleSignals) -> bool {
    if !owns(intent) {
        return false;
    }
    toggle_editor_layout(layout_toggle);
    true
}
