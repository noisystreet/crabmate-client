//! [`editor_edit`](super) 的**插入模式**那一半：`Insert` 的按键 + 断行 / 退格。
//!
//! 拆出来只为压 `editor_edit.rs` 的 920 行/文件门禁（那个文件贴着上限，普通模式那边
//! 还要长出词移动 / 计数 / 寄存器的分派）。口径与内核一致：改的是 `raw`（原文行），
//! 光标停在 `(row, col)` 的**字符**下标上；越界仍由 `handle` 末尾的 `clamp` 统一收。

use crossterm::event::{KeyCode, KeyEvent};

use super::{EditorEdit, VimMode};

impl EditorEdit {
    /// Insert 模式的一键。
    pub(super) fn insert_key(&mut self, key: &KeyEvent) -> bool {
        match key.code {
            KeyCode::Esc => {
                // 回 Normal：与 vim 一致，光标左移一格（`a` 进的 Insert 才落回原处）。
                self.mode = VimMode::Normal;
                self.col = self.col.saturating_sub(1);
                false
            }
            KeyCode::Char(c) => {
                self.insert_char(c);
                true
            }
            KeyCode::Enter => {
                self.split_line();
                true
            }
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete_chars(1),
            KeyCode::Left => {
                self.col = self.col.saturating_sub(1);
                false
            }
            KeyCode::Right => {
                self.col += 1;
                false
            }
            KeyCode::Up => {
                self.row = self.row.saturating_sub(1);
                false
            }
            KeyCode::Down => {
                self.row += 1;
                false
            }
            KeyCode::Home => {
                self.col = 0;
                false
            }
            KeyCode::End => {
                self.col = usize::MAX;
                false
            }
            _ => false,
        }
    }

    fn insert_char(&mut self, c: char) {
        let at = super::col_byte(&self.raw[self.row], self.col);
        self.raw[self.row].insert(at, c);
        self.col += 1;
    }

    /// `Enter`：在光标处断行（光标落到新行行首）。
    fn split_line(&mut self) {
        let line = &mut self.raw[self.row];
        let at = line
            .char_indices()
            .nth(self.col)
            .map_or(line.len(), |(i, _)| i);
        let tail = line.split_off(at);
        self.raw.insert(self.row + 1, tail);
        self.row += 1;
        self.col = 0;
    }

    fn backspace(&mut self) -> bool {
        if self.col > 0 {
            let row = self.row;
            let at = super::col_byte(&self.raw[row], self.col - 1);
            self.raw[row].remove(at);
            self.col -= 1;
            return true;
        }
        if self.row == 0 {
            return false;
        }
        let cur = self.raw.remove(self.row);
        self.row -= 1;
        self.col = self.raw[self.row].chars().count();
        self.raw[self.row].push_str(&cur);
        true
    }
}
