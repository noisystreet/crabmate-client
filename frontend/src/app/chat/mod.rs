//! 聊天主路径：主列视图、输入与流式、`wire_*` 接线（滚动、查找、时间线）。
//!
//! 属于 `frontend/src/app/chat/` 域（域划分与目录预算见 `AGENTS.md` 的 Coding Rules 与 `scripts/layout_budget.txt`）；[`ChatSessionSignals`](crate::chat_session_state::ChatSessionSignals) 仍在 crate 根以便与会话模态等共用。
//!
//! 直接子文件按用途分组：`chat_image_*`（图片落盘与灯箱）、`composer*`（输入与流式）、
//! `scroll*` / `find*` / `stream_*`（滚动、查找、流控）、`tui_*`（transcript 渲染）、
//! `wire_*`（接线）、`conversation_*`（serve 侧会话的水合、分页与 token 回填）、
//! `upload_plan` / `upload_src`（上传计划与来源）、`actions`（消息动作）。
//!
//! **`ChatSessionSignals` 故意留在 crate 根**（`crate::chat_session_state`）：它被 9 个域
//! 共 87 处引用（chat / shell / session / workspace / app_signals / settings / ide / sidebar_nav），
//! 搬进本域会让几乎所有域反向依赖 `app::chat` —— 那是「上帝模块」，不是清晰边界（#643 的取舍）。

pub(crate) mod actions;
mod chat_image_blob_io;
mod chat_image_filename;
mod chat_image_lightbox;
mod column;
mod column_keyboard;
mod composer;
pub(crate) mod composer_file_drop;
mod composer_follow_up;
mod composer_image_upload;
mod composer_input_stack;
mod composer_mirror;
mod composer_pending_images;
mod composer_slash_control;
mod composer_slash_menu;
mod composer_stream;
mod composer_uploading_images;
mod composer_wires;
pub(crate) mod conversation_hydrate;
pub(crate) mod conversation_hydrate_timeline;
pub(crate) mod conversation_messages_page;
pub(crate) mod conversation_prompt_tokens_apply;
mod find;
mod find_bar;
mod find_highlight;
mod foreground_stream_action;
mod handles;
mod message_row_actions;
mod message_turn_menu;
mod scroll;
mod scroll_follow;
mod scroll_shell;
mod session_hydrate;
mod session_storage;
mod stream_follow_up_gates;
mod stream_user_abort;
mod stream_visibility_resume;
mod tui_actions_bar;
mod tui_body_chunks;
mod tui_body_dom;
mod tui_body_parse_cache;
mod tui_diff_render;
mod tui_line_markdown;
mod tui_stream_dom_sync;
mod tui_stream_view;
mod tui_thinking_block;
mod tui_tool_process;
mod tui_transcript_sync;
pub(crate) mod turn_lifecycle;
pub(crate) mod upload_plan;
pub(crate) mod upload_src;
mod user_message_edit;
mod user_upload_images;
pub(crate) mod wire_chat_domain;
pub(crate) mod wire_chat_session_lifecycle;
mod workspace_image_hydrate;
pub use handles::{ChatColumnShell, ComposerStreamShell};

pub(crate) use handles::ChatComposerWires;

pub(crate) use column::chat_column_view;
pub(crate) use find_bar::ChatFindBar;
pub(crate) use session_hydrate::bump_session_hydrate_nonce;
