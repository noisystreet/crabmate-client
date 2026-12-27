//! `chat_classify` 的单测（原为文件内 `mod tests`，按 920 行文件帽搬出 ——
//! 与 `sessions_tests.rs` / `workspace_cmd_tests.rs` 同一手法）。
//!
//! **花括号陷阱**（`clarify_tests.rs` 也引这一段）：`lizard` 不认 Rust raw string 里的
//! 括号 —— 带 `\"` 转义的 JSON raw 字面量会让那个测试函数的区间一路吞到文件末尾，
//! CCN / nloc 全是假阳性。所以参数里带转义引号的帧用 `serde_json::json!` 或
//! [`tool_call_start_frame`] 拼，别写回 raw 字面量。

use super::*;

/// 拼一条 `TOOL_CALL_START` 帧（`arguments` 传 JSON 值，内部序列化成字符串）。
///
/// 为什么不写带 `\"` 的 raw 字面量：`lizard` 不认 Rust raw string 里的括号，
/// 那样这个测试函数的区间会被一路吞到文件末尾（CCN / nloc 假阳性）——
/// 与 `chat_classify_timeline_tests.rs` 当初被拆出去是同一条理由。
fn tool_call_start_frame(id: &str, name: &str, arguments: Value) -> String {
    serde_json::json!({
        "type": "TOOL_CALL_START",
        "toolCallId": id,
        "name": name,
        "arguments": arguments.to_string(),
    })
    .to_string()
}

#[test]
fn extracts_text_message_content() {
    let data = r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"你好"}"#;
    match classify_line(data).unwrap() {
        LineAction::WriteOut(s) => assert_eq!(s, "你好"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn dump_keeps_control_frames_and_drops_deltas() {
    assert!(dump_worthy(
        r#"{"type":"RUN_FINISHED","tiktokenPromptTokens":{"prompt_tokens":1}}"#
    ));
    assert!(dump_worthy(
        r#"{"type":"CUSTOM","customType":"conversation_saved"}"#
    ));
    // 控制类事件也留：真没快照时，要靠它判断 serve 发了什么。
    assert!(dump_worthy(r#"{"type":"RUN_STARTED","threadId":"t"}"#));
    // 正文 / 思维链 / 工具参数增量是高频路径，必须排除。
    assert!(!dump_worthy(
        r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"hi"}"#
    ));
    assert!(!dump_worthy(
        r#"{"type":"REASONING_MESSAGE_CONTENT","delta":"想"}"#
    ));
    assert!(!dump_worthy(r#"{"type":"TOOL_CALL_ARGS","delta":"{}"}"#));
}

#[test]
fn run_finished_with_tiktoken_yields_prompt_tokens() {
    // 形状照抄 fixtures/sse_ag_ui_golden.jsonl：快照挂在事件根，外层键是 camelCase。
    let line = r#"{"type":"RUN_FINISHED","threadId":"th-1","runId":"run-2","tiktokenPromptTokens":{"prompt_tokens":900,"tiktoken_model":"gpt-4o","used_input_tokens":1100,"max_input_tokens":9000}}"#;
    match classify_line(line).expect("classify") {
        LineAction::PromptTokens(snap) => {
            assert_eq!(snap.prompt_tokens, 900);
            assert_eq!(snap.used_input_tokens, Some(1100));
            assert_eq!(snap.max_input_tokens, Some(9000));
        }
        other => panic!("期望 PromptTokens，实际 {other:?}"),
    }
}

#[test]
fn conversation_saved_custom_event_yields_prompt_tokens() {
    // 第二个来源：`CUSTOM conversation_saved` 把快照放在 `data` 下。
    let line = r#"{"type":"CUSTOM","customType":"conversation_saved","data":{"revision":43,"tiktokenPromptTokens":{"prompt_tokens":1200,"tiktoken_model":"gpt-4o","used_input_tokens":1500,"max_input_tokens":9000,"counting_source":"provider_usage"}}}"#;
    match classify_line(line).expect("classify") {
        LineAction::PromptTokens(snap) => {
            assert_eq!(snap.prompt_tokens, 1200);
            assert_eq!(snap.used_input_tokens, Some(1500));
            assert_eq!(snap.counting_source.as_deref(), Some("provider_usage"));
        }
        other => panic!("期望 PromptTokens，实际 {other:?}"),
    }
}

#[test]
fn non_ended_lines_are_never_prompt_tokens() {
    // 守卫的回归：正文里出现 "token" 不该被当成用量帧。
    let line = r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"hello token"}"#;
    assert!(!matches!(
        classify_line(line).expect("classify"),
        LineAction::PromptTokens(_)
    ));
}

#[test]
fn carries_snapshot_follows_the_same_guard_as_extraction() {
    // dump 标记必须与真正摘快照走同一判据：标记说「有」而分类拿不到，排查就会指错方向。
    assert!(carries_snapshot(
        r#"{"type":"RUN_FINISHED","tiktokenPromptTokens":{"prompt_tokens":9}}"#
    ));
    assert!(carries_snapshot(
        r#"{"type":"CUSTOM","data":{"tiktoken_prompt_tokens":{"prompt_tokens":9}}}"#
    ));
    assert!(!carries_snapshot(
        r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"hello token"}"#
    ));
}

#[test]
fn reasoning_message_content_goes_to_stderr_channel() {
    let data = r#"{"type":"REASONING_MESSAGE_CONTENT","delta":"想想"}"#;
    match classify_line(data).unwrap() {
        LineAction::WriteErr(s) => assert_eq!(s, "想想"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn classifies_command_approval() {
    let data =
        r#"{"type":"CUSTOM","customType":"command_approval","data":{"command":"rm","args":"-f"}}"#;
    match classify_line(data).unwrap() {
        LineAction::Approve(req) => {
            assert_eq!(req.command, "rm");
            assert_eq!(req.args, "-f");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn malformed_approval_data_surfaces_system_line() {
    let data = r#"{"type":"CUSTOM","customType":"command_approval","data":{}}"#;
    match classify_line(data).unwrap() {
        LineAction::System(s) => {
            assert!(s.contains("command_approval"));
            assert!(s.contains("已跳过审批"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// `data` 字段整体缺失同样提示（不得静默跳过导致回合挂起）。
#[test]
fn approval_without_data_surfaces_system_line() {
    let data = r#"{"type":"CUSTOM","customType":"command_approval"}"#;
    match classify_line(data).unwrap() {
        LineAction::System(s) => {
            assert!(s.contains("command_approval"));
            assert!(s.contains("已跳过审批"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn tool_call_start_parses_name_and_id() {
    let data =
        r#"{"type":"TOOL_CALL_START","toolCallId":"tc-1","name":"exec","parentMessageId":"m1"}"#;
    match classify_line(data).unwrap() {
        LineAction::ToolStart {
            tool_call_id,
            name,
            note,
            path,
        } => {
            assert_eq!(tool_call_id, "tc-1");
            assert_eq!(name, "exec");
            assert!(note.is_none(), "无 summary / argsPreview 时不凭空造说明");
            assert!(path.is_none(), "无参数就没有文件可开");
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// `TOOL_CALL_START` 里的 `argsPreview` 要在**开始**就带到 UI：否则工具行只显示
/// 工具名，实际命令得等 `TOOL_CALL_RESULT` 回来才看得见。
#[test]
fn tool_call_start_carries_args_preview() {
    let data = r#"{"type":"TOOL_CALL_START","toolCallId":"tc-2","name":"run_command","argsPreview":"git status"}"#;
    match classify_line(data).unwrap() {
        LineAction::ToolStart {
            tool_call_id,
            name,
            note,
            path,
        } => {
            assert_eq!(tool_call_id, "tc-2");
            assert_eq!(name, "run_command");
            assert_eq!(note.as_deref(), Some("git status"));
            assert!(path.is_none(), "`run_command` 没有文件可开");
        }
        other => panic!("unexpected {other:?}"),
    }
}

// ── 参数侧文件路径（#845）：与 Desktop 的 *Open this file* 同一份共享规则 ──

/// `TOOL_CALL_START` 的 `arguments` 里就有 `path`：工具**还在跑**时这一行已经
/// 指得出文件（`/detail` 的 `o` 因此不必等 `TOOL_CALL_RESULT` 的 `primary_path`）。
#[test]
fn tool_call_start_carries_argument_file_path() {
    let data = tool_call_start_frame(
        "tc-6",
        "modify_file",
        serde_json::json!({ "path": "src/lib.rs" }),
    );
    match classify_line(&data).unwrap() {
        LineAction::ToolStart { path, .. } => {
            assert_eq!(path.as_deref(), Some("src/lib.rs"))
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// 只认得出「这次调用碰了哪个文件」的工具：`run_command` 没有文件可开，
/// `delete_files` 的 `path` 也已经不存在 —— 都给 `None`（别开空壳）。
#[test]
fn tool_call_start_has_no_path_for_tools_without_one_file() {
    for (name, args) in [
        (
            "run_command",
            serde_json::json!({ "command": "git status" }),
        ),
        ("delete_files", serde_json::json!({ "paths": ["a.rs"] })),
    ] {
        let data = serde_json::json!({
            "type": "TOOL_CALL_START",
            "toolCallId": "tc-7",
            "name": name,
            "arguments": args.to_string(),
        })
        .to_string();
        match classify_line(&data).unwrap() {
            LineAction::ToolStart { path, .. } => {
                assert!(path.is_none(), "{name} 不该给出路径：{path:?}")
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// 参数位可能是完整参数 **JSON**（共享解析器让 `arguments` 优先于 `argsPreview`）。
/// 不能原样上屏（`{"path":"a.rs"}` 会把标题印成 JSON 噪音），但也不该整段丢弃——
/// 共享层按语义槽压成 `path=a.rs` 这样的一行。
#[test]
fn tool_call_start_renders_json_arguments_compactly() {
    let data = tool_call_start_frame("tc-3", "create_file", serde_json::json!({ "path": "a.rs" }));
    match classify_line(&data).unwrap() {
        LineAction::ToolStart { note, .. } => assert_eq!(note.as_deref(), Some("path=a.rs")),
        other => panic!("unexpected {other:?}"),
    }
}

/// 本 bug 的端到端回归：Server 下发占位 `summary` 时，参数里的真实命令必须救回来。
#[test]
fn placeholder_summary_falls_back_to_args_command() {
    let data = serde_json::json!({
        "type": "TOOL_CALL_START",
        "toolCallId": "tc-5",
        "name": "run_command",
        "summary": "tool: run_command",
        "arguments": serde_json::json!({ "command": "git", "args": ["status", "-sb"] }).to_string(),
    })
    .to_string();
    match classify_line(&data).unwrap() {
        LineAction::ToolStart { note, .. } => {
            assert_eq!(note.as_deref(), Some("git status -sb"))
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// 超长 summary 要截到 [`NOTE_MAX_CHARS`]：工具行只有一行，几百字的摘要会把
/// 整个 transcript 挤变形。
#[test]
fn long_summary_is_truncated() {
    let long = "x".repeat(NOTE_MAX_CHARS + 50);
    let data = format!(
        r#"{{"type":"TOOL_CALL_START","toolCallId":"tc-4","name":"run_command","summary":"{long}"}}"#
    );
    match classify_line(&data).unwrap() {
        LineAction::ToolStart { note, .. } => {
            let note = note.expect("超长 summary 应保留截断后的内容");
            assert_eq!(note.chars().count(), NOTE_MAX_CHARS);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn tool_args_frame_carries_full_arguments() {
    let args = serde_json::json!({ "path": "a.rs" }).to_string();
    let data = serde_json::json!({
        "type": "TOOL_CALL_ARGS",
        "toolCallId": "tc-1",
        "args": args,
    })
    .to_string();
    match classify_line(&data).unwrap() {
        LineAction::ToolArgs {
            tool_call_id,
            args: got,
        } => {
            assert_eq!(tool_call_id, "tc-1");
            assert_eq!(got, args);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn tool_call_end_is_skipped() {
    assert!(matches!(
        classify_line(r#"{"type":"TOOL_CALL_END","toolCallId":"tc-1"}"#).unwrap(),
        LineAction::Skip
    ));
}

#[test]
fn tool_result_uses_summary_note() {
    let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"huge output...","metadata":{"name":"exec","ok":true,"summary":"exit 0"}}"#;
    match classify_line(data).unwrap() {
        LineAction::ToolResult {
            tool_call_id,
            name,
            ok,
            note,
            detail,
            ..
        } => {
            assert_eq!(tool_call_id, "tc-1");
            assert_eq!(name, "exec");
            assert_eq!(ok, Some(true));
            assert_eq!(note.as_deref(), Some("exit 0"));
            // 摘要与全文同时下发：`/detail` 展开的就是这个，别在这里丢掉。
            assert_eq!(detail.as_deref(), Some("huge output..."));
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// #731：一行文案来自共享 compact 生成器（与 Desktop 同一份），所以
/// `read file: a.rs` 这种 serve 英文 summary 到 TUI 这边已经是 `a.rs`
/// —— 名字由标签承担，措辞由生成器重写。
#[test]
fn tool_result_note_comes_from_the_shared_compact_generator() {
    let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"x","metadata":{"name":"read_file","ok":true,"summary":"read file: a.rs"}}"#;
    match classify_line(data).unwrap() {
        LineAction::ToolResult { note, .. } => {
            assert_eq!(note.as_deref(), Some("a.rs"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn tool_result_partial_chunk_skipped() {
    let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"partial out","metadata":{"name":"exec","partial":true}}"#;
    assert!(matches!(classify_line(data).unwrap(), LineAction::Skip));
}

#[test]
fn tool_result_falls_back_to_content_first_line() {
    let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"line1\nline2","metadata":{"name":"exec","ok":false,"exitCode":2}}"#;
    match classify_line(data).unwrap() {
        LineAction::ToolResult {
            ok,
            note,
            name,
            detail,
            ..
        } => {
            assert_eq!(ok, Some(false));
            assert_eq!(name, "exec");
            // 工具行只画得下一行（`note`），全文（`detail`）保留换行 ——
            // 「摘要是一行、详情是全文」这条口径就靠这两个断言钉住。
            assert_eq!(note.as_deref(), Some("line1"));
            // #733：详情改成共享生成器的多行卡片（带失败块），不再是 serve 的裸
            // 输出 —— 与 Desktop 同一个展开区内容。
            let detail = detail.expect("这一帧有输出，就有详情");
            assert!(detail.contains("line2"), "got {detail:?}");
            assert!(detail.contains("工具执行失败"), "失败块应出现: {detail:?}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// 没有 `summary` 的 `run_command`：`命令：…` 那一行折成命令本身，不许把字段名叠在
/// 标签后面读成 `命令执行: 命令：git status`。
#[test]
fn tool_result_without_summary_derives_the_note_from_the_output() {
    let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"命令：git status\n退出码：0\n标准输出：\n  on main","metadata":{"name":"run_command","ok":true}}"#;
    match classify_line(data).unwrap() {
        LineAction::ToolResult { note, .. } => assert_eq!(note.as_deref(), Some("git status")),
        other => panic!("unexpected {other:?}"),
    }
}

/// 未知 AG-UI `type` 静默跳过（不把原始 JSON 当正文打进终端）。
#[test]
fn unknown_ag_ui_type_is_skipped() {
    assert!(matches!(
        classify_line(r#"{"type":"NOT_A_REAL_EVENT","x":1}"#).unwrap(),
        LineAction::Skip
    ));
}

/// 非 AG-UI 文本增量（非 JSON / 无 `type`）按正文回落。
#[test]
fn non_ag_ui_payload_falls_back_to_plain() {
    match classify_line("hello world").unwrap() {
        LineAction::Plain(s) => assert_eq!(s, "hello world"),
        other => panic!("unexpected {other:?}"),
    }
    match classify_line(r#"{"foo":1}"#).unwrap() {
        LineAction::Plain(s) => assert_eq!(s, r#"{"foo":1}"#),
        other => panic!("unexpected {other:?}"),
    }
}

/// `RUN_ERROR` 经共享解析器格式化（带 `code` / `request_id` 元信息）后终止回合。
#[test]
fn run_error_reports_formatted_reason() {
    let data = r#"{"type":"RUN_ERROR","error":{"message":"fail","code":"ERR","requestId":"cm-1"}}"#;
    match classify_line(data) {
        Err(TermError::RunError(msg)) => {
            assert!(msg.contains("fail"));
            assert!(msg.contains("ERR"));
            assert!(msg.contains("cm-1"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// #782：终态判定与 `classify_line` 的动作无关 —— 带 `tiktokenPromptTokens` 的
/// `RUN_FINISHED` 会被 `classify_line` 短路成 `PromptTokens`，但它**同样是终态**。
#[test]
fn terminal_frames_are_recognised_even_when_classified_as_prompt_tokens() {
    assert!(is_terminal_frame(
        r#"{"type":"RUN_FINISHED","threadId":"t","runId":"r"}"#
    ));
    let with_tiktoken = r#"{"type":"RUN_FINISHED","tiktokenPromptTokens":{"prompt_tokens":9}}"#;
    assert!(is_terminal_frame(with_tiktoken));
    assert!(matches!(
        classify_line(with_tiktoken).unwrap(),
        LineAction::PromptTokens(_)
    ));
    assert!(is_terminal_frame(
        r#"{"type":"RUN_ERROR","error":{"message":"fail"}}"#
    ));
    // 非终态：正文 delta / 控制面事件 / 纯文本都不算
    assert!(!is_terminal_frame(
        r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"hi"}"#
    ));
    assert!(!is_terminal_frame(
        r#"{"type":"CUSTOM","customType":"timeline_log"}"#
    ));
    assert!(!is_terminal_frame("plain text"));
}

/// 预筛的边界：正文 / 控制面文本里**提到** `RUN_FINISHED` 不算终态帧（仍由解析器判定）。
#[test]
fn a_payload_mentioning_run_finished_is_not_a_terminal_frame() {
    assert!(!is_terminal_frame(
        r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"协议要求先发 RUN_FINISHED"}"#
    ));
    assert!(!is_terminal_frame(
        r#"{"type":"CUSTOM","customType":"timeline_log","detail":"RUN_ERROR 的处理"}"#
    ));
}

#[test]
fn run_finished_is_skipped() {
    assert!(matches!(
        classify_line(r#"{"type":"RUN_FINISHED","threadId":"t","runId":"r"}"#).unwrap(),
        LineAction::Skip
    ));
}
