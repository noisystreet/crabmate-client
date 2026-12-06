//! `KeyboardEvent` → 共享键位（`keymap::Chord`）的**唯一**归一入口。
//!
//! 只做归一，不做判定：判定在各 scope 的 handler 里（[`super::lane`] / [`super::view`]）。
//! 归一逻辑（[`chord_from`]）与 DOM 分开写，`make test-frontend`（host target，不是 wasm）
//! 才能测它 —— 一旦混进 `web_sys` 调用，这层就只能在浏览器里验了。
//!
//! ## macOS 的 `Cmd` 按「系统保留表」折算
//!
//! 适配器把 `metaKey` 交给 `meta_folds_to_ctrl` 判：系统没占的 `Cmd+S/F/G/Y` **折成**
//! `CTRL`（于是命中表里同一条绑定，mac 上 IDE 保存 / 查找 / 跳行可用）；被系统先吃掉的
//! `Cmd+N/T/W/Q/M/H`、`Cmd+数字`、`Cmd+Tab/Space` **保留** [`Mods::META`] 并查表落空
//! （它们本来就到不了页面，折过来只会让人以为能用）。
//!
//! 分界线在 `meta_folds_to_ctrl`，理由写在那里。`BINDINGS` 里始终不出现 `META`。
//!
//! IDE 那批键位（`Cmd+S` / `Cmd+F` …）**不经过**本适配器：它们在 `app_shell_effects` 里
//! 仍按 `meta_key() || ctrl_key()` 判定，等 PR-3b 迁进来时再收到这里 —— 折表就是为那一步
//! 准备的（迁进来后 mac 行为不变）。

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
    /// 共享层的修饰键集合（**全等**语义：四位都如实映射）。
    ///
    /// `meta` 要看键：见 [`meta_folds_to_ctrl`]。
    fn to_mods(self, key: Key) -> Mods {
        let mut mods = Mods::NONE;
        if self.alt {
            mods = mods.union(Mods::ALT);
        }
        if self.ctrl {
            mods = mods.union(Mods::CTRL);
        }
        if self.meta {
            mods = mods.union(if meta_folds_to_ctrl(key) {
                Mods::CTRL
            } else {
                Mods::META
            });
        }
        if self.shift {
            mods = mods.union(Mods::SHIFT);
        }
        mods
    }
}

/// macOS 会先吃掉、因而**不折** `Cmd` 的键。
///
/// 被系统吃掉的组合根本到不了页面（`Cmd+Q/W/M/H`、`Cmd+Tab`、`Cmd+Space`、`Cmd+数字`
/// 切标签、`Cmd+N` 新窗口），折成 `CTRL` 既无害也无用；能到页面的正是系统没占的那批
/// （`Cmd+S/F/G/Y`），折过来就能命中表里同一条绑定 —— 而这正是我们要的。
///
/// 所以这是一张**极小的排除表**，不是「逐个键判断」：新增一个普通字母/功能键绑定**不需要**
/// 来这里加行；但**不要给保留表里的键加 `Global` 绑定** —— 那等于把系统快捷键让给我们
/// （`every_reserved_key_stays_out_of_the_table` 会红）。
///
/// 已知边界：`Cmd+A/C/V/X/Z/O/P` 这类「系统编辑键」不在表里。今天无害（表里这些键没有
/// `Global` 绑定），但将来若给 `Global` 加 `Ctrl+A`（全选是很自然的需求），要先把 `a`
/// 加进这张表。
///
/// 副作用：mac 上 `Ctrl+W`（关标签）没有等价键 —— `Cmd+W` 是关窗，不该抢。
///
/// 写成常量数组而不是在 [`meta_folds_to_ctrl`] 里写 `matches!`：字面量集中在**非函数**
/// 的常量里，`lizard` 的 C 风格词法器才不会把相邻函数的边界算错（`hotkeys.rs` 里
/// `KEY_*` 那段是同一个坑）。
const MACOS_RESERVED: [Key; 17] = [
    Key::Char('n'),
    Key::Char('t'),
    Key::Char('w'),
    Key::Char('q'),
    Key::Char('m'),
    Key::Char('h'),
    Key::Char('1'),
    Key::Char('2'),
    Key::Char('3'),
    Key::Char('4'),
    Key::Char('5'),
    Key::Char('6'),
    Key::Char('7'),
    Key::Char('8'),
    Key::Char('9'),
    Key::Tab,
    Key::Space,
];

/// `Cmd` 能不能顶替 `Ctrl`：系统保留表**之外**才折。理由见 [`MACOS_RESERVED`]。
fn meta_folds_to_ctrl(key: Key) -> bool {
    !MACOS_RESERVED.contains(&key)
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
    let pressed = key_from(key)?;
    Some(Chord::new(pressed, mods.to_mods(pressed)))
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
    use crabmate_client_api::keymap::{Intent, Scope, Surface, lookup};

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

    /// `Cmd+S` 折成 `Ctrl+S` 之后真的能命中「保存当前文件」—— mac 上 IDE 保存可用。
    ///
    /// 这是折表的**正例**：`Cmd+S` 到得了页面（系统没占），折过来才有意义。
    #[test]
    fn cmd_s_folds_and_reaches_the_editor_save_binding() {
        let cmd = ModsInput {
            meta: true,
            ..ModsInput::default()
        };
        let chord = chord_from("s", cmd, false).expect("能归一");
        assert!(chord.mods.contains(Mods::CTRL), "Cmd+S 应折成 Ctrl+S");
        assert!(!chord.mods.contains(Mods::META));
        let binding =
            lookup(chord, Scope::Editor, Surface::Desktop).expect("Cmd+S 应命中保存当前文件");
        assert_eq!(binding.intent, Intent::SaveActiveFile);
    }

    /// `Cmd+N` **不折**（mac 的「新窗口」）⇒ 查表落空 ⇒ 不 `preventDefault`，系统性为保留。
    ///
    /// 这是排除表的**反例**：折了就会把系统快捷键吃掉。
    #[test]
    fn cmd_n_stays_with_the_system() {
        let cmd = ModsInput {
            meta: true,
            ..ModsInput::default()
        };
        let chord = chord_from("n", cmd, false).expect("能归一");
        assert!(chord.mods.contains(Mods::META), "Cmd+N 不该折成 Ctrl+N");
        assert!(
            lookup(chord, Scope::Global, Surface::Desktop).is_none(),
            "Cmd+N 不该命中任何绑定"
        );
    }

    /// 排除表里的每个键都必须「保留 META 且查表落空」。
    ///
    /// 这是「不抢系统键」的机器可验形式：将来有人把某个 `Cmd+X` 从排除表里删掉（或给
    /// `Ctrl+Q` 之类加绑定），这条会红。
    #[test]
    fn every_reserved_key_stays_out_of_the_table() {
        for key in MACOS_RESERVED {
            assert!(!meta_folds_to_ctrl(key), "{key:?} 应当保留 META");
            let chord = Chord::new(key, Mods::META);
            // **所有** scope 都要查：今天 dispatcher 只查 Global，但 `Chat` 里已经有
            // `Ctrl+C` 这类绑定，将来扩过去时若保留表里的键命中了就会吃掉系统快捷键。
            for scope in Scope::ALL {
                assert!(
                    lookup(chord, scope, Surface::Desktop).is_none(),
                    "{key:?} 在 {scope:?} 上不该有 Desktop 绑定"
                );
            }
        }
    }

    /// 系统没占的键才折：这条钉住「折表不是逐个判断，默认折」。
    #[test]
    fn ordinary_cmd_letters_fold() {
        for key in FOLDABLE_LETTERS {
            assert!(meta_folds_to_ctrl(key), "{key:?} 应当折成 CTRL");
        }
    }

    /// 应当折的普通字母键（单测用；写成常量数组而不是内联字面量 —— 与 `MACOS_RESERVED` 同理）。
    const FOLDABLE_LETTERS: [Key; 4] = [
        Key::Char('s'),
        Key::Char('f'),
        Key::Char('g'),
        Key::Char('y'),
    ];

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
