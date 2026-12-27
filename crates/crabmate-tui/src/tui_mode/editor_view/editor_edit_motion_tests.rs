//! [`editor_edit_motion`](super::editor_edit) 与计数 / 行寄存器那几条的单测：
//! `w` `b` `e` `^` `f<c>` `t<c>`、数字前缀（`3l` / `2x` / `2dd` / `3G` / `2gg`）、`yy` / `p` / `P`。
//!
//! 单独成文件与 `editor_edit_keys_tests.rs` 同一个理由：挤进别的测试文件会把那一段
//! 并成一只贴着 200 nloc 上限的「函数」，lizard 读数就红了。

use super::*;

fn opened(text: &str) -> EditorState {
    let mut ed = EditorState::default();
    ed.open_file("a.rs", 0);
    ed.accept(text);
    assert!(ed.begin_edit().is_ok());
    ed
}

/// 敲一串字符键（进的是 Normal 模式的分派：`yy` 就是两个 `y`）。
fn typed(ed: &mut EditorState, text: &str) {
    for ch in text.chars() {
        let _ = ed.apply_vim_key(&KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
}

/// `w` `b` `e`：词步走对；跨行 `w` 落下一行行首、`b` 落上一行最后一格。
#[test]
fn word_motions_walk_words_and_wrap_lines() {
    let mut ed = opened("foo bar\n\nbaz qux\n");
    typed(&mut ed, "w");
    assert_eq!((ed.edit.row, ed.edit.col), (0, 4), "w 到下一个词首");
    typed(&mut ed, "w");
    assert_eq!((ed.edit.row, ed.edit.col), (1, 0), "行尾的 w 落下一行行首");
    typed(&mut ed, "w");
    assert_eq!((ed.edit.row, ed.edit.col), (2, 0));
    typed(&mut ed, "e");
    assert_eq!((ed.edit.row, ed.edit.col), (2, 2), "e 到词尾");
    typed(&mut ed, "b");
    assert_eq!((ed.edit.row, ed.edit.col), (2, 0), "b 回词首");
    typed(&mut ed, "b");
    assert_eq!(
        (ed.edit.row, ed.edit.col),
        (1, 0),
        "行首的 b 落上一行最后一格"
    );
}

/// 数字前缀：`3l` / `2x` / `2dd` / `3G` / `2gg`；没计数时 `0` 仍是行首。
#[test]
fn count_prefix_repeats_motions_and_edits() {
    let mut ed = opened("abcdef\nghijkl\nmnopqr\n");
    typed(&mut ed, "3l");
    assert_eq!(ed.edit.col, 3, "3l 右移三格");
    typed(&mut ed, "2x");
    assert_eq!(ed.edit.raw[0], "abcf", "2x 删两个字符");
    typed(&mut ed, "0");
    assert_eq!(ed.edit.col, 0, "没计数时 0 是行首");
    typed(&mut ed, "20l");
    assert_eq!(ed.edit.col, 3, "20l 夹在该行最后一个字符上");
    // 交回只读视图那套的键（`PgDn`）把敲到一半的计数作废：回来按 `j` 只走一行。
    typed(&mut ed, "2");
    let _ = ed.apply_vim_key(&KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
    typed(&mut ed, "j");
    assert_eq!(ed.edit.row, 1, "交回去的键不该把计数留着");
    typed(&mut ed, "k");
    typed(&mut ed, "2j");
    assert_eq!(ed.edit.row, 2);
    typed(&mut ed, "3G");
    assert_eq!(ed.edit.row, 2, "3G 到第 3 行");
    typed(&mut ed, "2gg");
    assert_eq!((ed.edit.row, ed.edit.col), (1, 0), "2gg 到第 2 行行首");
    typed(&mut ed, "2dd");
    assert_eq!(ed.edit.raw, vec!["abcf"], "2dd 删两行，只剩第一行");
}

/// `yy` 进寄存器、`p` 贴到下方、`u` 撤得回来；`yy` 自身不改文本、不标脏。
#[test]
fn yy_yanks_a_line_and_p_puts_it_around_the_cursor() {
    let mut ed = opened("one\ntwo\nthree\n");
    typed(&mut ed, "yy");
    assert_eq!(ed.edit.raw, vec!["one", "two", "three"], "yy 不改文本");
    assert!(!ed.edit.dirty, "yy 不该标脏");
    typed(&mut ed, "p");
    assert_eq!(
        ed.edit.raw,
        vec!["one", "one", "two", "three"],
        "p 贴到当前行下方"
    );
    assert_eq!(ed.edit.row, 1, "光标落到贴进来的第一行");
    assert!(ed.edit.dirty);
    typed(&mut ed, "u");
    assert_eq!(ed.edit.raw, vec!["one", "two", "three"], "u 撤掉粘贴");

    let mut ed = opened("one\ntwo\n");
    typed(&mut ed, "2yy");
    typed(&mut ed, "P");
    assert_eq!(
        ed.edit.raw,
        vec!["one", "two", "one", "two"],
        "2yy + P：两行贴到当前行上方"
    );
    assert_eq!(ed.edit.row, 0);
}

/// `dd` 删掉的行落在同一个寄存器里：`p` 能把它贴回来。
#[test]
fn dd_fills_the_register_that_p_puts_back() {
    let mut ed = opened("one\ntwo\n");
    typed(&mut ed, "dd");
    assert_eq!(ed.edit.raw, vec!["two"]);
    typed(&mut ed, "p");
    assert_eq!(ed.edit.raw, vec!["two", "one"]);
}

/// `dd` 的护栏：只剩一行就把它清空（文件至少留一行）；本来就空则什么都不做、不标脏。
#[test]
fn dd_keeps_one_line_and_an_empty_buffer_is_not_dirtied() {
    let mut ed = opened("one\n");
    typed(&mut ed, "dd");
    assert_eq!(ed.edit.raw, vec![""], "删光要补一个空行");
    assert!(ed.edit.dirty);

    let mut ed = opened("\n");
    typed(&mut ed, "dd");
    assert_eq!(ed.edit.raw, vec![""]);
    assert!(!ed.edit.dirty, "空行上 dd 没有改动可标脏");
}

/// 计数也作用在 `X` 上（`2X` 删光标前两个字符，到行首就停）。
#[test]
fn count_works_on_backward_delete_too() {
    let mut ed = opened("abcdef\n");
    typed(&mut ed, "5l");
    typed(&mut ed, "2X");
    assert_eq!(ed.edit.raw[0], "abcf", "2X 删掉光标前两个字符");
    assert_eq!(ed.edit.col, 3);
    typed(&mut ed, "9X");
    assert_eq!(ed.edit.raw[0], "f", "9X 删到行首就停");
    assert_eq!(ed.edit.col, 0);
}

/// 寄存器空着按 `p`：只留一句提示，不改文本、不标脏。
#[test]
fn p_without_a_register_only_explains() {
    let mut ed = opened("abc\n");
    typed(&mut ed, "p");
    assert_eq!(ed.edit.raw, vec!["abc"]);
    assert!(!ed.edit.dirty);
    let note = ed.edit.note.clone().unwrap_or_default();
    assert!(note.contains("寄存器"), "要说出为什么：{note}");
}

/// `f<c>` / `t<c>`：落到行内下一个目标 / 它的前一格，计数取第 n 个；找不到就不动。
#[test]
fn f_and_t_jump_within_the_line() {
    let mut ed = opened("abcabc\n");
    typed(&mut ed, "fc");
    assert_eq!(ed.edit.col, 2);
    typed(&mut ed, "fc");
    assert_eq!(ed.edit.col, 5, "再按一次到下一个 c");
    typed(&mut ed, "0");
    typed(&mut ed, "tb");
    assert_eq!(ed.edit.col, 0, "t 停在目标前一格（目标就在下一格 = 不动）");
    typed(&mut ed, "2fb");
    assert_eq!(ed.edit.col, 4, "2fb 到第二个 b");
    typed(&mut ed, "fz");
    assert_eq!(ed.edit.col, 4, "找不到就不动");
}

/// `^` 到行首第一个非空白字符（`0` 仍回行首、`$` 仍在最后一个字符上）。
#[test]
fn caret_jumps_to_the_first_non_blank() {
    let mut ed = opened("    ab\n");
    typed(&mut ed, "^");
    assert_eq!(ed.edit.col, 4);
    typed(&mut ed, "$");
    assert_eq!(ed.edit.col, 5);
    typed(&mut ed, "0");
    assert_eq!(ed.edit.col, 0);
}

/// 外壳层最小夹具（与 `editor_edit_keys_tests.rs` 同款）：只读态的 `nav` 光标要经
/// `LaneApp::editor_nav_key` 才走得到，单测 `EditorState` 测不出来。
fn app(f: impl FnOnce(&mut crate::tui_mode::LaneApp<'_>)) {
    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};
    let client = test_client();
    let mut prefs = test_prefs();
    let (tx, rx) = std::sync::mpsc::channel();
    let (job_tx, _job_rx) = std::sync::mpsc::channel();
    let mut app = test_app(&client, &mut prefs, rx, tx, job_tx);
    f(&mut app);
}

fn k(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// 只读态的 `w` `b` `e` `^` 只挪 `nav` 光标，**不进**编辑态（与 `h` `j` `k` `l` 同一路）。
#[test]
fn read_only_word_motions_do_not_enter_edit() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("foo bar\n   baz\n", 100);
        a.on_key(k(KeyCode::Char('w')));
        assert_eq!(
            a.st.editor.nav,
            Some((0, 4)),
            "w 到下一个词首：{:?}",
            a.st.editor.nav
        );
        assert!(!a.st.editor.editing(), "词移动不该进编辑态");
        a.on_key(k(KeyCode::Char('e')));
        assert_eq!(a.st.editor.nav, Some((0, 6)), "e 到词尾");
        a.on_key(k(KeyCode::Char('b')));
        assert_eq!(a.st.editor.nav, Some((0, 4)), "b 回词首");
        a.on_key(k(KeyCode::Char('j')));
        a.on_key(k(KeyCode::Char('^')));
        assert_eq!(a.st.editor.nav, Some((1, 3)), "^ 到行首第一个非空白");
        assert!(!a.st.editor.editing(), "`^` 也不该进编辑态");
    });
}

/// 只读态按 `y` / `p` 直进编辑（`y` 要 Normal 上下文记第二个 `y`，`p` 贴寄存器）。
#[test]
fn y_and_p_enter_edit_and_do_the_register_work() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("one\ntwo\n", 100);
        a.on_key(k(KeyCode::Char('y')));
        assert!(a.st.editor.editing(), "`y` 该直进编辑");
        a.on_key(k(KeyCode::Char('y')));
        a.on_key(k(KeyCode::Char('p')));
        assert_eq!(
            a.st.editor.edit.text(),
            "one\none\ntwo\n",
            "`yy` + `p` 把这一行贴到当前行下方"
        );
    });
}
