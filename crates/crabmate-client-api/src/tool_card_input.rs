//! 工具结果的**展示输入**搬运（`#737` ③）：`ToolResultInfo`（SSE 载荷 DTO）→ `ToolCardInput`。
//!
//! 两类已经共享（`sse_dispatch::ToolResultInfo`、`crabmate_tool_card::ToolCardInput`），
//! 中间这段「逐字段搬运」此前两端各写一份（frontend 的 `message_format::tool_card` 与
//! TUI 的 `tool_row`），字段一律手工对齐 —— 契约增删字段时靠编译器在本文件里报错，而不是
//! 靠两份字面量各自改。
//!
//! # 依赖方向（#737 ③ 拍板）
//!
//! 边是 **`crabmate-client-api → crabmate-tool-card`**：展示 crate 保持 `serde_json`-only
//! （不拖契约 crate），而 `ToolResultInfo` 属共享 DTO 层，所以由共享层去够展示 crate。
//! 这条边记在 `AGENTS.md` 的边界段。
//!
//! 本模块只做字段搬运，不含文案与渲染（措辞留端）。

use crabmate_tool_card::ToolCardInput;

use crate::sse_dispatch::ToolResultInfo;

/// SSE `tool_result` 载荷 → 工具卡展示输入（字段一一对应）。
#[must_use]
pub fn tool_card_input_from_result(info: &ToolResultInfo) -> ToolCardInput {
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
/// 与 [`tool_card_input_from_result`] 同形（同句式）：展开区只多一段结果，而不是换一套模板
/// 重画，所以这一态也由共享层拼，别让两端各写一份字面量。
///
/// `goal_id` / `tool_call_id` 只有 Desktop 拿得到（TUI 的 `TOOL_CALL_START` 帧不带），
/// 拿不到就传 `None`。
#[must_use]
pub fn tool_card_input_running(
    name: &str,
    summary: &str,
    derived: Option<&str>,
    goal_id: Option<String>,
    tool_call_id: Option<String>,
) -> ToolCardInput {
    ToolCardInput {
        name: name.trim().to_string(),
        goal_id,
        tool_call_id,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// **全字段非默认**的载荷：任何一个字段在搬运里被漏掉 / 写错，下面的断言就会红。
    fn info() -> ToolResultInfo {
        ToolResultInfo {
            name: "run_command".into(),
            goal_id: Some("goal-1".into()),
            tool_call_id: Some("tc-1".into()),
            result_version: 2,
            summary: Some("serve 的摘要".into()),
            output: "命令：git status".into(),
            ok: Some(true),
            exit_code: Some(0),
            error_code: Some("E_NOPE".into()),
            failure_category: Some("invalid_input".into()),
            structured_preview: Some(serde_json::json!({"truncated": false})),
            tool_job_id: Some("job-1".into()),
            tool_job_poll_url: Some("/tools/jobs/job-1".into()),
            tool_job_status: Some("queued".into()),
        }
    }

    #[test]
    fn result_maps_field_for_field() {
        let i = info();
        let card = tool_card_input_from_result(&i);
        assert_eq!(card.name, i.name);
        assert_eq!(card.goal_id, i.goal_id);
        assert_eq!(card.tool_call_id, i.tool_call_id);
        assert_eq!(card.result_version, i.result_version);
        assert_eq!(card.summary, i.summary);
        assert_eq!(card.output, i.output);
        assert_eq!(card.ok, i.ok);
        assert_eq!(card.exit_code, i.exit_code);
        assert_eq!(card.error_code, i.error_code);
        assert_eq!(card.failure_category, i.failure_category);
        assert_eq!(card.structured_preview, i.structured_preview);
        assert_eq!(card.tool_job_id, i.tool_job_id);
        assert_eq!(card.tool_job_poll_url, i.tool_job_poll_url);
        assert_eq!(card.tool_job_status, i.tool_job_status);
    }

    /// 缺省字段原样落成 `None` / 空串 / `0`，不做任何「猜一个默认」（`result_version`
    /// 由 DTO 侧按契约补 1，这里不再兜一次）。
    #[test]
    fn missing_optional_fields_stay_absent() {
        let i = ToolResultInfo {
            name: "read_file".into(),
            goal_id: None,
            tool_call_id: None,
            result_version: 0,
            summary: None,
            output: String::new(),
            ok: None,
            exit_code: None,
            error_code: None,
            failure_category: None,
            structured_preview: None,
            tool_job_id: None,
            tool_job_poll_url: None,
            tool_job_status: None,
        };
        let card = tool_card_input_from_result(&i);
        assert_eq!(card.name, "read_file");
        assert!(card.goal_id.is_none() && card.tool_call_id.is_none());
        assert_eq!(card.result_version, 0);
        assert!(card.summary.is_none());
        assert!(card.ok.is_none());
        assert!(card.structured_preview.is_none());
    }

    /// 执行中那一态：名字 trim、`ok = None`、空 output、`result_version = 1`。
    #[test]
    fn running_input_is_the_running_shape() {
        let card = tool_card_input_running(
            "  run_command  ",
            "serve 摘要",
            Some("git status"),
            None,
            None,
        );
        assert_eq!(card.name, "run_command");
        assert_eq!(card.summary.as_deref(), Some("git status"), "derived 优先");
        assert!(card.ok.is_none());
        assert!(card.output.is_empty());
        assert_eq!(card.result_version, 1);
        assert!(card.goal_id.is_none() && card.tool_call_id.is_none());
        assert!(card.structured_preview.is_none() && card.tool_job_id.is_none());
    }

    /// 没有 `derived` 时回落到 serve 的 `summary`；Desktop 的两个 id 原样带过来（TUI 传 `None`）。
    #[test]
    fn running_input_falls_back_to_the_serve_summary_and_carries_ids() {
        let card = tool_card_input_running(
            "exec",
            "serve 摘要",
            None,
            Some("goal-1".into()),
            Some("tc-1".into()),
        );
        assert_eq!(card.summary.as_deref(), Some("serve 摘要"));
        assert_eq!(card.goal_id.as_deref(), Some("goal-1"));
        assert_eq!(card.tool_call_id.as_deref(), Some("tc-1"));
    }
}
