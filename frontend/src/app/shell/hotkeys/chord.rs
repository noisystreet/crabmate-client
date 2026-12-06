//! `KeyboardEvent` → 共享键位（`keymap::Chord`）的**唯一**归一入口。
//!
//! 只做归一，不做判定：判定在各 scope 的 handler 里（[`super::lane`] / [`super::view`]）。
//! 归一逻辑（[`chord_from`]）与 DOM 分开写，`make test-frontend`（host target，不是 wasm）
//! 才能测它 —— 一旦混进 `web_sys` 调用，这层就只能在浏览器里验了。
//!
//! ## macOS 的 `Cmd` 不折算
//!
//! 这里把 `metaKey` 如实映射成 [`Mods::META`]，而 `BINDINGS` 里**刻意没有** `META` 条目
//! （`crabmate-client-api` 有单测守着）—— 于是 `Cmd+N` 查表落空，仍然是系统「新窗口」，
//! 不会被本应用抢走。这与迁移前的行为一致：原来的 `alt_only()` / `ctrl_only()` 都要求
//! `!meta`。折成 `CTRL` 看着更「统一」，代价是 mac 上 `Cmd+N` 突然开始切 lane 并
//! `preventDefault`，那是对系统快捷键的静默掠夺。
//!
//! IDE 那批键位（`Cmd+S` / `Cmd+F` …）**不经过**本适配器：它们在 `app_shell_effects` 里
//! 仍按 `meta_key() || ctrl_key()` 判定，等 PR-3b 迁进来时再统一商量。

use crabmate_client_api::keymap::{Chord, Key, Mods};

/// 修饰键的纯逻辑输入（从 `KeyboardEvent` 抽出来，测试可以随便造）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ModsInput {
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub shift: bool,
}

impl ModsInput {
    /// 共享层的修饰键集合（**全等**语义：四位都如实映射，不做「至少含 Ctrl」）。
    fn to_mods(self) -> Mods {
        let mut mods = Mods::NONE;
        if self.alt {
            mods = mods.union(Mods::ALT);
        }
        if self.ctrl {
            mods = mods.union(Mods::CTRL);
        }
        if self.meta {
            mods = mods.union(Mods::META);
        }
        if self.shift {
            mods = mods.union(Mods::SHIFT);
        }
        mods
    }
}

/// 一次按键归一成共享键位。`None` = 输入法组字中 / 键不在词表里。
///
/// **不做「至少含」放宽**：`Alt+Shift+→` 与 `Ctrl+Shift+N` 各自是一个独立组合，查表自然
/// 落空（表里没有它们）。迁移前也是这个口径 —— `modifier_matching_is_exact` 那条用例守着。
fn chord_from(key: &str, mods: ModsInput, composing: bool) -> Option<Chord> {
    if composing {
        // 输入法组字中不拦任何键：否则中文/日文选词会被当成快捷键。
        return None;
    }
    Some(Chord::new(key_from(key)?, mods.to_mods()))
}

/// 归一之后的按键（`hotkeys` 内部只用 [`Chord`]）。
///
/// 从 DOM 取字段这一步单独成函数，其余全在 [`chord_from`] —— 那一层可 host 测。
pub(super) fn from_event(ev: &web_sys::KeyboardEvent) -> Option<Chord> {
    let mods = ModsInput {
        alt: ev.alt_key(),
        ctrl: ev.ctrl_key(),
        meta: ev.meta_key(),
        shift: ev.shift_key(),
    };
    chord_from(&ev.key(), mods, ev.is_composing())
}

/// DOM 的 `KeyboardEvent.key` → 共享词表的键。
///
/// 字母**归一到小写**：DOM 在按住 Shift 时给大写（`"N"`），而表里一律小写。归一是安全的 ——
/// 修饰键仍全等比较，所以 `Ctrl+Shift+N`（`"N"` + CTRL|SHIFT）不会变成 `Ctrl+N`。
fn key_from(key: &str) -> Option<Key> {
    match key {
        "ArrowLeft" => return Some(Key::Left),
        "ArrowRight" => return Some(Key::Right),
        "ArrowUp" => return Some(Key::Up),
        "ArrowDown" => return Some(Key::Down),
        "Home" => return Some(Key::Home),
        "End" => return Some(Key::End),
        "PageUp" => return Some(Key::PageUp),
        "PageDown" => return Some(Key::PageDown),
        "Enter" => return Some(Key::Enter),
        "Escape" => return Some(Key::Esc),
        "Delete" => return Some(Key::Delete),
        "Backspace" => return Some(Key::Backspace),
        "Tab" => return Some(Key::Tab),
        " " => return Some(Key::Space),
        _ => {}
    }
    function_key(key).or_else(|| single_char(key))
}

/// `"F1"`..`"F24"` → [`Key::F`]。
fn function_key(key: &str) -> Option<Key> {
    let digits = key.strip_prefix('F')?;
    // `strip_prefix` 之后只剩数字才算功能键：`"Foo"` 之类是普通词，不该被当 F 键。
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u8>().ok().map(Key::F)
}

/// 单字符键（字母 / 数字 / 标点），字母归一成小写。
fn single_char(key: &str) -> Option<Key> {
    let mut chars = key.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(Key::Char(c.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crabmate_client_api::keymap::{Scope, Surface, lookup};

    fn alt() -> ModsInput {
        ModsInput {
            alt: true,
            ..ModsInput::default()
        }
    }

    fn ctrl() -> ModsInput {
        ModsInput {
            ctrl: true,
            ..ModsInput::default()
        }
    }

    #[test]
    fn arrows_and_digits_keep_their_modifiers() {
        assert_eq!(
            chord_from("ArrowRight", alt(), false),
            Some(Chord::new(Key::Right, Mods::ALT))
        );
        assert_eq!(
            chord_from("ArrowLeft", alt(), false),
            Some(Chord::new(Key::Left, Mods::ALT))
        );
        assert_eq!(
            chord_from("3", alt(), false),
            Some(Chord::new(Key::Char('3'), Mods::ALT))
        );
    }

    #[test]
    fn function_keys_parse_but_words_starting_with_f_do_not() {
        assert_eq!(
            chord_from("F4", ModsInput::default(), false),
            Some(Chord::bare(Key::F(4)))
        );
        assert_eq!(
            chord_from("F12", ModsInput::default(), false),
            Some(Chord::bare(Key::F(12)))
        );
        // `"Foo"` 是普通词（DOM 不会这么给，但适配器不该把它解析成 F 键）。
        assert_eq!(key_from("Foo"), None);
        // 单独按 `F` **是字母键**，不是功能键：只有 `F` + 纯数字才是 `Key::F`。
        assert_eq!(key_from("F"), Some(Key::Char('f')));
        assert_eq!(key_from("f"), Some(Key::Char('f')));
    }

    /// 大写字母归一成小写：DOM 在按住 Shift 时给 `"N"`。
    #[test]
    fn letters_fold_to_lowercase() {
        assert_eq!(
            chord_from("N", ctrl(), false),
            Some(Chord::new(Key::Char('n'), Mods::CTRL))
        );
        assert_eq!(
            chord_from("T", ctrl(), false),
            Some(Chord::new(Key::Char('t'), Mods::CTRL))
        );
    }

    /// 修饰键**全等**：多一个 Shift 就是另一个组合，不是「至少含 Ctrl」。
    #[test]
    fn modifier_sets_are_exact() {
        let ctrl_shift = ModsInput {
            ctrl: true,
            shift: true,
            ..ModsInput::default()
        };
        assert_eq!(
            chord_from("n", ctrl_shift, false),
            Some(Chord::new(Key::Char('n'), Mods::CTRL.union(Mods::SHIFT)))
        );
        let alt_shift = ModsInput {
            alt: true,
            shift: true,
            ..ModsInput::default()
        };
        assert_eq!(
            chord_from("ArrowRight", alt_shift, false),
            Some(Chord::new(Key::Right, Mods::ALT.union(Mods::SHIFT)))
        );
    }

    /// `meta` 如实映射成 `META`，而表里没有 META 条目 —— 所以 `Cmd+N` 查表落空，
    /// 不会被本应用抢走（mac 上仍是系统「新窗口」）。
    #[test]
    fn meta_is_kept_and_never_matches_the_table() {
        let cmd = ModsInput {
            meta: true,
            ..ModsInput::default()
        };
        let chord = chord_from("n", cmd, false).expect("能归一");
        assert!(chord.mods.contains(Mods::META));
        assert!(
            lookup(chord, Scope::Global, Surface::Desktop).is_none(),
            "Cmd+N 不该命中任何绑定"
        );
    }

    /// 组字中一个键都不认（否则中文选词会被当快捷键）。
    #[test]
    fn composing_swallows_every_key() {
        assert_eq!(chord_from("n", ctrl(), true), None);
        assert_eq!(chord_from("ArrowRight", alt(), true), None);
    }

    /// 词表外的键（媒体键、`Insert`…）一律 `None`。
    #[test]
    fn unknown_keys_are_dropped() {
        assert_eq!(key_from("MediaPlayPause"), None);
        assert_eq!(key_from("Insert"), None);
        assert_eq!(key_from("Shift"), None);
    }
}
