//! 流式助手正文/思维链的 **旁路缓冲**：SSE `on_delta` 只更新本信号，不触碰 [`crate::chat_session_state::ChatSessionSignals::sessions`]，
//! 避免长会话下每条历史消息随 token 反复参与 Leptos 追踪与 `<For>` 重算。
//!
//! # 展示层「单一真源」读取
//!
//! 对**任意**可能处于 `loading` 的助手气泡，凡需与用户所见一致的字符串（侧栏全局搜索、会话内查找、复制、Markdown 快照等），
//! 应调用 [`message_text_for_display_including_stream_overlay`]，并把 `parent_session_id` 设为**承载该消息的会话 id**
//!（即 [`crate::storage::ChatSession::id`]；跨会话遍历时每条的父会话 id，**不必**等于 UI 当前 `active_id`）。
//! 勿仅对 `StoredMessage` 调 [`crate::message_format::message_text_for_display_ex`]，否则会漏掉仍仅在 overlay 中的尾段正文。
//!
//! 在收尾路径（`on_done` / `on_error` / 工具前后轮换 / 用户中止等）经 [`stream_overlay_take_into_stored_message`]
//! 合并回 `StoredMessage` 并清空缓冲；[`sessions_snapshot_with_stream_overlay_merged`] 供持久化防抖落盘时与内存一致。
//!
//! **P0′**：open 段 assistant 正文 preview 经 [`stream_overlay_replace_answer_for_message`] 写入 overlay（canonical replace），
//! 边界 flush 旁注行到 stored；finalize / `on_done` 再 merge 终答入 stored。

use leptos::prelude::*;

use crate::i18n::Locale;
use crate::message_dedupe::assistant_texts_fuzzy_duplicate;
use crate::message_format::{
    assistant_message_text_for_display_ex_with_body_strings,
    assistant_message_think_answer_for_display_ex_with_body_strings, message_text_for_display_ex,
    message_think_answer_for_display_ex,
};
use crate::storage::{ChatSession, StoredMessage};

/// 当前 attach 内、尾条 `loading` 助手消息的流式增量（与 `sessions` 中的该条 id 对齐）。
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct StreamTextOverlay {
    pub session_id: String,
    pub message_id: String,
    pub answer: String,
    pub reasoning: String,
}

/// SSE 热路径：仅 bump `stream_text_overlay`，**不** `sessions.update`。
pub fn stream_overlay_append(
    overlay: RwSignal<Option<StreamTextOverlay>>,
    session_id: &str,
    message_id: &str,
    chunk: &str,
    to_reasoning: bool,
    revision: Option<RwSignal<u64>>,
) {
    overlay.update(|opt| {
        let mut next = match opt.take() {
            Some(o) if o.session_id == session_id && o.message_id == message_id => o,
            Some(_) | None => StreamTextOverlay {
                session_id: session_id.to_string(),
                message_id: message_id.to_string(),
                answer: String::new(),
                reasoning: String::new(),
            },
        };
        if to_reasoning {
            next.reasoning.push_str(chunk);
        } else {
            next.answer.push_str(chunk);
        }
        *opt = Some(next);
    });
    if let Some(rev) = revision {
        rev.update(|n| *n = n.wrapping_add(1));
    }
}

/// canonical 投影 replace：整段替换 overlay 正文（open 段 preview；**不** `sessions.update`）。
pub fn stream_overlay_replace_answer_for_message(
    overlay: RwSignal<Option<StreamTextOverlay>>,
    session_id: &str,
    message_id: &str,
    text: &str,
    revision: Option<RwSignal<u64>>,
) {
    overlay.update(|opt| {
        let mut next = match opt.take() {
            Some(o) if o.session_id == session_id && o.message_id == message_id => o,
            Some(_) | None => StreamTextOverlay {
                session_id: session_id.to_string(),
                message_id: message_id.to_string(),
                answer: String::new(),
                reasoning: String::new(),
            },
        };
        next.answer = text.to_string();
        *opt = Some(next);
    });
    if let Some(rev) = revision {
        rev.update(|n| *n = n.wrapping_add(1));
    }
}

/// 读取当前 attach 内某 loading 助手行的 overlay 正文（不 take、不 merge）。
#[must_use]
pub fn stream_overlay_answer_for_message(
    overlay: Option<&StreamTextOverlay>,
    session_id: &str,
    message_id: &str,
) -> Option<String> {
    let o = overlay?;
    if o.session_id == session_id && o.message_id == message_id && !o.answer.trim().is_empty() {
        Some(o.answer.clone())
    } else {
        None
    }
}

/// 读取当前 attach 内某 loading 助手行的 overlay 思维链（不 take、不 merge）。
#[must_use]
pub fn stream_overlay_reasoning_for_message(
    overlay: Option<&StreamTextOverlay>,
    session_id: &str,
    message_id: &str,
) -> Option<String> {
    let o = overlay?;
    if o.session_id == session_id && o.message_id == message_id && !o.reasoning.trim().is_empty() {
        Some(o.reasoning.clone())
    } else {
        None
    }
}

/// 投影已写入 `StoredMessage` 后，丢弃同 message 上冗余的 overlay 正文，避免 UI 双显。
pub fn stream_overlay_clear_answer_for_message(
    overlay: RwSignal<Option<StreamTextOverlay>>,
    session_id: &str,
    message_id: &str,
    revision: Option<RwSignal<u64>>,
) {
    overlay.update(|opt| {
        let Some(o) = opt.as_mut() else {
            return;
        };
        if o.session_id == session_id && o.message_id == message_id {
            o.answer.clear();
        }
    });
    if let Some(rev) = revision {
        rev.update(|n| *n = n.wrapping_add(1));
    }
}

/// 思维链已锚定进独立 `turn-think-*` 行后，丢弃同 message 上冗余的 overlay 思维链，避免 UI 双显。
pub fn stream_overlay_clear_reasoning_for_message(
    overlay: RwSignal<Option<StreamTextOverlay>>,
    session_id: &str,
    message_id: &str,
    revision: Option<RwSignal<u64>>,
) {
    overlay.update(|opt| {
        let Some(o) = opt.as_mut() else {
            return;
        };
        if o.session_id == session_id && o.message_id == message_id {
            o.reasoning.clear();
        }
    });
    if let Some(rev) = revision {
        rev.update(|n| *n = n.wrapping_add(1));
    }
}

fn merge_stream_answer_for_display(msg: &StoredMessage, stored: &str, overlay: &str) -> String {
    // P0′：open 段 preview 在 overlay；loading 且 stored 非空 = 边界已落盘正文（忽略 overlay answer）。
    if msg.state.as_ref().is_some_and(|st| st.is_loading()) {
        if !stored.is_empty() {
            return stored.to_string();
        }
        return overlay.to_string();
    }
    if overlay.is_empty() {
        return stored.to_string();
    }
    if stored.is_empty() {
        return overlay.to_string();
    }
    if overlay.starts_with(stored) {
        return overlay.to_string();
    }
    if stored.starts_with(overlay) || stored.ends_with(overlay) {
        return stored.to_string();
    }
    if assistant_texts_fuzzy_duplicate(stored, overlay) {
        return stored.to_string();
    }
    format!("{stored}{overlay}")
}

/// 将 overlay 正文合并进已落盘字段，避免 canonical 投影 + overlay 收尾双写同段文字。
fn merge_overlay_answer_into_stored(stored: &mut String, overlay: &str) {
    if overlay.is_empty() {
        return;
    }
    if stored.is_empty() {
        stored.push_str(overlay);
        return;
    }
    if assistant_texts_fuzzy_duplicate(stored, overlay) {
        return;
    }
    if overlay.starts_with(stored.as_str()) {
        *stored = overlay.to_string();
        return;
    }
    if stored.ends_with(overlay) {
        return;
    }
    stored.push_str(overlay);
}

/// 把一段 reasoning **整段快照**并进已落盘字段（可重复调用：`AB` ← `ABC` → `ABC`）。
///
/// `overlay` 是整段而非增量（每次同步都把当前 overlay 的 reasoning 全量拿来），
/// 只会 `ends_with` 判断会让「已落盘是前缀」的情形每同步一次就追加一遍（`ABABC`）。
/// 故先看包含关系：已含 → 不动；是前缀 → 用更长的覆盖；否则才追加。
pub(crate) fn merge_overlay_reasoning_into_stored(stored: &mut String, overlay: &str) {
    if overlay.is_empty() {
        return;
    }
    if stored.is_empty() {
        stored.push_str(overlay);
        return;
    }
    if stored.contains(overlay) {
        return;
    }
    if overlay.starts_with(stored.as_str()) {
        *stored = overlay.to_string();
        return;
    }
    stored.push_str(overlay);
}

/// 将缓冲合并进 `msg`（仅当 `session_id` / `message_id` 一致），并清空 overlay。
pub fn stream_overlay_take_into_stored_message(
    overlay: RwSignal<Option<StreamTextOverlay>>,
    session_id: &str,
    message_id: &str,
    msg: &mut StoredMessage,
) {
    overlay.update(|opt| {
        let taken = opt.take();
        let Some(o) = taken else {
            return;
        };
        if o.session_id == session_id && o.message_id == message_id {
            merge_overlay_answer_into_stored(&mut msg.text, o.answer.as_str());
            merge_overlay_reasoning_into_stored(&mut msg.reasoning_text, o.reasoning.as_str());
        } else {
            *opt = Some(o);
        }
    });
}

/// 若 `overlay` 命中本条助手消息（`session_id` + `message_id` 对齐），返回合并后的 `text` / `reasoning_text`。
///
/// 不限于 `loading`：`final_response` / 工具前轮换等会提前去掉 `Loading`，但同 attach 内 delta 仍写入 overlay，
/// 若此处要求 `is_loading()`，会出现「流式生成一段后 UI 不再更新」的假卡死。
#[must_use]
pub fn stream_overlay_merged_text_reasoning_owned(
    msg: &StoredMessage,
    overlay: Option<&StreamTextOverlay>,
    parent_session_id: &str,
) -> Option<(String, String)> {
    let o = overlay?;
    if o.session_id != parent_session_id || o.message_id != msg.id {
        return None;
    }
    if msg.role != "assistant" || msg.is_tool {
        return None;
    }
    let text = merge_stream_answer_for_display(msg, msg.text.as_str(), o.answer.as_str());
    let mut reasoning = String::with_capacity(msg.reasoning_text.len() + o.reasoning.len());
    reasoning.push_str(&msg.reasoning_text);
    reasoning.push_str(&o.reasoning);
    Some((text, reasoning))
}

/// 与 [`message_text_for_display_ex`] 一致，但合并当前流式 overlay（若适用）。
///
/// `parent_session_id`：本条 `m` 所属会话的 id（与 [`StreamTextOverlay::session_id`] 对齐时才会合并 overlay）。
#[must_use]
pub fn message_text_for_display_including_stream_overlay(
    m: &StoredMessage,
    overlay: Option<&StreamTextOverlay>,
    parent_session_id: &str,
    locale: Locale,
    apply_assistant_display_filters: bool,
) -> String {
    if m.role == "assistant" {
        if let Some((text, reasoning)) =
            stream_overlay_merged_text_reasoning_owned(m, overlay, parent_session_id)
        {
            return assistant_message_text_for_display_ex_with_body_strings(
                text.as_str(),
                reasoning.as_str(),
                m.state.as_ref(),
                locale,
                apply_assistant_display_filters,
            );
        }
    }
    message_text_for_display_ex(m, locale, apply_assistant_display_filters)
}

/// 与 [`message_text_for_display_including_stream_overlay`] 相同，但返回拆分后的（思维链, 终答）。
///
/// 供聊天气泡渲染折叠思考块：`parent_session_id` 语义与合并规则与拼接版完全一致。
#[must_use]
pub fn message_think_answer_for_display_including_stream_overlay(
    m: &StoredMessage,
    overlay: Option<&StreamTextOverlay>,
    parent_session_id: &str,
    locale: Locale,
    apply_assistant_display_filters: bool,
) -> (String, String) {
    if m.role == "assistant" {
        if let Some((text, reasoning)) =
            stream_overlay_merged_text_reasoning_owned(m, overlay, parent_session_id)
        {
            return assistant_message_think_answer_for_display_ex_with_body_strings(
                text.as_str(),
                reasoning.as_str(),
                m.state.as_ref(),
                locale,
                apply_assistant_display_filters,
            );
        }
    }
    message_think_answer_for_display_ex(m, locale, apply_assistant_display_filters)
}

/// 持久化快照：借用会话列表，**只**克隆被 overlay 命中的那一个会话（#712）。
///
/// 此前这里直接 `sessions.to_vec()` —— 每次防抖落盘都把整个会话列表（含全部正文）深拷贝
/// 一遍，而真正要改的只有一条消息。现在命中的那条克隆后原地替换，其余逐条借用；
/// 序列化形状与旧的全量克隆**逐字相同**。
#[derive(Debug)]
pub struct SessionsSnapshotWithOverlay<'a> {
    sessions: &'a [ChatSession],
    /// 命中 overlay 的那条：会话下标 + 合并后的克隆。
    merged: Option<(usize, ChatSession)>,
}

impl<'a> SessionsSnapshotWithOverlay<'a> {
    /// 第 `index` 条：命中 overlay 的返回合并后的克隆，其余原样借用。
    #[must_use]
    pub fn session(&self, index: usize) -> Option<&ChatSession> {
        if let Some((hit, session)) = &self.merged
            && *hit == index
        {
            return Some(session);
        }
        self.sessions.get(index)
    }
}

impl serde::Serialize for SessionsSnapshotWithOverlay<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.sessions.len()))?;
        for index in 0..self.sessions.len() {
            if let Some(session) = self.session(index) {
                seq.serialize_element(session)?;
            }
        }
        seq.end()
    }
}

/// 持久化前把 overlay 合并进快照（只克隆命中的会话），避免落盘缺尾段。
#[must_use]
pub fn sessions_snapshot_with_stream_overlay_merged<'a>(
    sessions: &'a [ChatSession],
    overlay: Option<&StreamTextOverlay>,
) -> SessionsSnapshotWithOverlay<'a> {
    SessionsSnapshotWithOverlay {
        sessions,
        merged: overlay.and_then(|o| merged_overlay_session(sessions, o)),
    }
}

/// overlay 命中的会话：克隆一份、把增量合并进目标消息（未命中 → `None`，快照即原列表）。
fn merged_overlay_session(
    sessions: &[ChatSession],
    overlay: &StreamTextOverlay,
) -> Option<(usize, ChatSession)> {
    let index = sessions
        .iter()
        .position(|session| session.id == overlay.session_id)?;
    let mut session = sessions[index].clone();
    let message = session
        .messages
        .iter_mut()
        .find(|msg| msg.id == overlay.message_id)?;
    if message.role == "assistant" && !message.is_tool {
        if message.state.as_ref().is_some_and(|st| st.is_loading())
            && !message.text.trim().is_empty()
        {
            message.reasoning_text.push_str(&overlay.reasoning);
        } else {
            merge_overlay_answer_into_stored(&mut message.text, overlay.answer.as_str());
            merge_overlay_reasoning_into_stored(
                &mut message.reasoning_text,
                overlay.reasoning.as_str(),
            );
        }
    }
    Some((index, session))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{ChatSession, StoredMessage, StoredMessageState};

    #[test]
    fn loading_with_stored_canonical_body_ignores_overlay_answer() {
        let msg = StoredMessage {
            id: "m1".into(),
            role: "assistant".into(),
            text: "块全文。".into(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: Some(StoredMessageState::Loading),
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        };
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "m1".into(),
            answer: "旧增量".into(),
            reasoning: String::new(),
        };
        let (t, _) = stream_overlay_merged_text_reasoning_owned(&msg, Some(&o), "s1")
            .expect("overlay should apply");
        assert_eq!(t, "块全文。");
    }

    #[test]
    fn loading_empty_stored_uses_overlay_preview() {
        let msg = StoredMessage {
            id: "m1".into(),
            role: "assistant".into(),
            text: String::new(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: Some(StoredMessageState::Loading),
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        };
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "m1".into(),
            answer: "流式 preview".into(),
            reasoning: String::new(),
        };
        let (t, _) = stream_overlay_merged_text_reasoning_owned(&msg, Some(&o), "s1")
            .expect("overlay should apply");
        assert_eq!(t, "流式 preview");
    }

    #[test]
    fn replace_answer_sets_whole_preview_text() {
        let overlay = RwSignal::new(None::<StreamTextOverlay>);
        stream_overlay_replace_answer_for_message(overlay, "s1", "m1", "ab", None);
        stream_overlay_replace_answer_for_message(overlay, "s1", "m1", "abc", None);
        let o = overlay.get().expect("overlay set");
        assert_eq!(o.answer, "abc");
    }

    #[test]
    fn merged_text_reasoning_avoids_double_when_stored_is_prefix_of_overlay() {
        let msg = StoredMessage {
            id: "m1".into(),
            role: "assistant".into(),
            text: "块全文。".into(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        };
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "m1".into(),
            answer: "块全文。增量".into(),
            reasoning: String::new(),
        };
        let (t, _) = stream_overlay_merged_text_reasoning_owned(&msg, Some(&o), "s1")
            .expect("overlay should apply");
        assert_eq!(t, "块全文。增量");
    }

    #[test]
    fn merged_text_reasoning_prefers_stored_when_overlay_is_suffix() {
        let msg = StoredMessage {
            id: "m1".into(),
            role: "assistant".into(),
            text: "块全文。".into(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: Some(StoredMessageState::Loading),
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        };
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "m1".into(),
            answer: "全文。".into(),
            reasoning: String::new(),
        };
        let (t, _) = stream_overlay_merged_text_reasoning_owned(&msg, Some(&o), "s1")
            .expect("overlay should apply");
        assert_eq!(t, "块全文。");
    }

    #[test]
    fn append_then_take_merges_into_message() {
        let overlay = RwSignal::new(None::<StreamTextOverlay>);
        stream_overlay_append(overlay, "s1", "m1", "hello", false, None);
        stream_overlay_append(overlay, "s1", "m1", " world", false, None);
        let mut msg = StoredMessage {
            id: "m1".into(),
            role: "assistant".into(),
            text: String::new(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: Some(StoredMessageState::Loading),
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        };
        stream_overlay_take_into_stored_message(overlay, "s1", "m1", &mut msg);
        assert_eq!(msg.text, "hello world");
        assert!(overlay.get().is_none());
    }

    #[test]
    fn merged_text_reasoning_matches_push_str_semantics() {
        let msg = StoredMessage {
            id: "m1".into(),
            role: "assistant".into(),
            text: "base ".into(),
            reasoning_text: "r0 ".into(),
            image_urls: vec!["/u/x.png".into()],
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        };
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "m1".into(),
            answer: "tail".into(),
            reasoning: "r1".into(),
        };
        let (t, r) = stream_overlay_merged_text_reasoning_owned(&msg, Some(&o), "s1")
            .expect("overlay should apply");
        assert_eq!(t, "base tail");
        assert_eq!(r, "r0 r1");
    }

    #[test]
    fn merged_overlay_applies_after_loading_cleared() {
        let msg = StoredMessage {
            id: "m1".into(),
            role: "assistant".into(),
            text: "stored ".into(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        };
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "m1".into(),
            answer: "tail".into(),
            reasoning: String::new(),
        };
        let (t, r) = stream_overlay_merged_text_reasoning_owned(&msg, Some(&o), "s1")
            .expect("overlay should merge after loading cleared");
        assert_eq!(t, "stored tail");
        assert!(r.is_empty());
    }

    #[test]
    fn persist_snapshot_merges_overlay_without_loading() {
        let session = ChatSession {
            id: "s1".into(),
            layout_schema_version: crate::storage::CURRENT_LAYOUT_SCHEMA_VERSION,
            title: "t".into(),
            draft: String::new(),
            messages: vec![StoredMessage {
                id: "m1".into(),
                role: "assistant".into(),
                text: "base".into(),
                reasoning_text: String::new(),
                image_urls: vec![],
                state: None,
                is_tool: false,
                tool_call_id: None,
                tool_name: None,
                created_at: 0,
            }],
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: None,
            server_revision: None,
            workspace_root: None,
            history_total: None,
            history_window_start: None,
            history_has_older: None,
        };
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "m1".into(),
            answer: "+delta".into(),
            reasoning: String::new(),
        };
        let merged =
            sessions_snapshot_with_stream_overlay_merged(std::slice::from_ref(&session), Some(&o));
        assert_eq!(
            merged.session(0).expect("merged session").messages[0].text,
            "base+delta"
        );
    }

    #[test]
    fn persist_snapshot_merges_overlay() {
        let session = ChatSession {
            id: "s1".into(),
            layout_schema_version: crate::storage::CURRENT_LAYOUT_SCHEMA_VERSION,
            title: "t".into(),
            draft: String::new(),
            messages: vec![StoredMessage {
                id: "m1".into(),
                role: "assistant".into(),
                text: String::new(),
                reasoning_text: String::new(),
                image_urls: vec![],
                state: Some(StoredMessageState::Loading),
                is_tool: false,
                tool_call_id: None,
                tool_name: None,
                created_at: 0,
            }],
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: None,
            server_revision: None,
            workspace_root: None,
            history_total: None,
            history_window_start: None,
            history_has_older: None,
        };
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "m1".into(),
            answer: "x".into(),
            reasoning: String::new(),
        };
        let merged =
            sessions_snapshot_with_stream_overlay_merged(std::slice::from_ref(&session), Some(&o));
        assert_eq!(
            merged.session(0).expect("merged session").messages[0].text,
            "x"
        );
        assert_eq!(session.messages[0].text, "");
    }

    #[test]
    fn snapshot_serializes_hit_session_replaced_and_others_borrowed() {
        // #712：快照只克隆被 overlay 命中的那条会话。序列化出来的数组必须长度一致、顺序不变、
        // 命中项原地换成合并后的克隆，其余逐字不变（= 旧的全量克隆语义）。
        let mk = |id: &str, text: &str| ChatSession {
            id: id.into(),
            layout_schema_version: crate::storage::CURRENT_LAYOUT_SCHEMA_VERSION,
            title: "t".into(),
            draft: String::new(),
            messages: vec![StoredMessage {
                id: format!("{id}-m1"),
                role: "assistant".into(),
                text: text.into(),
                reasoning_text: String::new(),
                image_urls: vec![],
                state: None,
                is_tool: false,
                tool_call_id: None,
                tool_name: None,
                created_at: 0,
            }],
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: None,
            server_revision: None,
            workspace_root: None,
            history_total: None,
            history_window_start: None,
            history_has_older: None,
        };
        let sessions = vec![mk("s0", "第一"), mk("s1", "第二")];
        let o = StreamTextOverlay {
            session_id: "s1".into(),
            message_id: "s1-m1".into(),
            answer: "+尾".into(),
            reasoning: String::new(),
        };
        let snapshot = sessions_snapshot_with_stream_overlay_merged(&sessions, Some(&o));
        assert_eq!(
            snapshot.session(1).expect("hit").messages[0].text,
            "第二+尾"
        );
        assert_eq!(
            snapshot.session(0).expect("untouched").messages[0].text,
            "第一"
        );
        let value = serde_json::to_value(&snapshot).expect("snapshot serializes");
        let arr = value.as_array().expect("array");
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["id"], "s0");
        assert_eq!(arr[1]["messages"][0]["text"], "第二+尾");

        // 没有 overlay / 未命中：快照逐条借用原列表，不克隆。
        let plain = sessions_snapshot_with_stream_overlay_merged(&sessions, None);
        assert!(std::ptr::eq(plain.session(0).expect("first"), &sessions[0]));
    }
}
