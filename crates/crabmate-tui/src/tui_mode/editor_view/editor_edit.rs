//! `/editor` 的 vim 模式编辑内核（issue #656）：两道模式 + `(行, 列)` 光标 + 对**原文行**的纯文本操作。
//!
//! 三条口径：
//!
//! 1. **编辑与保存都走 `raw`**（原文行：不展开 tab、不剥 `\r`），`lines`（展开过 tab）仍只用于渲染 ——
//!    否则保存会把一份 tab 缩进的文件改写成 4 个空格。换行风格与末尾有没有换行在装载时记住，
//!    保存时照原样拼回去（不把 CRLF 文件改成 LF）。
//! 2. **只做 `Normal` / `Insert` 两道模式**。寄存器 / 宏 / 可视 / `:s` 都不做；`:` 只认
//!    `w` / `q` / `wq` / `q!`。普通模式里未绑定的键**静默 no-op**（不落进缓冲）。
//!    `Normal` 的 `Esc` 回**只读**（与 `:q` 同一条路，脏标照样拦）；`Insert` 的 `Esc`
//!    只回 `Normal`。改键：`x` `X` `s` `S` `D` `C` `~` `J` `r<c>` `dd` `o` `O`。
//! 3. **纯逻辑**：`handle` 只吃 `KeyEvent`、只改 `raw` 与光标，host 上直接可测。
//!
//! 单独成文件的理由与 `editor_find` 相同：`editor_view/mod.rs` 贴着 920 行/文件门禁。

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

mod editor_edit_ops;

use super::super::LaneApp;
use super::super::state::LineKind;
use super::{EditorMode, EditorState};
use crate::serve::FILE_VIEW_MAX_LINES;

/// 两道模式。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum VimMode {
    /// 普通模式：移动 / 改（`x` / `dd`）/ 进 Insert（`i` `a` `o` …）/ `:` 命令行。
    #[default]
    Normal,
    /// 插入模式：敲什么写什么。
    Insert,
}

impl VimMode {
    /// 提示行里的读数（写成 vim 的样子，认得出自己当前在哪一道模式里）。
    fn label(self) -> &'static str {
        match self {
            Self::Normal => "-- NORMAL --",
            Self::Insert => "-- INSERT --",
        }
    }
}

/// `handle` 的返回：上层要做的**非文本**动作（文本改动由第二个返回值报告）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VimOutcome {
    /// 只消费了键
    None,
    /// 不是编辑器的键（`PgUp` / `PgDn` / `Alt+↑↓` / 其它 Ctrl 组合）：交回只读视图那套滚动键
    Ignore,
    /// `:w` / `Ctrl+S`
    Save,
    /// `:wq`
    SaveQuit,
    /// `:q`（有未保存改动时上层拒绝并给提示）
    Quit,
    /// `:q!`
    QuitForce,
}

/// 编辑态的全部状态：原文行 + 光标 + 模式 + 脏标。
#[derive(Debug, Default)]
pub(crate) struct EditorEdit {
    /// 是否处于编辑态（`/editor --edit` 进、`:q` / `/editor --ro` 出）。
    pub active: bool,
    /// 当前模式。
    pub mode: VimMode,
    /// 原文行（未展开 tab、未剥 `\r`）。
    pub raw: Vec<String>,
    /// 装载时的原文；`dirty` 由「有改动」标记，保存成功后回到它。
    pub baseline: String,
    /// 有未保存改动。
    pub dirty: bool,
    /// 原文是 CRLF（保存时照原样拼回去）。
    crlf: bool,
    /// 原文末尾有换行（保存时补回，否则会把文件的末尾换行吃掉）。
    trailing_nl: bool,
    /// 光标：`raw` 的行 / 字符下标（`col` 可以等于该行字符数 = 行尾）。
    pub row: usize,
    pub col: usize,
    /// 等第二个键：`d`（`dd`）/ `g`（`gg`）。
    pending: Option<char>,
    /// `:` 命令行缓冲（`Some` = 正在敲命令）。
    cmdline: Option<String>,
    /// 给提示行的一句话（未进编辑的原因 / 保存失败 / 已保存 / 未知命令）。
    pub note: Option<String>,
    /// 撤销栈：每项是**改动前**的原文（上限 [`editor_edit_ops::UNDO_MAX`] 条）。
    undo: Vec<Vec<String>>,
    /// 上一次改动前那份原文（推栈用：省得每个按键都整份克隆）。
    shadow: Vec<String>,
    /// 刚发生过一次撤销（`handle` 别再把脏标一律置真）。
    just_undone: bool,
    /// 已发出去那次保存的载荷：`mark_saved` 的基线取**它**（不是此刻的 `raw`）——
    /// 保存往返期间又改了几笔时，`dirty` 不能被直接清成 `false`。
    pending_save: Option<String>,
}

impl EditorEdit {
    /// 装载一段原文。`max_lines` 与 [`EditorState::accept_limited`] 同一个上限：
    /// 截断过的文件只留前 N 行（`begin_edit` 会以 `truncated` 拒绝它）。
    pub(super) fn load(&mut self, text: &str, max_lines: usize) {
        self.crlf = text.contains("\r\n");
        self.trailing_nl = text.ends_with('\n');
        let mut raw: Vec<String> = text
            .lines()
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
            .collect();
        // 空文件也要留一行：否则光标无处可落，`i` 进去敲的第一个字符会 panic。
        if raw.is_empty() {
            raw.push(String::new());
        }
        raw.truncate(max_lines.max(1));
        self.raw = raw;
        self.undo.clear();
        self.shadow = self.raw.clone();
        self.just_undone = false;
        self.pending_save = None;
        self.baseline = self.join();
        self.dirty = false;
        self.active = false;
        self.mode = VimMode::Normal;
        self.row = 0;
        self.col = 0;
        self.pending = None;
        self.cmdline = None;
        self.note = None;
    }

    /// 保存载荷：原文按原来的换行风格拼回去。
    pub(crate) fn text(&self) -> String {
        self.join()
    }

    /// 渲染用的行（tab 展开，与 `EditorState::lines` 同一口径）。
    pub(super) fn render_lines(&self) -> Vec<String> {
        self.raw.iter().map(|l| super::expand_tabs(l)).collect()
    }

    /// 光标在**显示列**上的位置（tab 按 [`TAB_COLS`] 列算）。
    pub(super) fn display_col(&self) -> usize {
        let Some(line) = self.raw.get(self.row) else {
            return 0;
        };
        line.chars()
            .take(self.col)
            .map(|c| {
                if c == '\t' {
                    super::TAB_WIDTH
                } else {
                    UnicodeWidthChar::width(c).unwrap_or(0)
                }
            })
            .sum()
    }

    /// 一个键进来：返回「上层要做的动作」与「文本是否变了」。
    pub(super) fn handle(&mut self, key: &KeyEvent) -> (VimOutcome, bool) {
        // 滚动键与 Ctrl 组合不归编辑内核：`PgUp/PgDn`、`Alt+↑↓` 是只读视图那套，
        // 除 `Ctrl+S` 之外的 Ctrl 组合（`Ctrl+C` 取消回合等）更不能被吞。
        if key.modifiers.contains(KeyModifiers::ALT)
            || matches!(key.code, KeyCode::PageUp | KeyCode::PageDown)
        {
            return (VimOutcome::Ignore, false);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            let out = if matches!(key.code, KeyCode::Char('s')) {
                VimOutcome::Save
            } else {
                VimOutcome::Ignore
            };
            return (out, false);
        }
        if self.cmdline.is_some() {
            return (self.cmdline_key(key), false);
        }
        // Normal 里的 `Esc` 回**只读**（与 `:q` 同一条路：有未保存改动照样被拦下并给提示）。
        // Insert 的 `Esc` 仍是「回 Normal」（在 `insert_key` 里）—— 两步分开，别一步到位。
        if self.mode == VimMode::Normal && key.code == KeyCode::Esc {
            // `d` / `g` / `r` 的半个命令也一并作废（否则被拦下后那一键还挂着）。
            self.pending = None;
            return (VimOutcome::Quit, false);
        }
        let changed = match self.mode {
            VimMode::Insert => self.insert_key(key),
            VimMode::Normal => self.normal_key(key),
        };
        if changed {
            self.mark_changed();
        }
        self.clamp();
        (VimOutcome::None, changed)
    }

    /// `:` 命令行里的一键（`w` / `q` / `wq` / `q!`）。
    fn cmdline_key(&mut self, key: &KeyEvent) -> VimOutcome {
        let mut buf = self.cmdline.take().unwrap_or_default();
        match key.code {
            KeyCode::Esc => self.note = None,
            KeyCode::Backspace => {
                buf.pop();
                self.cmdline = Some(buf);
            }
            KeyCode::Enter => return self.run_cmdline(&buf),
            KeyCode::Char(c) => {
                buf.push(c);
                self.cmdline = Some(buf);
            }
            _ => self.cmdline = Some(buf),
        }
        VimOutcome::None
    }

    /// 执行 `:` 命令。只认四个：别的写进 `note`（不静默吃掉）。
    fn run_cmdline(&mut self, buf: &str) -> VimOutcome {
        match buf.trim() {
            "w" => VimOutcome::Save,
            "q" => VimOutcome::Quit,
            "q!" => VimOutcome::QuitForce,
            "wq" => VimOutcome::SaveQuit,
            other => {
                self.note = Some(format!("未知命令：:{other}（只认 :w :q :wq :q!）"));
                VimOutcome::None
            }
        }
    }

    /// Insert 模式的一键。
    fn insert_key(&mut self, key: &KeyEvent) -> bool {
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
            KeyCode::Delete => self.delete_forward(),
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

    /// Normal 模式的一键。未绑定的键**静默 no-op**（不落进缓冲）。
    fn normal_key(&mut self, key: &KeyEvent) -> bool {
        if let Some(p) = self.pending.take() {
            return self.pending_key(p, key);
        }
        match key.code {
            KeyCode::Char(':') => {
                self.cmdline = Some(String::new());
                false
            }
            KeyCode::Char('i') => {
                self.mode = VimMode::Insert;
                false
            }
            KeyCode::Char('a') => {
                self.mode = VimMode::Insert;
                self.col += 1;
                false
            }
            KeyCode::Char('A') => {
                self.mode = VimMode::Insert;
                self.col = usize::MAX;
                false
            }
            KeyCode::Char('I') => {
                self.mode = VimMode::Insert;
                self.col = 0;
                false
            }
            KeyCode::Char('o') => {
                self.open_line(true);
                true
            }
            KeyCode::Char('O') => {
                self.open_line(false);
                true
            }
            KeyCode::Char('d') => {
                self.pending = Some('d');
                false
            }
            KeyCode::Char('g') => {
                self.pending = Some('g');
                false
            }
            KeyCode::Char('x') | KeyCode::Delete => self.delete_forward(),
            KeyCode::Char('X') => self.delete_backward(),
            // `s` / `S` / `C`：先删再进 Insert（vim 同款：这一步是「改」不是「换模式」）。
            KeyCode::Char('s') => {
                let changed = self.delete_forward();
                self.mode = VimMode::Insert;
                changed
            }
            KeyCode::Char('S') => {
                let changed = self.clear_line();
                self.mode = VimMode::Insert;
                changed
            }
            KeyCode::Char('C') => {
                let changed = self.delete_to_eol();
                self.mode = VimMode::Insert;
                changed
            }
            KeyCode::Char('D') => self.delete_to_eol(),
            KeyCode::Char('~') => self.toggle_case(),
            KeyCode::Char('u') => self.undo_pop(),
            KeyCode::Char('J') => self.join_next_line(),
            // `r<c>`：等第二个键（`pending` 里那个 `r`）。
            KeyCode::Char('r') => {
                self.pending = Some('r');
                false
            }
            KeyCode::Char('h') | KeyCode::Left => {
                self.col = self.col.saturating_sub(1);
                false
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.col += 1;
                false
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.row += 1;
                false
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.row = self.row.saturating_sub(1);
                false
            }
            KeyCode::Char('0') | KeyCode::Home => {
                self.col = 0;
                false
            }
            KeyCode::Char('$') | KeyCode::End => {
                self.col = usize::MAX;
                false
            }
            KeyCode::Char('G') => {
                self.row = usize::MAX;
                self.col = 0;
                false
            }
            _ => false,
        }
    }

    /// `dd` / `gg` 的第二键；匹配不上就什么都不做（`pending` 已经消费掉）。
    fn pending_key(&mut self, pending: char, key: &KeyEvent) -> bool {
        match (pending, key.code) {
            ('d', KeyCode::Char('d')) => self.delete_line(),
            ('g', KeyCode::Char('g')) => {
                self.row = 0;
                self.col = 0;
                false
            }
            ('r', KeyCode::Char(c)) => self.replace_char(c),
            _ => false,
        }
    }

    /// 光标夹回 `raw` 的范围内（`usize::MAX` 那些「行尾 / 末行」写法在这里落地）。
    ///
    /// Normal 模式下光标不能停在行尾的空位（vim：停在该行最后一个字符上）；空行仍是 0。
    fn clamp(&mut self) {
        if self.raw.is_empty() {
            self.raw.push(String::new());
        }
        self.row = self.row.min(self.raw.len() - 1);
        let len = self.raw[self.row].chars().count();
        let max = match self.mode {
            VimMode::Insert => len,
            VimMode::Normal => len.saturating_sub(1),
        };
        self.col = self.col.min(max);
    }

    fn insert_char(&mut self, c: char) {
        let at = col_byte(&self.raw[self.row], self.col);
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
            let at = col_byte(&self.raw[row], self.col - 1);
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

    fn delete_forward(&mut self) -> bool {
        let row = self.row;
        let at = col_byte(&self.raw[row], self.col);
        if at >= self.raw[row].len() {
            return false;
        }
        self.raw[row].remove(at);
        true
    }

    /// `dd`：删掉当前行。只剩一行时把它清空（与 vim 一致：文件至少要留一行）。
    fn delete_line(&mut self) -> bool {
        if self.raw.len() == 1 {
            if self.raw[0].is_empty() {
                return false;
            }
            self.raw[0].clear();
            self.col = 0;
            return true;
        }
        self.raw.remove(self.row);
        self.row = self.row.min(self.raw.len() - 1);
        self.col = 0;
        true
    }

    /// `o` / `O`：在当前行下 / 上开一行并进 Insert。
    fn open_line(&mut self, below: bool) {
        let at = if below { self.row + 1 } else { self.row };
        self.raw.insert(at, String::new());
        self.row = at;
        self.col = 0;
        self.mode = VimMode::Insert;
    }

    fn join(&self) -> String {
        let sep = if self.crlf { "\r\n" } else { "\n" };
        let mut s = self.raw.join(sep);
        if self.trailing_nl {
            s.push_str(sep);
        }
        s
    }
}

impl EditorState {
    /// 是否处于编辑态（vim 键与提示行读数都看它）。
    pub(crate) fn editing(&self) -> bool {
        self.edit.active
    }

    /// `/editor --edit`：进编辑态。
    ///
    /// 拒绝的三条各有理由（都写进返回的文案，调用方原文转进 transcript）：
    /// 没开文件 / 还在读取 / 读取失败 / **已截断**（保存会把文件截短 —— 那是数据丢失）。
    pub(crate) fn begin_edit(&mut self) -> Result<(), String> {
        if self.rel.is_none() {
            return Err("先用 /editor <相对路径> 打开一个文件".to_string());
        }
        if self.loading {
            return Err("文件还在读取，等它显示出来".to_string());
        }
        if self.error.is_some() {
            return Err("这个文件读取失败，先 /editor 重读".to_string());
        }
        if self.truncated {
            return Err(format!(
                "只读了前 {FILE_VIEW_MAX_LINES} 行（已截断）：保存会把文件截短，拒绝编辑"
            ));
        }
        self.edit.active = true;
        self.edit.mode = VimMode::Normal;
        self.edit.row = 0;
        self.edit.col = 0;
        self.edit.note = None;
        // md 预览没有可编辑的行模型：进编辑就切源码（提示行会显示当前模式）。
        self.mode = EditorMode::Source;
        Ok(())
    }

    /// 退出编辑态（`:q` / `/editor --ro`）。
    pub(super) fn end_edit(&mut self) {
        self.edit.active = false;
        self.edit.mode = VimMode::Normal;
        self.edit.pending = None;
        self.edit.cmdline = None;
        // 退出编辑态后底部回到 `-- 只读 --`：上一道模式的读数（`已修改` / `:w 保存`）留着
        // 就变成了在只读态里说编辑态的话。
        self.edit.note = None;
    }

    /// 把一个键交给 vim 内核；内容变了就重建渲染行 + 作废缓存，并让视口跟上光标。
    pub(crate) fn apply_vim_key(&mut self, key: &KeyEvent) -> VimOutcome {
        let (out, changed) = self.edit.handle(key);
        if changed {
            self.lines = self.edit.render_lines();
            self.invalidate_caches();
            // 光标移到视口上方就把视口拉下来（上界由渲染前的 `clamped_scroll` 收）。
            self.scroll = self.scroll.min(self.edit.row);
        }
        out
    }

    /// 提示行里那段编辑态读数：`-- INSERT -- 12:3 · 已修改`。
    pub(crate) fn edit_status(&self) -> Option<String> {
        if !self.edit.active {
            return None;
        }
        let mut s = format!(
            "{} {}:{}",
            self.edit.mode.label(),
            self.edit.row + 1,
            self.edit.col + 1
        );
        if let Some(buf) = self.edit.cmdline.as_deref() {
            s.push_str(&format!(" · :{buf}"));
        }
        if self.edit.dirty {
            s.push_str(" · 已修改 · :w 保存 · :q 退出");
        }
        // 备注**不跟脏标互斥**：保存失败后 dirty 仍为真，那时正是最该把 serve 的话显示出来的时候。
        if let Some(note) = self.edit.note.as_deref() {
            s.push_str(&format!(" · {note}"));
        }
        Some(s)
    }
}

impl LaneApp<'_> {
    /// `/editor --edit|--ro` 的分支（[`edit_flag`] 认得才会进来）。
    pub(super) fn apply_edit_flag(&mut self, enter: bool) {
        if enter {
            match self.st.editor.begin_edit() {
                Ok(()) => {
                    self.st.editor.edit.note =
                        Some("i/a/o 进 Insert · :w 保存 · :q 退出".to_string());
                }
                Err(e) => self
                    .st
                    .push_line(LineKind::System, &format!("不能编辑：{e}")),
            }
            return;
        }
        if self.st.editor.edit.dirty {
            // 文案与 `editor_dirty_guard` 同一套：`/editor --ro` **此刻正是被拒的那条**，
            // 别再把它写成「退出」的路（旧的写法自相矛盾）。
            self.st.editor.edit.note = Some("有未保存改动（:w 保存 · :q! 丢弃）".to_string());
            return;
        }
        self.st.editor.end_edit();
    }

    /// `:q`：有未保存改动就拒绝并留一句提示（`force` = `:q!` 直接退，丢弃改动）。
    pub(crate) fn editor_quit(&mut self, force: bool) {
        if self.st.editor.edit.dirty && !force {
            self.st.editor.edit.note = Some("有未保存改动（:w 保存 · :q! 强制退出）".to_string());
            return;
        }
        if force {
            self.drop_edits();
        }
        self.st.editor.end_edit();
    }

    /// 丢弃未保存改动，并把渲染行 / 缓存拉回基线内容（`:q!`）。
    fn drop_edits(&mut self) {
        self.st.editor.edit.discard();
        self.st.editor.lines = self.st.editor.edit.render_lines();
        self.st.editor.invalidate_caches();
    }

    /// 有未保存改动就拦下（回聊天视图 / 重读 / 换文件），**返回 `true` = 已拦下**。
    ///
    /// `:q` / Normal `Esc` / `/editor --ro` 三处早就拦了，但另外三条路会直接走
    /// `EditorEdit::load`（重铺 `raw` 并把 `dirty` 置假）：`/editor` 重读、`/editor <别的>`
    /// （树 Enter 同一入口）、`Ctrl+T` / `/chat` 关视图之后再打开。不拦就是**静默丢改动**。
    /// 提示写两处：编辑态时提示行看得到，只读态 / 刚关视图时 transcript 那行看得到。
    pub(super) fn editor_dirty_guard(&mut self, what: &str) -> bool {
        if !self.st.editor.edit.dirty {
            return false;
        }
        let msg = format!("有未保存改动，不能{what}（:w 保存 · :q! 丢弃）");
        self.st.editor.edit.note = Some(msg.clone());
        self.st.push_line(LineKind::System, &msg);
        true
    }
}

/// `/editor` 的编辑开关：`--edit`（进编辑）/ `--ro`（退出编辑）。`None` = 不是这两个开关。
pub(super) fn edit_flag(arg: Option<&str>) -> Option<bool> {
    match arg?.split_whitespace().next()? {
        "--edit" | "-e" => Some(true),
        "--ro" | "--readonly" => Some(false),
        _ => None,
    }
}

/// 把一行的显示列 `col` 染成反色（光标）。越界（光标在行尾）就补一个反色空格。
///
/// 在**已经分好段的 span** 上做：光标只改一格，不该让语法色重算一遍。
pub(super) fn with_cursor(line: Vec<Span<'static>>, col: usize) -> Vec<Span<'static>> {
    let mut out: Vec<Span<'static>> = Vec::with_capacity(line.len() + 1);
    let mut used = 0usize;
    let mut placed = false;
    for span in line {
        let style = span.style;
        let width = span.content.width();
        if placed || used + width <= col {
            used += if placed { 0 } else { width };
            out.push(Span::styled(span.content.to_string(), style));
            continue;
        }
        let (before, hit, after) = split_at_col(&span.content, col - used);
        if !before.is_empty() {
            out.push(Span::styled(before, style));
        }
        let mark = hit.unwrap_or(' ');
        out.push(Span::styled(
            mark.to_string(),
            style.add_modifier(Modifier::REVERSED),
        ));
        if !after.is_empty() {
            out.push(Span::styled(after, style));
        }
        placed = true;
    }
    if !placed {
        out.push(Span::styled(
            " ".to_string(),
            Style::default().add_modifier(Modifier::REVERSED),
        ));
    }
    out
}

/// 按显示列把一段文本切成「光标前 / 光标字符 / 光标后」；光标不在本段里时后者为 `None`。
fn split_at_col(text: &str, col: usize) -> (String, Option<char>, String) {
    let mut before = String::new();
    let mut used = 0usize;
    for (i, ch) in text.char_indices() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(0).max(1);
        if used + w > col {
            return (before, Some(ch), text[i + ch.len_utf8()..].to_string());
        }
        before.push(ch);
        used += w;
    }
    (before, None, String::new())
}

/// 第 `col` 个字符在字节串里的下标（`col` 超出行宽 = 行尾）。
///
/// 单独成函数而不是 `&self` 方法：调用点要一边读 `self.raw[row]`、一边随后可写它，
/// 借 `self` 的话就只能整行 `clone()` —— 而那是按键路径（长行 = 每次敲键复制一整行）。
fn col_byte(line: &str, col: usize) -> usize {
    line.char_indices().nth(col).map_or(line.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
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
}

// 编辑态在 `EditorState` 上的那几个方法单测（单独成文件，见该文件的头注释）。
#[cfg(test)]
#[path = "editor_edit_state_tests.rs"]
mod state_tests;

#[cfg(test)]
#[path = "editor_edit_keys_tests.rs"]
mod keys_tests;

#[cfg(test)]
#[path = "editor_edit_guard_tests.rs"]
mod guard_tests;
