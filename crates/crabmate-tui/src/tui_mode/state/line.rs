//! 一条 transcript 记录 `LogLine`（从 `state/mod.rs` 拆出：那里贴着 920 行/文件门禁）。
//!
//! 字段是 `pub(super)`（只给 `state` 及其子模块：`fold` / `tools` / `context` 要直接读写
//! 那几个标记位），改内容仍只走本文件的方法 —— body 行级缓存只凭 `rev` 判断「这一行变没变」。

use super::{LineKind, ToolOutcome, next_rev, next_uid};

#[derive(Debug, Clone)]
pub struct LogLine {
    pub(super) kind: LineKind,
    pub(super) text: String,
    /// thinking 折叠态（默认折叠；Ctrl+E 切换全局展开）。
    pub(super) collapsed: bool,
    /// 工具行状态；仅供渲染分色与进度位，不参与文本（文本仍是 `tool_end_text` 的完整串）。
    pub(super) tool_state: ToolOutcome,
    /// 被折叠进一条过程摘要行（issue #369）：`true` = 整行不渲染，展开时逐字还原。
    /// 与 `collapsed`（一行折成一行预览）是两回事，见 [`Self::is_hidden`]。
    pub(super) hidden: bool,
    /// 用户用 `/fold` 显式展开过（issue #369）：后续自动折叠不再碰它。
    /// 没有这一位，展开的内容会在下一轮结束时被重新折回去 —— 用户意图被静默覆盖。
    pub(super) sticky_visible: bool,
    /// 中途答案（工具之前流出的助手正文，= Desktop 的 `turn-commentary-*` 行）：折叠时按过程行处理。
    pub(super) commentary: bool,
    /// 过程摘要行（`LineKind::Process`）的成员是否处于展开态：`false` = 折叠（`▸ `），
    /// `true` = 展开（`▾ `）。只对这一种行有意义；其它行恒为 `false`。
    ///
    /// 与 `collapsed` 刻意分开：那个是「一行折成一行预览」（thinking），把摘要行的
    /// 开合塞进去会让 `Ctrl+E` 的全局 thinking 切换顺手改掉过程段的开合。
    pub(super) run_open: bool,
    /// 行版本：内容 / 折叠 / 工具状态每变一次就换一个新值，供 body 行级缓存做指纹（O(1)）。
    /// 不用「文本长度」或逐行哈希：前者漏等长替换，后者每帧都要重算一遍全文。
    pub(super) rev: u64,
    /// 行的**身份**：创建时分配，内容改动、`/older` 前插平移都不改（见 [`next_uid`]）。
    ///
    /// `/detail` 的侧表与浮层按它作键 —— 用行号的话每次前插都要手工平移一遍。
    pub(super) uid: u64,
}

impl LogLine {
    /// `collapsed` 由调用方按全局 thinking 展开态传入（thinking 默认折叠，
    /// 用户 Ctrl+E 展开后新建的 thinking 行也应保持展开）。
    pub(super) fn new(kind: LineKind, text: &str, collapsed: bool) -> Self {
        Self {
            kind,
            text: text.to_string(),
            collapsed,
            // 非工具行没有状态可言；工具行由 `tool_start` 换成 `Running`。
            tool_state: ToolOutcome::Unknown,
            commentary: false,
            hidden: false,
            sticky_visible: false,
            run_open: false,
            rev: next_rev(),
            uid: next_uid(),
        }
    }

    /// 同上，但给定初始工具状态（回放的历史行 / 刚起的工具行）。
    pub(super) fn with_tool_state(
        kind: LineKind,
        text: &str,
        collapsed: bool,
        tool_state: ToolOutcome,
    ) -> Self {
        Self {
            tool_state,
            ..Self::new(kind, text, collapsed)
        }
    }

    /// 从落盘数据还原一行（历史回放）：文本与成败一次落定。
    pub(crate) fn replayed(
        kind: LineKind,
        text: &str,
        collapsed: bool,
        tool_ok: Option<bool>,
    ) -> Self {
        Self::with_tool_state(kind, text, collapsed, ToolOutcome::from_ok(tool_ok))
    }

    #[must_use]
    pub(crate) fn kind(&self) -> LineKind {
        self.kind
    }

    /// 行的身份（见 [`Self::uid`] 的字段说明）。
    #[must_use]
    pub(crate) fn uid(&self) -> u64 {
        self.uid
    }

    #[must_use]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub(crate) fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    #[must_use]
    pub(crate) fn tool_state(&self) -> ToolOutcome {
        self.tool_state
    }

    /// 行版本 —— body 行级缓存的指纹。
    #[must_use]
    pub(crate) fn rev(&self) -> u64 {
        self.rev
    }

    pub(super) fn touch(&mut self) {
        self.rev = next_rev();
    }

    pub(super) fn append(&mut self, delta: &str) {
        self.text.push_str(delta);
        self.touch();
    }

    /// 工具结果回填：文本与状态一起换。
    pub(super) fn finish(&mut self, text: String, ok: Option<bool>) {
        self.text = text;
        self.tool_state = ToolOutcome::from_ok(ok);
        self.touch();
    }

    /// 整行文本替换（旁注行的同轮改写，见 `state_context` 的 `note_context_trim`）。
    ///
    /// 与 `append` 分开：那里接的是增量，这里换的是整条公告（次数与两个数字都变了）。
    pub(super) fn set_text(&mut self, text: &str) {
        if self.text != text {
            self.text = text.to_string();
            self.touch();
        }
    }

    #[must_use]
    pub(crate) fn is_commentary(&self) -> bool {
        self.commentary
    }
    /// 标成中途答案（只由 `tools::mark_commentary_before_tools` 调；版本跟着换，body 缓存才不给旧行）。
    pub(super) fn mark_commentary(&mut self) {
        self.commentary = true;
        self.touch();
    }

    /// 折叠态变化（没变就不动版本，免得白白让缓存重建）。
    pub(super) fn set_collapsed(&mut self, collapsed: bool) {
        if self.collapsed != collapsed {
            self.collapsed = collapsed;
            self.touch();
        }
    }
}
