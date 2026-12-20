//! [`super::send_chat_stream`] 用的抽取逻辑（降低 CCN）。

use web_sys::Response;

use crabmate::cm_sse_protocol::StreamEndReason;

use crate::api::error_diag;
use crate::i18n::Locale;

use super::{
    ChatStreamCallbacks, body_reader, body_reader::ChatStreamBodyConsumeResult, http_request,
};

/// 尚无 `job_id`（首轮请求）时 `fetch` 被拒的重试上限。
///
/// 此处无法续流：重试会原样重发整个提问，若上一次请求其实已到达 serve 并跑完，
/// 重发就会多出一个回合。故只给很小的预算，按 [`sleep_chat_stream_retry_backoff`] 退避（约 400ms）。
const PRE_JOB_FETCH_MAX_ATTEMPTS: u32 = 2;
/// 已持有 `job_id`（`stream_resume` 续流）时 `fetch` 被拒的重试上限；重发只续传 `after_seq` 之后的事件。
const RESUME_FETCH_MAX_ATTEMPTS: u32 = 6;

/// 判断 `fetch` 拒绝（连接未建立 / DNS 抖动 / 连接被重置）是否已耗尽重试。
///
/// 首轮曾直接判耗尽，导致一次瞬时网络抖动即上报传输错误、用户需手动重发；现按是否已持有
/// `job_id` 采用不同预算（见上方常量）。
pub(super) fn chat_stream_fetch_retry_exhausted(
    stream_resume_job_id: Option<u64>,
    attempt: u32,
) -> bool {
    let max_attempts = if stream_resume_job_id.is_some() {
        RESUME_FETCH_MAX_ATTEMPTS
    } else {
        PRE_JOB_FETCH_MAX_ATTEMPTS
    };
    attempt >= max_attempts
}

/// `/chat/stream` 非 2xx 的错误文案：`message (CODE) [request_id=…] [http=…] [conv=…] [at=…]`。
///
/// 尾三项是排查用的（见 [`error_diag`]）：serve 日志不带 request_id，能与日志对上的
/// 只有发生时刻；`conv` 指明去查哪个会话；`http` 区分「409 直接被拒」与「流内 SSE
/// error」两条路径（后者 200，走 `on_error` 闭包，那里没有 status）。
pub(super) async fn chat_stream_http_error_message(
    resp: &Response,
    loc: Locale,
    conversation_id: Option<&str>,
) -> Result<String, String> {
    let status = resp.status();
    let body = http_request::chat_stream_read_error_body(resp, loc).await?;
    let mut out = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| chat_stream_error_headline(&v))
        .unwrap_or(body);
    error_diag::append_error_diag(
        &mut out,
        Some(status),
        conversation_id,
        &error_diag::now_utc_second_iso(),
    );
    Ok(out)
}

/// 错误体 → `message (CODE) [request_id=…]`；认不出 `message` / `error` 就返回 `None`
/// （调用方回退成原始 body）。
fn chat_stream_error_headline(v: &serde_json::Value) -> Option<String> {
    let text = str_field(v, "message").or_else(|| str_field(v, "error"))?;
    let mut out = text.to_string();
    if let Some(c) = str_field(v, "code") {
        out.push_str(&format!(" ({c})"));
    }
    if let Some(r) = str_field(v, "request_id") {
        out.push_str(&format!(" [request_id={r}]"));
    }
    Some(out)
}

fn str_field<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(super) enum ChatStreamConsumeOutcome {
    Finished { saw_stream_ended: bool },
    ResumeReconnect,
}

pub(super) async fn consume_chat_stream_body_phase(
    resp: Response,
    signal: &web_sys::AbortSignal,
    last_event_id: &mut u64,
    cbs: &ChatStreamCallbacks,
    loc: Locale,
    stream_resume_job_id: Option<u64>,
) -> Result<ChatStreamConsumeOutcome, String> {
    let Some(rb) = resp.body() else {
        return Err(crate::i18n::api_err_no_response_body(loc).to_string());
    };
    let ChatStreamBodyConsumeResult {
        stream_finished_normally,
        saw_stream_ended,
    } = body_reader::consume_chat_stream_response_body(
        rb,
        signal,
        last_event_id,
        cbs,
        loc,
        stream_resume_job_id,
    )
    .await?;
    Ok(if stream_finished_normally {
        ChatStreamConsumeOutcome::Finished { saw_stream_ended }
    } else {
        ChatStreamConsumeOutcome::ResumeReconnect
    })
}

pub(super) enum ChatStreamRoundOutcome {
    Completed,
    ResumeReconnect,
}

fn dispatch_finished_round_callbacks(
    saw_stream_ended: bool,
    mut on_missing_stream_ended: impl FnMut(),
    mut on_done: impl FnMut(),
) {
    if !saw_stream_ended {
        on_missing_stream_ended();
    }
    on_done();
}

/// 单轮 HTTP 响应：`410` / 错误体 / SSE 体消费与正常收尾回调。
pub(super) async fn run_chat_stream_http_round(
    resp: Response,
    cbs: &ChatStreamCallbacks,
    stream_resume_job_id: &mut Option<u64>,
    signal: &web_sys::AbortSignal,
    last_event_id: &mut u64,
    loc: Locale,
    conversation_id: Option<&str>,
) -> Result<ChatStreamRoundOutcome, String> {
    http_request::apply_chat_stream_response_headers(&resp, cbs, stream_resume_job_id);
    if resp.status() == 410 {
        return Err(crate::i18n::api_err_stream_gone(loc).to_string());
    }
    if !resp.ok() {
        return Err(chat_stream_http_error_message(&resp, loc, conversation_id).await?);
    }
    match consume_chat_stream_body_phase(
        resp,
        signal,
        last_event_id,
        cbs,
        loc,
        *stream_resume_job_id,
    )
    .await?
    {
        ChatStreamConsumeOutcome::Finished { saw_stream_ended } => {
            // #780 不变量：`Finished && !saw_stream_ended` 现在只剩「用户中止
            // （`signal.aborted()`）」这一条路 —— 没有终态帧的其它出口都返回
            // `ResumeReconnect`（有 job id 就续流，没有就报错），不再假造「完成」。
            dispatch_finished_round_callbacks(
                saw_stream_ended,
                || (cbs.on_stream_ended)(StreamEndReason::Completed.to_string(), None),
                || (cbs.on_done)(),
            );
            Ok(ChatStreamRoundOutcome::Completed)
        }
        ChatStreamConsumeOutcome::ResumeReconnect => Ok(ChatStreamRoundOutcome::ResumeReconnect),
    }
}

#[cfg(test)]
mod tests {
    use super::{chat_stream_fetch_retry_exhausted, dispatch_finished_round_callbacks};
    use std::cell::Cell;

    #[test]
    fn pre_job_fetch_failure_retries_once_before_exhaustion() {
        assert!(
            !chat_stream_fetch_retry_exhausted(None, 0),
            "首轮 fetch 失败应先退避重试，而不是立即上报传输错误"
        );
        assert!(!chat_stream_fetch_retry_exhausted(None, 1));
        assert!(chat_stream_fetch_retry_exhausted(None, 2));
    }

    #[test]
    fn resume_fetch_failure_keeps_wider_budget() {
        assert!(!chat_stream_fetch_retry_exhausted(Some(7), 0));
        assert!(!chat_stream_fetch_retry_exhausted(Some(7), 5));
        assert!(chat_stream_fetch_retry_exhausted(Some(7), 6));
    }

    #[test]
    fn body_completion_dispatches_done_exactly_once_after_run_finished() {
        let ended = Cell::new(0u32);
        let done = Cell::new(0u32);
        dispatch_finished_round_callbacks(
            true,
            || ended.set(ended.get() + 1),
            || done.set(done.get() + 1),
        );
        assert_eq!(ended.get(), 0, "RUN_FINISHED already entered draining");
        assert_eq!(done.get(), 1);
    }

    #[test]
    fn body_completion_synthesizes_missing_end_before_single_done() {
        let ended = Cell::new(0u32);
        let done = Cell::new(0u32);
        dispatch_finished_round_callbacks(
            false,
            || ended.set(ended.get() + 1),
            || done.set(done.get() + 1),
        );
        assert_eq!(ended.get(), 1);
        assert_eq!(done.get(), 1);
    }
}
