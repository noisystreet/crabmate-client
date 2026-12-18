//! 工具结果写入 [`crate::storage::StoredMessage`] 的**单一入口**（SSE 与水合共用）。

pub use crabmate_tool_card::{ToolStoredText, tool_stored_text};

use crate::i18n::Locale;
use crate::sse_dispatch::ToolResultInfo;

use crabmate_client_api::tool_card_input::tool_card_input_from_result;

/// 由 SSE [`ToolResultInfo`] 生成与持久化一致的展示字段。
#[must_use]
pub fn tool_stored_text_from_result_info(info: &ToolResultInfo, loc: Locale) -> ToolStoredText {
    let card_loc = match loc {
        Locale::ZhHans => crabmate_tool_card::ToolCardLocale::ZhHans,
        Locale::En => crabmate_tool_card::ToolCardLocale::En,
    };
    tool_stored_text(&tool_card_input_from_result(info), card_loc)
}
