//! `keymap_label` 的单测（与 `keymap` → `keymap_tests` 同一拆法）。

use super::*;

#[test]
fn modifier_order_is_ctrl_alt_shift() {
    assert_eq!(
        chord_label(Chord::new(Key::Char('s'), Mods::CTRL.union(Mods::SHIFT))),
        "Ctrl+Shift+S"
    );
    assert_eq!(
        chord_label(Chord::new(Key::Right, Mods::ALT.union(Mods::SHIFT))),
        "Alt+Shift+→"
    );
}

#[test]
fn bare_keys_render_without_a_prefix() {
    assert_eq!(chord_label(Chord::bare(Key::F(3))), "F3");
    assert_eq!(chord_label(Chord::bare(Key::F(12))), "F12");
    assert_eq!(chord_label(Chord::bare(Key::Esc)), "Esc");
    assert_eq!(chord_label(Chord::bare(Key::Delete)), "Delete");
    assert_eq!(
        chord_label(Chord::new(Key::Delete, Mods::SHIFT)),
        "Shift+Delete"
    );
}

/// 字母一律大写渲染：用户看到的是键帽上的字，不是表里便于比较的小写。
#[test]
fn letters_render_uppercase() {
    assert_eq!(
        chord_label(Chord::new(Key::Char('y'), Mods::CTRL)),
        "Ctrl+Y"
    );
    assert_eq!(chord_label(Chord::new(Key::Char('1'), Mods::ALT)), "Alt+1");
}

/// `BackTab` 表里记成 bare，渲染时必须补 `Shift+`，否则会写成 `Tab`（与真实按键不符）。
#[test]
fn back_tab_renders_as_shift_tab() {
    assert_eq!(chord_label(Chord::bare(Key::BackTab)), "Shift+Tab");
    // 万一以后有人把 SHIFT 也写进 mods，不该渲染成 `Shift+Shift+Tab`。
    assert_eq!(
        chord_label(Chord::new(Key::BackTab, Mods::SHIFT)),
        "Shift+Tab"
    );
}

#[test]
fn aliases_join_in_table_order() {
    // `BINDINGS` 里 `Alt+→` 登记在 `Ctrl+N` 之前。
    assert_eq!(
        intent_label(IntentKind::NextLane, Surface::Desktop).as_deref(),
        Some("Alt+→/Ctrl+N")
    );
    assert_eq!(
        intent_label(IntentKind::NextLane, Surface::Tui).as_deref(),
        Some("Alt+→/Ctrl+N")
    );
    // 单条的直接就是键位本身。
    assert_eq!(
        intent_label(IntentKind::ToggleView, Surface::Desktop).as_deref(),
        Some("Ctrl+T")
    );
}

/// `GotoLane` 的 8 条要合并成一段区间，而不是 `Alt+1/Alt+2/…/Alt+8`。
#[test]
fn lane_goto_merges_into_a_range() {
    assert_eq!(
        intent_label(IntentKind::GotoLane, Surface::Desktop).as_deref(),
        Some("Alt+1..8")
    );
    assert_eq!(
        intent_label(IntentKind::GotoLane, Surface::Tui).as_deref(),
        Some("Alt+1..8")
    );
}

/// 该端没有这条绑定就返回 `None` —— 调用方据此**不显示**，而不是显示一个空键位。
#[test]
fn intents_absent_on_a_surface_have_no_label() {
    // `F7`（重开澄清问卷）只在 TUI 绑。
    assert_eq!(
        intent_label(IntentKind::ReopenClarify, Surface::Desktop),
        None
    );
    assert_eq!(
        intent_label(IntentKind::ReopenClarify, Surface::Tui).as_deref(),
        Some("F7")
    );
    // `F2`（面板保存）也只在 TUI。
    assert_eq!(
        intent_label(IntentKind::SaveSettings, Surface::Desktop),
        None
    );
}

/// `Mods::META` 不进表，但渲染层必须能写出来（万一将来有 mac 专属绑定）。
#[test]
fn meta_renders_as_cmd() {
    assert_eq!(chord_label(Chord::new(Key::Char('s'), Mods::META)), "Cmd+S");
}

/// 每个 `IntentKind` 在两端**至多**产出一种写法，且两端至少有一端不是 `None`
/// （表里每个 kind 至少一条绑定，这条守住「渲染层没把它漏掉」）。
#[test]
fn every_intent_kind_renders_on_at_least_one_surface() {
    for kind in IntentKind::ALL {
        let desktop = intent_label(kind, Surface::Desktop);
        let tui = intent_label(kind, Surface::Tui);
        assert!(
            desktop.is_some() || tui.is_some(),
            "{kind:?} 两端都渲染不出键位"
        );
    }
}
