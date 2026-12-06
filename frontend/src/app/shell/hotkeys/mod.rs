//! 窗口级快捷键的**单一入口**（#649 PR-3）。
//!
//! ## 为什么收成一个
//!
//! 桌面侧的键位判定原先散在**五处**独立的 `add_event_listener("keydown")` 里：lane 切换、
//! 视图切换、IDE、删会话、Esc 分层。每处各写一套「修饰键怎么比」，同一个 `Ctrl+T` 在两个
//! 文件里被判一次 —— 改键位要动两处，这正是 #649 要消灭的「两份真相」。
//!
//! 另有**两处元素级**监听：输入框的 `Enter` / 斜杠菜单（`chat::composer::input_stack`）与
//! 对话列的 `Home` / `End`（`chat::column_keyboard`）。它们绑在具体元素上、依赖焦点，
//! **不会**也不该进这里 —— 别把它们算进下面的顺序表。
//!
//! ## 判定顺序（**先认领先 `preventDefault`**）
//!
//! ```text
//! 1. blocking dialog（审批 / 确认 / 新建文件）—— 见 app_shell_effects::escape，暂未并入
//! 2. editor  （IDE 布局下）                  —— 见 app_shell_effects::ide_hotkeys，暂未并入
//! 3. global  （lane 切换 / 视图切换）        —— 本目录 lane.rs / view.rs
//! 4. session list（删会话）                  —— 见 app_shell_effects::session_delete_hotkey，暂未并入
//! ```
//!
//! 顺序很重要：`Esc` 在「有模态」时要连输入框里也拦，而在普通状态下输入框里的 `Esc`
//! 属于输入法 / 浏览器；`Delete` 要等「焦点不在文本输入」才认领。这些前提各不一样，
//! 所以**本 PR 只收 lane 与视图两个 scope**，其余三个连同它们的前置条件一起留给 PR-3b ——
//! 一次性搬进来只会让这个入口变成一坨互不相关的 if。
//!
//! ## 一次按键只查一次表
//!
//! [`dispatch`] 调一次 `keymap::lookup`，再按 scope 顺序把 `Intent` 递给 handler；
//! handler 只回答「这个意图归不归我」（[`lane::owns`] / [`view::owns`]）与「怎么执行」。
//! 键位与 scope 因此只有一处来源 —— 表。没有 handler 认领的键**绝不 `preventDefault`**，
//! 否则输入框里打字、浏览器前进后退都会被吞。

mod chord;
mod lane;
mod view;

use crabmate_client_api::keymap::{Chord, IntentKind, Scope, Surface, lookup};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::app::app_signals::LaneSet;
use crate::app::ide::layout_switch::IdeLayoutToggleSignals;

/// 装 window 级 `keydown` 监听：**整个应用只调一次**（`App` 挂载时）。
///
/// 合并成一个监听是这一步的主要收益：原先两个监听各自 `preventDefault`，谁先响应取决于
/// 注册顺序；现在顺序在 [`dispatch`] 里写着，且新增一个 scope 不会再新增一个监听。
pub(crate) fn wire_global_hotkeys(lanes: LaneSet, layout_toggle: IdeLayoutToggleSignals) {
    let Some(win) = web_sys::window() else {
        return;
    };
    let cb =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            let Some(chord) = chord::from_event(&ev) else {
                return;
            };
            if dispatch(chord, &lanes, layout_toggle) {
                ev.prevent_default();
            }
        });
    let _ = win.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
    // 监听随页面存活，与壳层其它全局监听同一处置：它绑的是窗口级信号，没有「某个组件卸载
    // 就该摘掉」的语义。
    cb.forget();
}

/// 查表一次 + 按 scope 顺序问谁认领。`true` = 有人认领（调用方据此 `preventDefault`）。
fn dispatch(chord: Chord, lanes: &LaneSet, layout_toggle: IdeLayoutToggleSignals) -> bool {
    let Some(binding) = lookup(chord, Scope::Global, Surface::Desktop) else {
        return false;
    };
    lane::apply(binding.intent, lanes) || view::apply(binding.intent, layout_toggle)
}

/// 这个动作在本端**已经有 handler** 吗。
///
/// 两处用：设置页的快捷键说明只列已接线的动作（列一个按了没反应的键比不列更糟），
/// 以及下面那条守卫用例。定义**只此一处** —— 说明页与守卫都从它取，就不会出现
/// 「说明里有、实际没接」这种漂移。
pub(crate) fn implemented(kind: IntentKind) -> bool {
    lane::owns_kind(kind) || view::owns_kind(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crabmate_client_api::keymap::{BINDINGS, Binding, Intent};

    /// 表里登记了、但 Desktop 侧**还没有** handler 的键。
    ///
    /// 加 handler 时要顺手从这里删一行（`pending_entries_are_really_unowned` 会提醒）。
    /// 反过来才是要防的那一半：表里加了新键却忘了写 handler —— 那会红。
    const PENDING: [Intent; 4] = [
        // `app_shell_effects::escape` 的按层 dismiss，PR-3b
        Intent::DismissTopLayer,
        // 桌面侧的设置是路由（`#/settings`），没有快捷键
        Intent::SettingsPanel,
        // 右列状态栈只有点击入口，PR-4
        Intent::StatusStack,
        // PR-4
        Intent::CopyReplyOrPath,
    ];

    /// 表里所有「Global + Desktop」的绑定。
    fn global_desktop() -> impl Iterator<Item = &'static Binding> {
        BINDINGS
            .iter()
            .filter(|b| b.scope == Scope::Global && b.surfaces.contains(Surface::Desktop))
    }

    /// 表里每一条 Global+Desktop 绑定都要有人认领，或者在 [`PENDING`] 里写明为什么没有。
    ///
    /// 缺了这条，「表里加了键、忘了接 handler」就是**静默失效** —— 正是 #649 要消灭的模式。
    /// TUI 侧守同一件事的用例是 `every_tui_global_binding_maps_to_a_top_hotkey`。
    #[test]
    fn every_global_desktop_binding_is_owned_or_pending() {
        for binding in global_desktop() {
            if PENDING.contains(&binding.intent) {
                continue;
            }
            assert!(
                implemented(binding.intent.kind()),
                "{:?}（{:?}）在表里是 Global+Desktop，但没有任何 handler 认领",
                binding.intent,
                binding.chord
            );
        }
    }

    /// 白名单不能掩盖已经落地的实现：handler 写好了却还留在 `PENDING` 里，说明清单过期了。
    #[test]
    fn pending_entries_are_really_unowned() {
        for intent in PENDING {
            assert!(
                !implemented(intent.kind()),
                "{intent:?} 已经有 handler 了，把它从 PENDING 里删掉"
            );
        }
    }

    /// 两个 scope 的认领集合不能相交：`||` 短路会让排在后面的 scope 永远不执行。
    #[test]
    fn owned_intents_do_not_overlap() {
        for binding in global_desktop() {
            assert!(
                !(lane::owns(binding.intent) && view::owns(binding.intent)),
                "{:?} 同时被两个 scope 认领",
                binding.intent
            );
        }
    }
}
