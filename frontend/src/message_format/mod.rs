//! 消息与工具摘要的展示用字符串处理（含 `agent_reply_plan` 围栏与流式缓冲语义）。
//!
//! - [`plain`]：与角色无关的行级整理
//! - [`display`]：助手/用户/系统正文管道（内分 `plan_fence` / `thinking_strip` / `message_ex`）
//!
//! 工具卡展示输入（`ToolResultInfo → ToolCardInput`）的搬运在共享层
//! `crabmate_client_api::tool_card_input`（#737 ③），本模块不再有 `tool_card` 子模块。

mod display;
pub(crate) mod file_ref_display;
mod plain;
mod skill_slash_display;
mod stored_message;
mod tool_envelope;

pub(crate) use skill_slash_display::parse_user_skill_slash;

pub(crate) use crabmate_tool_card::strip_ansi_codes;
#[cfg(test)]
pub(crate) use display::assistant_text_for_display;
pub(crate) use display::{
    assistant_message_text_for_display_ex_with_body_strings,
    assistant_message_think_answer_for_display_ex_with_body_strings, message_text_for_display_ex,
    message_think_answer_for_display_ex, stored_message_is_staged_planner_round,
};
#[cfg(test)]
pub(crate) use display::{
    assistant_thinking_body_and_answer_raw, filter_assistant_thinking_markers_for_display,
};
pub(crate) use stored_message::tool_stored_text_from_result_info;
pub(crate) use tool_envelope::{
    format_tool_role_content_for_stored_message, stored_tool_message_compact_text,
    stored_tool_message_detail_text, tool_result_info_from_stored_content,
};
