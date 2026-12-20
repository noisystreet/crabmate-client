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
    /// fetch 失败重试计数（`chat_stream_fetch_or_backoff` / `chat_stream_fetch_retry_exhausted`）。
    fetch_attempt: &'a mut u32,
    /// 连续「零进展」的续流轮数（见 [`next_resume_attempt`]）。
    ///
    /// **与 `fetch_attempt` 分开**：前者数的是「连接/读取失败了几次」，后者数的是
    /// 「续了几轮还一帧新东西都没拿到」—— 两本账的语义与清零时机都不同，别再用一个变量兼。
    resume_rounds: &'a mut u32,
    loc: Locale,
}

async fn chat_stream_one_attempt(
    ctx: &mut ChatStreamAttemptCtx<'_>,
    body_parts: http_request::ChatStreamPostBodyParts<'_>,
) -> Result<ChatStreamAttemptControl, String> {
    let conversation_id = body_parts.conversation_id.clone();
    // 本轮开始时的 SSE 序号：这一轮若把它推进了，就算「有进展」（见 `next_resume_attempt`）。
    let event_id_before = *ctx.last_event_id;
    let body = http_request::build_chat_stream_post_body(body_parts)?;
    let body_json = serde_json::to_string(&body).map_err(|e| e.to_string())?;
    let req =
        http_request::build_chat_stream_fetch_request(&body_json, ctx.signal, *ctx.last_event_id)
            .await?;
    let Some(resp) =
        chat_stream_fetch_or_backoff(ctx.w, &req, *ctx.stream_resume_job_id, ctx.fetch_attempt)
            .await?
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
                // #780：没有 job id 就续不上 —— 说清楚是「没收到终态帧」，别再报「无响应体」。
                return Err(crate::i18n::api_err_stream_unterminated(ctx.loc).to_string());
            }
            // 有进展（这一轮收到过带 `id:` 的帧）= 连接是好的：把 fetch 重试账也归零；
            // 续流轮数按「连续零进展」推进（合法长回合不该被整轮累计次数误杀，#780）。
            let made_progress = *ctx.last_event_id > event_id_before;
            if made_progress {
                *ctx.fetch_attempt = 0;
            }
            *ctx.resume_rounds = next_resume_attempt(*ctx.resume_rounds, made_progress);
            if *ctx.resume_rounds >= MAX_RESUME_ROUNDS {
                return Err(crate::i18n::api_err_request_failed(ctx.loc).to_string());
            }
            http_request::sleep_chat_stream_retry_backoff(*ctx.resume_rounds).await;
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
    // 两本账分开记（#780）：连接/fetch 失败的次数 vs「连续零进展的续流轮数」。
    let mut fetch_attempt: u32 = 0;
    let mut resume_rounds: u32 = 0;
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
                fetch_attempt: &mut fetch_attempt,
                resume_rounds: &mut resume_rounds,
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

/// 连续多少轮「零进展」的重连才放弃（沿用旧值 6）。
const MAX_RESUME_ROUNDS: u32 = 6;

/// 续流预算的推进（#780）：**有进展就清零**，只在连续零进展时累加。
///
/// 旧写法是「整轮累计次数、永不归零」—— 合法长回合（工具静默几分钟、审批等待）
/// 会按每轮 180 s 被判死；真正该放弃的是「连续好几轮一点新帧都没收到」。
fn next_resume_attempt(attempt: u32, made_progress: bool) -> u32 {
    if made_progress {
        0
    } else {
        attempt.saturating_add(1)
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_RESUME_ROUNDS, next_resume_attempt};

    /// 只要还在收帧，重连预算永远用不完（长回合不该被误杀，见 #780）。
    #[test]
    fn progress_keeps_resetting_the_resume_budget() {
        let mut attempt = 0_u32;
        for _ in 0..(MAX_RESUME_ROUNDS * 4) {
            attempt = next_resume_attempt(attempt, true);
            assert!(attempt < MAX_RESUME_ROUNDS);
        }
    }

    /// 连续零进展才累加，累到上限就该放弃（防「无限重连」）。
    #[test]
    fn consecutive_rounds_without_progress_reach_the_cap() {
        let mut attempt = 0_u32;
        for _ in 0..MAX_RESUME_ROUNDS {
            attempt = next_resume_attempt(attempt, false);
        }
        assert!(attempt >= MAX_RESUME_ROUNDS);
    }

    /// 一次进展就能把已经累起来的计数清零（而不是只停一次）。
    #[test]
    fn one_progress_clears_an_accumulated_budget() {
        assert_eq!(next_resume_attempt(5, true), 0);
        assert_eq!(next_resume_attempt(5, false), 6);
    }
}
