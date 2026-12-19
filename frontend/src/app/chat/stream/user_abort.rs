//! 用户主动中止进行中的 **`/chat/stream`**：将 **`AbortController`**、
//! [`TurnLifecycle`](crate::app::turn_lifecycle) 与会话内 **assistant / 工具** 的 **`Loading`** 占位收口到 **[`apply_user_abort_of_inflight_stream`]**，
//! 避免接线层散落「只清信号、不改消息」的隐式分裂。
//!
//! **与其它收尾路径的关系**（与 [`crate::chat_session_state::make_chat_stream_busy_memos`] 同源）：
//! - **正常结束**：工具时间线占位通常已由 SSE（如 `tool_result`）消化；`on_done` 再 [`ShellReleased`](crate::app::turn_lifecycle::TurnLifecycleEvent::ShellReleased) 并清 abort 槽。
//! - **用户中止**：本模块 [`apply_user_abort_of_inflight_stream`] 同时 **`POST /chat/stream/{job_id}/cancel`**（停服务端回合）、收口助手/工具 **`Loading`** 行并 dispatch lifecycle 收尾。
//! - **SSE/HTTP 错误**：`on_error` 对会话 `messages` 的写回应经 `callbacks::error_session::apply_stream_error_on_messages`（助手尾泡 + **`Loading`** 工具行），不能只清 lifecycle，否则时间线卡与谓词长期不一致。
//!
//! 会话目标与 SSE 写入一致：使用 [`crate::chat_session_state::ChatSessionSignals::effective_stream_message_session_id`]。

use crate::app::turn_lifecycle::turn_lifecycle_stream_turn_busy;
use crate::chat_session_state::MAX_ABORTED_TURN_ANCHORS;
use crate::chat_session_state::{ChatSessionSignals, session_has_loading_tool_message};
use crate::domain::session::{
    finalize_user_abort_in_session, last_loading_assistant_id, stop_loading_tool_rows_if_any,
    stop_superseded_assistant_loading_rows, superseded_loading_assistant_ids,
};
use crate::domain::transcript_fold::AbortedTurnAnchor;
use crate::i18n::Locale;
use crate::storage::{ChatSession, StoredMessage};
use crate::stream_text_overlay::{StreamTextOverlay, stream_overlay_take_into_stored_message};
use leptos::prelude::{GetUntracked, RwSignal, Update, WithUntracked};

use super::super::composer::stream::{
    abort_in_flight_stream, mark_user_cancelled, spawn_post_chat_stream_cancel,
};
use super::super::handles::ComposerStreamShell;

/// 新一轮 `/chat/stream` 已排队且已 `push` 新尾条 `loading` 助手时，将**同会话内**其它仍处 `loading` 的助手占位收口为「已中断」，
/// 避免上一轮被 `abort` 后迟到回调与 [`crate::chat_session_state::ChatSessionSignals::stream_attach_generation_untracked`] 门闩叠加留下僵尸尾泡。
pub(crate) fn finalize_superseded_assistant_loading_rows_except(
    chat: ChatSessionSignals,
    session_id: &str,
    keep_asst_id: &str,
    loc: Locale,
) {
    chat.update_sessions_composer(|list| {
        // overlay 是信号（副作用），只能在这一层 flush；顺序上必须在前 ——
        // 域层按 `text` 判断「已有内容」，反了就会把已经流出来的正文换成「已终止」。
        for mid in superseded_loading_assistant_ids(list, session_id, keep_asst_id) {
            flush_stream_overlay_for_message(list, session_id, &mid, chat.stream_text_overlay);
        }
        let _ = stop_superseded_assistant_loading_rows(list, session_id, keep_asst_id, loc);
    });
}

/// 把流式旁路缓冲 flush 进指定的那条消息。
///
/// 这是本模块唯一保留的「就地改消息」动作：`stream_text_overlay` 是信号，而
/// [`crate::domain::session`] 不允许接触信号 —— 规则与副作用因此分在两处，由调用点定序。
fn flush_stream_overlay_for_message(
    list: &mut [ChatSession],
    session_id: &str,
    message_id: &str,
    overlay: RwSignal<Option<StreamTextOverlay>>,
) {
    let Some(s) = list.iter_mut().find(|s| s.id == session_id) else {
        return;
    };
    let Some(m) = s.messages.iter_mut().find(|m| m.id == message_id) else {
        return;
    };
    stream_overlay_take_into_stored_message(overlay, session_id, message_id, m);
}

/// 单轮流式 UI 是否仍视为「在途」；与 [`crate::chat_session_state::make_chat_stream_busy_memos`] 的 **`stream_turn_busy_ui`** 同源（`get_untracked`）。
#[must_use]
pub(crate) fn stream_ui_inflight_untracked(
    chat: ChatSessionSignals,
    shell: &ComposerStreamShell,
) -> bool {
    let _ = chat;
    turn_lifecycle_stream_turn_busy(
        shell.stream.turn_lifecycle.get_untracked(),
        shell
            .stream
            .abort_cell
            .lock()
            .expect("流控制 Mutex 未中毒")
            .is_some(),
    )
}

/// 尚无 `x-stream-job-id` 时不要 abort SSE，否则永远拿不到 `job_id`、无法 POST cancel。
#[cfg(test)]
#[must_use]
pub(crate) fn should_defer_sse_abort_until_job_id(job_id: Option<u64>) -> bool {
    job_id.is_none()
}

/// 用户从 Web 主列点击「停止」时的**唯一**收口（`cancel_stream` 闭包仅调用此处）。
///
/// 1. 若 [`stream_ui_inflight_untracked`] 为真：置取消标志；已有 `job_id` 则 POST cancel 并 abort SSE。
///    尚无 `job_id` 则**保持** fetch，等响应头 `on_stream_job_id` 再 cancel+abort。
///    然后收口助手/工具 `Loading`，dispatch lifecycle 收尾。
/// 2. 否则若仍有僵尸工具 `Loading`（流已结束未配对 `tool_result`、或重启后残留）：仅收口工具占位，返回 `true`。
/// 3. 皆无则返回 `false`。
///
/// 「整轮在途」谓词与 **`stream_turn_busy_ui`** 一致。
#[must_use]
pub(crate) fn apply_user_abort_of_inflight_stream(
    chat: ChatSessionSignals,
    shell: &ComposerStreamShell,
    loc: Locale,
) -> bool {
    if stream_ui_inflight_untracked(chat, shell) {
        mark_user_cancelled(shell);
        if let Some(jid) = chat
            .stream_bound_resume_handles_untracked()
            .and_then(|(_, jid)| jid)
        {
            spawn_post_chat_stream_cancel(jid, loc);
            abort_in_flight_stream(shell);
        }
        let sid = chat.effective_stream_message_session_id();
        // 锚点在收口**之前**取：`finalize_*` 会把 `Loading` 清掉，之后就认不出这一轮的尾行了。
        let anchor_id = chat
            .sessions
            .with_untracked(|list| aborted_turn_anchor_id(list, &sid));
        finalize_loading_placeholders_after_user_abort_on_session(chat, &sid, loc);
        if let Some(anchor_id) = anchor_id {
            record_aborted_turn_anchor(
                chat,
                AbortedTurnAnchor {
                    session_id: sid.clone(),
                    anchor_id,
                },
            );
        }
        let attach_gen = chat.stream_attach_generation_untracked();
        shell.stream.dispatch_turn_lifecycle(
            crate::app::chat::turn_lifecycle::TurnLifecycleEvent::UserAbortRequested {
                attach_generation: attach_gen,
            },
        );
        shell.stream.apply_release_turn_and_stream_run(attach_gen);
        crate::mobile_stream_keepalive::on_stream_attach_finished();
        return true;
    }
    if !session_has_loading_tool_message(chat) {
        return false;
    }
    let sid = chat.effective_stream_message_session_id();
    let mut stopped = false;
    chat.update_sessions_composer(|list| {
        // 用户主动点「停止」：即使用户文案「已终止」，勿标成重启语义的 OrphanRestored（见域层函数注释）。
        stopped = stop_loading_tool_rows_if_any(list, &sid, loc);
    });
    stopped
}

/// 这一轮的**锚点行**（#705）：最后一条仍 `Loading` 的助手尾泡，没有则退回该会话最后一条消息。
///
/// 必须在收口**之前**调用：`finalize_*` 把 `Loading` 清掉后就认不出这一轮的尾行了。
/// 它只是 `domain::transcript_fold::aborted_turn_region` 的查找键，不是判断本身 ——
/// 「哪些段属于这一轮」由纯规则算（见该函数文档）。
fn aborted_turn_anchor_id(list: &[ChatSession], session_id: &str) -> Option<String> {
    last_loading_assistant_id(list, session_id).or_else(|| {
        list.iter()
            .find(|s| s.id == session_id)
            .and_then(|s| s.messages.last().map(|m| m.id.clone()))
    })
}

/// 记一条「这一轮被用户中断」的锚点（#705）。
///
/// **追加、不覆盖**：同会话再中断一轮时，上一轮的「已中断」不能被抹掉 —— 那正是把事实换成
/// 布尔会踩的第 3 个坑。只按 [`MAX_ABORTED_TURN_ANCHORS`] 截断最旧的；同一锚点连点不重复记。
fn record_aborted_turn_anchor(chat: ChatSessionSignals, anchor: AbortedTurnAnchor) {
    chat.aborted_turn_anchors.update(|list| {
        if list.last() == Some(&anchor) {
            return;
        }
        list.push(anchor);
        let overflow = list.len().saturating_sub(MAX_ABORTED_TURN_ANCHORS);
        if overflow > 0 {
            list.drain(..overflow);
        }
    });
}

fn finalize_loading_placeholders_after_user_abort_on_session(
    chat: ChatSessionSignals,
    session_id: &str,
    loc: Locale,
) {
    chat.update_sessions_composer(|list| {
        // flush 在前：域层按 `text` 判断「已有内容」，顺序反了就会把已流出的正文换成「已终止」。
        if let Some(mid) = last_loading_assistant_id(list, session_id) {
            flush_stream_overlay_for_message(list, session_id, &mid, chat.stream_text_overlay);
        }
        let _ = finalize_user_abort_in_session(list, session_id, loc);
    });
    chat.clear_stream_text_overlay();
}

/// 将仍处 `Loading` 的工具时间线占位收口为「已终止」展示（与用户点击停止的文案/语义对齐）。
///
/// **调用方**：流式错误路径由 `callbacks::error_session::apply_stream_error_on_messages`
/// 在写回尾助手错误时**一并**调用本函数（用户中止路径走
/// [`crate::domain::session::finalize_user_abort_in_session`]）。
/// 若只 dispatch lifecycle 收尾而不改消息，
/// `Loading` 工具泡仍会使 [`crate::chat_session_state::session_has_loading_tool_message`] 长期为真，状态栏/停止按钮语义卡住。
pub(crate) fn finalize_loading_tool_placeholders_to_stopped(
    messages: &mut [StoredMessage],
    loc: Locale,
) {
    crate::message_loading::finalize_loading_tool_placeholders(
        messages,
        loc,
        crate::message_loading::ToolLoadingFinalizeKind::UserStopped,
    );
}

#[cfg(test)]
mod tests {
    use super::{aborted_turn_anchor_id, should_defer_sse_abort_until_job_id};
    use crate::i18n::Locale;
    use crate::storage::{ChatSession, StoredMessage, StoredMessageState};

    fn loading_tool(text: &str) -> StoredMessage {
        StoredMessage {
            id: "t1".to_string(),
            role: "system".to_string(),
            text: text.to_string(),
            reasoning_text: "tool: x\nstatus: running".to_string(),
            image_urls: vec![],
            state: Some(StoredMessageState::Loading),
            is_tool: true,
            tool_call_id: None,
            tool_name: Some("git".to_string()),
            created_at: 0,
        }
    }

    #[test]
    fn orphan_stale_finalize_marks_interrupted() {
        use crate::message_loading::{ToolLoadingFinalizeKind, finalize_loading_tool_placeholders};
        let mut msgs = vec![loading_tool("工具：http_fetch")];
        finalize_loading_tool_placeholders(
            &mut msgs,
            Locale::ZhHans,
            ToolLoadingFinalizeKind::OrphanStreamEnded,
        );
        assert!(!msgs[0].state.as_ref().is_some_and(|s| s.is_loading()));
        assert!(msgs[0].reasoning_text.contains("interrupted (stale)"));
        assert!(msgs[0].text.contains("已中断"));
    }

    #[test]
    fn defers_sse_abort_until_stream_job_id_header() {
        assert!(should_defer_sse_abort_until_job_id(None));
        assert!(!should_defer_sse_abort_until_job_id(Some(1)));
    }

    fn message(id: &str, role: &str) -> StoredMessage {
        StoredMessage {
            id: id.to_string(),
            role: role.to_string(),
            text: String::new(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        }
    }

    fn session(id: &str, messages: Vec<StoredMessage>) -> ChatSession {
        ChatSession {
            id: id.to_string(),
            layout_schema_version: crate::storage::CURRENT_LAYOUT_SCHEMA_VERSION,
            title: String::new(),
            draft: String::new(),
            messages,
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: None,
            server_revision: None,
            workspace_root: None,
            history_total: None,
            history_window_start: None,
            history_has_older: None,
        }
    }

    /// 锚点取**最后一条 `Loading` 助手尾泡**——不是会话最后一条（那可能是工具行，
    /// 取错会让 `aborted_turn_region` 的右端落进某个过程段里）。
    #[test]
    fn aborted_turn_anchor_prefers_the_loading_assistant_tail() {
        let mut tail = message("a-tail", "assistant");
        tail.state = Some(StoredMessageState::Loading);
        let mut tool = loading_tool("工具：http_fetch");
        tool.id = "t-loading".to_string();
        let list = vec![session("s1", vec![message("u1", "user"), tail, tool])];
        assert_eq!(
            aborted_turn_anchor_id(&list, "s1").as_deref(),
            Some("a-tail")
        );
    }

    /// 没有 `Loading` 助手时退回该会话最后一条消息；会话不存在时返回 `None`（不跨会话兜底）。
    #[test]
    fn aborted_turn_anchor_falls_back_to_the_last_message() {
        let list = vec![session(
            "s1",
            vec![message("u1", "user"), message("a1", "assistant")],
        )];
        assert_eq!(aborted_turn_anchor_id(&list, "s1").as_deref(), Some("a1"));
        assert_eq!(aborted_turn_anchor_id(&list, "gone"), None);
    }
}
