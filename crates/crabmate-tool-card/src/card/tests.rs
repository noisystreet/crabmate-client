use super::{
    tool_card_compact_text, tool_card_text, tool_detail_presentable,
    tool_detail_scrub_row_redundancy, tool_detail_text, tool_signal_beside_title,
    tool_signal_beside_tool, tool_signal_from_output,
};
use crate::ToolCardInput;
use crate::locale::ToolCardLocale;
use serde_json::json;

fn mk(summary: &str) -> ToolCardInput {
    ToolCardInput {
        name: "run_command".to_string(),
        goal_id: None,
        tool_call_id: None,
        result_version: 1,
        summary: Some(summary.to_string()),
        output: String::new(),
        ok: Some(true),
        exit_code: Some(0),
        error_code: None,
        failure_category: None,
        structured_preview: None,
        tool_job_id: None,
        tool_job_poll_url: None,
        tool_job_status: None,
    }
}

#[test]
fn compact_snake_tool_skips_pipe_when_summary_hyphen_cli_dup() {
    let mut info = mk("");
    info.name = "pre_commit_run".to_string();
    info.summary = Some("pre_commit_run\n\npre-commit run".to_string());
    let compact = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(
        !compact.contains('｜'),
        "不应拼出 snake 与 CLI 同义的两段: {compact:?}"
    );
    let detail = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(
        !detail.contains("pre_commit_run\n\npre-commit run"),
        "详情不应叠两行同义: {detail:?}"
    );
}

#[test]
fn compact_git_diff_keeps_paren_suffix_without_dup_cli_head() {
    let mut info = mk("");
    info.name = "git_diff".to_string();
    info.summary =
        Some("git diff (working): frontend/src/message_format/tool_card/mod.rs".to_string());
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(
        out.contains("(working): frontend/src/message_format/tool_card/mod.rs"),
        "应保留参数后缀: {out:?}"
    );
    assert!(
        !out.contains("git diff (working)"),
        "不应重复整段 CLI 头: {out:?}"
    );
    assert!(out.starts_with("git_diff"), "compact={out:?}");
}

#[test]
fn terminal_session_success_detail_shows_command_and_capture() {
    let mut info = mk("✅ terminal_session 成功: terminal_session exec python3");
    info.name = "terminal_session".to_string();
    info.summary = Some("terminal_session exec python3 -c \"print('Hello, World!')\"".to_string());
    info.output = "Hello, World!\n".to_string();
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(
        out.starts_with("$ python3 -c \"print('Hello, World!')\""),
        "unexpected detail head: {out:?}"
    );
    assert!(out.contains("Hello, World!"));
    assert!(!out.contains("交互终端"));
    assert!(!out.contains("terminal_session exec"));
}

#[test]
fn create_file_detail_shows_write_diff_and_strips_json_line_from_raw() {
    let mut info = mk("✅ create_file 成功");
    info.name = "create_file".to_string();
    let header = json!({
        "kind": "crabmate_tool_output",
        "tool": "create_file",
        "version": 1,
        "preview": "workspace_write_diff",
        "files": [{
            "path": "a.rs",
            "unified_diff": "--- a/a.rs\n+++ b/a.rs\n+fn x() {}\n",
            "truncated": false
        }],
        "preview_truncated": false
    });
    let line1 = serde_json::to_string(&header).unwrap();
    info.structured_preview = Some(header);
    info.output = format!("{line1}\n路径：a.rs\n已创建");
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("变更预览"));
    assert!(out.contains("```diff"));
    assert!(!out.contains("crabmate_tool_output"));
    assert!(out.contains("路径：a.rs"));
}

#[test]
fn run_command_success_detail_shell_title_skips_dup_cmd_line() {
    let mut info = mk("git diff --cached --stat");
    info.output =
        "命令：git diff --cached --stat\n退出码：0\n标准输出：\n  foo.rs | 1 +\n".to_string();
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(
        out.starts_with("$ git diff --cached --stat"),
        "unexpected head: {out:?}"
    );
    assert!(
        !out.contains("命令执行"),
        "should not use generic title: {out}"
    );
    assert!(
        !out.contains("命令：git diff"),
        "should drop duplicate 命令 line: {out}"
    );
    assert!(out.contains("退出码：0"), "{out}");
    assert!(out.contains("foo.rs"), "{out}");
}

/// #767：多行 `script` 的 invocation 不得只取首行 —— compact 信号与详情标题 `$ …` 都要完整，
/// 且正文不得再重复同一段脚本。
///
/// 摘要按 Server 真实形态折成一行（`fold_and_cap_summary_line`），而 output 的回显跨多行。
#[test]
fn multiline_script_invocation_kept_whole_in_compact_and_detail() {
    let mut info = mk("set -e cd /repo && ls | head -3");
    info.name = "run_command".to_string();
    info.output =
        "命令：set -e\ncd /repo && ls | head -3\n退出码：0\n标准输出：\nAGENTS.md\n".to_string();
    let compact = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(
        compact.contains("set -e cd /repo && ls | head -3"),
        "compact 只剩首行: {compact:?}"
    );
    assert!(!compact.contains('\n'), "compact 必须是一行: {compact:?}");
    let detail = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(
        detail.starts_with("$ set -e\ncd /repo && ls | head -3"),
        "detail 标题只剩首行: {detail:?}"
    );
    assert!(
        !detail.contains("命令：set -e"),
        "回显段应整段去掉: {detail:?}"
    );
    assert_eq!(
        detail.matches("ls | head -3").count(),
        1,
        "脚本不应在详情里出现两次: {detail:?}"
    );
    assert!(detail.contains("退出码：0"), "{detail:?}");
    assert!(detail.contains("AGENTS.md"), "{detail:?}");
}

/// 无 `命令：` 回显（老 serve / 纯文本结果）时，多行 invocation 仍从
/// `structured_preview.invocation` 取到，且不因去重而丢掉退出码段。
#[test]
fn multiline_script_invocation_from_structured_preview_when_no_echo() {
    let mut info = mk("tool: run_command");
    info.name = "run_command".to_string();
    info.output = "退出码：0\n标准输出：\nAGENTS.md\n".to_string();
    info.structured_preview = Some(serde_json::json!({
        "schema": "run_command_exit_v1",
        "invocation": "set -e\ncd /repo\nls | head -3"
    }));
    let compact = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(
        compact.contains("set -e cd /repo ls | head -3"),
        "compact={compact:?}"
    );
    let detail = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(
        detail.starts_with("$ set -e\ncd /repo\nls | head -3"),
        "detail={detail:?}"
    );
    assert!(detail.contains("退出码：0"), "{detail:?}");
    assert!(detail.contains("AGENTS.md"), "{detail:?}");
}

/// #767：多行 invocation 的 `$ …` 标题块**不得**按「行文案的回显」剥掉 —— 旧判据
/// `one.starts_with(cmd)` 会把 `$ set -e` 误判成回显，脚本首行之外的排版信息随之丢失。
#[test]
fn multiline_script_detail_keeps_the_shell_title_block() {
    let mut info = mk("set -e cd /repo && ls | head -3");
    info.name = "run_command".to_string();
    info.output =
        "命令：set -e\ncd /repo && ls | head -3\n退出码：0\n标准输出：\nAGENTS.md\n".to_string();
    // TUI / Desktop 传的是工具行上那一句（折叠后的旁侧信号）。
    let one_line = "set -e cd /repo && ls | head -3";
    let detail = tool_detail_text(&info, one_line, ToolCardLocale::ZhHans, false);
    assert!(
        detail.starts_with("$ set -e\ncd /repo && ls | head -3"),
        "多行标题块被当成回显剥掉了: {detail:?}"
    );
    assert!(detail.contains("退出码：0"), "{detail:?}");
    assert!(detail.contains("AGENTS.md"), "{detail:?}");
}

/// 单行命令的 `$ <cmd>` 与工具行那一句是同一信息 → 详情里照旧剥掉（行为不变）。
#[test]
fn single_line_shell_echo_is_still_dropped_from_detail() {
    let detail = tool_detail_scrub_row_redundancy(
        "run_command",
        "命令执行\n\n$ git diff --cached --stat\n\n退出码：0",
        "git diff --cached --stat",
        ToolCardLocale::ZhHans,
    );
    assert!(!detail.contains("$ git diff"), "{detail:?}");
    assert!(!detail.contains("命令执行"), "{detail:?}");
    assert!(detail.contains("退出码：0"), "{detail:?}");
}

/// 超时 / 取消在 `命令：` 前面多一行提示（Server `split_invocation_and_body` 用
/// `find("命令：")` 定位）：客户端也要取到 invocation，且提示行留在正文里、不被剥掉。
#[test]
fn notice_line_before_the_echo_still_yields_the_invocation() {
    let mut info = mk("sleep 30");
    info.name = "run_command".to_string();
    info.ok = Some(false);
    info.exit_code = Some(-1);
    info.output =
        "命令执行超时（5 秒）；子进程已发送终止信号。\n命令：sleep 30\n退出码：-1\n".to_string();
    let compact = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(compact.contains("sleep 30"), "compact={compact:?}");
    let detail = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(detail.contains("命令执行超时"), "提示行应保留: {detail:?}");
    assert!(detail.contains("退出码：-1"), "{detail:?}");
}

/// `命令：` 后为空（invocation 以换行开头）时后续行并入 invocation —— 与 Server 同口径
/// （`split_invocation_and_body` 从 `命令：` 之后一路吃到终止标记）。
#[test]
fn empty_echo_head_absorbs_the_following_lines() {
    let mut info = mk("ls | head -3");
    info.name = "run_command".to_string();
    info.output = "命令：\nls | head -3\n退出码：0\n标准输出：\nAGENTS.md\n".to_string();
    let detail = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(detail.starts_with("$ ls | head -3"), "{detail:?}");
    assert!(detail.contains("退出码：0"), "{detail:?}");
}

/// 终止标记不止 `退出码：`：`标准错误：` 与 `(无输出)` 同样结束 invocation 回显。
#[test]
fn echo_stops_at_stderr_and_empty_output_markers() {
    let mut info = mk("set -e cd /repo");
    info.name = "run_command".to_string();
    info.output = "命令：set -e\ncd /repo\n标准错误：\nboom\n退出码：1\n".to_string();
    let detail = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(detail.starts_with("$ set -e\ncd /repo\n"), "{detail:?}");
    assert!(detail.contains("标准错误："), "{detail:?}");
    assert!(
        !detail.contains("cd /repo\nboom"),
        "invocation 不该吃到 stdio: {detail:?}"
    );

    let mut ok = mk("pwd");
    ok.name = "run_command".to_string();
    ok.output = "命令：pwd\n(无输出)\n退出码：0\n".to_string();
    let compact = tool_card_compact_text(&ok, ToolCardLocale::ZhHans);
    assert!(
        compact.contains("pwd") && !compact.contains("(无输出)"),
        "compact={compact:?}"
    );
}

#[test]
fn git_status_success_detail_appends_raw_stdout() {
    let mut info = mk("✅ git_status 成功");
    info.name = "git_status".to_string();
    info.summary = Some("git status".to_string());
    info.output = "On branch main\nnothing to commit, working tree clean\n".to_string();
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("On branch main"), "{out}");
    assert!(out.contains("working tree clean"), "{out}");
}

#[test]
fn compact_git_status_skips_pipe_when_signal_is_cli_spelling_of_tool_id() {
    let mut info = mk("");
    info.name = "git_status".to_string();
    info.summary = Some("git status".to_string());
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(
        !out.contains("｜"),
        "不应拼出 tool_id 与摘要 CLI 的重复两段: {out:?}"
    );
    assert_eq!(out, "git_status");
}

#[test]
fn git_status_detail_skips_redundant_summary_body_before_raw() {
    let mut info = mk("");
    info.name = "git_status".to_string();
    info.summary = Some("git status".to_string());
    info.output = "On branch main\n".to_string();
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(
        !out.contains("git_status\n\ngit status"),
        "详情不应叠两行同义: {out:?}"
    );
    assert!(out.contains("On branch main"), "{out}");
}

#[test]
fn rewrite_raw_success_summary_to_readable_text() {
    let s = "✅ run_command 成功: 退出码：0 标准输出： build CMakeLists.txt main.cpp";
    let out = tool_card_text(&mk(s), ToolCardLocale::ZhHans);
    assert!(out.starts_with("命令执行"));
    assert!(!out.starts_with("命令执行完成"));
    assert!(!out.contains("run_command 已完成"));
    assert!(out.contains("输出：build CMakeLists.txt main.cpp"));
    assert!(!out.contains("完成了什么"));
    assert!(!out.contains("已成功完成"));
    assert!(!out.contains("✅"));
}

#[test]
fn failed_tool_uses_standardized_sections() {
    let mut info = mk("❌ run_command 失败: 退出码：1 标准错误： permission denied");
    info.ok = Some(false);
    info.exit_code = Some(1);
    info.error_code = Some("command_failed".to_string());
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("发生了什么"));
    assert!(out.contains("影响范围"));
    assert!(out.contains("建议下一步"));
}

#[test]
fn failed_non_whitelist_tool_appends_full_output_block() {
    let mut info = mk("");
    // read_file 在跳过列表中：失败时走「完整输出」标题块，而非先整段拼接 output。
    info.name = "read_file".to_string();
    info.summary = Some("❌ read_file 失败: not found".to_string());
    info.ok = Some(false);
    info.output = "no such path: missing.rs".to_string();
    info.error_code = Some("not_found".to_string());
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(
        out.contains("完整输出"),
        "expected heading in detail text: {out}"
    );
    assert!(out.contains("no such path: missing.rs"));
}

#[test]
fn cargo_check_success_detail_appends_raw_stdout() {
    let mut info = mk("✅ cargo_check 成功");
    info.name = "cargo_check".to_string();
    info.summary = Some("cargo check --message-format=short".to_string());
    info.output = "    Checking foo v0.1.0\n    Finished dev [unoptimized] target(s)\n".to_string();
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("Checking foo"), "{out}");
    assert!(out.contains("Finished dev"), "{out}");
}

#[test]
fn compact_text_stays_single_line_and_no_template_headers() {
    let s = "✅ run_command 成功: 退出码：0 标准输出： build CMakeLists.txt";
    let out = tool_card_compact_text(&mk(s), ToolCardLocale::ZhHans);
    assert!(!out.contains("完成了什么"));
    assert!(!out.contains('\n'));
    assert!(!out.contains("run_command 已完成"));
}

#[test]
fn compact_run_command_prefers_invocation_from_output() {
    let mut info = mk("cargo check");
    info.name = "run_command".to_string();
    info.output = "命令：cargo check --workspace\n退出码：0\n(无输出)\n".to_string();
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("命令执行"));
    assert!(out.contains("cargo check --workspace"), "compact={out}");
    assert!(
        !out.contains("命令  cargo") && !out.contains("命令 ｜ cargo"),
        "不应重复「命令」标签: compact={out}"
    );
}

#[test]
fn compact_run_command_uses_structured_preview_invocation() {
    let mut info = mk("tool: run_command");
    info.name = "run_command".to_string();
    info.output = "退出码：0\n(无输出)\n".to_string();
    info.structured_preview = Some(serde_json::json!({
        "schema": "run_command_exit_v1",
        "invocation": "cargo test --all -- --nocapture"
    }));
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(
        out.contains("cargo test --all -- --nocapture"),
        "compact={out}"
    );
}

#[test]
fn compact_read_dir_uses_short_human_signal() {
    let mut info = mk("✅ read_dir 成功: 目录： . 总计遍历： 0，展示： 0");
    info.name = "read_dir".to_string();
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("读取目录"));
    assert!(!out.contains("读取目录完成"));
    assert!(out.contains(". 0 项"));
    assert!(
        !out.contains("读取目录 目录"),
        "不应重复「目录」标签: compact={out}"
    );
}

#[test]
fn compact_read_file_uses_path_and_line_count() {
    let mut info = mk("✅ read_file 成功: 路径： src/main.cpp 行数： 128");
    info.name = "read_file".to_string();
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("读取文件"));
    assert!(!out.contains("读取文件完成"));
    assert!(out.contains("src/main.cpp 128 行"));
}

#[test]
fn compact_read_file_parses_english_summary_line() {
    let mut info = mk("read file: src/lib.rs [1-10]");
    info.name = "read_file".to_string();
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("读取文件"));
    assert!(
        out.contains("src/lib.rs"),
        "应展示路径而非占位「文件」: compact={out}"
    );
    assert!(!out.contains("读取文件  文件") && !out.contains("读取文件 ｜ 文件"));
}

#[test]
fn compact_copy_file_shows_from_to_without_extra_label() {
    let mut info = mk("✅ copy_file 成功");
    info.name = "copy_file".to_string();
    info.output = "从→到：a.txt → b.txt\n已复制（12 字节）".to_string();
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("a.txt → b.txt"), "compact 应含源→目标: {out}");
    assert!(!out.contains("从→到"), "不应再叠「从→到」标签: {out}");
}

#[test]
fn compact_read_file_prefers_json_header_in_output() {
    let hdr = r#"{"kind":"crabmate_tool_output","tool":"read_file","version":1,"path":"README.md","start_line":1,"end_line_shown":20,"line_count_returned":20,"total_lines":200,"truncated_by_max_lines":false,"has_more":true,"file_empty":false}"#;
    let mut info = mk("");
    info.name = "read_file".to_string();
    info.summary = Some("read file: README.md".to_string());
    info.output = format!("{hdr}\n文件: README.md\n总行数: 200\n...\n");
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("README.md 200 行"), "compact={out}");
}

#[test]
fn compact_read_file_shows_the_skill_directory_instead_of_skill_md() {
    let hdr = r#"{"kind":"crabmate_tool_output","tool":"read_file","version":1,"path":".crabmate/skills/api-design/SKILL.md","start_line":1,"end_line_shown":20,"line_count_returned":20,"total_lines":120,"truncated_by_max_lines":false,"has_more":true,"file_empty":false}"#;
    let mut info = mk("");
    info.name = "read_file".to_string();
    info.summary = Some("read file: .crabmate/skills/api-design/SKILL.md".to_string());
    info.output = format!("{hdr}\n...\n");
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("api-design 120 行"), "compact={out}");
    assert!(!out.contains("SKILL.md"), "不该显示约定文件名: {out}");
}

#[test]
fn compact_read_file_keeps_skill_md_when_its_parent_is_the_skills_root() {
    let hdr = r#"{"kind":"crabmate_tool_output","tool":"read_file","version":1,"path":".crabmate/skills/SKILL.md","start_line":1,"end_line_shown":20,"line_count_returned":20,"total_lines":40,"truncated_by_max_lines":false,"has_more":true,"file_empty":false}"#;
    let mut info = mk("");
    info.name = "read_file".to_string();
    info.summary = Some("read file: .crabmate/skills/SKILL.md".to_string());
    info.output = format!("{hdr}\n...\n");
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    // 上一层目录就是 `skills`：没有 id 可退，退回文件名本身（不能显示成 `skills`）。
    assert!(out.contains("SKILL.md 40 行"), "compact={out}");
    assert!(!out.contains("skills 40 行"), "compact={out}");
}

#[test]
fn compact_search_prefers_structured_output_with_scope_and_hits() {
    let hdr = r#"{"kind":"crabmate_tool_output","tool":"search_in_files","version":1,"pattern":"TODO","root":".","match_count":7,"files_visited":20,"max_results":200,"truncated":false}"#;
    let mut info = mk("✅ search_in_files 成功");
    info.name = "search_in_files".to_string();
    info.output =
        format!("{hdr}\n搜索：\"TODO\"\n范围：.\n匹配结果（最多 200 条，实际 7 条）：\n\n");
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("全文检索"));
    assert!(!out.contains("全文检索完成"));
    assert!(out.contains("搜索 TODO · . · 命中 7 处"), "compact={out}");
}

#[test]
fn compact_search_legacy_summary_fallback_keyword_and_hits() {
    let mut info = mk("✅ search_in_files 成功: 关键词： TODO 命中： 7");
    info.name = "search_in_files".to_string();
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("全文检索"));
    assert!(out.contains("关键词 TODO 命中 7 处"));
}

#[test]
fn compact_strips_stream_placeholder_running_suffix_zh() {
    let mut info = mk("");
    info.name = "git_log".to_string();
    info.summary = Some("git log · 工具执行中…".to_string());
    let out = tool_card_compact_text(&info, ToolCardLocale::ZhHans);
    assert!(!out.contains("工具执行中"), "不应保留流式占位后缀: {out:?}");
}

#[test]
fn compact_strips_stream_placeholder_running_suffix_en() {
    let mut info = mk("");
    info.name = "git_log".to_string();
    info.summary = Some("git log · Running tools…".to_string());
    let out = tool_card_compact_text(&info, ToolCardLocale::En);
    assert!(
        !out.contains("Running tools"),
        "should not keep stream placeholder suffix: {out:?}"
    );
}

#[test]
fn signal_beside_title_keeps_paren_mode_drops_dup_name() {
    assert_eq!(
        tool_signal_beside_title("git_diff_stat", "git_diff_stat (working)").as_deref(),
        Some("(working)")
    );
    assert_eq!(
        tool_signal_beside_title("git_diff_stat", "git diff --stat (working)").as_deref(),
        Some("(working)")
    );
    assert_eq!(
        tool_signal_beside_title("git_status", "git_status").as_deref(),
        None
    );
    assert_eq!(
        tool_signal_beside_title("git_status", "git_status · git status").as_deref(),
        None
    );
    assert_eq!(
        tool_signal_beside_title("read_file", "read_file README.md 12 行").as_deref(),
        Some("README.md 12 行")
    );
}

#[test]
fn signal_beside_tool_strips_human_title_for_run_command() {
    let compact = "命令执行 cargo clippy --manifest-path frontend/Cargo.toml --all-targets --all-features -- -D warnings";
    assert_eq!(
        tool_signal_beside_tool("run_command", compact, ToolCardLocale::ZhHans).as_deref(),
        Some(
            "cargo clippy --manifest-path frontend/Cargo.toml --all-targets --all-features -- -D warnings"
        )
    );
    assert_eq!(
        tool_signal_beside_tool("run_command", "命令执行", ToolCardLocale::ZhHans).as_deref(),
        None
    );
    assert_eq!(
        tool_signal_beside_tool(
            "run_command",
            "Command run cargo check --workspace",
            ToolCardLocale::En
        )
        .as_deref(),
        Some("cargo check --workspace")
    );
}

#[test]
fn signal_beside_tool_strips_failed_title_before_human_prefix() {
    assert_eq!(
        tool_signal_beside_tool(
            "run_command",
            "命令执行失败 cargo clippy --workspace",
            ToolCardLocale::ZhHans
        )
        .as_deref(),
        Some("cargo clippy --workspace")
    );
    assert_eq!(
        tool_signal_beside_tool(
            "run_command",
            "Command run failed cargo check",
            ToolCardLocale::En
        )
        .as_deref(),
        Some("cargo check")
    );
}

#[test]
fn signal_beside_tool_strips_id_failed_before_bare_id() {
    assert_eq!(
        tool_signal_beside_tool(
            "cargo_check",
            "cargo_check失败 cargo check (exit=101)",
            ToolCardLocale::ZhHans
        )
        .as_deref(),
        Some("cargo check (exit=101)")
    );
    assert!(
        !tool_signal_beside_tool(
            "cargo_check",
            "cargo_check失败 cargo check (exit=101)",
            ToolCardLocale::ZhHans
        )
        .unwrap()
        .starts_with("失败"),
        "不应留下裸「失败」前缀"
    );
}

#[test]
fn signal_beside_tool_drops_the_separator_after_the_title() {
    // 标题后面紧跟的分隔符是「名字 → 信号」的分界，不是信号的一部分：
    // 留下 `: exit 0` 会让行印成 `exec — : exit 0`（#731 修的就是这个）。
    assert_eq!(
        tool_signal_beside_tool("exec", "exec: exit 0", ToolCardLocale::ZhHans).as_deref(),
        Some("exit 0")
    );
    assert_eq!(
        tool_signal_beside_tool("exec", "exec — 命中 3 行", ToolCardLocale::ZhHans).as_deref(),
        Some("命中 3 行")
    );
    // 名字后面不是分隔符就不是「同名 + 信号」：`exec.md` 不能被吃成 `.md`。
    assert_eq!(
        tool_signal_beside_tool("exec", "exec.md", ToolCardLocale::ZhHans).as_deref(),
        Some("exec.md")
    );
}

#[test]
fn detail_scrub_drops_title_and_matching_one_line() {
    let scrubbed = tool_detail_scrub_row_redundancy(
        "run_command",
        "命令执行\n\ncargo check --workspace\n\nstderr here",
        "cargo check --workspace",
        ToolCardLocale::ZhHans,
    );
    assert!(!scrubbed.contains("命令执行"), "{scrubbed}");
    assert!(
        scrubbed
            .lines()
            .next()
            .is_none_or(|l| l.trim() != "cargo check --workspace"),
        "{scrubbed}"
    );
    assert!(scrubbed.contains("stderr here"), "{scrubbed}");
}

/// AG-UI SSE 面不下发 `structured_preview`：正文首行信封本身就是 diff 来源（#323）。
#[test]
fn create_file_detail_uses_first_line_header_without_structured_preview() {
    let mut info = mk("✅ create_file 成功");
    info.name = "create_file".to_string();
    let header = json!({
        "kind": "crabmate_tool_output",
        "tool": "create_file",
        "version": 1,
        "ok": true,
        "preview": "workspace_write_diff",
        "files": [{
            "path": "a.rs",
            "unified_diff": "--- a/a.rs\n+++ b/a.rs\n@@ -0,0 +1 @@\n+fn x() {}\n",
            "truncated": false
        }],
        "preview_truncated": false
    });
    info.structured_preview = None;
    info.output = format!(
        "{}\n路径：a.rs\n已创建",
        serde_json::to_string(&header).unwrap()
    );
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(out.contains("变更预览"), "detail={out}");
    assert!(out.contains("```diff"), "detail={out}");
    assert!(out.contains("+fn x() {}"), "detail={out}");
    assert!(!out.contains("crabmate_tool_output"), "detail={out}");
}

/// 非写盘工具的首行信封（如 `read_file`）不得被当成 diff 区块。
#[test]
fn read_file_header_does_not_render_diff_section() {
    let mut info = mk("✅ read_file 成功");
    info.name = "read_file".to_string();
    let header = json!({
        "kind": "crabmate_tool_output",
        "tool": "read_file",
        "version": 1,
        "path": "a.rs"
    });
    info.output = format!(
        "{}\nfn main() {{}}",
        serde_json::to_string(&header).unwrap()
    );
    let out = tool_card_text(&info, ToolCardLocale::ZhHans);
    assert!(!out.contains("变更预览"), "detail={out}");
    assert!(!out.contains("```diff"), "detail={out}");
}

/// `ToolCardInput.name` 必须是工具 **id**，不是显示名。
///
/// `render_tool_title` 自己就把 id 映射成人类名，而 compact / 详情里所有「这个工具
/// 要不要特殊处理」的判断都按 id 匹配（`compact_run_command_invocation`、
/// `TOOLS_SKIP_APPEND_RAW_OUTPUT`、`terminal_session` 早退…）。传显示名会让它们
/// 整体失效，且**不会报错** —— 只能靠这条测试把契约钉住。
#[test]
fn name_must_be_the_tool_id_not_the_display_name() {
    let mut by_id = mk("hello.rs");
    by_id.name = "read_file".to_string();
    by_id.output = "RAW_OUTPUT_MARKER".to_string();
    let by_id_detail = tool_card_text(&by_id, ToolCardLocale::ZhHans);
    assert!(
        !by_id_detail.contains("RAW_OUTPUT_MARKER"),
        "`read_file` 在跳过白名单里，详情不该重复原始输出: {by_id_detail:?}"
    );

    let mut by_human = mk("hello.rs");
    by_human.name = "读取文件".to_string();
    by_human.output = "RAW_OUTPUT_MARKER".to_string();
    let by_human_detail = tool_card_text(&by_human, ToolCardLocale::ZhHans);
    assert!(
        by_human_detail.contains("RAW_OUTPUT_MARKER"),
        "传显示名会让白名单失效——这正是 name 必须传 id 的原因: {by_human_detail:?}"
    );
}

/// #733：详情出口剥掉 `status:` 机器行（数据层标记不该进展开区）；`loading` 时
/// `status: running` 还是真的，不剥。
#[test]
fn detail_presentable_strips_machine_status_lines() {
    let detail = "命令执行\n\nstatus: running\n退出码：0";
    let out = tool_detail_presentable(detail, "run_command", "", ToolCardLocale::ZhHans, false);
    assert!(!out.contains("status: running"), "got {out:?}");
    assert!(out.contains("退出码：0"), "got {out:?}");
    let loading = tool_detail_presentable(detail, "run_command", "", ToolCardLocale::ZhHans, true);
    assert!(loading.contains("status: running"), "got {loading:?}");
}

/// #733：`tool_detail_text` = 生成器 + 出口那两步；与工具行重复的标题/摘要行被剥掉，
/// 所以两端展开区的首行是同一句。
#[test]
fn detail_text_drops_the_title_that_repeats_the_row() {
    let mut info = mk("read file: a.rs");
    info.name = "read_file".to_string();
    let detail = tool_detail_text(&info, "a.rs", ToolCardLocale::ZhHans, false);
    assert!(
        !detail.contains("读取文件"),
        "名字已由工具行承担: {detail:?}"
    );
    assert!(detail.contains("a.rs"), "got {detail:?}");
}

/// 没有 summary 时仍能从输出正文推导旁侧信号：`run_command` 的首行 `命令：git status`
/// 折成 `git status`（少了这一步，标签槽后面会印成 `命令执行: 命令：git status`）。
#[test]
fn signal_from_output_derives_the_command_when_summary_is_absent() {
    let mut info = mk("");
    info.summary = None;
    info.output = "命令：git status\n退出码：0".to_string();
    assert_eq!(
        tool_signal_from_output(&info, ToolCardLocale::ZhHans).as_deref(),
        Some("git status")
    );

    // 别的工具（输出没有可推导的形状）/ 空正文：推不出信号 → `None`，调用方照旧回退。
    let mut plain = mk("");
    plain.name = "exec".to_string();
    plain.summary = None;
    plain.output = "line1".to_string();
    assert_eq!(
        tool_signal_from_output(&plain, ToolCardLocale::ZhHans),
        None
    );
    let mut empty = mk("");
    empty.summary = None;
    empty.output = String::new();
    assert_eq!(
        tool_signal_from_output(&empty, ToolCardLocale::ZhHans),
        None
    );
}
