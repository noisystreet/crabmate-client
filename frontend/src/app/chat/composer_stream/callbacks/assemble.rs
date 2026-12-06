//! 装配 [`crate::api::ChatStreamCallbacks`]：集中各 `on_*` 闭包。

use std::rc::Rc;

use leptos::prelude::*;

use crate::api::ChatStreamCallbacks;
use crate::app::chat::hydrate::conversation_hydrate::TiktokenPromptTokensSnapshot;
use crate::clarification_form::PendingClarificationForm;
use crate::sse_dispatch::{ClarificationQuestionnaireInfo, CommandApprovalData, ThinkingTraceInfo};

use super::super::context::ChatStreamCallbackCtx;
use super::super::shell_abort;
use super::builders::*;
use super::delta_apply::{chat_stream_on_delta_builder, chat_stream_on_reasoning_delta_builder};
use super::turn_layout::TurnLayout;

/// 由 [`super::super::make_attach_chat_stream`](super::super::make_attach_chat_stream) 调用；集中所有 `on_*` 闭包，降低父模块维护面。
pub(crate) fn build_chat_stream_callbacks(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
) -> ChatStreamCallbacks {
    let accum = stream_ctx.scratch.accum();
    let on_delta: Rc<dyn Fn(String)> =
        chat_stream_on_delta_builder(Rc::clone(&stream_ctx), Rc::clone(&accum));

    // 思维链专用分流：不与正文共享 `on_delta`，避免 lane 被提前推进后第二段思考落成正文。
    let on_reasoning_delta: Rc<dyn Fn(String)> =
        chat_stream_on_reasoning_delta_builder(Rc::clone(&stream_ctx));

    let on_done: Rc<dyn Fn()> =
        chat_stream_on_done_builder(Rc::clone(&stream_ctx), Rc::clone(&accum));

    let on_error: Rc<dyn Fn(String)> = chat_stream_on_error_builder(Rc::clone(&stream_ctx));

    let on_ws: Rc<dyn Fn()> = chat_stream_on_ws_builder(Rc::clone(&stream_ctx));

    let on_tool_call = chat_stream_on_tool_call_builder(Rc::clone(&stream_ctx), Rc::clone(&accum));

    let on_tool_status = make_on_tool_status_with_stream_phase(Rc::clone(&stream_ctx));

    let on_tool_result = make_on_tool_result(Rc::clone(&stream_ctx));

    let on_tool_output_chunk = make_on_tool_output_chunk(Rc::clone(&stream_ctx));

    let on_approval: Rc<dyn Fn(CommandApprovalData)> = {
        let stream_ctx = Rc::clone(&stream_ctx);
        Rc::new(move |req: CommandApprovalData| {
            if stream_ctx.is_stale() {
                return;
            }
            stream_ctx.shell.approval.replace_with_pending_approval((
                stream_ctx.approval_session_store_id.clone(),
                req.command.clone(),
                req.args.clone(),
            ));
            crate::mobile_stream_keepalive::on_command_approval(
                &req.command,
                &req.args,
                stream_ctx.locale.get_untracked(),
            );
        })
    };

    let on_cid: Rc<dyn Fn(String)> = make_on_conversation_id_builder(Rc::clone(&stream_ctx));

    let on_conv_rev: Rc<dyn Fn(u64, Option<TiktokenPromptTokensSnapshot>)> =
        make_on_conversation_revision_builder(Rc::clone(&stream_ctx));

    let on_stream_ended =
        make_on_stream_ended_with_stream_phase(Rc::clone(&stream_ctx), Rc::clone(&accum));

    let on_stream_draining = make_on_stream_draining_with_stream_phase(Rc::clone(&stream_ctx));

    let on_stream_job_id: Rc<dyn Fn(u64)> = {
        let stream_ctx = Rc::clone(&stream_ctx);
        Rc::new(move |jid: u64| {
            if stream_ctx.is_stale() {
                return;
            }
            stream_ctx
                .chat
                .stream_transport
                .update(|t| t.set_stream_job_id(jid));
            if shell_abort::user_cancelled_flag(&stream_ctx.shell) {
                let loc = stream_ctx.locale.get_untracked();
                shell_abort::spawn_post_chat_stream_cancel(jid, loc);
                shell_abort::abort_in_flight_stream(&stream_ctx.shell);
            }
        })
    };

    let on_last_sse_event_id: Rc<dyn Fn(u64)> = {
        let stream_ctx = Rc::clone(&stream_ctx);
        Rc::new(move |seq: u64| {
            if stream_ctx.is_stale() {
                return;
            }
            stream_ctx.chat.stream_last_sse_event_seq.set(seq);
        })
    };

    let on_assistant_answer_phase =
        make_on_assistant_answer_phase_with_stream_phase(Rc::clone(&stream_ctx));

    let on_parsing_tool_calls: Rc<dyn Fn(bool)> = {
        let stream_ctx = Rc::clone(&stream_ctx);
        let accum = Rc::clone(&accum);
        Rc::new(move |parsing: bool| {
            if !parsing || stream_ctx.is_stale() {
                return;
            }
            TurnLayout::demote_answer_before_tools(stream_ctx.as_ref(), accum.as_ref());
        })
    };

    let on_clarification: Rc<dyn Fn(ClarificationQuestionnaireInfo)> = {
        let stream_ctx = Rc::clone(&stream_ctx);
        Rc::new(move |info: ClarificationQuestionnaireInfo| {
            if stream_ctx.is_stale() {
                return;
            }
            stream_ctx
                .shell
                .approval
                .replace_with_pending_clarification(PendingClarificationForm::from_sse(info));
        })
    };

    let on_timeline_log = make_on_timeline_log(Rc::clone(&stream_ctx), Rc::clone(&accum));

    let on_turn_segment_start = make_on_turn_segment_start(Rc::clone(&stream_ctx));
    let on_turn_segment_end = make_on_turn_segment_end(Rc::clone(&stream_ctx));
    let on_turn_tool_phase_end = make_on_turn_tool_phase_end(Rc::clone(&stream_ctx));

    // thinking_trace 写入侧栏调试台（`thinking_trace_log`），不进聊天正文。
    const MAX_THINKING_TRACE_ENTRIES: usize = 512;
    let on_thinking_trace: Rc<dyn Fn(ThinkingTraceInfo)> = {
        let stream_ctx = Rc::clone(&stream_ctx);
        Rc::new(move |info: ThinkingTraceInfo| {
            if stream_ctx.is_stale() {
                return;
            }
            #[cfg(debug_assertions)]
            web_sys::console::log_1(&format!("thinking_trace {:?}", info).into());
            stream_ctx.shell.approval.thinking_trace_log.update(|v| {
                v.push(info);
                let overflow = v.len().saturating_sub(MAX_THINKING_TRACE_ENTRIES);
                if overflow > 0 {
                    v.drain(..overflow);
                }
            });
        })
    };

    ChatStreamCallbacks {
        on_delta,
        on_reasoning_delta,
        on_done: on_done.clone(),
        on_error: on_error.clone(),
        on_workspace_changed: on_ws,
        on_tool_status,
        on_tool_output_chunk,
        on_tool_result,
        on_tool_call,
        on_approval,
        on_conversation_id: on_cid,
        on_conversation_revision: on_conv_rev,
        on_stream_ended,
        on_stream_draining,
        on_stream_job_id,
        on_last_sse_event_id,
        on_assistant_answer_phase,
        on_parsing_tool_calls,
        on_clarification_questionnaire: on_clarification,
        on_thinking_trace,
        on_timeline_log,
        on_turn_segment_start,
        on_turn_segment_end,
        on_turn_tool_phase_end,
    }
}
