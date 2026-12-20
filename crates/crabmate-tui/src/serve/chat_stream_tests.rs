//! `chat_stream.rs` 的用例（原先内联在同一文件的 `mod tests`）。
//!
//! 抽成独立文件的原因很具体：`chat_stream.rs` 正好顶到 **920 行** 的单文件上限
//! （`scripts/fn-nloc-ratchet.sh`），再加 #782 的用例就超了。
//! 与 `chat_classify_tests.rs` / `sessions_tests.rs` 同一手法。

use super::*;
use crate::serve::approval::{ApprovalDecision, AutoAllowOnce, CommandApprovalData};

struct CaptureGate {
    seen: Vec<CommandApprovalData>,
    decision: ApprovalDecision,
}

impl ApprovalGate for CaptureGate {
    fn decide(&mut self, req: &CommandApprovalData) -> Result<ApprovalDecision, TermError> {
        self.seen.push(req.clone());
        Ok(self.decision)
    }
}

/// 问卷答案只在**提交那一轮**出现；普通回合不带该键（服务端按键存在性解析）。
#[test]
fn clarify_answers_ride_only_the_submitting_turn() {
    let plain = ChatStreamOptions {
        message: "继续".into(),
        ..ChatStreamOptions::default()
    };
    assert!(
        chat_stream_body(&plain)
            .get("clarify_questionnaire_answers")
            .is_none(),
        "普通回合不该带问卷答案"
    );

    let answering = ChatStreamOptions {
        message: "（已回答澄清问卷）".into(),
        clarify_questionnaire_answers: Some(serde_json::json!({
            "questionnaire_id": "q-42",
            "answers": {"name": "crabmate"}
        })),
        ..ChatStreamOptions::default()
    };
    let body = chat_stream_body(&answering);
    assert_eq!(
        body["clarify_questionnaire_answers"]["questionnaire_id"],
        "q-42"
    );
    assert_eq!(
        body["clarify_questionnaire_answers"]["answers"]["name"],
        "crabmate"
    );
    // 题面本身不发回去：服务端按 `questionnaire_id` 认领，重发会撑大请求体。
    assert!(
        body["clarify_questionnaire_answers"]
            .get("fields")
            .is_none()
    );
}

#[test]
fn auto_allow_once_gate() {
    let mut g = AutoAllowOnce;
    let req = CommandApprovalData {
        command: "x".into(),
        args: String::new(),
        allowlist_key: None,
        permission_level: None,
    };
    assert_eq!(g.decide(&req).unwrap(), ApprovalDecision::AllowOnce);
}

#[test]
fn capture_gate_records() {
    let mut g = CaptureGate {
        seen: Vec::new(),
        decision: ApprovalDecision::Deny,
    };
    let req = CommandApprovalData {
        command: "df".into(),
        args: "-h".into(),
        allowlist_key: Some("df".into()),
        permission_level: None,
    };
    assert_eq!(g.decide(&req).unwrap(), ApprovalDecision::Deny);
    assert_eq!(g.seen.len(), 1);
}

fn base_opts() -> ChatStreamOptions {
    ChatStreamOptions {
        message: "hi".into(),
        approval_session_id: "a1".into(),
        ..ChatStreamOptions::default()
    }
}

#[test]
fn chat_body_includes_client_llm_fields() {
    let body = chat_stream_body(&ChatStreamOptions {
        conversation_id: Some("c1".into()),
        client_llm: Some(ClientLlmFields {
            api_key: Some(" sk-abc ".into()),
            model: Some("gpt-x".into()),
            api_base: None,
            llm_thinking_mode: None,
            llm_context_tokens: None,
        }),
        ..base_opts()
    });
    assert_eq!(body["message"], "hi");
    assert_eq!(body["client_sse_protocol"], SSE_PROTOCOL_VERSION);
    assert_eq!(body["client_llm"]["api_key"], "sk-abc");
    assert_eq!(body["client_llm"]["model"], "gpt-x");
    assert!(body["client_llm"].get("api_base").is_none());
    assert!(body.get("stream_resume").is_none());
}

#[test]
fn chat_body_includes_thinking_mode_only_when_on_or_off() {
    let body = chat_stream_body(&ChatStreamOptions {
        client_llm: Some(ClientLlmFields {
            llm_thinking_mode: Some(" on ".into()),
            ..ClientLlmFields::default()
        }),
        ..base_opts()
    });
    assert_eq!(body["client_llm"]["llm_thinking_mode"], "on");

    let body = chat_stream_body(&ChatStreamOptions {
        client_llm: Some(ClientLlmFields {
            model: Some("m".into()),
            llm_thinking_mode: Some("off".into()),
            ..ClientLlmFields::default()
        }),
        ..base_opts()
    });
    assert_eq!(body["client_llm"]["llm_thinking_mode"], "off");

    for silent in [None, Some("server".to_string()), Some("".to_string())] {
        let body = chat_stream_body(&ChatStreamOptions {
            client_llm: Some(ClientLlmFields {
                model: Some("m".into()),
                llm_thinking_mode: silent,
                ..ClientLlmFields::default()
            }),
            ..base_opts()
        });
        assert!(
            body["client_llm"].get("llm_thinking_mode").is_none(),
            "server/空思考模式不发送"
        );
    }
}

#[test]
fn chat_body_top_level_temperature_when_valid_range() {
    let body = chat_stream_body(&ChatStreamOptions {
        temperature: Some(0.7),
        ..base_opts()
    });
    assert_eq!(body["temperature"], 0.7);

    let body = chat_stream_body(&ChatStreamOptions {
        temperature: Some(2.0),
        ..base_opts()
    });
    assert_eq!(body["temperature"], 2.0);

    for t in [
        None,
        Some(-0.1),
        Some(2.1),
        Some(f64::NAN),
        Some(f64::INFINITY),
    ] {
        let body = chat_stream_body(&ChatStreamOptions {
            temperature: t,
            ..base_opts()
        });
        assert!(
            body.get("temperature").is_none(),
            "非法/越界温度不发送 {t:?}"
        );
    }
}

#[test]
fn chat_body_context_tokens_only_positive_number() {
    let body = chat_stream_body(&ChatStreamOptions {
        client_llm: Some(ClientLlmFields {
            model: Some("m".into()),
            llm_context_tokens: Some(" 8000 ".into()),
            ..ClientLlmFields::default()
        }),
        ..base_opts()
    });
    assert_eq!(body["client_llm"]["llm_context_tokens"], 8000);

    // 0 / 非数字 / 空 → 键省略（client_llm 仍因 model 存在而发送）。
    for silent in [Some("0".to_string()), Some("abc".to_string()), None] {
        let body = chat_stream_body(&ChatStreamOptions {
            client_llm: Some(ClientLlmFields {
                model: Some("m".into()),
                llm_context_tokens: silent.clone(),
                ..ClientLlmFields::default()
            }),
            ..base_opts()
        });
        assert!(
            body["client_llm"].get("llm_context_tokens").is_none(),
            "0/非数字/空不发送 {silent:?}"
        );
    }
}

#[test]
fn chat_body_readonly_ttl_secs_sends_zero_when_disabled() {
    let body = chat_stream_body(&ChatStreamOptions {
        readonly_tool_ttl_cache_secs: Some(0),
        ..base_opts()
    });
    assert_eq!(body["readonly_tool_ttl_cache_secs"], 0);

    let base = chat_stream_body(&base_opts());
    assert!(base.get("readonly_tool_ttl_cache_secs").is_none());
}

#[test]
fn chat_body_omits_client_llm_when_empty() {
    let base = chat_stream_body(&base_opts());
    assert!(base.get("client_llm").is_none());

    let blank = chat_stream_body(&ChatStreamOptions {
        client_llm: Some(ClientLlmFields {
            api_key: Some("   ".into()),
            model: None,
            api_base: Some(String::new()),
            llm_thinking_mode: Some("server".into()),
            llm_context_tokens: None,
        }),
        ..base_opts()
    });
    assert_eq!(blank, base);
}

#[test]
fn chat_body_includes_stream_resume() {
    let body = chat_stream_body(&ChatStreamOptions {
        conversation_id: Some("c1".into()),
        stream_resume: Some(StreamResume {
            job_id: 42,
            after_seq: 7,
        }),
        ..base_opts()
    });
    assert_eq!(body["stream_resume"]["job_id"], 42);
    assert_eq!(body["stream_resume"]["after_seq"], 7);
    assert!(body.get("client_llm").is_none());
}

#[test]
fn chat_body_includes_agent_role_and_session_mode() {
    let body = chat_stream_body(&ChatStreamOptions {
        agent_role: Some(" coder ".into()),
        session_mode: Some("plan".into()),
        ..base_opts()
    });
    assert_eq!(body["agent_role"], "coder");
    assert_eq!(body["session_mode"], "plan");
}

#[test]
fn chat_body_omits_mode_and_role_when_unset() {
    let body = chat_stream_body(&ChatStreamOptions {
        session_mode: Some("   ".into()),
        ..base_opts()
    });
    assert!(body.get("agent_role").is_none());
    assert!(body.get("session_mode").is_none());
}

#[test]
fn chat_body_carries_permission_level_intent_and_trims_it() {
    let body = chat_stream_body(&ChatStreamOptions {
        permission_level: Some(" read ".into()),
        ..base_opts()
    });
    assert_eq!(body["permission_level"], "read");
    // 空白 = 不表达意图（沿用会话持久值），不能发一个空串过去被当成非法档位。
    let blank = chat_stream_body(&ChatStreamOptions {
        permission_level: Some("   ".into()),
        ..base_opts()
    });
    assert!(blank.get("permission_level").is_none());
}

#[test]
fn chat_body_default_omits_optional_blocks() {
    let body = chat_stream_body(&base_opts());
    assert!(body.get("client_llm").is_none());
    assert!(body.get("agent_role").is_none());
    assert!(body.get("session_mode").is_none());
    assert!(body.get("stream_resume").is_none());
}

#[test]
fn stream_error_keeps_resume_point_when_job_known() {
    let outcome = ChatStreamOutcome {
        job_id: Some(9),
        last_event_id: 3,
        ..ChatStreamOutcome::default()
    };
    match stream_read_error(&outcome, "synthetic stream error") {
        TermError::InterruptedStream {
            job_id, after_seq, ..
        } => {
            assert_eq!(job_id, 9);
            assert_eq!(after_seq, 3);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn parses_stream_job_id() {
    assert_eq!(parse_stream_job_id(" 42 "), Some(42));
    assert_eq!(parse_stream_job_id("12"), Some(12));
    assert_eq!(parse_stream_job_id("abc"), None);
    assert_eq!(parse_stream_job_id(""), None);
}

/// #782：读到 EOF 却没见到终态帧 ⇒ **不算完成**，按读失败交回上层（有 job 就给续流点）。
#[test]
fn eof_without_terminal_frame_is_interrupted_not_completed() {
    let with_job = ChatStreamOutcome {
        job_id: Some(12),
        last_event_id: 7,
        ..ChatStreamOutcome::default()
    };
    match require_terminal_frame(&with_job) {
        Err(TermError::InterruptedStream {
            job_id, after_seq, ..
        }) => {
            assert_eq!(job_id, 12);
            assert_eq!(after_seq, 7);
        }
        other => panic!("无终态帧的 EOF 应给 InterruptedStream，实际 {other:?}"),
    }
    // 没有 job_id（拿不到 x-stream-job-id）：只能报普通读失败
    assert!(matches!(
        require_terminal_frame(&ChatStreamOutcome::default()),
        Err(TermError::Stream(_))
    ));
    // 见到终态帧才算完成
    let completed = ChatStreamOutcome {
        saw_terminal: true,
        ..ChatStreamOutcome::default()
    };
    assert!(require_terminal_frame(&completed).is_ok());
}

#[test]
fn stream_cancel_counts_first_then_force_quit() {
    let c = StreamCancel::new();
    assert_eq!(*c.rx.borrow(), 0);
    c.cancel();
    assert_eq!(*c.rx.borrow(), 1);
    c.cancel();
    assert_eq!(*c.rx.borrow(), 2);
}
