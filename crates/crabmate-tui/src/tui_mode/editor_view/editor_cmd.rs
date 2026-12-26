//! `/editor` 视图的命令面：`/editor` 进、`/chat` 回、`Ctrl+T` 切、滚轮、文件内容回包。
//!
//! 从 `mod.rs` 拆出来（issue #844）：那份已经贴着 920 行/文件门禁，加未保存改动的守卫就顶破了。
//! 只放对外的入口；`EditorState` 自己的状态机仍在 `mod.rs`。

use super::editor_edit;
use super::{EditorMode, WHEEL_LINES, normalize_rel, parse_editor_arg};
use crate::serve::WorkspaceFile;
use crate::tui_mode::LaneApp;
use crate::tui_mode::state::{Focus, LineKind};

impl LaneApp<'_> {
    /// `/editor [--md|--src] [<相对路径>]`：进入视图；给了路径就直接打开。
    ///
    /// 模式开关只认**第一个** token（见 [`parse_editor_arg`]），所以文件名里的 `--md`
    /// 不会被当成开关。
    pub(in crate::tui_mode) fn editor_command(&mut self, arg: Option<String>) {
        // `--edit` / `--ro` 是编辑开关（issue #656）：与模式开关一样只认第一个 token。
        if let Some(enter) = editor_edit::edit_flag(arg.as_deref()) {
            return self.apply_edit_flag(enter);
        }
        let (mode, target) = parse_editor_arg(arg.as_deref());
        // 「没给参数」与「给了参数但没路径」是两件事：
        // - `/editor`：沿用当前文件（或先把视图打开）；
        // - `/editor --md`：同上，但换模式；
        // - `/editor    `：**只有空白**，仍按用法错误处理（与改造前一致，别让它悄悄变成
        //   「打开视图」—— 输入法误触更容易发生在这条上）。
        let Some(target) = target else {
            return self.editor_reopen_current(mode);
        };
        if target.trim().is_empty() {
            if mode.is_none() {
                self.editor_usage();
                return;
            }
            return self.editor_reopen_current(mode);
        }
        self.open_editor_with_mode(&target, mode);
    }

    /// 无路径的 `/editor`：重读当前文件，或（还没打开过文件时）只把视图打开。
    ///
    /// 重读而不是沿用旧内容：文件可能已经被 agent 改过，显示旧内容是更坏的选择。
    pub(super) fn editor_reopen_current(&mut self, mode: Option<EditorMode>) {
        if self.editor_dirty_guard("重读这个文件") {
            return;
        }
        match self.st.editor.rel.clone() {
            Some(rel) => {
                self.st
                    .editor
                    .open_file_with_mode(&rel, self.st.ws_generation, mode);
                let _ = self.fetch_ws_file(rel);
            }
            // 还没打开过任何文件：**照样把视图打开**，占位文案由 `view_lines` 给。
            //
            // 以前这里只往聊天区塞一行用法提示、视图保持关闭，看起来就是「/editor
            // 没生效」；更要紧的是树上双击/Enter 打开文件只在视图开着时才生效，
            // 于是用户先 `/editor`、再双击文件行 -- 两步都没有反应。而那一行提示
            // 本身也看不见：聊天区正被视图占着的话，提示落在被遮住的那一栏。
            None => {
                self.st.editor.open = true;
                // 开关先记下：真打开文件时由 `open_file` 按扩展名重判，
                // 所以这里只管「当前没有文件可切」时的显示。
                if let Some(m) = mode {
                    self.st.editor.mode = m;
                }
            }
        }
    }

    /// 用法提示（路径为空时）。
    pub(super) fn editor_usage(&mut self) {
        self.st.push_line(
            LineKind::System,
            "用法：/editor [--md|--src] [--edit|--ro] <工作区相对路径>",
        );
    }

    /// 打开某个文件（`/editor <rel>`、目录树 Enter）。
    ///
    /// 只接受工作区相对路径：`/editor /etc/passwd` 这类绝对路径交给 serve 判（它会拒绝），
    /// 客户端不自己做前缀检查 —— 那条规则在 Server，抄一份只会两边漂移。
    pub(in crate::tui_mode) fn open_editor(&mut self, rel: &str) {
        self.open_editor_with_mode(rel, None);
    }

    /// [`Self::open_editor`] + 显式模式（`None` = 按扩展名判定）。
    pub(in crate::tui_mode) fn open_editor_with_mode(
        &mut self,
        rel: &str,
        mode: Option<EditorMode>,
    ) {
        let rel = normalize_rel(rel);
        if rel.is_empty() {
            self.editor_usage();
            return;
        }
        if self.editor_dirty_guard("打开别的文件") {
            return;
        }
        // `None` 走不带覆盖的入口：模式按扩展名判定，那是唯一一处默认口径。
        if let Some(m) = mode {
            self.st
                .editor
                .open_file_with_mode(&rel, self.st.ws_generation, Some(m));
        } else {
            self.st.editor.open_file(&rel, self.st.ws_generation);
        }
        let _ = self.fetch_ws_file(rel);
    }

    /// 滚轮：一格滚 [`WHEEL_LINES`] 行。
    ///
    /// 视图开着时它占的正是聊天列，滚轮继续滚 transcript 只能表现为「滚了没反应」——
    /// 那部分内容被视图整片盖住。步长与聊天区滚轮取同一个数，上下界沿用
    /// [`super::EditorState::scroll_by`]（末行可顶到顶部，`less` 的行为）。
    pub(in crate::tui_mode) fn editor_wheel(&mut self, up: bool) {
        let step = WHEEL_LINES as isize;
        self.st.editor.scroll_by(if up { -step } else { step });
    }

    /// `/chat`：回到聊天视图（幂等）。
    pub(in crate::tui_mode) fn editor_close(&mut self) {
        if self.editor_dirty_guard("回聊天视图") {
            return;
        }
        if self.st.editor.open {
            self.st.editor.close();
            // 焦点交回输入框：切回来就是为了继续打字。
            self.st.focus = Focus::Input;
            self.st
                .push_line(LineKind::System, "已回到聊天视图（/editor 再次打开）");
        } else {
            self.st.push_line(LineKind::System, "已在聊天视图");
        }
    }

    /// `Ctrl+T` / 点状态栏 `view` 段：聊天 ↔ 编辑器视图。
    ///
    /// 两个方向都复用现成入口，**不另写一份「打开」逻辑**：`/editor` 的语义（重读当前
    /// 文件、还没打开过文件时开一个占位视图、切视图不打断在跑的回合）就是唯一定义，
    /// 抄第二份的那天起两个入口就会给出不同结果。
    ///
    /// 关闭方向走 [`Self::editor_close`]，连带那行系统提示与「焦点交回输入框」——
    /// 按 Ctrl+T 回来本来就是接着打字。
    pub(in crate::tui_mode) fn toggle_view(&mut self) {
        if self.st.editor.open {
            self.editor_close();
        } else {
            self.editor_reopen_current(None);
        }
    }

    /// 文件内容回包。
    ///
    /// 只认「当前视图正在看的那一份」：读取在途时又打开了另一个文件（`/editor b.rs`），
    /// a.rs 的迟到回包不能覆盖 b.rs —— 判据是 `rel` 与当前视图一致，而不是「最近发出的请求」。
    pub(in crate::tui_mode) fn on_workspace_file(
        &mut self,
        rel: &str,
        result: Result<WorkspaceFile, String>,
    ) {
        if self.st.editor.rel.as_deref() != Some(rel) {
            return;
        }
        match result {
            Ok(f) => self
                .st
                .editor
                .accept(f.content.as_deref().unwrap_or_default()),
            Err(e) => self.st.editor.fail(e),
        }
    }
}
