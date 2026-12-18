//! transcript 渲染组：把助手正文 / thinking 块 / 工具行拼成主列 DOM 的那一层。
//!
//! 自 `chat/` 顶层搬入（#660），`tui_` 前缀在 #667 去掉（目录已表达分组；
//! 「tui」原本只是行 / 块模型沿用 TUI 行语义的历史命名，这些代码与终端无关）。
//!
//! 分组：
//! - [`line_markdown`] / [`body_chunks`] / [`body_parse_cache`]：Markdown → 安全 HTML 的块切分与增量解析缓存；
//! - [`body_dom`] / [`stream_dom_sync`]：把块写进 DOM 的增量同步（每 token 合帧）；
//! - [`stream_view`] / [`transcript_sync`]：视图根与 transcript 行同步；
//! - [`thinking_block`] / [`tool_process`] / [`diff_render`] / [`actions_bar`]：thinking 折叠块、
//!   工具行摘要、写盘工具卡的 diff 着色、回合动作条。
//!
//! 消费者在 `chat` 层的有 `column` / `message_turn_menu` / `upload::user_images`，因此
//! [`actions_bar`] / [`line_markdown`] / [`stream_view`] 用 `pub(super) mod` 只外露到 `chat`；
//! 其余模块保持私有（`pub(super)` 项随之收在本组内，不放宽）。
//!

pub(super) mod actions_bar;
mod body_chunks;
mod body_dom;
mod body_parse_cache;
mod diff_render;
mod find_reveal;
mod fold_sync;
pub(super) mod line_markdown;
mod mount_state;
mod section_html_cache;
pub(super) mod stream_dom_sync;
pub(super) mod stream_view;
mod thinking_block;
mod tool_process;
mod transcript_sync;
