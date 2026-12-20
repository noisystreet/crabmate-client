//! 外链被拒时的提示落点（#688）。
//!
//! scheme 判定本身在 `crabmate_client_api::external_link` —— Desktop 壳的命令与 Web UI 的
//! 点击拦截必须给出同一个答案，所以清单只有一份。这里只处理「用户点了一个不支持外部打开的
//! 链接」在 Web UI 里的反馈。

use std::cell::Cell;

use leptos::prelude::{GetUntracked as _, RwSignal, Set as _};

use crate::i18n::Locale;

/// 权威 scheme 清单只有 wasm 侧的 `tauri_shell`（下发 JS 桥）消费 —— host 构建里没有
/// 消费者，转出口就成 unused，故就地 cfg 掉。
#[cfg(target_arch = "wasm32")]
pub(crate) use crabmate_client_api::external_link::EXTERNAL_LINK_SCHEMES;
pub(crate) use crabmate_client_api::external_link::{
    external_link_scheme, external_link_scheme_allowed,
};

/// 提示在状态栏停留的时长。
///
/// 一次性信息，不留给下一次操作 —— 正因为这样它**没有**复用
/// `StreamControlSignals::status_err`：那是「流式对话错误」位，会把指示器置 Error 并一直
/// 挂到下次发消息，与真实错误互相覆盖。
#[cfg(target_arch = "wasm32")]
const NOTICE_TTL_MS: u32 = 5_000;

/// 提示落点：窗口级 `notice` + 窗口级 `locale`（与状态栏读 locale 同一份）。
///
/// 两个都是窗口级，所以多 lane 下前台任何一条 lane 都能看到它 —— 这是它相对 `status_err`
/// （lane 级）的另一个理由。
type NoticeSink = (RwSignal<Option<String>>, RwSignal<Locale>);

thread_local! {
    /// `App` 启动时由 [`register_external_link_notice`] 挂上。
    static NOTICE: Cell<Option<NoticeSink>> = const { Cell::new(None) };
}

/// 注册「不支持在该浏览器外打开的链接」的提示落点（`App` 启动时调用，可重复覆盖）。
///
/// 与 [`crate::confirm_dialog::register_shell_confirm`] 同一模式：底层模块不持有 App
/// 状态，由启动路径注入。
pub(crate) fn register_external_link_notice(
    notice: RwSignal<Option<String>>,
    locale: RwSignal<Locale>,
) {
    NOTICE.set(Some((notice, locale)));
}

/// 往窗口级 `notice` 写一句**一次性**提示，并按 TTL 自动清空 —— 唯一的写入口。
///
/// 不止外链在用（lane 行断开后的「已断开 …」也走这里），TTL 与「只在提示没被换掉时才清」
/// 的规则因此只有一份。`notice` 是**窗口级**信号：多 lane 下前台任何一条都能看到它 ——
/// 这也是它没复用 `StreamControlSignals::status_err`（lane 级「流式对话错误」位）的理由。
pub(crate) fn show_transient_notice(notice: RwSignal<Option<String>>, text: String) {
    notice.set(Some(text));
    schedule_notice_clear(notice);
}

/// 白名单外的一次点击：不交给系统，但要说一句，否则用户看到的是「点了没反应」。
pub(crate) fn notify_unsupported_external_link(scheme: &str) {
    if let Some((notice, locale)) = NOTICE.get() {
        show_transient_notice(
            notice,
            crate::i18n::external_link_unsupported(locale.get_untracked(), scheme),
        );
    }
}

/// 到点清空 —— 但只在提示没被换成新的那条时清（否则会把用户刚触发的新提示一起抹掉）。
#[cfg(target_arch = "wasm32")]
fn schedule_notice_clear(notice: RwSignal<Option<String>>) {
    let shown = notice.get_untracked();
    gloo_timers::callback::Timeout::new(NOTICE_TTL_MS, move || {
        if notice.get_untracked() == shown {
            notice.set(None);
        }
    })
    .forget();
}

/// 非 wasm（host 单测 / SSR）没有计时器：只写入、不清空，断言读到的是刚写进去的那条。
#[cfg(not(target_arch = "wasm32"))]
fn schedule_notice_clear(_: RwSignal<Option<String>>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_scheme_lands_in_the_notice_slot() {
        let notice = RwSignal::new(None);
        register_external_link_notice(notice, RwSignal::new(Locale::ZhHans));

        notify_unsupported_external_link("file");

        let msg = notice.get_untracked().expect("应写入提示");
        assert!(msg.contains("file"), "提示要带上是哪种 scheme：{msg}");
        assert!(msg.contains("不支持"), "{msg}");
    }

    /// 文案跟 `locale` 走 —— 这个模块根本不持有 `status_err`，所以「错误」语义不会被复用。
    #[test]
    fn notice_text_follows_the_locale() {
        let notice = RwSignal::new(None);
        register_external_link_notice(notice, RwSignal::new(Locale::En));

        notify_unsupported_external_link("smb");

        let msg = notice.get_untracked().expect("应写入提示");
        assert!(msg.contains("smb"), "{msg}");
        assert!(!msg.contains("不支持"), "英文 locale 不该出中文：{msg}");
    }

    /// 空的 scheme（解析不出来时）不能渲染成空括号。
    #[test]
    fn empty_scheme_still_produces_a_readable_message() {
        let notice = RwSignal::new(None);
        register_external_link_notice(notice, RwSignal::new(Locale::ZhHans));

        notify_unsupported_external_link("");

        let msg = notice.get_untracked().expect("应写入提示");
        assert!(!msg.contains("（）"), "空 scheme 要有占位：{msg}");
    }
}
