//! `/detail` 的两个类型：侧表的值（`ToolDetail`）与浮层状态（`DetailOverlay`）。
//!
//! 拆成 `state` 的子模块只为压那里贴着 920 行的门禁；语义上它们是 `UiState` 的
//! `tool_details` / `detail` 两个字段的载荷，所以仍然从 `state` re-export。
//!
//! 与 `fold` 的分工：折叠改「哪些行可见」（可逆开合），详情只读一行现成文本。
//! 行为测试在 `tools/tests.rs`：侧表的写入、截断与淘汰都是 `tool_end` 做的，那里才拿得到
//! 私有 `evict_details` 与 `DETAIL_MAX_CHARS`。

/// 一次工具调用的完整输出（`/detail` 的数据源，issue #428 第 3 条）。
#[derive(Debug, Clone)]
pub struct ToolDetail {
    /// 正文（已在存入时按 `state_tools::DETAIL_MAX_CHARS` 截断）。
    pub text: String,
    /// 是否被 TUI 的内存上限截断 —— 浮层尾行据此说明「看到的不一定是全部」，
    /// 而不是让用户以为工具就只输出了这些。
    pub truncated: bool,
}

/// `/detail` 浮层：把某次工具调用的输出原文铺在主区，可滚动、只读。
///
/// 按**行的 uid** 指认那一行（issue #849）：行号会在 `/older` 前插时平移，uid 不会。
/// 标题在打开时从那一行抄一份 —— 之后行被折叠 / 前插 / 截断，浮层里的「这是哪一次调用」
/// 也不跟着变。
#[derive(Debug, Clone)]
pub struct DetailOverlay {
    /// 被展开那一行的 uid（`LineKind::Tool`）。
    pub uid: u64,
    /// 打开时那一行的文本（浮层标题用）。
    pub title: String,
    /// 折行后的滚动起点（渲染侧按可用高度再夹一次上界）。
    pub scroll: usize,
}
