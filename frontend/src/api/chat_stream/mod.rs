//! `/chat/stream`：`fetch` + SSE 帧解析与 `sse_dispatch` 桥接。
//!
//! 子模块：[`http_request`]（POST 体与请求头）、[`body_reader`]（ReadableStream 消费）、[`sse_frame`]（SSE 块解析）。

mod body_reader;
mod http_request;
mod parser_v2;
mod send_helpers;
mod sse_frame;
mod sse_parser;

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::Response;

use crate::i18n::Locale;

use super::browser::format_fetch_transport_error;
use send_helpers::{
    ChatStreamRoundOutcome, chat_stream_fetch_retry_exhausted, run_chat_stream_http_round,
};

pub type OnToolCallFn = std::rc::Rc<
    dyn Fn(String, String, Option<String>, Option<String>, Option<String>, Option<String>),
>;

pub struct ChatStreamCallbacks {
    pub on_delta: std::rc::Rc<dyn Fn(String)>,
    /// AG-UI `REASONING_MESSAGE_CONTENT`：思维链增量专用分流，写入尾泡 `reasoning_text`。
    ///
    /// 注册后思维链**不再**回落 [`Self::on_delta`]，因而即便 lane 已被 `assistant_answer_phase`
    /// 推进到正文相（工具后第二轮），第二段 reasoning 仍渲染为折叠思考块而非正文气泡。
    pub on_reasoning_delta: std::rc::Rc<dyn Fn(String)>,
    pub on_done: std::rc::Rc<dyn Fn()>,
    pub on_error: std::rc::Rc<dyn Fn(String)>,
    pub on_workspace_changed: std::rc::Rc<dyn Fn()>,
    pub on_tool_status: std::rc::Rc<dyn Fn(bool)>,
    pub on_tool_output_chunk: std::rc::Rc<dyn Fn(crate::sse_dispatch::ToolOutputChunkInfo)>,
    pub on_tool_result: std::rc::Rc<dyn Fn(crate::sse_dispatch::ToolResultInfo)>,
    pub on_approval: std::rc::Rc<dyn Fn(crate::sse_dispatch::CommandApprovalData)>,
    pub on_conversation_id: std::rc::Rc<dyn Fn(String)>,
    /// SSE `conversation_saved.revision` 与可选 tiktoken，供 `POST /chat/branch` 与底栏用量。
    pub on_conversation_revision: std::rc::Rc<
        dyn Fn(u64, Option<crate::app::chat::hydrate::conversation::TiktokenPromptTokensSnapshot>),
    >,
    /// 收到 `stream_ended` 控制面时调用（如 `completed` / `cancelled` / `conflict` 等）。
    pub on_stream_ended: std::rc::Rc<
        dyn Fn(
            String,
            Option<crate::app::chat::hydrate::conversation::TiktokenPromptTokensSnapshot>,
        ),
    >,
    /// 非终态 `CUSTOM stream_draining`：仅推进 Draining 文案；**不得**清 abort / resume / 终态 reason。
    pub on_stream_draining: std::rc::Rc<dyn Fn()>,
    /// 响应头 **`x-stream-job-id`**（新流首包；用于断线重连）。
    pub on_stream_job_id: std::rc::Rc<dyn Fn(u64)>,
    /// 每条 SSE 事件的 **`id:`**（单调序号），供断线后 `stream_resume.after_seq` / `Last-Event-ID`。
    pub on_last_sse_event_id: std::rc::Rc<dyn Fn(u64)>,
    /// 控制面 `assistant_answer_phase`：后续 `on_delta` 为终答（此前为思维链）。
    pub on_assistant_answer_phase: std::rc::Rc<dyn Fn()>,
    /// 模型流式输出中出现 `tool_calls` 块（早于 execute_tools 的 `tool_call` SSE）。
    pub on_parsing_tool_calls: std::rc::Rc<dyn Fn(bool)>,
    /// SSE `clarification_questionnaire`（模型经工具触发）。
    pub on_clarification_questionnaire:
        std::rc::Rc<dyn Fn(crate::sse_dispatch::ClarificationQuestionnaireInfo)>,
    pub on_thinking_trace: std::rc::Rc<dyn Fn(crate::sse_dispatch::ThinkingTraceInfo)>,
    pub on_timeline_log: std::rc::Rc<dyn Fn(crate::sse_dispatch::TimelineLogInfo)>,
    /// SSE `tool_call`：工具调用事件，包含名称、摘要、参数预览和完整参数。
    pub on_tool_call: OnToolCallFn,
    /// SSE `turn_segment_start`：工具前旁注段锚点。
    pub on_turn_segment_start: std::rc::Rc<dyn Fn(crate::sse_dispatch::TurnSegmentStartInfo)>,
    /// SSE `turn_segment_end`：关闭旁注段。
    pub on_turn_segment_end: std::rc::Rc<dyn Fn(String)>,
    /// SSE `turn_tool_phase_end`：工具批结束。
    pub on_turn_tool_phase_end: std::rc::Rc<dyn Fn()>,
}

impl Clone for ChatStreamCallbacks {
    fn clone(&self) -> Self {
        Self {
            on_delta: std::rc::Rc::clone(&self.on_delta),
            on_reasoning_delta: std::rc::Rc::clone(&self.on_reasoning_delta),
            on_done: std::rc::Rc::clone(&self.on_done),
            on_error: std::rc::Rc::clone(&self.on_error),
            on_workspace_changed: std::rc::Rc::clone(&self.on_workspace_changed),
            on_tool_status: std::rc::Rc::clone(&self.on_tool_status),
            on_tool_output_chunk: std::rc::Rc::clone(&self.on_tool_output_chunk),
            on_tool_result: std::rc::Rc::clone(&self.on_tool_result),
            on_approval: std::rc::Rc::clone(&self.on_approval),
            on_conversation_id: std::rc::Rc::clone(&self.on_conversation_id),
            on_conversation_revision: std::rc::Rc::clone(&self.on_conversation_revision),
            on_stream_ended: std::rc::Rc::clone(&self.on_stream_ended),
            on_stream_draining: std::rc::Rc::clone(&self.on_stream_draining),
            on_stream_job_id: std::rc::Rc::clone(&self.on_stream_job_id),
            on_last_sse_event_id: std::rc::Rc::clone(&self.on_last_sse_event_id),
            on_assistant_answer_phase: std::rc::Rc::clone(&self.on_assistant_answer_phase),
            on_parsing_tool_calls: std::rc::Rc::clone(&self.on_parsing_tool_calls),
            on_clarification_questionnaire: std::rc::Rc::clone(
                &self.on_clarification_questionnaire,
            ),
            on_thinking_trace: std::rc::Rc::clone(&self.on_thinking_trace),
            on_timeline_log: std::rc::Rc::clone(&self.on_timeline_log),
            on_tool_call: std::rc::Rc::clone(&self.on_tool_call),
            on_turn_segment_start: std::rc::Rc::clone(&self.on_turn_segment_start),
            on_turn_segment_end: std::rc::Rc::clone(&self.on_turn_segment_end),
            on_turn_tool_phase_end: std::rc::Rc::clone(&self.on_turn_tool_phase_end),
        }
    }
}

/// `/chat/stream` 请求参数（缩短 [`send_chat_stream`] 形参列表）。
pub struct SendChatStreamParams<'a> {
    pub message: String,
    pub image_urls: Vec<String>,
    pub conversation_id: Option<String>,
    pub agent_role: Option<String>,
    pub session_mode: Option<String>,
    /// 会话级权限等级**意图**（`None` = 不带该字段，沿用会话持久值）。
    pub permission_level: Option<String>,
    pub approval_session_id: Option<String>,
    pub stream_resume_job_id: Option<u64>,
    pub stream_resume_after_seq: Option<u64>,
    pub signal: &'a web_sys::AbortSignal,
    pub cbs: ChatStreamCallbacks,
    pub loc: Locale,
    /// 可选：`POST /chat/stream` 的 `clarify_questionnaire_answers`（`questionnaire_id` + `answers`）。
    pub clarify_questionnaire_answers: Option<serde_json::Value>,
}

enum ChatStreamAttemptControl {
    Completed,
    Retry,
}

async fn chat_stream_fetch_or_backoff(
    w: &web_sys::Window,
    req: &web_sys::Request,
    stream_resume_job_id: Option<u64>,
    attempt: &mut u32,
) -> Result<Option<Response>, String> {
    match JsFuture::from(w.fetch_with_request(req)).await {
        Ok(v) => {
            let resp: Response = v.dyn_into().map_err(|_| "not Response")?;
            Ok(Some(resp))
        }
        Err(e) => {
            if chat_stream_fetch_retry_exhausted(stream_resume_job_id, *attempt) {
                return Err(format_fetch_transport_error(&e));
            }
            *attempt = attempt.saturating_add(1);
            http_request::sleep_chat_stream_retry_backoff(*attempt).await;
            Ok(None)
        }
    }
}

struct ChatStreamAttemptCtx<'a> {
    w: &'a web_sys::Window,
    signal: &'a web_sys::AbortSignal,
    cbs: &'a ChatStreamCallbacks,
    stream_resume_job_id: &'a mut Option<u64>,
    last_event_id: &'a mut u64,
    attempt: &'a mut u32,
    loc: Locale,
}

async fn chat_stream_one_attempt(
    ctx: &mut ChatStreamAttemptCtx<'_>,
    body_parts: http_request::ChatStreamPostBodyParts<'_>,
) -> Result<ChatStreamAttemptControl, String> {
    let conversation_id = body_parts.conversation_id.clone();
    let body = http_request::build_chat_stream_post_body(body_parts)?;
    let body_json = serde_json::to_string(&body).map_err(|e| e.to_string())?;
    let req =
        http_request::build_chat_stream_fetch_request(&body_json, ctx.signal, *ctx.last_event_id)
            .await?;
    let Some(resp) =
        chat_stream_fetch_or_backoff(ctx.w, &req, *ctx.stream_resume_job_id, ctx.attempt).await?
    else {
        return Ok(ChatStreamAttemptControl::Retry);
    };
    match run_chat_stream_http_round(
        resp,
        ctx.cbs,
        ctx.stream_resume_job_id,
        ctx.signal,
        ctx.last_event_id,
        ctx.loc,
        conversation_id.as_deref(),
    )
    .await?
    {
        ChatStreamRoundOutcome::Completed => Ok(ChatStreamAttemptControl::Completed),
        ChatStreamRoundOutcome::ResumeReconnect => {
            if ctx.stream_resume_job_id.is_none() {
                return Err(crate::i18n::api_err_no_response_body(ctx.loc).to_string());
            }
            *ctx.attempt = ctx.attempt.saturating_add(1);
            if *ctx.attempt >= 6 {
                return Err(crate::i18n::api_err_request_failed(ctx.loc).to_string());
            }
            http_request::sleep_chat_stream_retry_backoff(*ctx.attempt).await;
            Ok(ChatStreamAttemptControl::Retry)
        }
    }
}

/// `/chat/stream`：支持 **`Last-Event-ID`** 与 JSON **`stream_resume`** 断线重连（网络抖动时自动重试若干次）。
pub async fn send_chat_stream(p: SendChatStreamParams<'_>) -> Result<(), String> {
    let SendChatStreamParams {
        message,
        image_urls,
        conversation_id,
        agent_role,
        session_mode,
        permission_level,
        approval_session_id,
        mut stream_resume_job_id,
        stream_resume_after_seq,
        signal,
        cbs,
        loc,
        clarify_questionnaire_answers,
    } = p;
    let w = super::browser::window().ok_or_else(|| "no window".to_string())?;
    let mut last_event_id: u64 = stream_resume_after_seq.unwrap_or(0);
    let mut attempt: u32 = 0;
    loop {
        if signal.aborted() {
            return Ok(());
        }
        let body_parts = http_request::ChatStreamPostBodyParts {
            message: &message,
            image_urls: &image_urls,
            conversation_id: &conversation_id,
            agent_role: &agent_role,
            session_mode: &session_mode,
            permission_level: &permission_level,
            approval_session_id: &approval_session_id,
            stream_resume_job_id,
            last_event_id,
            clarify_questionnaire_answers: &clarify_questionnaire_answers,
        };
        match chat_stream_one_attempt(
            &mut ChatStreamAttemptCtx {
                w: &w,
                signal,
                cbs: &cbs,
                stream_resume_job_id: &mut stream_resume_job_id,
                last_event_id: &mut last_event_id,
                attempt: &mut attempt,
                loc,
            },
            body_parts,
        )
        .await?
        {
            ChatStreamAttemptControl::Completed => return Ok(()),
            ChatStreamAttemptControl::Retry => {}
        }
    }
}
