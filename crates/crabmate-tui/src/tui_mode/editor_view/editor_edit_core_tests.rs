//! [`editor_edit`](super) 的内核单测（原先挤在 `editor_edit.rs` 里的 `mod tests`）。
//!
//! 搬出来只为给 `editor_edit.rs` 腾行数：那个文件贴着 920 行/文件门禁，而普通模式还要
//! 长出词移动 / 计数 / 寄存器的分派 —— 测试与实现混在一个文件里，加一个键就得从别处抠两行。

use super::*;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn press(ed: &mut EditorEdit, code: KeyCode) {
    let _ = ed.handle(&key(code));
}

fn typed(ed: &mut EditorEdit, text: &str) {
    for ch in text.chars() {
        press(ed, KeyCode::Char(ch));
    }
}

fn loaded(text: &str) -> EditorEdit {
    let mut ed = EditorEdit::default();
    ed.load(text, FILE_VIEW_MAX_LINES);
    ed.active = true;
    ed
}

/// `i` 进 Insert 敲字；`Esc` 回 Normal；文本与光标都对。
#[test]
fn insert_mode_types_and_esc_returns_to_normal() {
    let mut ed = loaded("alpha\nbeta\n");
    press(&mut ed, KeyCode::Char('i'));
    typed(&mut ed, "XY");
    assert_eq!(ed.mode, VimMode::Insert);
    assert_eq!(ed.raw[0], "XYalpha");
    press(&mut ed, KeyCode::Esc);
    assert_eq!(ed.mode, VimMode::Normal);
    assert_eq!(ed.col, 1, "Esc 后光标左移一格（vim 语义）");
    assert!(ed.dirty);
}

/// `a` 在光标**后**开插；`A` 到行尾。
#[test]
fn a_and_upper_a_append() {
    let mut ed = loaded("ab");
    press(&mut ed, KeyCode::Char('a'));
    typed(&mut ed, "Z");
    assert_eq!(ed.raw[0], "aZb");
    press(&mut ed, KeyCode::Esc);
    press(&mut ed, KeyCode::Char('A'));
    typed(&mut ed, "!");
    assert_eq!(ed.raw[0], "aZb!");
}

/// `x` 删当前字符、`dd` 删整行、`o` / `O` 开新行并进 Insert。
#[test]
fn x_dd_o_and_upper_o_edit_lines() {
    let mut ed = loaded("one\ntwo\nthree");
    press(&mut ed, KeyCode::Char('x'));
    assert_eq!(ed.raw[0], "ne");
    press(&mut ed, KeyCode::Char('d'));
    press(&mut ed, KeyCode::Char('d'));
    assert_eq!(
        ed.raw,
        vec!["two", "three"],
        "dd 删掉当前行，光标落到下一行行首"
    );
    press(&mut ed, KeyCode::Char('o'));
    typed(&mut ed, "new");
    assert_eq!(ed.raw, vec!["two", "new", "three"]);
    press(&mut ed, KeyCode::Esc);
    press(&mut ed, KeyCode::Char('O'));
    assert_eq!(ed.raw[1], "", "O 在当前行上方开一行");
    assert_eq!(ed.mode, VimMode::Insert);
}

/// 移动键：`j` / `k` / `0` / `$` / `G` / `gg`，以及 Normal 下不越过行尾。
#[test]
fn motions_clamp_to_the_line() {
    let mut ed = loaded("ab\ncdef\nghi");
    press(&mut ed, KeyCode::Char('$'));
    assert_eq!(ed.col, 1, "Normal 的光标停在该行最后一个字符上");
    press(&mut ed, KeyCode::Char('j'));
    press(&mut ed, KeyCode::Char('$'));
    assert_eq!((ed.row, ed.col), (1, 3));
    press(&mut ed, KeyCode::Char('g'));
    press(&mut ed, KeyCode::Char('g'));
    assert_eq!((ed.row, ed.col), (0, 0));
    press(&mut ed, KeyCode::Char('G'));
    assert_eq!(ed.row, 2);
    press(&mut ed, KeyCode::Char('0'));
    assert_eq!(ed.col, 0);
}

/// Insert 下 `Enter` 断行、`Backspace` 跨行合并、`Delete` 向后删。
#[test]
fn enter_splits_and_backspace_joins_lines() {
    let mut ed = loaded("ab");
    press(&mut ed, KeyCode::Char('A'));
    press(&mut ed, KeyCode::Enter);
    typed(&mut ed, "cd");
    assert_eq!(ed.raw, vec!["ab", "cd"]);
    press(&mut ed, KeyCode::Home);
    press(&mut ed, KeyCode::Backspace);
    assert_eq!(ed.raw, vec!["abcd"], "行首 Backspace 合并到上一行行尾");
    press(&mut ed, KeyCode::End);
    press(&mut ed, KeyCode::Left);
    press(&mut ed, KeyCode::Delete);
    assert_eq!(ed.raw[0], "abc");
}

/// `:w` / `:q` / `:q!` / `:wq` 分别是哪一路动作；未知命令写进 note 而不是静默。
#[test]
fn colon_commands_map_to_outcomes() {
    let mut ed = loaded("x");
    press(&mut ed, KeyCode::Char(':'));
    typed(&mut ed, "w");
    let (out, _) = ed.handle(&key(KeyCode::Enter));
    assert_eq!(out, VimOutcome::Save);
    press(&mut ed, KeyCode::Char(':'));
    typed(&mut ed, "q!");
    let (out, _) = ed.handle(&key(KeyCode::Enter));
    assert_eq!(out, VimOutcome::QuitForce);
    press(&mut ed, KeyCode::Char(':'));
    typed(&mut ed, "zz");
    let (out, _) = ed.handle(&key(KeyCode::Enter));
    assert_eq!(out, VimOutcome::None);
    assert!(ed.note.unwrap_or_default().contains("未知命令"));
}

/// `Ctrl+S` 是 Save；其它 Ctrl 组合与滚动键 `Ignore`（交回只读视图那套）。
#[test]
fn ctrl_s_saves_and_other_keys_are_ignored() {
    let mut ed = loaded("x");
    let (out, _) = ed.handle(&KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    assert_eq!(out, VimOutcome::Save);
    let (out, _) = ed.handle(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert_eq!(out, VimOutcome::Ignore);
    let (out, _) = ed.handle(&key(KeyCode::PageDown));
    assert_eq!(out, VimOutcome::Ignore);
}

/// 保存载荷：tab 不被展开、CRLF 与末尾换行照原样拼回去。
#[test]
fn text_round_trips_tabs_crlf_and_trailing_newline() {
    let mut ed = EditorEdit::default();
    ed.load("a\tb\r\nc\r\n", FILE_VIEW_MAX_LINES);
    assert_eq!(ed.text(), "a\tb\r\nc\r\n");
    ed.active = true;
    press(&mut ed, KeyCode::Char('x'));
    assert_eq!(
        ed.text(),
        "\tb\r\nc\r\n",
        "编辑改的是原文行（没把 tab 变 4 空格）"
    );
    let mut lf = EditorEdit::default();
    lf.load("a\nb", FILE_VIEW_MAX_LINES);
    assert_eq!(lf.text(), "a\nb", "原来没有末尾换行，就别补一个");
}

/// 空文件也能进编辑（`raw` 留一行占位）；`load` 之后脏标是干净的。
#[test]
fn an_empty_file_still_has_a_line_to_edit() {
    let mut ed = EditorEdit::default();
    ed.load("", FILE_VIEW_MAX_LINES);
    assert_eq!(ed.raw, vec![""]);
    ed.active = true;
    press(&mut ed, KeyCode::Char('i'));
    typed(&mut ed, "hi");
    assert_eq!(ed.raw[0], "hi");
    assert!(ed.dirty);
}

/// 光标显示列：tab 按 4 列换算（渲染要把光标画在展开后的那一列上）。
#[test]
fn display_col_expands_tabs() {
    let mut ed = EditorEdit::default();
    ed.load("\tx", FILE_VIEW_MAX_LINES);
    ed.col = 1;
    assert_eq!(ed.display_col(), 4);
}

/// `with_cursor` 把指定显示列那一格染反色；行尾（越界）补一个反色空格。
#[test]
fn with_cursor_marks_exactly_one_cell() {
    let line = vec![Span::raw("ab".to_string()), Span::raw("cd".to_string())];
    let marked = with_cursor(line.clone(), 2);
    let text: String = marked.iter().map(|s| s.content.to_string()).collect();
    assert_eq!(text, "abcd");
    assert_eq!(
        marked
            .iter()
            .filter(|s| s.style.add_modifier.contains(Modifier::REVERSED))
            .map(|s| s.content.to_string())
            .collect::<Vec<_>>(),
        vec!["c".to_string()]
    );
    let tail = with_cursor(line, 9);
    assert_eq!(tail.last().unwrap().content.to_string(), " ");
}
