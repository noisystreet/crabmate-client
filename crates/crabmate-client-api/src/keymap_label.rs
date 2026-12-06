//! 键位的人读写法（跨端共用的**呈现**层，与 `keymap` 的判定表分开）。
//!
//! 为什么单独成文件：`keymap.rs` 已近 800 行、贴着 920 的文件门禁；更要紧的是这两件事的
//! 关注点不同 —— 判定用 `Eq` 比 `(Key, Mods)`，呈现要处理大小写、方向箭头、`1..8` 连号合并。
//! 混在一起的话，改一个箭头符号会动到判定表所在的文件。
//!
//! 这一层**不含措辞**： [`intent_label`] 只回答「这个动作在哪个端上是哪些键」；动作叫什么
//! （「设置面板」/ `Settings`）由各端 i18n 提供。一端一个语言环境，共享层不替它们选词 ——
//! 同一条边界 `keymap.rs` 的文件头已经写过。

use crate::keymap::{BINDINGS, Chord, Intent, IntentKind, Key, MAX_LANE_SHORTCUT, Mods, Surface};

/// 一条绑定的键位写法：`Ctrl+N` / `Alt+→` / `F3` / `Shift+Delete` / `Ctrl+Shift+S`。
#[must_use]
pub fn chord_label(chord: Chord) -> String {
    let mut out = mods_prefix(chord.mods, chord.key);
    out.push_str(&key_label(chord.key));
    out
}

/// 某个意图（按 [`IntentKind`]）在某个端上的键位写法。
///
/// - 该端没有这条绑定 → `None`（调用方据此不显示，而不是显示一个空键位）
/// - 一条 → `Ctrl+T`
/// - 多条别名 → `Alt+→/Ctrl+N`（顺序照 `BINDINGS` 里的登记顺序）
/// - [`IntentKind::GotoLane`] 且 `1..=MAX_LANE_SHORTCUT` 连号 → `Alt+1..8`
///
/// 用 `IntentKind` 而不是 `Intent`：调用方关心的是「直达连接」这件事，不是「第 3 条」
/// 那一个具体数值；后者会让 `intent_label` 只渲染出 `Alt+3`。
#[must_use]
pub fn intent_label(kind: IntentKind, surface: Surface) -> Option<String> {
    if matches!(kind, IntentKind::GotoLane)
        && let Some(merged) = lane_range_label(surface)
    {
        return Some(merged);
    }
    let labels: Vec<String> = BINDINGS
        .iter()
        .filter(|b| b.surfaces.contains(surface) && b.intent.kind() == kind)
        .map(|b| chord_label(b.chord))
        .collect();
    (!labels.is_empty()).then(|| labels.join("/"))
}

/// 修饰键前缀（`Ctrl+` / `Alt+` / `Shift+` / `Cmd+`，按这个顺序拼）。
///
/// `BackTab` 本身就是「`Shift` + `Tab`」（crossterm 与 DOM 都是），而表里把它记成 bare，
/// 所以这里按键位补一个 `Shift+` —— 否则会渲染成 `Tab`，与真实按键不符。
fn mods_prefix(mods: Mods, key: Key) -> String {
    let mut out = String::new();
    if mods.contains(Mods::CTRL) {
        out.push_str("Ctrl+");
    }
    if mods.contains(Mods::ALT) {
        out.push_str("Alt+");
    }
    if mods.contains(Mods::SHIFT) || key == Key::BackTab {
        out.push_str("Shift+");
    }
    if mods.contains(Mods::META) {
        out.push_str("Cmd+");
    }
    out
}

/// 单个键的写法。字母大写（`Ctrl+Y` 而不是 `Ctrl+y`），方向键用箭头。
fn key_label(key: Key) -> String {
    match key {
        Key::Char(c) => c.to_ascii_uppercase().to_string(),
        Key::F(n) => format!("F{n}"),
        Key::Left => "←".to_string(),
        Key::Right => "→".to_string(),
        Key::Up => "↑".to_string(),
        Key::Down => "↓".to_string(),
        Key::Home => "Home".to_string(),
        Key::End => "End".to_string(),
        Key::PageUp => "PgUp".to_string(),
        Key::PageDown => "PgDn".to_string(),
        Key::Enter => "Enter".to_string(),
        Key::Esc => "Esc".to_string(),
        Key::Delete => "Delete".to_string(),
        Key::Backspace => "Backspace".to_string(),
        Key::Tab => "Tab".to_string(),
        // `Shift+` 由 [`mods_prefix`] 补，这里只出键名。
        Key::BackTab => "Tab".to_string(),
        Key::Space => "空格".to_string(),
    }
}

/// `Alt+1..8` 这类连号写法：只有 `1..=MAX_LANE_SHORTCUT` 全都在表里、键位就是对应数字、
/// 且修饰键完全一致时才合并；任何一条不满足就返回 `None`（调用方回退到逐条 `join`）。
fn lane_range_label(surface: Surface) -> Option<String> {
    let mut shared: Option<Mods> = None;
    for n in 1..=MAX_LANE_SHORTCUT {
        let binding = BINDINGS
            .iter()
            .find(|b| b.surfaces.contains(surface) && b.intent == Intent::GotoLane(n))?;
        if binding.chord.key != Key::Char(char::from_digit(u32::from(n), 10)?) {
            return None;
        }
        match shared {
            None => shared = Some(binding.chord.mods),
            Some(m) if m == binding.chord.mods => {}
            Some(_) => return None,
        }
    }
    let prefix = mods_prefix(shared?, Key::Char('1'));
    Some(format!("{prefix}1..{MAX_LANE_SHORTCUT}"))
}

#[cfg(test)]
#[path = "keymap_label_tests.rs"]
mod tests;
