//! [`editor_edit`](super) 的**普通模式改键**那一半：`X` `x` `s` `S` `D` `C` `~` `J` `r<c>`
//! 与行寄存器（`dd` / `yy` 写，`p` / `P` 贴），加计数版的删字符 / 删行。
//!
//! 拆出来只为压 `editor_edit.rs` 的 920 行/文件门禁（那几个键各自一个 `fn` + 注释）。
//! 口径与内核一致：改的是 `raw`（原文行），光标停在 `(row, col)` 的**字符**下标上。
//! 这里的 `fn` 都是 `EditorEdit` 的方法，靠「子模块能看父模块的私有字段」直接改 `raw`。

use super::super::EditorState;
use super::EditorEdit;
use super::VimMode;

/// 撤销栈上限：再多也只是把整份原文的旧副本堆在内存里。
pub(in crate::tui_mode::editor_view) const UNDO_MAX: usize = 100;
use super::col_byte;

impl EditorEdit {
    /// `X`：删光标**前** `n` 个字符（到行首就停）。
    pub(super) fn delete_backward(&mut self, n: usize) -> bool {
        if self.col == 0 {
            return false;
        }
        let row = self.row;
        let from_col = self.col.saturating_sub(n.max(1));
        let from = col_byte(&self.raw[row], from_col);
        let to = col_byte(&self.raw[row], self.col);
        self.raw[row].replace_range(from..to, "");
        self.col = from_col;
        true
    }

    /// `x` / `Delete`：删光标处往后 `n` 个字符（到行尾就停）。
    pub(super) fn delete_chars(&mut self, n: usize) -> bool {
        let row = self.row;
        let from = col_byte(&self.raw[row], self.col);
        let to = col_byte(&self.raw[row], self.col + n.max(1));
        if to <= from {
            return false;
        }
        self.raw[row].replace_range(from..to, "");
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

    /// `dd`：删掉当前行起 `n` 行（删掉的那些进寄存器，`p` / `P` 能贴回来）。
    ///
    /// 至少留一行（与 vim 一致）：删光时补一个空行。只有一行且本来就是空的时候
    /// 什么都不做（返回 `false`，不标脏）。
    pub(super) fn delete_lines(&mut self, n: usize) -> bool {
        if self.raw.len() == 1 && self.raw[0].is_empty() {
            return false;
        }
        let end = (self.row + n.max(1)).min(self.raw.len());
        let removed: Vec<String> = self.raw.drain(self.row..end).collect();
        if self.raw.is_empty() {
            self.raw.push(String::new());
        }
        self.reg = Some(removed);
        self.row = self.row.min(self.raw.len() - 1);
        self.col = 0;
        true
    }

    /// `yy`：把当前行起 `n` 行放进无名寄存器（只记事，不改文本）。
    pub(super) fn yank_lines(&mut self, n: usize) {
        let end = (self.row + n.max(1)).min(self.raw.len());
        self.reg = Some(self.raw[self.row..end].to_vec());
        self.note = Some(format!("已复制 {} 行（p 贴到下一行）", end - self.row));
    }

    /// `p` / `P`：把寄存器里的行贴到当前行**下 / 上**方（`n` = 贴 `n` 遍）。
    ///
    /// 寄存器空只留一句提示、不改文本（返回 `false`，不标脏）。光标落到贴进来的第一行行首。
    pub(super) fn paste_lines(&mut self, above: bool, n: usize) -> bool {
        let Some(block) = self.reg.clone() else {
            self.note = Some("寄存器为空（先用 yy 复制一行）".to_string());
            return false;
        };
        let mut insert: Vec<String> = Vec::with_capacity(block.len() * n.max(1));
        for _ in 0..n.max(1) {
            insert.extend(block.iter().cloned());
        }
        let at = if above { self.row } else { self.row + 1 };
        let added = insert.len();
        self.raw.splice(at..at, insert);
        self.row = at.min(self.raw.len() - 1);
        self.col = 0;
        self.note = Some(format!("已贴入 {added} 行"));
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

    /// 一次**真的改动了文本**之后：置脏标并把「改动前」那份推上撤销栈。
    ///
    /// `u` 自己走 [`Self::undo_pop`]（它不该再往栈里推一次），所以先看 `just_undone`。
    pub(super) fn mark_changed(&mut self) {
        if self.just_undone {
            self.just_undone = false;
            return;
        }
        self.dirty = true;
        if self.undo.len() >= UNDO_MAX {
            self.undo.remove(0);
        }
        // `shadow` 换成「改完之后」这份，推上去的是「改之前」那份。
        let before = std::mem::replace(&mut self.shadow, self.raw.clone());
        self.undo.push(before);
    }

    /// `u`：回到上一次改动前的原文（栈空就给一句提示，什么都不动）。
    ///
    /// 脏标按「和装载时那份一样吗」**重算**：撤回到原样之后 `:q` 不该再拦人。
    pub(super) fn undo_pop(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            self.note = Some("没有可撤销的改动".to_string());
            return false;
        };
        self.raw = prev;
        self.shadow = self.raw.clone();
        self.dirty = self.join() != self.baseline;
        self.just_undone = true;
        true
    }

    /// 编辑态里「此刻按的键算普通模式的键」吗：`active` + `Normal` + 没有开着的 `:`
    /// 命令行 + 没有挂着的半个命令（`d` / `y` / `g` / `r` / `f` / `t`）+ 没有敲到一半的
    /// 数字前缀。`/` 与 `n` 靠它决定认不认。
    pub(crate) fn normal_prompt(&self) -> bool {
        self.active
            && self.mode == VimMode::Normal
            && self.cmdline.is_none()
            && self.pending.is_none()
            && self.count.is_none()
    }

    /// `:w` 把载荷发出去**之前**先把它记下来：回包拿它当基线（见 `mark_saved`）。
    pub(crate) fn begin_save(&mut self, payload: String) {
        self.pending_save = Some(payload);
    }

    pub(super) fn mark_saved(&mut self) {
        // 基线取**发出去的那份**（不是此刻的 `raw`）：保存往返期间又改了几笔时，`dirty`
        // 要按「现在的原文 vs 发出去的那份」重算 —— 直接清成 `false` 会把那几笔说成已保存。
        self.baseline = self.pending_save.take().unwrap_or_else(|| self.join());
        self.dirty = self.join() != self.baseline;
    }

    /// 丢弃未保存改动：正文回到上次装载 / 保存时的基线（`:q!`，issue #844）。
    ///
    /// 只把 `active` 置假是不够的：缓冲里那笔没存进去的改动还在，再 `/editor --edit`
    /// 进来它又冒出来了。所以这里按 `baseline` 把 `raw` 重铺一遍（换行风格 / 末尾换行
    /// 仍记在 `crlf` / `trailing_nl` 上，不重新推断）。
    pub(super) fn discard(&mut self) {
        self.raw = self
            .baseline
            .lines()
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
            .collect();
        if self.raw.is_empty() {
            self.raw.push(String::new());
        }
        self.undo.clear();
        self.shadow = self.raw.clone();
        self.just_undone = false;
        self.pending_save = None;
        self.dirty = false;
        self.mode = VimMode::Normal;
        self.row = 0;
        self.col = 0;
        self.pending = None;
        self.count = None;
        self.cmdline = None;
    }
}

impl EditorState {
    /// 保存回包（`POST /workspace/file`）：成功清脏标，失败把 serve 的话放进提示行。
    ///
    /// 只认「当前视图这份文件」：在途期间换了文件，这条回包不属于它。
    pub(crate) fn on_editor_saved(
        &mut self,
        rel: &str,
        result: Result<(), String>,
        quit_after: bool,
    ) {
        if self.rel.as_deref() != Some(rel) {
            return;
        }
        match result {
            Ok(()) => {
                self.edit.mark_saved();
                self.edit.note = Some("已保存".to_string());
                if quit_after {
                    self.end_edit();
                    // `:wq` 之后人已经回到只读视图：`end_edit` 会清 `note`，「已保存」得留下
                    // 一句在底部读数里 —— 不然保存成没成看不出来（只读态本来就只有 `-- 只读 --`）。
                    self.edit.note = Some("已保存".to_string());
                }
            }
            Err(e) => {
                self.edit.pending_save = None;
                self.edit.note = Some(format!("保存失败：{e}"));
            }
        }
    }
}
