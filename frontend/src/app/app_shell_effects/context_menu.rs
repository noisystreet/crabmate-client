//! 压掉 **WebView 原生右键菜单**（桌面壳里 WebKitGTK 会弹「后退 / 前进 / 停止 / 重新加载」）。
//!
//! 那四项不是我们的 UI：本仓没有任何一处安装全局 `contextmenu` 拦截，而 app 自己的 9 处
//! `on:contextmenu` handler 都在元素上 `prevent_default()` —— 于是**只有没挂自建菜单的区域**
//! （聊天列背景、状态栏、IDE 空区…）会漏出原生菜单。在 SPA 里「重新加载」等于丢掉当前 UI 状态
//! （正在跑的流、还没落的草稿），「停止 / 后退」更没有意义。
//!
//! 只兜底，不抢：本监听挂在 `window` 的 **bubble** 阶段，元素上的自建菜单 handler 先跑，
//! 到这里 `default_prevented()` 已经是 `true`（[`should_suppress_native_context_menu`] 直接
//! 放行），所以 9 处菜单的既有行为一个都不动。
//!
//! **文本输入类元素放行**（[`event_target_is_text_entry`]：`input` / `textarea` / `select` /
//! `option` / `contenteditable`）：那里的原生「复制 / 粘贴」是真需求，而输入框我们**没有**
//! 自建菜单。

use leptos::prelude::*;
use leptos_dom::helpers::window_event_listener;

use super::escape::event_target_is_text_entry;

/// 该不该压掉这一次原生右键菜单（纯判定，host 可测）。
///
/// - `default_prevented`：元素上的自建菜单已经处理过 → **不再**插手；
/// - `on_text_entry`：落在文本输入类元素 → 放行原生菜单（复制 / 粘贴）。
#[must_use]
pub(crate) fn should_suppress_native_context_menu(
    default_prevented: bool,
    on_text_entry: bool,
) -> bool {
    !default_prevented && !on_text_entry
}

/// 装一次窗口级 `contextmenu` 兜底（只在窗口级注册一次，别放进 `app_body`：
/// 每条 lane 各注册一份的话，多 lane 下同一个事件会走 N 遍）。
pub fn wire_suppress_native_context_menu() {
    Effect::new(move |_| {
        let h = window_event_listener(leptos::ev::contextmenu, move |ev: web_sys::MouseEvent| {
            let hit = should_suppress_native_context_menu(
                ev.default_prevented(),
                event_target_is_text_entry(ev.target()),
            );
            if hit {
                ev.prevent_default();
            }
        });
        on_cleanup(move || h.remove());
    });
}

#[cfg(test)]
mod tests {
    use super::should_suppress_native_context_menu as decide;

    #[test]
    fn a_bare_area_is_suppressed() {
        assert!(decide(false, false), "没挂自建菜单的区域要压掉原生菜单");
    }

    #[test]
    fn an_app_menu_that_already_prevented_is_left_alone() {
        assert!(
            !decide(true, false),
            "元素上的自建菜单已经 prevent_default ⇒ 兜底不得再插手"
        );
    }

    #[test]
    fn text_entry_keeps_the_native_menu() {
        assert!(
            !decide(false, true),
            "输入框要留原生复制 / 粘贴菜单（我们没给输入框做自建菜单）"
        );
        assert!(!decide(true, true));
    }
}
