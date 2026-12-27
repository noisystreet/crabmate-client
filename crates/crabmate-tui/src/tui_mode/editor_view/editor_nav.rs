//! 只读视图的 **vim 光标**：`h` `j` `k` `l` `w` `b` `e` `^` `0` `$` `G` `gg` 只动「看哪儿」，
//! **不进**编辑态。
//!
//! 与 [`super::editor_edit`] 的分工：那边是「改文件」的一套（`edit.row/col` 只在编辑态有意义，
//! 还得有一份 `raw` 原文）；这里只记一个 `(行, 字符列)` 下标，渲染时画成反色那一格 ——
//! 让人在**只读**的源码视图里也能像 vim 那样挪光标，而 `dirty` / `raw` / 保存一概不碰。
//! md 预览不接（那一列是折行后的物理行，与源码行号不是一回事）。

use crossterm::event::{KeyCode, KeyEvent};
use unicode_width::UnicodeWidthChar;

use super::super::LaneApp;
use super::EditorState;
use super::editor_edit::editor_edit_motion::{WordStep, first_non_blank, word_step};

impl LaneApp<'_> {
    /// 只读态的 vim 光标键（返回 `true` = 已消费）。编辑态的键归 `editor_edit` 内核，不走这里。
    pub(crate) fn editor_nav_key(&mut self, key: &KeyEvent) -> bool {
        let ed = &mut self.st.editor;
        if ed.lines.is_empty() || ed.mode != super::EditorMode::Source {
            return false;
        }
        // `gg` 的半个命令：上一键是 `g`、这一键还是 `g` 才跳顶（别的键一来就作废）。
        let was_g = std::mem::take(&mut ed.nav_g);
        let last = ed.lines.len() - 1;
        // 还没动过光标时从「当前视口顶部」起算：第一下 `j` 不会把人从第 500 行弹回开头。
        let (mut row, mut col) = ed.nav.unwrap_or((ed.scroll.min(last), 0));
        match key.code {
            KeyCode::Char('g') if was_g => (row, col) = (0, 0),
            KeyCode::Char('g') => {
                ed.nav_g = true;
                return true;
            }
            KeyCode::Char('G') => (row, col) = (last, 0),
            KeyCode::Char('j') => row = (row + 1).min(last),
            KeyCode::Char('k') => row = row.saturating_sub(1),
            KeyCode::Char('h') => col = col.saturating_sub(1),
            KeyCode::Char('l') => col += 1,
            KeyCode::Char('0') => col = 0,
            KeyCode::Char('$') => col = usize::MAX,
            // `^` `w` `b` `e` 与编辑态同一份词移动（`editor_edit_motion`）：只挪光标，不进编辑态。
            // 只读态不接数字前缀与 `f` / `t`（它们要计数 / 半个命令的状态，那是编辑内核那一份）。
            KeyCode::Char('^') => col = first_non_blank(&ed.lines, row),
            KeyCode::Char('w') => (row, col) = word_step(&ed.lines, row, col, 1, WordStep::Forward),
            KeyCode::Char('b') => (row, col) = word_step(&ed.lines, row, col, 1, WordStep::Back),
            KeyCode::Char('e') => (row, col) = word_step(&ed.lines, row, col, 1, WordStep::End),
            _ => return false,
        }
        // 列夹回这一行的范围内（vim 普通模式的站位：最后一个字符上；空行是 0）。
        let len = ed.lines.get(row).map_or(0, |l| l.chars().count());
        ed.nav = Some((row, col.min(len.saturating_sub(1))));
        let visible = self.st.page_rows.max(1);
        let row = ed.nav.map_or(0, |(r, _)| r);
        ed.reveal_row(row, visible);
        true
    }
}

/// 这一帧要画光标的那一格 `(行, 显示列)`：编辑态用 `edit` 那套（按原文算 tab 宽度），
/// 只读态用 `nav`（`lines` 已经展开过 tab，只需补上宽字符的宽度）。
pub(super) fn cursor_cell(ed: &EditorState, gutter: usize) -> Option<(usize, usize)> {
    if ed.edit.active {
        return Some((ed.edit.row, gutter + 3 + ed.edit.display_col()));
    }
    ed.nav
        .map(|(r, c)| (r, gutter + 3 + nav_display_col(&ed.lines, r, c)))
}

/// 只读光标在那一行里的**显示**列：`lines[row][..col]` 的字符宽度之和（宽字符占 2 列）。
fn nav_display_col(lines: &[String], row: usize, col: usize) -> usize {
    lines.get(row).map_or(0, |l| {
        l.chars()
            .take(col)
            .map(|c| UnicodeWidthChar::width(c).unwrap_or(0))
            .sum()
    })
}
