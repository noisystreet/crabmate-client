//! [`editor_edit`](super) 的**普通模式改键**那一半：`X` `s` `S` `D` `C` `~` `J` `r<c>`。
//!
//! 拆出来只为压 `editor_edit.rs` 的 920 行/文件门禁（那几个键各自一个 `fn` + 注释）。
//! 口径与内核一致：改的是 `raw`（原文行），光标停在 `(row, col)` 的**字符**下标上。
//! 这里的 `fn` 都是 `EditorEdit` 的方法，靠「子模块能看父模块的私有字段」直接改 `raw`。

use super::EditorEdit;
use super::col_byte;

impl EditorEdit {
    /// `X`：删光标**前**一个字符（行首什么都不做）。
    pub(super) fn delete_backward(&mut self) -> bool {
        if self.col == 0 {
            return false;
        }
        let row = self.row;
        let at = col_byte(&self.raw[row], self.col - 1);
        self.raw[row].remove(at);
        self.col -= 1;
        true
    }

    /// `D` / `C`：删掉光标处到行尾那一段。
    pub(super) fn delete_to_eol(&mut self) -> bool {
        let row = self.row;
        let at = col_byte(&self.raw[row], self.col);
        if at >= self.raw[row].len() {
            return false;
        }
        self.raw[row].truncate(at);
        true
    }

    /// `S`：清空当前行（行本身留着）。空行返回 `false`（没有改动可标脏）。
    pub(super) fn clear_line(&mut self) -> bool {
        if self.raw[self.row].is_empty() {
            return false;
        }
        self.raw[self.row].clear();
        self.col = 0;
        true
    }

    /// `~`：光标处那个字符切大小写，然后右移一格（vim 的行为）。
    pub(super) fn toggle_case(&mut self) -> bool {
        let mut chars: Vec<char> = self.raw[self.row].chars().collect();
        let Some(c) = chars.get_mut(self.col) else {
            return false;
        };
        let flipped = if c.is_uppercase() {
            c.to_lowercase().next()
        } else {
            c.to_uppercase().next()
        };
        if let Some(f) = flipped {
            *c = f;
        }
        self.raw[self.row] = chars.into_iter().collect();
        self.col += 1;
        true
    }

    /// `J`：把下一行接到当前行后面。**不插空格**（与 [`Self::join`] 的保存口径一致）。
    pub(super) fn join_next_line(&mut self) -> bool {
        if self.row + 1 >= self.raw.len() {
            return false;
        }
        let next = self.raw.remove(self.row + 1);
        self.raw[self.row].push_str(&next);
        true
    }

    /// `r<c>`：把光标处那个字符换成 `<c>`（只换一个，光标不动）。
    pub(super) fn replace_char(&mut self, c: char) -> bool {
        let row = self.row;
        let at = col_byte(&self.raw[row], self.col);
        if at >= self.raw[row].len() {
            return false;
        }
        self.raw[row].remove(at);
        self.raw[row].insert(at, c);
        true
    }
}
