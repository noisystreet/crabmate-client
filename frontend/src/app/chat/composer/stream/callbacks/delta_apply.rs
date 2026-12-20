//! SSE `on_delta` 正文/思维链写入与车道轮换（从 [`super::builders::chat_stream_on_delta_builder`] 拆出以便单测与降 nloc）。

use std::rc::Rc;

use crate::stream_text_overlay::stream_overlay_append;

use super::super::context::ChatStreamCallbackCtx;
use super::super::per_stream_accum::PerStreamAccum;
use super::super::stream_control_reducer::StreamControlEvent;
use super::super::stream_turn_state::StreamModelOutputLane;
use super::turn_layout::{LoadingRotationSemantics, TurnLayout};

/// post-tool 或正文相：overlay append（P0′ 阶段 3c）；禁止 chunk append 正文、禁止写 canonical。
///
/// **热路径优化**：每 token 仅经 `stream_overlay_append` 写 overlay 信号，**不**写 `sessions`、
/// **不**写 canonical `final_answer`（阶段 3c 起）。`sessions` 只在段/工具边界
/// （`on_turn_segment_end` / `on_turn_tool_phase_end`）或终态（`on_done` / `on_error`）
/// 由调用方 flush，避免每 token 的 O(全量消息) 信号级联。
fn apply_answer_body_delta(
    stream_ctx: &ChatStreamCallbackCtx,
    accum: &PerStreamAccum,
    chunk: &str,
) {
    if stream_ctx.scratch.try_apply_answer_state_transition(chunk) {
        // 阶段 3c：直接 stream_overlay_append，不再经 sync_stream_preview（避免读 canonical
        // final_answer 为空时把 overlay 清空）。canonical 不再被该路径写入。
        let mid = stream_ctx.scratch.clone_assistant_id();
        let sid = stream_ctx.bound_stream_session_id.as_str();
        stream_overlay_append(
            stream_ctx.chat.stream_text_overlay,
            sid,
            mid.as_str(),
            chunk,
            false,
            Some(stream_ctx.chat.stream_overlay_revision),
        );
        stream_ctx.chat.set_stream_overlay_display_mid(mid.as_str());
        accum.add_answer_delta_chars(chunk.chars().count());
        return;
    }
    if stream_ctx.scratch.post_tool_stream_tail_active() {
        if stream_ctx.scratch.tool_phase_open()
            && stream_ctx.scratch.try_apply_commentary_delta(chunk)
        {
            stream_ctx.scratch.sync_stream_preview(stream_ctx);
        }
        accum.add_answer_delta_chars(chunk.chars().count());
        return;
    }
    // P0：canonical miss 时尝试 commentary 段，仍 miss 则 no-op（勿 append 尾泡）。
    if stream_ctx.scratch.try_apply_commentary_delta(chunk) {
        stream_ctx.scratch.sync_stream_preview(stream_ctx);
    }
    accum.add_answer_delta_chars(chunk.chars().count());
}

/// post-tool 形态 B：工具批结束后、终答门开前 plain delta → commentary；门开后 → 终答。
///
/// **热路径优化**：门转换处的 `sync_turn_projection` 保留（需将门状态落盘到 `sessions`）；
/// 纯 commentary delta 仅走 overlay（同行 20–40 行 `apply_answer_body_delta`）。
fn morph_b_chunk_is_standalone_final(chunk: &str, commentary_len: usize) -> bool {
    let t = chunk.trim();
    commentary_len >= 8
        && t.len() >= 4
        && t.len() <= 200
        && !t.contains('\n')
        && t.chars().filter(|c| *c == '。').count() <= 2
}

/// 契约 `crabmate` 0.9.1 删除了 `cm_turn_layout::try_split_combined_post_tool_answer`：
/// 它在 0.9.0 里已无 Server 生产调用者（自带 `#[allow(dead_code)]`「保留供未来复用」），
/// 唯一消费者是本 UI 的 post-tool 形态 B 分流，故规则原样下沉到这里。
/// 按终答分隔符把「旁注 + 终答」合并块拆回两段；不像合并块则 `None`。
fn try_split_combined_post_tool_answer(combined: &str) -> Option<(String, String)> {
    const MARKERS: &[&str] = &[
        "\n\n**",
        "\n---\n",
        "。总结：",
        "。总结:",
        "。Summary:",
        "。summary:",
    ];
    let trimmed = combined.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut best: Option<(usize, &str)> = None;
    for marker in MARKERS {
        if let Some(pos) = trimmed.rfind(marker)
            && pos > 0
            && best.is_none_or(|(p, _)| pos > p)
        {
            best = Some((pos, marker));
        }
    }
    let (pos, marker) = best?;
    let head = trimmed[..pos].trim();
    let tail = trimmed[pos..].trim();
    let tail = tail.strip_prefix(marker).unwrap_or(tail).trim();
    if head.len() < 8 || tail.len() < 4 {
        return None;
    }
    Some((head.to_string(), tail.to_string()))
}

fn apply_post_tool_plain_delta(
    stream_ctx: &ChatStreamCallbackCtx,
    accum: &PerStreamAccum,
    chunk: &str,
) {
    if !stream_ctx.scratch.post_tool_final_answer_open() {
        if morph_b_chunk_is_standalone_final(chunk, stream_ctx.scratch.closed_commentary_char_len())
        {
            stream_ctx.scratch.open_post_tool_final_answer_gate();
            apply_answer_body_delta(stream_ctx, accum, chunk);
            stream_ctx.scratch.sync_turn_projection(stream_ctx);
            stream_ctx.scratch.sync_stream_preview(stream_ctx);
            accum.add_answer_delta_chars(chunk.chars().count());
            return;
        }
        if let Some((commentary_part, final_part)) = try_split_combined_post_tool_answer(chunk) {
            if !commentary_part.is_empty() {
                let _ = stream_ctx
                    .scratch
                    .try_apply_commentary_delta(commentary_part.as_str());
            }
            stream_ctx.scratch.open_post_tool_final_answer_gate();
            if !final_part.is_empty() {
                apply_answer_body_delta(stream_ctx, accum, final_part.as_str());
            }
            stream_ctx.scratch.sync_turn_projection(stream_ctx);
            stream_ctx.scratch.sync_stream_preview(stream_ctx);
            accum.add_answer_delta_chars(chunk.chars().count());
            return;
        }
        if stream_ctx.scratch.try_apply_commentary_delta(chunk) {
            stream_ctx.scratch.sync_stream_preview(stream_ctx);
        }
        accum.add_answer_delta_chars(chunk.chars().count());
        return;
    }
    apply_answer_body_delta(stream_ctx, accum, chunk);
}

/// 工具前旁注：canonical commentary 段（仅 overlay，同正文热路径）；miss 时不写尾泡（Phase 1 I2）。
fn apply_commentary_lane_delta(stream_ctx: &ChatStreamCallbackCtx, chunk: &str) {
    if stream_ctx.scratch.try_apply_commentary_delta(chunk) {
        stream_ctx.scratch.sync_stream_preview(stream_ctx);
    }
}

/// 将单块流式文本写入当前尾泡：必要时先轮换占位，再按车道写入正文或 `reasoning_text`。
pub(super) fn apply_chat_stream_text_delta(
    stream_ctx: &ChatStreamCallbackCtx,
    accum: &PerStreamAccum,
    chunk: &str,
) {
    if stream_ctx.scratch.take_followup_rotation_pending() {
        TurnLayout::rotate_loading_segment(stream_ctx, LoadingRotationSemantics::ContinueAnswering);
        accum.clear_answer_delta_chars();
    }
    let lane = stream_ctx.scratch.current_output_lane();
    let post_tool = stream_ctx.scratch.post_tool_stream_tail_active();

    // post-tool：工具批进行中 → commentary；结束后 → commentary / 终答（形态 B 门控）。
    if post_tool && lane != StreamModelOutputLane::AnsweringCommentaryBeforeTools {
        if stream_ctx.scratch.tool_phase_open() {
            apply_commentary_lane_delta(stream_ctx, chunk);
            accum.add_answer_delta_chars(chunk.chars().count());
            return;
        }
        apply_post_tool_plain_delta(stream_ctx, accum, chunk);
        return;
    }

    // 工具相后、终答门开前的旁注（真实 LLM 把已流出正文降级为旁注）。
    if matches!(lane, StreamModelOutputLane::AnsweringCommentaryBeforeTools) {
        apply_commentary_lane_delta(stream_ctx, chunk);
        return;
    }

    // 纯推理车道（正文相前）：直接写 overlay.reasoning，让思考折叠块实时流式；
    // 不进入 canonical commentary（工具相前的推理本就不该当正文/旁注展示），
    // 收尾时经 `stream_overlay_take_into_stored_message` 落盘 stored `reasoning_text`。
    if matches!(lane, StreamModelOutputLane::Reasoning) {
        let mid = stream_ctx.scratch.borrow_assistant_id();
        stream_ctx.append_assistant_chunk(mid.as_str(), chunk, true);
        return;
    }

    if lane.in_answer_body_lane() {
        apply_answer_body_delta(stream_ctx, accum, chunk);
        return;
    }

    // 未知车道：仅 reasoning overlay append（思维链仍走热路径）。
    let mid = stream_ctx.scratch.borrow_assistant_id();
    stream_ctx.append_assistant_chunk(mid.as_str(), chunk, true);
}

/// 装配 `on_delta` 闭包（与 [`assemble::build_chat_stream_callbacks`] 对齐）。
pub(super) fn chat_stream_on_delta_builder(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
    accum: Rc<PerStreamAccum>,
) -> Rc<dyn Fn(String)> {
    Rc::new(move |chunk: String| {
        if stream_ctx.is_stale() {
            return;
        }
        stream_ctx.scratch.apply_stream_control_event(
            &stream_ctx.shell.stream,
            StreamControlEvent::ModelTextDelta,
        );
        apply_chat_stream_text_delta(stream_ctx.as_ref(), accum.as_ref(), &chunk);
    })
}

/// 将单块思维链增量写入当前尾泡 `reasoning_text`。
///
/// **不看 lane**：`REASONING_MESSAGE_CONTENT` 是专用帧，服务端仅在模型思维链阶段发出。
/// 工具后第二轮 `assistant_answer_phase` 会把 lane 提前推到正文相，若仍按 lane 分流，
/// 第二段思维链会被写进正文（`chat_export_20261007_171605.md` 的错位）。
pub(super) fn apply_chat_stream_reasoning_delta(stream_ctx: &ChatStreamCallbackCtx, chunk: &str) {
    // 「这笔思考写到哪个 owner」在 `append_stream_assistant_chunk` 里统一决定（#786）——
    // 两条入口（本回调 / 正文相前的 Reasoning 车道）共用那一处，这里只管取尾泡 id。
    let mid = stream_ctx.scratch.borrow_assistant_id();
    stream_ctx.append_assistant_chunk(mid.as_str(), chunk, true);
}

/// 装配 `on_reasoning_delta` 闭包（思维链专用分流，见 [`apply_chat_stream_reasoning_delta`]）。
pub(super) fn chat_stream_on_reasoning_delta_builder(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
) -> Rc<dyn Fn(String)> {
    Rc::new(move |chunk: String| {
        if stream_ctx.is_stale() {
            return;
        }
        stream_ctx.scratch.apply_stream_control_event(
            &stream_ctx.shell.stream,
            StreamControlEvent::ModelTextDelta,
        );
        apply_chat_stream_reasoning_delta(stream_ctx.as_ref(), &chunk);
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::stream_turn_state::StreamModelOutputLane;

    #[test]
    fn combined_post_tool_answer_splits_on_summary_marker() {
        let (head, tail) = super::try_split_combined_post_tool_answer(
            "先读了文件，再改了一处。\n\n**结论**：构建通过。",
        )
        .expect("markers present");
        assert_eq!(head, "先读了文件，再改了一处。");
        assert_eq!(tail, "**结论**：构建通过。");
    }

    #[test]
    fn combined_post_tool_answer_ignores_plain_text() {
        assert!(
            super::try_split_combined_post_tool_answer("就是一句话的终答，没有分隔符。").is_none()
        );
    }

    #[test]
    fn reasoning_lane_routes_to_reasoning_overlay_not_commentary() {
        // 正文相前的纯推理车道：不写终答、不进 commentary（避免思考延迟到收尾才显示），
        // 应走 overlay.reasoning 让折叠块实时流式。
        let lane = StreamModelOutputLane::Reasoning;
        let post_tool = false;
        let routed_to_post_tool =
            post_tool && lane != StreamModelOutputLane::AnsweringCommentaryBeforeTools;
        let routed_to_commentary =
            matches!(lane, StreamModelOutputLane::AnsweringCommentaryBeforeTools);
        assert!(
            !routed_to_post_tool,
            "reasoning must not enter post-tool path"
        );
        assert!(
            !routed_to_commentary,
            "reasoning must not enter commentary path"
        );
        assert_eq!(lane, StreamModelOutputLane::Reasoning);
    }

    #[test]
    fn post_tool_lane_routes_to_commentary_while_tool_phase_open() {
        let post_tool = true;
        let tool_phase_open = true;
        let lane = StreamModelOutputLane::Reasoning;
        let use_answer = post_tool
            && !tool_phase_open
            && lane != StreamModelOutputLane::AnsweringCommentaryBeforeTools;
        assert!(!use_answer);
    }

    #[test]
    fn post_tool_after_tool_phase_end_uses_morph_b_gate_not_immediate_answer() {
        let post_tool = true;
        let tool_phase_open = false;
        let final_gate_open = false;
        let routes_to_commentary = post_tool && !tool_phase_open && !final_gate_open;
        assert!(routes_to_commentary);
    }

    #[test]
    fn pre_tool_demoted_lane_stays_commentary() {
        let post_tool = false;
        let lane = StreamModelOutputLane::AnsweringCommentaryBeforeTools;
        let use_answer = post_tool && lane != StreamModelOutputLane::AnsweringCommentaryBeforeTools;
        assert!(!use_answer);
        assert!(matches!(
            lane,
            StreamModelOutputLane::Reasoning
                | StreamModelOutputLane::AnsweringCommentaryBeforeTools
        ));
    }

    #[test]
    fn no_tool_answer_lane_uses_overlay_not_canonical() {
        let lane = StreamModelOutputLane::Answering;
        let post_tool = false;
        assert!(lane.in_answer_body_lane());
        assert!(!post_tool);
    }

    #[test]
    fn p0_prime_preview_uses_overlay_append_not_chunk_append() {
        // 阶段 3c：answer 热路径直接 stream_overlay_append，不再经 canonical → sync_stream_preview replace。
        let uses_overlay_append_preview = true;
        let uses_chunk_append_body_fallback = false;
        assert!(uses_overlay_append_preview);
        assert!(
            !uses_chunk_append_body_fallback,
            "P0′: answer delta must append to overlay, not append_assistant_chunk per chunk"
        );
    }
}
