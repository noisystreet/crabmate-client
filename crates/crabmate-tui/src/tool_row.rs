//! 工具行「一行文案」的统一入口（#731）：实时 SSE 与历史回放都从这里拿那一行。
//!
//! 生成器是共享层 `crabmate-tool-card` 的 `tool_card_compact_text` —— **Desktop 用的
//! 同一份**。此前 TUI 直接印 serve 的 `summary`（英文、未重写），两端在同一状态下说
//! 两种话；#731 起一行文案的来源只剩这一个。
//!
//! 回退仍留在调用方：生成器给不出内容（空 name / 空摘要）时用 serve 的 `summary`
//! 或输出首行 —— 老 serve 的纯文本结果没有信封，也得有东西可画。

use crabmate_client_api::sse_dispatch::ToolResultInfo;
use crabmate_tool_card::{
    ToolCardInput, ToolCardLocale, compact_one_line, tool_card_compact_text,
    tool_signal_beside_tool,
};

/// 工具卡语言：TUI 界面文案固定中文（同 `keymap` 的取舍：措辞留端）。
const CARD_LOCALE: ToolCardLocale = ToolCardLocale::ZhHans;

/// SSE `tool_result` 载荷 → 工具卡展示输入（字段一一对应）。
///
/// 与 Desktop 的 `message_format::tool_card::tool_result_to_card_input` 同形：两处都只是
/// 逐字段搬运，`ToolResultInfo` 与 `ToolCardInput` 本就是同一份契约的两个视图。
pub(crate) fn card_input_from_result(info: &ToolResultInfo) -> ToolCardInput {
    ToolCardInput {
        name: info.name.clone(),
        goal_id: info.goal_id.clone(),
        tool_call_id: info.tool_call_id.clone(),
        result_version: info.result_version,
        summary: info.summary.clone(),
        output: info.output.clone(),
        ok: info.ok,
        exit_code: info.exit_code,
        error_code: info.error_code.clone(),
        failure_category: info.failure_category.clone(),
        structured_preview: info.structured_preview.clone(),
        tool_job_id: info.tool_job_id.clone(),
        tool_job_poll_url: info.tool_job_poll_url.clone(),
        tool_job_status: info.tool_job_status.clone(),
    }
}

/// 执行中（`TOOL_CALL_START`）的展示输入：`ok = None` + 空 output + **推导后**的 summary。
///
/// 与 Desktop 的运行态输入同形，所以「刚开始跑」与「跑完」是同一句式：展开区只多一段
/// 结果，而不是换一套模板重画。
pub(crate) fn card_input_running(
    name: &str,
    summary: &str,
    derived: Option<&str>,
) -> ToolCardInput {
    ToolCardInput {
        name: name.trim().to_string(),
        goal_id: None,
        tool_call_id: None,
        result_version: 1,
        summary: Some(derived.unwrap_or(summary).to_string()),
        output: String::new(),
        ok: None,
        exit_code: None,
        error_code: None,
        failure_category: None,
        structured_preview: None,
        tool_job_id: None,
        tool_job_poll_url: None,
        tool_job_status: None,
    }
}

/// 一行文案的**旁侧信号**：`compact_one_line(tool_card_compact_text(..))` → 再用
/// `tool_signal_beside_tool` 把「标签已经承担的名字」剥掉。
///
/// 取信号而不是整串 compact：TUI 的标签槽（`tool_label`）与 Desktop 的 chip 槽是同一件
/// 事，所以旁侧只要说明本身 —— 整串塞进 note 会印成 `命令执行 命令执行 git status`（去重
/// 之后则是 `命令执行 git status`，丢掉了 TUI 一贯的 `标签: 说明` 形态）。
///
/// `None` = 没有可读的说明（空 name、空摘要、compact 只有标题）：调用方据此回退到
/// serve 的 `summary` / 输出首行。
pub(crate) fn row_signal(input: &ToolCardInput) -> Option<String> {
    if input.name.trim().is_empty() {
        return None;
    }
    let compact = compact_one_line(&tool_card_compact_text(input, CARD_LOCALE));
    tool_signal_beside_tool(&input.name, &compact, CARD_LOCALE)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 执行中那一行也取**旁侧信号**：名字由标签承担，信号只留命令本身。
    #[test]
    fn running_signal_uses_the_derived_summary() {
        let input = card_input_running("run_command", "", Some("git status"));
        assert_eq!(row_signal(&input).as_deref(), Some("git status"));
    }

    /// 空 name / 空摘要时没有可读信号 —— 调用方据此回退到 serve 的 summary。
    #[test]
    fn blank_inputs_have_no_signal() {
        assert_eq!(row_signal(&card_input_running("  ", "x", None)), None);
        assert_eq!(row_signal(&card_input_running("read_file", "", None)), None);
    }
}
