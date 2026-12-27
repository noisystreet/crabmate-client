//! 「这一行工具卡指向哪个文件」（issue #845 项 4）。
//!
//! 两端都要回答同一个问题：Desktop 的 *Open this file* 路径链接、TUI 的「在 `/editor` 打开」。
//! 规则只写一份 —— 放这里（`serde_json`-only，不碰 DOM / IO / 契约 crate）。

use serde_json::Value;

use crate::ToolCardInput;

/// 工具卡指向的文件（工作区相对路径）；取不到就是 `None`。
///
/// 只认两个**结构化**来源，按可靠性排序：
///
/// 1. `structured_preview.files[].path` —— 写类工具的 diff 预览（`preview: workspace_write_diff`）。
///    多文件时取**第一个**：那是用户刚看到改动的那一行，也是 `apply_patch` 的主路径。
/// 2. `output` 首行 `crabmate_tool_output` 头里的 `path` —— `read_file` 那类只读工具。
///
/// 不从 `summary` / 自由文本里抠路径：那是猜，猜错了就会把用户送去打开一个不存在的文件。
#[must_use]
pub fn primary_path(input: &ToolCardInput) -> Option<String> {
    preview_first_path(input).or_else(|| header_path(input))
}

/// ① 写类工具：`structured_preview.files[0].path`。
fn preview_first_path(input: &ToolCardInput) -> Option<String> {
    let files = input
        .structured_preview
        .as_ref()?
        .get("files")?
        .as_array()?;
    let path = files.first()?.get("path")?.as_str()?;
    clean(path)
}

/// ② 只读工具：`output` 首行那个 `crabmate_tool_output` JSON 头里的 `path`。
///
/// 头之后是正文，所以只解析**第一行**；头本身不是 JSON（老 serve / 纯文本结果）就没有。
fn header_path(input: &ToolCardInput) -> Option<String> {
    let first = input.output.lines().next()?;
    let head: Value = serde_json::from_str(first).ok()?;
    clean(head.get("path")?.as_str()?)
}

/// 空白与空串不算路径（`path: ""` 在头里出现过）。
fn clean(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str, output: &str) -> ToolCardInput {
        ToolCardInput {
            name: name.to_string(),
            goal_id: None,
            tool_call_id: None,
            result_version: 1,
            summary: None,
            output: output.to_string(),
            ok: Some(true),
            exit_code: None,
            error_code: None,
            failure_category: None,
            structured_preview: None,
            tool_job_id: None,
            tool_job_poll_url: None,
            tool_job_status: None,
        }
    }

    /// 写类工具：路径来自 `structured_preview.files[].path`（多文件取第一个）。
    #[test]
    fn write_preview_gives_the_first_file_path() {
        let mut card = input("apply_patch", "改了两个文件");
        card.structured_preview = Some(serde_json::json!({
            "preview": "workspace_write_diff",
            "files": [{"path": "src/a.rs", "unified_diff": "--- a"}, {"path": "src/b.rs"}]
        }));
        assert_eq!(primary_path(&card).as_deref(), Some("src/a.rs"));
    }

    /// 只读工具：路径来自 `output` 首行的 `crabmate_tool_output` 头。
    #[test]
    fn read_header_gives_the_path() {
        let card = input(
            "read_file",
            "{\"kind\":\"crabmate_tool_output\",\"tool\":\"read_file\",\"version\":1,\"path\":\"README.md\"}\n1|# hi\n2|",
        );
        assert_eq!(primary_path(&card).as_deref(), Some("README.md"));
    }

    /// 预览优先于输出头：两者都在时取预览（那是这一行主打的产物）。
    #[test]
    fn the_preview_wins_over_the_header() {
        let mut card = input(
            "apply_patch",
            "{\"kind\":\"crabmate_tool_output\",\"path\":\"old.rs\"}",
        );
        card.structured_preview = Some(serde_json::json!({
            "files": [{"path": "new.rs"}]
        }));
        assert_eq!(primary_path(&card).as_deref(), Some("new.rs"));
    }

    /// 两个来源都没有 / 是空白 / 头不是 JSON：`None`（调用方据此把入口藏起来，别开空壳）。
    #[test]
    fn no_structured_source_means_no_path() {
        assert_eq!(
            primary_path(&input("run_command", "命令：git status\n退出码：0")),
            None
        );
        assert_eq!(
            primary_path(&input(
                "read_file",
                "{\"kind\":\"crabmate_tool_output\",\"path\":\"  \"}"
            )),
            None,
            "空白路径不算"
        );
        let mut card = input("apply_patch", "");
        card.structured_preview = Some(serde_json::json!({"files": []}));
        assert_eq!(primary_path(&card), None, "files 为空");
    }
}
