//! `keymap` 的单测（从 `keymap.rs` 拆出：主文件贴着 920 行门禁，测试占三成）。
//!
//! 与 `ctl.rs` → `ctl_tests.rs` 同一做法。`mod tests` 仍是 `keymap` 的子模块，
//! 所以 `use super::*;` 拿到的就是表与类型本身。

use std::collections::HashSet;

use super::*;

/// 同 `(键位, 分组)` 在同一个端上只能有一条：否则查表结果取决于数组顺序，
/// 「哪个键干什么」就不再是表说了算。
#[test]
fn chord_scope_is_unique_per_surface() {
    let mut seen: HashSet<(Chord, Scope, Surface)> = HashSet::new();
    for binding in BINDINGS {
        for surface in [Surface::Desktop, Surface::Tui] {
            if !binding.surfaces.contains(surface) {
                continue;
            }
            let key = (binding.chord, binding.scope, surface);
            assert!(
                seen.insert(key),
                "重复绑定：{surface:?} 的 {:?} 在 {:?}",
                binding.chord,
                binding.scope
            );
        }
    }
}

/// 死条目守卫：没有任何端的绑定永远不会命中。
#[test]
fn no_binding_is_unreachable() {
    for binding in BINDINGS {
        assert!(!binding.surfaces.is_empty(), "{:?} 没有端", binding.intent);
    }
}

/// 「加了意图忘了给键位」在这里变红：`Intent::kind` 是穷尽 match，而每个 kind 都必须
/// 在表里至少出现一次。
#[test]
fn every_intent_kind_has_at_least_one_binding() {
    let present: HashSet<IntentKind> = BINDINGS.iter().map(|b| b.intent.kind()).collect();
    for kind in IntentKind::ALL {
        assert!(present.contains(&kind), "{kind:?} 没有任何键位");
    }
}

/// 反过来也守一遍：表里不该出现 `ALL` 之外的 kind（漏登记会让上一条测试白通过）。
#[test]
fn bindings_only_use_registered_kinds() {
    let registered: HashSet<IntentKind> = IntentKind::ALL.into_iter().collect();
    assert_eq!(registered.len(), IntentKind::ALL.len(), "ALL 里有重复");
    for binding in BINDINGS {
        assert!(
            registered.contains(&binding.intent.kind()),
            "{:?} 不在 IntentKind::ALL 里",
            binding.intent
        );
    }
}

/// `Alt+1..8` 必须整段连续：少了中间一个数字，那个 lane 就没有直达键。
#[test]
fn lane_goto_covers_one_through_the_cap() {
    let mut got: Vec<u8> = BINDINGS
        .iter()
        .filter_map(|b| match b.intent {
            Intent::GotoLane(n) => Some(n),
            _ => None,
        })
        .collect();
    got.sort_unstable();
    let want: Vec<u8> = (1..=MAX_LANE_SHORTCUT).collect();
    assert_eq!(got, want);
}

/// `Alt+1..8` 的序号必须与**本条自己的**键位字符一致。
///
/// 少了这一条，`Char('1') → GotoLane(2)` 这种错位在两支现有用例下全是绿的（序号集合仍是
/// `1..=8`、`(键位, 分组, 端)` 也不重复），而用户的感受是「按 1 跳到了第 2 条」。
#[test]
fn lane_goto_number_matches_its_own_digit() {
    for binding in BINDINGS {
        if let Intent::GotoLane(n) = binding.intent {
            let digit = char::from_digit(u32::from(n), 10).expect("1..=8 都是数字");
            assert_eq!(binding.chord.key, Key::Char(digit), "GotoLane({n}) 的键位");
        }
    }
}

/// 表里的字母必须小写。
///
/// DOM 侧 `ev.key()` 在按住 Shift 时回大写，两端适配器只做「归一到小写」；表里写
/// `Char('S')` 会让 `Ctrl+S` 与 `Ctrl+Shift+S` 都查不到，而 `lookup` 刻意不做
/// `eq_ignore_ascii_case`（那会让 `Ctrl+Shift+N` 命中 `Ctrl+N`）。
#[test]
fn table_letters_are_lowercase() {
    for binding in BINDINGS {
        if let Key::Char(c) = binding.chord.key {
            assert!(
                !c.is_ascii_uppercase(),
                "{:?} 的键位含大写字母",
                binding.intent
            );
        }
    }
}

/// `Mods::META` 只给端的归一阶段用，表里出现它就说明「同一动作在 mac 上要两行」。
///
/// 用 `contains` 而不是全等：`CTRL|META` 这种组合全等比较查不出来。
#[test]
fn the_table_never_uses_meta() {
    for binding in BINDINGS {
        assert!(
            !binding.chord.mods.contains(Mods::META),
            "{:?} 用了 META（应折成 CTRL，见 Mods::META 的文档）",
            binding.intent
        );
    }
}

/// 同键不同义靠分组区分：`Ctrl+W` 在 Chat 是进工作区树、在 Editor 是关标签。
#[test]
fn ctrl_w_means_different_things_per_scope() {
    let ctrl_w = Chord::new(Key::Char('w'), Mods::CTRL);
    let chat = lookup(ctrl_w, Scope::Chat, Surface::Tui).expect("TUI 的 Ctrl+W");
    let editor = lookup(ctrl_w, Scope::Editor, Surface::Desktop).expect("Desktop 的 Ctrl+W");
    assert_eq!(chat.intent, Intent::FocusWorkspaceTree);
    assert_eq!(editor.intent, Intent::CloseActiveTab);
    // 交叉查不到：Desktop 的 Chat 里没有 Ctrl+W，TUI 的 Editor 里也没有。
    assert!(lookup(ctrl_w, Scope::Chat, Surface::Desktop).is_none());
    assert!(lookup(ctrl_w, Scope::Editor, Surface::Tui).is_none());
}

/// 同义不同键：换行在两端各一个键，且都指向同一个意图。
#[test]
fn newline_differs_by_surface_but_shares_the_intent() {
    let tui =
        lookup(Chord::new(Key::Enter, Mods::ALT), Scope::Chat, Surface::Tui).expect("TUI 换行");
    let desktop = lookup(
        Chord::new(Key::Enter, Mods::SHIFT),
        Scope::Chat,
        Surface::Desktop,
    )
    .expect("Desktop 换行");
    assert_eq!(tui.intent, desktop.intent);
    assert_eq!(tui.intent, Intent::NewlineInComposer);
    // 反过来查不到：TUI 收不到 Shift+Enter，Desktop 的 Alt+Enter 不作换行。
    assert!(
        lookup(
            Chord::new(Key::Enter, Mods::SHIFT),
            Scope::Chat,
            Surface::Tui
        )
        .is_none()
    );
    assert!(
        lookup(
            Chord::new(Key::Enter, Mods::ALT),
            Scope::Chat,
            Surface::Desktop
        )
        .is_none()
    );
}

/// 别名：`Alt+→` 与 `Ctrl+N` 给出**同一个**意图，下游只需一条实现。
#[test]
fn alt_right_and_ctrl_n_are_the_same_intent() {
    let right = lookup(
        Chord::new(Key::Right, Mods::ALT),
        Scope::Global,
        Surface::Tui,
    )
    .expect("Alt+→");
    let ctrl_n = lookup(
        Chord::new(Key::Char('n'), Mods::CTRL),
        Scope::Global,
        Surface::Desktop,
    )
    .expect("Ctrl+N");
    assert_eq!(right.intent, Intent::NextLane);
    assert_eq!(right.intent, ctrl_n.intent);
}

/// 修饰键精确匹配：多一个 `Shift` 就不是同一条绑定。
#[test]
fn modifier_matching_is_exact() {
    let alt_shift = Chord::new(Key::Right, Mods::ALT.union(Mods::SHIFT));
    assert!(lookup(alt_shift, Scope::Global, Surface::Tui).is_none());
}

/// 端过滤：只在 TUI 绑的键（`F2` 保存设置）在 Desktop 上查不到，反之亦然。
#[test]
fn lookup_respects_the_surface() {
    let f2 = Chord::bare(Key::F(2));
    assert!(lookup(f2, Scope::Panel, Surface::Tui).is_some());
    assert!(lookup(f2, Scope::Panel, Surface::Desktop).is_none());

    // `Ctrl+S` 自 2026-12（issue #656）起是 BOTH：TUI 的 `/editor` 也能保存了。桌面专属的
    // 例子换成同在 Editor scope 的 `Ctrl+W`（Desktop 关标签 / TUI 是进工作区树，另一条绑定）。
    let ctrl_w = Chord::new(Key::Char('w'), Mods::CTRL);
    assert!(lookup(ctrl_w, Scope::Editor, Surface::Desktop).is_some());
    assert!(lookup(ctrl_w, Scope::Editor, Surface::Tui).is_none());
}

/// `bindings_for` 与 `lookup` 说的是同一件事（说明页不会列出查不到的键）。
#[test]
fn bindings_for_agrees_with_lookup() {
    for scope in Scope::ALL {
        for surface in [Surface::Desktop, Surface::Tui] {
            for binding in bindings_for(scope, surface) {
                let hit = lookup(binding.chord, scope, surface).expect("同一张表");
                assert_eq!(hit.intent, binding.intent);
            }
        }
    }
}

/// 分组在「有意义的那几端」都要有条目。
///
/// TUI 每个分组都有键位；**Desktop 的 Panel 是空的，这不是欠账**：桌面设置页是原生表单
/// 控件 + 鼠标（`Tab` 的焦点顺序由浏览器给，`Enter` 由控件自己处理），没有「面板内键盘
/// 导航」这层语义。别为了凑齐分组给 Desktop 硬加一个什么都不做的组合键 —— 那比缺一条
/// 更糟：用户按下没反应时，会以为是自己记错了键。
#[test]
fn scopes_are_populated_where_they_have_meaning() {
    for scope in Scope::ALL {
        assert!(
            bindings_for(scope, Surface::Tui).count() > 0,
            "TUI 的 {} 没有条目",
            scope.label()
        );
    }
    for scope in [
        Scope::Global,
        Scope::Chat,
        Scope::SessionList,
        Scope::Editor,
    ] {
        assert!(
            bindings_for(scope, Surface::Desktop).count() > 0,
            "Desktop 的 {} 没有条目",
            scope.label()
        );
    }
    assert_eq!(
        bindings_for(Scope::Panel, Surface::Desktop).count(),
        0,
        "Desktop 设置页没有面板内键盘导航"
    );
}

/// 端集合的显示形态（诊断用，例如测试失败信息里）。
#[test]
fn surfaces_display_names_each_combination() {
    assert_eq!(Surfaces::BOTH.to_string(), "desktop+tui");
    assert_eq!(Surfaces::DESKTOP.to_string(), "desktop");
    assert_eq!(Surfaces::TUI.to_string(), "tui");
    assert_eq!(Surfaces::NONE.to_string(), "none");
}
