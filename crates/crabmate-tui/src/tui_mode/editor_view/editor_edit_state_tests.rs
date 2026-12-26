//! [`editor_edit`](super) 的 `EditorState` 侧单测：单独成文件只为压 lizard 的 nloc 读数 ——
//! 挤在 `editor_edit.rs` 里时它会把这几个用例并成一只两百多行的「函数」。

use super::*;

/// `begin_edit` 的三道门：没开文件 / 已截断都拒绝；进了编辑就是 Normal 且切源码。
#[test]
fn begin_edit_refuses_without_a_file_and_on_truncated_input() {
    let mut ed = EditorState::default();
    assert!(ed.begin_edit().is_err(), "没开文件不能编辑");
    ed.open_file("a.md", 0);
    ed.accept_limited("one\ntwo\n", 1);
    assert!(ed.truncated);
    assert!(
        ed.begin_edit().is_err(),
        "截断的文件不能编辑（保存会把文件截短）"
    );
    ed.accept("one\ntwo\n");
    assert!(ed.begin_edit().is_ok());
    assert_eq!(ed.edit.mode, VimMode::Normal);
    assert_eq!(
        ed.mode,
        EditorMode::Source,
        "md 预览没有可编辑的行模型，进编辑切源码"
    );
}

/// 保存回包：成功清脏标并留「已保存」；换了文件之后的回包不认。
#[test]
fn a_save_reply_clears_dirty_only_for_the_same_file() {
    let mut ed = EditorState::default();
    ed.open_file("a.rs", 0);
    ed.accept("ab\n");
    assert!(ed.begin_edit().is_ok());
    let _ = ed.apply_vim_key(&KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
    assert!(ed.edit.dirty);
    ed.on_editor_saved("other.rs", Ok(()), false);
    assert!(ed.edit.dirty, "别的文件的回包不该清这份的脏标");
    ed.on_editor_saved("a.rs", Ok(()), false);
    assert!(!ed.edit.dirty);
    assert_eq!(ed.edit.text(), "b\n");
    ed.on_editor_saved("a.rs", Err("too large".to_string()), false);
    assert!(
        ed.edit.note.unwrap_or_default().contains("too large"),
        "保存失败要把 serve 的话显示出来"
    );
}

/// 改完之后 `EditorState::lines`（渲染用）跟着重建、缓存作废。
#[test]
fn edits_rebuild_the_render_lines_and_invalidate_caches() {
    let mut ed = EditorState::default();
    ed.open_file("a.rs", 0);
    ed.accept("\tx\n");
    assert!(ed.begin_edit().is_ok());
    let before = ed.text_rev;
    let _ = ed.apply_vim_key(&KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    let _ = ed.apply_vim_key(&KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::NONE));
    assert_eq!(ed.lines[0], "Y    x", "tab 在渲染行里仍展开成 4 空格");
    assert_eq!(ed.edit.text(), "Y\tx\n", "保存载荷里 tab 没被展开");
    assert_ne!(ed.text_rev, before);
}

/// 外壳层最小夹具（与 `editor_view/tests.rs` 同款）：这两条考的是**按键归属**，
/// 只测 `EditorState` 测不到「键到底有没有落进 composer」。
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

/// 编辑器视图**独占键盘**：只读视图下敲字符也不再进 composer（那一格已经不画了）。
#[test]
fn the_editor_view_swallows_characters_instead_of_the_composer() {
    app(|a| {
        a.st.editor.open = true;
        a.on_key(k(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(a.st.input_snapshot(), "", "文件视图里敲的字符不该落进草稿");
    });
}

/// `Esc` 回聊天不再被「草稿非空」挡住 —— 视图里没有输入框可清，它只能是**返回**。
#[test]
fn esc_leaves_the_editor_view_even_with_a_draft() {
    app(|a| {
        a.st.insert_char('d');
        a.st.editor.open = true;
        a.on_key(k(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!a.st.editor.open, "Esc 该把视图关掉");
        assert!(
            a.st.input_snapshot().contains('d'),
            "草稿不该被 Esc 吃掉：{:?}",
            a.st.input_snapshot()
        );
    });
}

/// 只读态底部常驻 `-- 只读 --`；按 `i` **直接进编辑并落到 Insert**（不必先 `/editor --edit`）。
#[test]
fn the_read_only_footer_names_the_state_and_i_enters_edit() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("fn main() {}\n", 100);
        let footer = |a: &mut LaneApp<'_>| {
            crate::tui_mode::editor_view::hint_line(&a.st.editor, 80, &a.st.palette)
                .spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        let before = footer(a);
        assert!(before.contains("-- 只读 --"), "只读态要写出状态：{before}");

        a.on_key(k(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(a.st.editor.editing(), "只读态按 i 该进编辑态");
        let after = footer(a);
        assert!(
            after.contains("-- INSERT --"),
            "底部该切成编辑读数：{after}"
        );
    });
}

/// 进编辑的那几道门照样拦：**已截断**的文件按 `i` 不许进（保存会把文件截短），
/// 拒绝原因写进底部读数，而不是静默什么都不做。
#[test]
fn a_truncated_file_keeps_i_out_of_edit_and_says_why() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("one\ntwo\n", 1);
        assert!(a.st.editor.truncated);
        a.on_key(k(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(!a.st.editor.editing(), "截断的文件不该进编辑态");
        let note = a.st.editor.edit.note.clone().unwrap_or_default();
        assert!(note.contains("截断"), "要说出为什么：{note}");
    });
}

/// 只读态按 `x` / `dd` 也直进编辑（不是只有进 Insert 那几个键）：进门之后**真的删**。
#[test]
fn x_and_dd_enter_edit_and_do_the_deletion() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("let x = 1;\nlet y = 2;\n", 100);
        a.on_key(k(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(a.st.editor.editing(), "`x` 该直进编辑");
        assert_eq!(
            a.st.editor.edit.text(),
            "et x = 1;\nlet y = 2;\n",
            "`x` 进门后要真的删掉光标处那个字符"
        );
        a.on_key(k(KeyCode::Char('d'), KeyModifiers::NONE));
        a.on_key(k(KeyCode::Char('d'), KeyModifiers::NONE));
        assert_eq!(a.st.editor.edit.text(), "let y = 2;\n", "`dd` 删整行");
    });
}

/// 纯移动（`j` / `G`）不该把人送进编辑态：只读那边自己滚。
#[test]
fn plain_motion_keys_stay_out_of_edit_mode() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("one\ntwo\n", 100);
        a.on_key(k(KeyCode::Char('j'), KeyModifiers::NONE));
        assert!(!a.st.editor.editing(), "`j` 在只读态不是进编辑的键");
    });
}

/// 普通模式新收的一批改键：`X` `s` `S` `D` `C` `~` `J` `r<c>`。
///
/// 一条一条按「进编辑 → 按那个键 → 看原文」的方式钉死：它们都是**改**键，错了就是改错原文。
#[test]
fn normal_mode_gains_x_s_d_c_tilde_join_and_replace() {
    let opened = || {
        let mut ed = EditorState::default();
        ed.open_file("a.rs", 0);
        ed.accept("abc\ndef\ngh\n");
        assert!(ed.begin_edit().is_ok());
        ed
    };
    let at = |ed: &mut EditorState, c: char| {
        let _ = ed.apply_vim_key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    };

    // `X`：行首不动，第二列删掉前一个字符。
    let mut ed = opened();
    at(&mut ed, 'X');
    assert_eq!(ed.edit.text(), "abc\ndef\ngh\n", "行首按 X 不该动");
    at(&mut ed, 'l');
    at(&mut ed, 'X');
    assert_eq!(ed.edit.text(), "bc\ndef\ngh\n", "X 删光标前那个字符");

    // `D`：删到行尾。
    let mut ed = opened();
    at(&mut ed, 'l');
    at(&mut ed, 'D');
    assert_eq!(ed.edit.text(), "a\ndef\ngh\n");

    // `C`：删到行尾并进 Insert。
    let mut ed = opened();
    at(&mut ed, 'l');
    at(&mut ed, 'C');
    at(&mut ed, 'Z');
    assert_eq!(ed.edit.text(), "aZ\ndef\ngh\n");

    // `s`：删光标处那个字符并进 Insert。
    let mut ed = opened();
    at(&mut ed, 's');
    at(&mut ed, 'Z');
    assert_eq!(ed.edit.text(), "Zbc\ndef\ngh\n");

    // `S`：清空整行并进 Insert。
    let mut ed = opened();
    at(&mut ed, 'S');
    at(&mut ed, 'h');
    at(&mut ed, 'i');
    assert_eq!(ed.edit.text(), "hi\ndef\ngh\n");

    // `~`：切大小写（并把光标右移一格）。
    let mut ed = opened();
    at(&mut ed, '~');
    assert_eq!(ed.edit.text(), "Abc\ndef\ngh\n");

    // `J`：把下一行接上来（不插空格）。
    let mut ed = opened();
    at(&mut ed, 'J');
    assert_eq!(ed.edit.text(), "abcdef\ngh\n");

    // `r<c>`：换掉光标处那个字符，光标不动。
    let mut ed = opened();
    at(&mut ed, 'r');
    at(&mut ed, 'Z');
    at(&mut ed, 'l');
    assert_eq!(ed.edit.text(), "Zbc\ndef\ngh\n", "r 只换一个、光标不挪");
}

/// Normal 里的 `Esc` 回只读（走 `:q` 那条路）；有未保存改动时被拦下并给提示。
#[test]
fn esc_in_normal_leaves_edit_and_dirty_still_blocks_it() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("ab\n", 100);
        a.on_key(k(KeyCode::Char('i'), KeyModifiers::NONE)); // 只读 → Insert
        assert!(a.st.editor.editing());
        a.on_key(k(KeyCode::Esc, KeyModifiers::NONE)); // Insert → Normal
        assert!(a.st.editor.editing(), "Insert 的 Esc 只回 Normal");
        a.on_key(k(KeyCode::Esc, KeyModifiers::NONE)); // Normal → 只读
        assert!(!a.st.editor.editing(), "Normal 的 Esc 该退出编辑");

        a.on_key(k(KeyCode::Char('i'), KeyModifiers::NONE));
        a.on_key(k(KeyCode::Char('z'), KeyModifiers::NONE)); // 改一个字符 → 脏
        a.on_key(k(KeyCode::Esc, KeyModifiers::NONE));
        a.on_key(k(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.st.editor.editing(), "有未保存改动时 Esc 不该退出");
        let note = a.st.editor.edit.note.clone().unwrap_or_default();
        assert!(note.contains("未保存"), "要说出为什么：{note}");
    });
}

/// 只读态按 `:` 进编辑态并开着命令行：紧接着敲 `q` + Enter 就退出编辑（`q!` 同）。
#[test]
fn colon_in_the_read_only_view_opens_the_cmdline() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("ab\n", 100);
        a.on_key(k(KeyCode::Char(':'), KeyModifiers::NONE));
        assert!(a.st.editor.editing(), "`:` 该进编辑态（命令行开着）");
        assert!(a.st.editor.edit_status().unwrap_or_default().contains(':'));
        a.on_key(k(KeyCode::Char('q'), KeyModifiers::NONE));
        a.on_key(k(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!a.st.editor.editing(), ":q 该回到只读");
    });
}
