//! 设置页「快捷键」栏（#649 的 L3：**说明与判定同源**）。
//!
//! 键位由 `keymap_label::intent_label` 从共享表渲染，动作名由 `i18n::shortcut_action` 提供 ——
//! 本文件里**不写任何一个键位字面量**，改键位只改 `crabmate-client-api` 的那张表。
//! 迁移前这里是一段手写 i18n 文案（`Esc` / `End` / `Tab` 三条），与真实绑定早已脱钩。
//!
//! 只列 [`hotkeys::implemented`] 为真的动作：列一个按了没反应的键，比不列更糟。
//! 端内专属行为（`Esc` 关最上层、输入框外的 `End` 滚底、对话框内的 `Tab` 循环）不在共享表里，
//! 仍由 `i18n::settings_shortcuts_body` 那段文字说明。
//!
//! 单独成文件是因为 `sections.rs` 已 900+ 行、贴着 920 的门禁；本栏的逻辑（取表 → 渲染 → 拼行）
//! 也与那批表单块不同源。

use crabmate_client_api::keymap::{BINDINGS, IntentKind, Surface};
use crabmate_client_api::keymap_label::intent_label;
use leptos::prelude::*;

use crate::app::shell::hotkeys;
use crate::i18n::{self, Locale};

#[component]
pub(crate) fn SettingsShortcutsBlock(
    locale: RwSignal<Locale>,
    body_class: &'static str,
) -> impl IntoView {
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_shortcuts(locale.get())}</h3>
            <p class=body_class>{move || shortcuts_line(locale.get())}</p>
            <p class=body_class>{move || i18n::settings_shortcuts_body(locale.get())}</p>
        </div>
    }
}

/// 已接线的动作，按表里的登记顺序去重（`GotoLane` 有 8 条绑定，只算一个动作）。
fn implemented_kinds() -> Vec<IntentKind> {
    let mut kinds: Vec<IntentKind> = Vec::new();
    for binding in BINDINGS
        .iter()
        .filter(|b| b.surfaces.contains(Surface::Desktop))
    {
        let kind = binding.intent.kind();
        if hotkeys::implemented(kind) && !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
}

/// 一行清单：`Alt+→/Ctrl+N 切下一条连接 · …`（键位在前，与 TUI 面板同一排版）。
fn shortcuts_line(locale: Locale) -> String {
    shortcut_rows(locale)
        .into_iter()
        .map(|(keys, action)| format!("{keys} {action}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// 已接线动作的 `(键位, 动作名)`，按表里的登记顺序去重。
///
/// 两处消费：设置页那一行（`键位 动作名 · …`）与 `/help` 的「快捷键」分组（左列键位 /
/// 右列动作，与命令组同一套列宽）。说明文案因此只有这一份来源。
pub(crate) fn shortcut_rows(locale: Locale) -> Vec<(String, &'static str)> {
    implemented_kinds()
        .iter()
        .filter_map(|kind| shortcut_item(*kind, locale))
        .collect()
}

/// 单条：`(键位, 动作名)`。缺键位（该端没绑）或缺措辞都返回 `None` —— 宁可少一条，
/// 也不要出现「有键位没动作名」的半截条目。
fn shortcut_item(kind: IntentKind, locale: Locale) -> Option<(String, &'static str)> {
    let keys = intent_label(kind, Surface::Desktop)?;
    let action = i18n::shortcut_action(locale, kind);
    (!action.is_empty()).then_some((keys, action))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 说明栏的内容 = 表里**已接线**的那些，且键位由表渲染。
    ///
    /// 这条取代了迁移前那段手写文案的「存在性」：当时 `Esc`/`End`/`Tab` 三条与真实绑定
    /// 早已脱钩，而没有任何东西会红。
    #[test]
    fn the_line_lists_implemented_desktop_shortcuts() {
        let zh = shortcuts_line(Locale::ZhHans);
        assert!(zh.contains("Alt+→/Ctrl+N"), "{zh}");
        assert!(zh.contains("Alt+←"), "{zh}");
        assert!(zh.contains("Alt+1..8"), "{zh}");
        assert!(zh.contains("F4"), "{zh}");
        assert!(zh.contains("Ctrl+T"), "{zh}");
    }

    /// 还没接线的动作**不能**出现在说明里 —— 列一个按了没反应的键比不列更糟。
    ///
    /// 补 `F6`/`F3`/`Ctrl+Y` 的 handler 时，这条会红：那时把它们从 `hotkeys::PENDING`
    /// 删掉的同时，这里的断言也该跟着去掉。
    #[test]
    fn pending_actions_are_not_advertised() {
        let zh = shortcuts_line(Locale::ZhHans);
        for absent in ["F6", "F3", "Ctrl+Y"] {
            assert!(
                !zh.contains(absent),
                "{absent} 还没接线，不该出现在说明里：{zh}"
            );
        }
    }

    /// 两个语言的键位部分相同，只有动作名不同。
    #[test]
    fn both_locales_show_the_same_keys() {
        let zh = shortcuts_line(Locale::ZhHans);
        let en = shortcuts_line(Locale::En);
        assert_ne!(zh, en, "两种语言的措辞应当不同");
        for keys in ["Alt+→/Ctrl+N", "Alt+1..8", "Ctrl+T"] {
            assert_eq!(zh.matches(keys).count(), 1, "{keys} in zh: {zh}");
            assert_eq!(en.matches(keys).count(), 1, "{keys} in en: {en}");
        }
    }
}
