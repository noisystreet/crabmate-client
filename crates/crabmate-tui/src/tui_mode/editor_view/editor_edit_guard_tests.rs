//! [`editor_edit`](super) 里「未保存改动的守卫」那几条单测（issue #844）：
//! 单独成文件只为压 lizard 的 nloc 读数（挤在 `editor_edit_state_tests.rs` 里会把它顶过 200）。

use super::*;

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

/// 有未保存改动时，**关视图 / 重读 / 换文件**三条路都被拦下（issue #844）——
/// 它们原本会直接走 `EditorEdit::load`，静默把改动冲掉。
#[test]
fn dirty_edits_block_close_reload_and_another_file() {
    app(|a| {
        a.st.editor.open_file("src/lib.rs", 0);
        a.st.editor.accept_limited("ab\n", 100);
        a.on_key(k(KeyCode::Char('i'), KeyModifiers::NONE));
        a.on_key(k(KeyCode::Char('z'), KeyModifiers::NONE)); // 改一笔 → 脏
        assert!(a.st.editor.edit.dirty);

        a.editor_close();
        assert!(a.st.editor.open, "脏着不能回聊天视图");
        assert!(a.st.editor.editing(), "拦下来时编辑态也得留着");

        a.open_editor("other.rs");
        assert_eq!(
            a.st.editor.rel.as_deref(),
            Some("src/lib.rs"),
            "脏着不能换文件"
        );

        a.editor_reopen_current(None);
        assert!(a.st.editor.edit.dirty, "脏着不能重读（重读会把改动冲掉）");
        assert_eq!(a.st.editor.edit.text(), "zab\n");
        let note = a.st.editor.edit.note.clone().unwrap_or_default();
        assert!(note.contains("未保存"), "要说出为什么：{note}");
    });
}

/// `:q!` 真的丢弃：缓冲回到基线，渲染行跟着回去，再进编辑不该复活被丢掉的改动。
#[test]
fn quit_bang_discards_the_buffer_back_to_the_baseline() {
    app(|a| {
        a.st.editor.open_file("a.rs", 0);
        a.st.editor.accept_limited("abc\n", 100);
        a.on_key(k(KeyCode::Char('i'), KeyModifiers::NONE));
        a.on_key(k(KeyCode::Char('z'), KeyModifiers::NONE));
        assert!(a.st.editor.edit.dirty);

        a.editor_quit(true);
        assert!(!a.st.editor.editing(), ":q! 退出编辑态");
        assert!(!a.st.editor.edit.dirty, ":q! 之后没有未保存改动了");
        assert_eq!(a.st.editor.edit.text(), "abc\n", "缓冲回到装载时的原文");
        assert_eq!(a.st.editor.lines[0], "abc", "视图也回到基线内容");

        assert!(a.st.editor.begin_edit().is_ok());
        assert_eq!(
            a.st.editor.edit.text(),
            "abc\n",
            "再进编辑不该复活被丢弃的改动"
        );
    });
}
