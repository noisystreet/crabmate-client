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
