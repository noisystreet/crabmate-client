//! `turn_segment_*` / `turn_tool_phase_end` SSE 回调工厂。

use std::rc::Rc;

use crate::sse_dispatch::TurnSegmentStartInfo;

use super::super::turn_layout::{LoadingRotationSemantics, TurnLayout};

use super::super::super::context::ChatStreamCallbackCtx;

pub(in super::super) fn make_on_turn_segment_start(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
) -> Rc<dyn Fn(TurnSegmentStartInfo)> {
    Rc::new(move |info: TurnSegmentStartInfo| {
        if stream_ctx.is_stale() {
            return;
        }
        // kind == "answer" 表示新一轮 LLM 调用开始（outer loop 非首轮），
        // 此时应结束当前 loading 气泡并创建新气泡。
        //
        // 注意：此处用 Cleanup 语义（仅轮换，lane 保持 Reasoning），不要把 lane 推进到
        // Answering：后端在**本轮首个正文 delta** 时才下发 assistant_answer_phase，由后者
        // 推进 lane，随后的 on_delta 消费轮换；若某轮只有 reasoning + tool_calls、没有正文，
        // 则不发 phase，lane 保持 Reasoning（同样正确）。若用 ContinueAnswering 会导致双重轮换：
        //   1. turn_segment_start 中 ContinueAnswering 设置 lane = Answering
        //   2. 随后 assistant_answer_phase 事件将 lane 推进到 AnsweringPendingFollowupBubble
        //   3. 导致下一个 on_delta 触发第二次不必要的轮换
        if info.kind == "answer" {
            TurnLayout::rotate_loading_segment(
                stream_ctx.as_ref(),
                LoadingRotationSemantics::Cleanup,
            );
            stream_ctx.scratch.reset_answer_state_for_new_round();
        }
        // #801：新段开始 —— 上一段的「接管方」作废（漏清只是 fail-open，不藏正文）。
        TurnLayout::clear_answer_claim(stream_ctx.as_ref());
        stream_ctx.scratch.on_turn_segment_start(info);
        stream_ctx.scratch.sync_turn_projection(stream_ctx.as_ref());
        TurnLayout::reset_loading_tail_streaming_text(stream_ctx.as_ref());
        stream_ctx.scratch.sync_stream_preview(stream_ctx.as_ref());
    })
}

pub(in super::super) fn make_on_turn_segment_end(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
) -> Rc<dyn Fn(String)> {
    Rc::new(move |segment_id: String| {
        if stream_ctx.is_stale() {
            return;
        }
        stream_ctx.scratch.on_turn_segment_end(segment_id);
        stream_ctx.scratch.sync_turn_projection(stream_ctx.as_ref());
        stream_ctx.scratch.sync_stream_preview(stream_ctx.as_ref());
    })
}

pub(in super::super) fn make_on_turn_tool_phase_end(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
) -> Rc<dyn Fn()> {
    Rc::new(move || {
        if stream_ctx.is_stale() {
            return;
        }
        stream_ctx.scratch.on_turn_tool_phase_end();
        // #801：工具批收尾 —— 之后的终答是新的一段，接管方作废（见 `domain::answer_claim`）。
        TurnLayout::clear_answer_claim(stream_ctx.as_ref());
        stream_ctx.scratch.sync_turn_projection(stream_ctx.as_ref());
        stream_ctx.scratch.sync_stream_preview(stream_ctx.as_ref());
    })
}
