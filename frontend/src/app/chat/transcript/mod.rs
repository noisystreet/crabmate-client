//! transcript 渲染组：把助手正文 / thinking 块 / 工具行拼成主列 DOM 的那一层。
//!
//! 自 `chat/` 顶层搬入（#660），**只搬位置不改逻辑**。模块名保留 `tui_` 前缀——它是历史
//! 命名（行 / 块模型沿用 TUI 的行语义），去前缀会与「零行为变化」混在一个 PR 里，
//! 留给后续独立改动。
//!
//! 分组：
//! - [`tui_line_markdown`] / [`tui_body_chunks`] / [`tui_body_parse_cache`]：Markdown → 安全 HTML
//!   的块切分与增量解析缓存；
//! - [`tui_body_dom`] / [`tui_stream_dom_sync`]：把块写进 DOM 的增量同步（每 token 合帧）；
//! - [`tui_stream_view`] / [`tui_transcript_sync`]：视图根与 transcript 行同步；
//! - [`tui_thinking_block`] / [`tui_tool_process`] / [`tui_diff_render`] / [`tui_actions_bar`]：
//!   thinking 折叠块、工具行摘要、写盘工具卡的 diff 着色、回合动作条。
//!
//! 消费者在 `chat` 层的有 `column` / `message_turn_menu` / `user_upload_images`，因此
//! [`tui_actions_bar`] / [`tui_line_markdown`] / [`tui_stream_view`] 用 `pub(super) mod`
//! 只外露到 `chat`；其余模块保持私有（`pub(super)` 项随之收在本组内，不放宽）。

pub(super) mod tui_actions_bar;
mod tui_body_chunks;
mod tui_body_dom;
mod tui_body_parse_cache;
mod tui_diff_render;
pub(super) mod tui_line_markdown;
pub(super) mod tui_stream_dom_sync;
pub(super) mod tui_stream_view;
mod tui_thinking_block;
mod tui_tool_process;
mod tui_transcript_sync;
