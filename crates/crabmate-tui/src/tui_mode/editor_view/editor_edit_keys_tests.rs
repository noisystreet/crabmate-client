//! [`editor_edit`](super) 里「撤销（`u`）与查找别名键（`/` `n` `N`）」那几条单测。
//!
//! 单独成文件只为压 lizard 的 nloc 读数：挤进 `editor_edit_state_tests.rs` 时它会把整段
//! 并成一只两百多行的「函数」（那个文件已经贴着 200 了）。

use super::*;

/// 外壳层最小夹具（与 `editor_edit_state_tests.rs` / `editor_view/tests.rs` 同款）：
/// 这几条考的是**键的归属**（只读 / Normal / Insert 三种位置），只测 `EditorState` 不够。
fn app(f: impl FnOnce(&mut crate::tui_mode::LaneApp<'_>)) {
    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};
    let client = test_client();
    let mut prefs = test_prefs();
    let (tx, rx) = std::sync::mpsc::channel();
    let (job_tx, _job_rx) = std::sync::mpsc::channel();
    let mut app = test_app(&client, &mut prefs, rx, tx, job_tx);
    f(&mut app);
}

fn k(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, mods)
}

/// `u` 撤销：回到上一次改动前的原文；栈空只给一句提示；撤回原样后脏标自己落回。
#[test]
fn u_undoes_the_last_change_and_recomputes_dirty() {
    let mut ed = EditorState::default();
    ed.open_file("a.rs", 0);
    ed.accept("abc\n");
    assert!(ed.begin_edit().is_ok());
    let press = |ed: &mut EditorState, c: char| {
        let _ = ed.apply_vim_key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    };
    press(&mut ed, 'x');
    assert_eq!(ed.edit.text(), "bc\n");
    assert!(ed.edit.dirty);
    press(&mut ed, 'u');
    assert_eq!(ed.edit.text(), "abc\n", "`u` 该回到改动前");
    assert!(!ed.edit.dirty, "撤回原样之后不该还算脏（`:q` 不该再拦）");
    press(&mut ed, 'u');
    assert_eq!(ed.edit.text(), "abc\n", "栈空不该动文本");
    assert!(
        ed.edit.note.clone().unwrap_or_default().contains("撤销"),
        "栈空要给一句提示"
    );
}

/// 只读态 `/` 开查找（与 `Ctrl+F` 同一套），`n` 跳下一处；Insert 里 `/` `n` 就是字符。
#[test]
fn slash_opens_find_and_n_steps_through_hits() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("foo\nbar\nfoo\n", 100);
        a.on_key(k(KeyCode::Char('/'), KeyModifiers::NONE));
        assert!(
            a.st.editor.find.open,
            "`/` 该进查找态（与 Ctrl+F 同一条路）"
        );
        for ch in "foo".chars() {
            a.on_key(k(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        a.on_key(k(KeyCode::Enter, KeyModifiers::NONE));
        a.on_key(k(KeyCode::Esc, KeyModifiers::NONE));
        // `Enter` 已经前进了一处（第 1 处 → 第 2 处）。
        let note = a.st.editor.find.inline_note().unwrap_or_default();
        assert!(note.contains("2 / 2"), "Enter 该落到第二处：{note}");
        a.on_key(k(KeyCode::Char('n'), KeyModifiers::NONE));
        let note = a.st.editor.find.inline_note().unwrap_or_default();
        assert!(note.contains("1 / 2"), "`n` 该绕回第一处：{note}");
        a.on_key(k(KeyCode::Char('N'), KeyModifiers::NONE));
        let note = a.st.editor.find.inline_note().unwrap_or_default();
        assert!(note.contains("2 / 2"), "`N` 该回上一处：{note}");
    });
}

/// Insert 模式里 `/` 与 `n` 是**字符**，不是查找：别把人正在打的字偷走。
#[test]
fn slash_and_n_are_plain_characters_in_insert_mode() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("ab\n", 100);
        a.on_key(k(KeyCode::Char('i'), KeyModifiers::NONE));
        a.on_key(k(KeyCode::Char('/'), KeyModifiers::NONE));
        a.on_key(k(KeyCode::Char('n'), KeyModifiers::NONE));
        assert!(!a.st.editor.find.open, "Insert 里不该开查找");
        assert_eq!(a.st.editor.edit.text(), "/nab\n", "两个键都该落成字符");
    });
}
