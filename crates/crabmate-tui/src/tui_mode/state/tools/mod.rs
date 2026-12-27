//! 工具行的开始 / 结果回填：从 `state.rs` 拆出，压 920 行文件门禁（同 `state_search`）。
//!
//! 这一块是「按工具调用 id 原位更新」的全部逻辑：`tool_start` 记下行号，`tool_end`
//! 找回那一行改文本；续流中段找不到行时才补一行收尾。与「整段折叠」（`state_fold`）
//! 相邻但不同层：那个改的是「哪些行可见」，这里改的是「一行写什么」。

use crate::tui_mode::tool_summary::{tool_end_text, tool_row_text};

use super::{LineKind, LogLine, ToolDetail, ToolOutcome, UiState};

/// 单次工具输出在 TUI 侧保留的字符上限（64K **字符**）。
///
/// 真正的上界在 **Server** 侧（工具输出的长度上限），这里只是「终端里留多少可回看」：
/// 全量留存会让长会话常驻几十 MB，而 `/detail` 是回看用途，不是归档。
pub(crate) const DETAIL_MAX_CHARS: usize = 64 * 1024;

/// 全部工具详情共用的字符预算（4M 字符）。
///
/// 超出时从**最旧**的开始丢（`BTreeMap` 的迭代顺序即行号顺序）：`/detail` 的默认落点是
/// 最近一条，丢最近的会让命令立刻变得没用。被丢的行在 `/detail` 里表现为「没有详情」，
/// 与回放行走同一句提示。
pub(crate) const DETAIL_TOTAL_CHARS: usize = 4 * 1024 * 1024;

impl UiState {
    // ── 工具行摘要 ───────────────────────────────────────────

    /// 工具开始：记一个「进行中」摘要行，RESULT 到达时原位补标记与状态。
    ///
    /// `note` 是事件里已经给出的「要执行什么」（`TOOL_CALL_START` 的 summary /
    /// argsPreview）——一开始就显示，别等结果回来才让用户看到跑的是什么命令。
    ///
    /// 返回这一行的行号：起点就带参数侧文件路径时（issue #845），调用方要拿它写
    /// `/detail` 的侧表（`remember_tool_path`）。
    pub fn tool_start(&mut self, tool_call_id: &str, name: &str, note: Option<&str>) -> usize {
        let display = if name.trim().is_empty() { "tool" } else { name };
        let idx = self.lines.len();
        self.lines.push(LogLine::with_tool_state(
            LineKind::Tool,
            &tool_row_text(display, note),
            false,
            ToolOutcome::Running,
        ));
        // 没有 id 就无法按 id 找回这一行；结果到达时会另起一行，本行就此停在
        // `Running`——与「id 缺失等于放弃了原位更新」的既有语义一致。
        if !tool_call_id.is_empty() {
            self.tool_pending.insert(tool_call_id.to_string(), idx);
        }
        self.mark_commentary_before_tools();
        self.search_on_line_added();
        idx
    }

    /// 工具行一出现，就把**本轮**在它之前流出的助手正文标成「中途答案」。
    ///
    /// 与 Desktop 的 `turn-commentary-*` 行同义（`is_process_row` 也把它算过程行）：模型在
    /// 工具之前说的那段话属于执行过程，折叠时与思考 / 工具一起收进摘要；工具之后的正文才是
    /// 终答。本轮边界 = 最后一条 `User` 行（同 Desktop 的 `current_turn_start`）。
    fn mark_commentary_before_tools(&mut self) {
        for line in self.lines.iter_mut().rev() {
            match line.kind() {
                LineKind::User => break,
                LineKind::Assistant => line.mark_commentary(),
                _ => {}
            }
        }
    }

    /// 工具结果：更新对应摘要行（note 与工具名重复时省略前缀，如 `✓ read file: hello.cpp`）；
    /// 找不到 start（如续流中段）则补一行收尾。
    ///
    /// `detail` 是这一帧带回来的输出全文，只进侧表（`/detail`），不参与这一行的文本 ——
    /// 工具行永远只有一行摘要，展开是浮层的事（issue #428 第 3 条）。
    pub fn tool_end(
        &mut self,
        tool_call_id: &str,
        name: &str,
        ok: Option<bool>,
        note: Option<&str>,
        detail: Option<&str>,
    ) -> usize {
        let display = if name.trim().is_empty() { "tool" } else { name };
        let text = tool_end_text(display, ok, note);
        let idx = self.tool_pending.remove(tool_call_id);
        let row = match idx {
            Some(i)
                if self
                    .lines
                    .get(i)
                    .is_some_and(|l| l.kind() == LineKind::Tool) =>
            {
                let line = &mut self.lines[i];
                line.finish(text, ok);
                // 原位替换了文本：命中集合要跟着改（可能是中间行，不是末尾）。
                self.search_on_line_changed(i);
                i
            }
            _ => {
                // 没有对应的 start 行（续流中段）：直接补一行「已结束」。
                self.lines.push(LogLine::with_tool_state(
                    LineKind::Tool,
                    &text,
                    false,
                    ToolOutcome::from_ok(ok),
                ));
                self.mark_commentary_before_tools();
                self.search_on_line_added();
                self.lines.len() - 1
            }
        };
        // 全文挂到**最终落定的那一行**上：原位更新与补行两条路都要挂，否则
        // 「续流中段才拿到的结果」就没有详情可展开。
        self.remember_detail(row, detail);
        row
    }

    /// 把一次工具调用的全文挂到它的行上（`/detail` 的唯一写入点）。
    ///
    /// 截断按**字符**（与 `chat_classify::trim_tail` 同口径）：字节级会把中文切成半个字。
    ///
    /// `pub(super)`：`state::history_page` 的回放路径（#733）也要写这张表——回放行带详情
    /// 之后，`/detail` 不再只有本进程跑过的工具才有。
    pub(super) fn remember_detail(&mut self, row: usize, detail: Option<&str>) {
        let Some(raw) = detail.filter(|t| !t.trim().is_empty()) else {
            return;
        };
        // 键是**行的 uid**，不是行号（issue #849）：`/older` 前插一页会让所有行号 +
        // n，uid 不动 —— 侧表因此不必跟着平移。
        let Some(uid) = self.lines.get(row).map(LogLine::uid) else {
            return;
        };
        // 同一行再次到达（续流重发结果）时先扣掉旧值，否则预算会被同一段文本重复占用。
        if let Some(prev) = self.tool_details.remove(&uid) {
            self.detail_chars = self.detail_chars.saturating_sub(prev.text.chars().count());
        }
        let total = raw.chars().count();
        let text: String = raw.chars().take(DETAIL_MAX_CHARS).collect();
        let kept = text.chars().count();
        self.evict_details(kept);
        self.detail_chars += kept;
        self.tool_details.insert(
            uid,
            ToolDetail {
                text,
                truncated: total > kept,
            },
        );
    }

    /// 记下这一行工具卡指向的文件（issue #845 项 4；`primary_path` 的结果）。
    ///
    /// 与 [`Self::remember_detail`] 同一把键（行 uid）；空白 / `None` 不写 —— 没路径的行
    /// 就该查不到，`/detail` 浮层据此把那一下变成「说清楚为什么开不了」而不是开空壳。
    pub(crate) fn remember_tool_path(&mut self, row: usize, path: Option<&str>) {
        let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
            return;
        };
        let Some(uid) = self.lines.get(row).map(LogLine::uid) else {
            return;
        };
        self.tool_paths.insert(uid, path.to_string());
    }

    /// 腾出总量预算（口径见 [`DETAIL_TOTAL_CHARS`]）。
    ///
    /// 丢的顺序是「**行序最早的先丢**」。不能直接 `pop_first()`：`BTreeMap` 现在按 uid
    /// 排，而 `/older` 前插进来的（更早的）行是后来构造的、uid 更大 —— 那样会先把本轮
    /// 刚跑完的工具详情丢掉，正好反了。
    fn evict_details(&mut self, incoming: usize) {
        while self.detail_chars + incoming > DETAIL_TOTAL_CHARS {
            let Some(uid) = self
                .lines
                .iter()
                .map(LogLine::uid)
                .find(|uid| self.tool_details.contains_key(uid))
            else {
                break;
            };
            let Some(dropped) = self.tool_details.remove(&uid) else {
                break;
            };
            self.tool_paths.remove(&uid);
            self.detail_chars = self
                .detail_chars
                .saturating_sub(dropped.text.chars().count());
        }
    }

    /// 回合开始时清理上轮工具行映射。
    pub fn reset_run_tools(&mut self) {
        self.tool_pending.clear();
    }
}

// `/detail` 侧表的测试挂在本模块内（`tools/tests.rs`）：它要调私有 `evict_details`
// 与 `DETAIL_MAX_CHARS`，同级目录里没有第二处能拿到。
#[cfg(test)]
mod tests;
