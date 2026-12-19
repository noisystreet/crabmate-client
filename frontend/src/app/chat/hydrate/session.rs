//! `GET /conversation/messages` 与本地 [`crate::storage::ChatSession`] 对齐（水合）。
//!
//! 位于 **`app/chat/`**，与 [`super::super::wire_chat_session_lifecycle`] 顺序接线。
//!
//! ## Effect 订阅纪律
//!
//! - **只订阅** `session_hydrate_nonce` + `active_id`（及门闸 `AppBootstrapPhase::hydration_effects_enabled`）。
//! - **勿**订阅 `sessions` 或会被水合写回的信号，否则会在合并后再次触发并叠加重复行。
//! - 异步段经 [`conversation_hydration_cycle::run`]；同步段用 [`try_hydration_wire_snapshot`]。
//!
//! ## 尾部合并
//!
//! - v2 finalized projection 保持不可变；服务端 revision 包含新增 user 回合时，仅追加该回合起的 canonical 后缀。
//! - 有会话级 `layout` 时先把本页历史行映射成稳定 v2 行键
//!   （[`crate::layout_projection`]），对不齐则整页回落 legacy。
//! - 无 v2 投影（旧会话 / 冷启动）时**服务端快照权威**：保留已加载的更早前缀，只把与尾页重叠的本地段
//!   换成服务端快照，并丢弃已被结果卡代表的水合调用短卡（[`drop_superseded_tool_call_stubs`]）。

use crabmate_client_api::session_mode::is_known_mode;
use std::collections::HashSet;

#[path = "layout_glue.rs"]
mod layout_glue;

pub(crate) use layout_glue::TailMergeOutcome;
use layout_glue::{
    append_server_only_turns_to_v2_projection, project_layout_rows, scope_older_page_row_ids,
    window_prefix_len,
};

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::app_bootstrap_phase::AppBootstrapPhase;
use crate::app::chat::hydrate::conversation::{
    ConversationMessagesResponse, stored_messages_for_hydration_or_parse_failed,
};
use crate::app::session::ops::title_from_user_prompt;
use crate::app::shell::status::tasks_state::StatusTasksSignals;
use crate::app_prefs::status_bar_selected_agent_role_from_persisted;
use crate::chat_session_state::ChatSessionSignals;
use crate::domain::session::restore_reasoning_texts;
use crate::i18n::{self, Locale};
use crate::message_loading::messages_have_any_loading;
use crate::storage::{
    CURRENT_LAYOUT_SCHEMA_VERSION, ChatSession, LEGACY_LAYOUT_SCHEMA_VERSION, StoredMessage,
};

fn count_user_role_bubbles(messages: &[StoredMessage]) -> usize {
    messages.iter().filter(|m| m.role == "user").count()
}

fn conversation_server_id_if_hydratable_for_wire(s: &ChatSession) -> Option<String> {
    if messages_have_any_loading(&s.messages) {
        return None;
    }
    s.trimmed_server_conversation_id().map(str::to_string)
}

/// 将服务端快照合并进当前会话时的守卫结果（原 `merge_*` 各 `return false` 路径的显式命名）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionHydrationMergeOutcome {
    Applied,
    SkippedActiveSessionMismatch,
    SkippedLoadingPlaceholders,
    SkippedConversationIdMismatch,
    SkippedHydrateNonceMismatch,
    SkippedEmptyHydrateAgainstLocalMessages,
    SkippedHydratedUserRegression,
}

impl SessionHydrationMergeOutcome {
    #[must_use]
    pub(crate) const fn is_applied(self) -> bool {
        matches!(self, Self::Applied)
    }
}

/// 合并水合快照时的标识与会话状态（避免 `merge_*` 长参数列表）。
struct MergeHydrationIntoActiveSessionArgs<'a> {
    session: &'a mut ChatSession,
    aid: &'a str,
    cid: &'a str,
    hydrated: Vec<StoredMessage>,
    resp: &'a ConversationMessagesResponse,
    nonce_at_start: u64,
    current_nonce: u64,
    active_id: &'a str,
    selected_agent_role: RwSignal<Option<String>>,
    agent_role_user_override: RwSignal<bool>,
    selected_session_mode: RwSignal<String>,
    session_mode_user_override: RwSignal<bool>,
    default_agent_role_id: Option<&'a str>,
}

/// 尾页合并（[`merge_tail_page_into_session_messages`]）保留的本地前缀长度：
/// v2 projection 合并只追加服务端新回合（本地行一条都不替换 → `len`）；有窗口信息时保留
/// `window_start_index` 之前的本地行；无窗口信息时本地列表整体被服务端快照覆盖（`0`）。
fn local_overwrite_prefix_len(session: &ChatSession, resp: &ConversationMessagesResponse) -> usize {
    if session.has_v2_layout_projection() && session.has_v2_finalized_rows() {
        return session.messages.len();
    }
    window_prefix_len(session, resp)
}

/// 尾页合并会用服务端快照替换的本地尾部（见 [`local_overwrite_prefix_len`]）。
fn local_tail_within_hydration_overwrite_range<'a>(
    session: &'a ChatSession,
    resp: &ConversationMessagesResponse,
) -> &'a [StoredMessage] {
    &session.messages[local_overwrite_prefix_len(session, resp)..]
}

/// 内容对比类守卫（空快照 / user 回退）：user 回退比较限定在尾页覆盖范围内，
/// 否则分页长会话必然误判（本地全量 user 数 > 尾页 user 数）而永久跳过水合，
/// tiktoken 快照无法写回。返回 `Some(skip)` 时调用方应直接短路。
fn hydration_content_guard_outcome(
    session: &ChatSession,
    hydrated: &[StoredMessage],
    resp: &ConversationMessagesResponse,
) -> Option<SessionHydrationMergeOutcome> {
    if !session.messages.is_empty() && hydrated.is_empty() {
        return Some(SessionHydrationMergeOutcome::SkippedEmptyHydrateAgainstLocalMessages);
    }
    let local_users =
        count_user_role_bubbles(local_tail_within_hydration_overwrite_range(session, resp));
    let hydrated_users = count_user_role_bubbles(hydrated);
    if local_users > 0 && hydrated_users < local_users {
        return Some(SessionHydrationMergeOutcome::SkippedHydratedUserRegression);
    }
    None
}

/// 水合合并前的**有序守卫**：返回 `Err(skip)` 时调用方应直接返回对应 [`SessionHydrationMergeOutcome`]。
fn try_hydration_merge_precheck(
    args: &MergeHydrationIntoActiveSessionArgs<'_>,
) -> Result<(), SessionHydrationMergeOutcome> {
    if args.active_id != args.aid {
        return Err(SessionHydrationMergeOutcome::SkippedActiveSessionMismatch);
    }
    if messages_have_any_loading(&args.session.messages) {
        return Err(SessionHydrationMergeOutcome::SkippedLoadingPlaceholders);
    }
    if args.session.trimmed_server_conversation_id() != Some(args.cid) {
        return Err(SessionHydrationMergeOutcome::SkippedConversationIdMismatch);
    }
    if args.current_nonce != args.nonce_at_start {
        return Err(SessionHydrationMergeOutcome::SkippedHydrateNonceMismatch);
    }
    if let Some(out) = hydration_content_guard_outcome(args.session, &args.hydrated, args.resp) {
        return Err(out);
    }
    Ok(())
}

/// 将 `GET /conversation/messages` 结果合并进当前会话；[`SessionHydrationMergeOutcome::Applied`] 表示已写 `messages` / `server_revision` 等。
fn apply_history_meta_from_response(
    session: &mut ChatSession,
    resp: &ConversationMessagesResponse,
) {
    if resp.total_count > 0 || !resp.messages.is_empty() {
        session.history_total = Some(resp.total_count);
        session.history_window_start = Some(resp.window_start_index);
        session.history_has_older = Some(resp.has_older);
    }
}

/// 尾部水合：v2 projection 只追加服务端新回合；否则服务端快照权威——保留已加载的更早前缀，
/// 把与尾页重叠的本地段整体换成服务端快照（同 revision 重放亦幂等）。
pub(crate) fn merge_tail_page_into_session_messages(
    session: &ChatSession,
    hydrated: Vec<StoredMessage>,
    resp: &ConversationMessagesResponse,
) -> TailMergeOutcome {
    // 短卡先丢：水合快照里「调用短卡 + 结果卡」是同一个 `tool_call_id`，
    // 不先收编就会让 layout 段数与本地工具行数对不上，映射必然回落。
    let hydrated = drop_superseded_tool_call_stubs(hydrated);
    let (rows, layout_projected) = project_layout_rows(hydrated, resp);
    crate::layout_debug_counters::note_hydration_layout_projection(layout_projected);
    let messages = if session.has_v2_layout_projection() && session.has_v2_finalized_rows() {
        append_server_only_turns_to_v2_projection(session, resp, rows)
    } else {
        let keep = local_overwrite_prefix_len(session, resp);
        let mut out: Vec<StoredMessage> = session.messages[..keep].to_vec();
        out.extend(rows);
        out
    };
    TailMergeOutcome {
        messages,
        layout_projected,
    }
}

/// 水合调用短卡：`assistant` 只有 `tool_calls`（空正文）时由 [`crate::conversation_hydrate`]
/// 建出的占位卡，文案为「工具：name」/「Tool: name」/「工具调用」。
fn is_hydrate_tool_call_stub(m: &StoredMessage) -> bool {
    if !m.is_tool || !m.reasoning_text.trim().is_empty() {
        return false;
    }
    let t = m.text.trim();
    t.starts_with("工具：")
        || t.starts_with("Tool:")
        || t == "工具调用"
        || t.eq_ignore_ascii_case("tool call")
        || t.eq_ignore_ascii_case("tool calls")
}

fn trimmed_nonempty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|x| !x.is_empty())
}

/// 短卡是否已被某张结果卡代表：
/// - 双边都有 `tool_call_id`：仅 id 相等才算（避免同名另一次调用的 orphan 短卡被误丢）；
/// - 短卡无 id（旧快照）：仅当同名结果**唯一**时才收编——多张同名结果无法判定是哪一次调用，
///   宁可多留一张短卡，也不要吞掉另一次调用的占位。
fn tool_stub_superseded_by_result(stub: &StoredMessage, results: &[StoredMessage]) -> bool {
    if let Some(stub_id) = trimmed_nonempty(stub.tool_call_id.as_deref()) {
        return results
            .iter()
            .any(|m| trimmed_nonempty(m.tool_call_id.as_deref()) == Some(stub_id));
    }
    let Some(name) = trimmed_nonempty(stub.tool_name.as_deref()) else {
        return false;
    };
    let same_name = results
        .iter()
        .filter(|m| trimmed_nonempty(m.tool_name.as_deref()) == Some(name))
        .count();
    same_name == 1
}

/// 丢弃已被同一次调用的结果卡代表的调用短卡，避免「工具短卡 → 终答 → 工具结果」夹心。
///
/// 整页判定而非按位置：短卡与结果卡谁先到都不影响结论（水合快照里两者顺序不稳定）。
fn drop_superseded_tool_call_stubs(rows: Vec<StoredMessage>) -> Vec<StoredMessage> {
    let results: Vec<StoredMessage> = rows
        .iter()
        .filter(|m| m.is_tool && !is_hydrate_tool_call_stub(m))
        .cloned()
        .collect();
    if results.is_empty() {
        return rows;
    }
    rows.into_iter()
        .filter(|m| !(is_hydrate_tool_call_stub(m) && tool_stub_superseded_by_result(m, &results)))
        .collect()
}

/// 是否把服务端快照写回会话：空缓存或服务端 revision 不低于本地即合并。
///
/// 同 revision 也合并：v2 projection 的追加是 no-op，无 v2 投影时服务端快照替换亦幂等，
/// 因此不需要再为「保存竞态 + 重放」保留同 revision 止血守卫；内容真的没变时
/// [`apply_hydrated_tail_if_newer`] 不会重新赋值，所以也不会触发持久化。本地 revision 更新时仍跳过。
pub(crate) fn should_merge_hydrated_messages(
    session: &ChatSession,
    resp: &ConversationMessagesResponse,
) -> bool {
    session.messages.is_empty()
        || session
            .server_revision
            .is_none_or(|local_revision| local_revision <= resp.revision)
}

pub(crate) fn hydration_revision_after_response(
    local_revision: Option<u64>,
    response_revision: u64,
) -> u64 {
    local_revision.unwrap_or_default().max(response_revision)
}

/// 响应 revision 不低于本地时，才可把 `active_*` 元数据写回底栏（同 revision 重开仍同步）。
#[must_use]
pub(crate) fn hydration_response_meta_is_fresh(
    local_revision: Option<u64>,
    response_revision: u64,
) -> bool {
    response_revision >= local_revision.unwrap_or(0)
}

pub(crate) fn apply_hydrated_tail_if_newer(
    session: &mut ChatSession,
    hydrated: Vec<StoredMessage>,
    resp: &ConversationMessagesResponse,
) {
    if !should_merge_hydrated_messages(session, resp) {
        return;
    }
    let preserved_v2_projection =
        session.has_v2_layout_projection() && session.has_v2_finalized_rows();
    let outcome = merge_tail_page_into_session_messages(session, hydrated, resp);
    // 内容未变就不重新赋值：`sessions` 信号变化会触发一次去抖持久化，否则同 revision 的每次
    // 加载都会多发一次 `PUT /user-data/...`（内容相同、服务端幂等，但那是纯噪声）。
    if outcome.messages == session.messages {
        return;
    }
    session.messages = outcome.messages;
    // 映射成功且真的落了 v2 键才 stamp：只有版本字段、没有稳定行键的会话仍按 legacy 处理
    // （见 `ChatSession::has_v2_layout_projection` 的注释——空投影会让后续水合误判）。
    if outcome.layout_projected && session.has_v2_finalized_rows() {
        session.layout_schema_version = CURRENT_LAYOUT_SCHEMA_VERSION;
    } else if !preserved_v2_projection {
        apply_hydration_layout_schema(session);
    }
}

/// GET 还原的历史行没有稳定的 v2 projection key，因此整页换成服务端快照后仍标记 legacy：
/// 后续水合继续走「服务端快照权威」，直到本回合流式写入 v2 finalized 行再升级。
/// 流式活键不得 stamp 到持久化水合行。
fn apply_hydration_layout_schema(session: &mut ChatSession) {
    session.layout_schema_version = LEGACY_LAYOUT_SCHEMA_VERSION;
}

fn prepend_older_page_into_session(
    session: &mut ChatSession,
    hydrated: Vec<StoredMessage>,
    resp: &ConversationMessagesResponse,
) {
    // 更早页的行同样拿确定性 id（页内命名空间），否则每次翻页都整块换 id、
    // 同一页重复加载还会因 id 变而重复插入。
    let mut hydrated = hydrated;
    scope_older_page_row_ids(&mut hydrated, resp);
    let existing_ids: HashSet<_> = session.messages.iter().map(|m| m.id.as_str()).collect();
    let older: Vec<StoredMessage> = hydrated
        .into_iter()
        .filter(|m| !existing_ids.contains(m.id.as_str()))
        .collect();
    let mut combined = older;
    combined.append(&mut session.messages);
    session.messages = combined;
    apply_history_meta_from_response(session, resp);
}

/// 响应的 `active_agent_role` / `active_session_mode` 仅在用户未手动覆盖时写回底栏。
fn apply_persisted_session_meta(
    resp: &ConversationMessagesResponse,
    agent_role_user_override: RwSignal<bool>,
    session_mode_user_override: RwSignal<bool>,
    selected_agent_role: RwSignal<Option<String>>,
    selected_session_mode: RwSignal<String>,
    default_agent_role_id: Option<&str>,
) {
    if !agent_role_user_override.get_untracked()
        && let Some(role) = resp
            .active_agent_role
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
    {
        selected_agent_role.set(status_bar_selected_agent_role_from_persisted(
            Some(role),
            default_agent_role_id,
        ));
    }
    if !session_mode_user_override.get_untracked()
        && let Some(mode) = resp
            .active_session_mode
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
    {
        let m = mode.to_ascii_lowercase();
        if is_known_mode(&m) {
            selected_session_mode.set(m);
        }
    }
}

fn merge_hydration_into_active_session(
    args: MergeHydrationIntoActiveSessionArgs<'_>,
) -> SessionHydrationMergeOutcome {
    if let Err(out) = try_hydration_merge_precheck(&args) {
        return out;
    }
    let MergeHydrationIntoActiveSessionArgs {
        session,
        hydrated,
        resp,
        selected_agent_role,
        agent_role_user_override,
        selected_session_mode,
        session_mode_user_override,
        default_agent_role_id,
        ..
    } = args;
    apply_hydrated_tail_if_newer(session, hydrated, resp);
    apply_history_meta_from_response(session, resp);
    // 过期响应（revision 低于本地）仍可能通过 nonce 门闸；勿用其 role/mode 覆盖底栏。
    let apply_persisted_meta =
        hydration_response_meta_is_fresh(session.server_revision, resp.revision);
    session.server_revision = Some(hydration_revision_after_response(
        session.server_revision,
        resp.revision,
    ));
    if apply_persisted_meta {
        apply_persisted_session_meta(
            resp,
            agent_role_user_override,
            session_mode_user_override,
            selected_agent_role,
            selected_session_mode,
            default_agent_role_id,
        );
    }
    let user_count = session.messages.iter().filter(|m| m.role == "user").count();
    if user_count == 1 && i18n::is_default_session_title(&session.title) {
        if let Some(u) = session.messages.iter().find(|m| m.role == "user") {
            session.title = title_from_user_prompt(&u.text);
        }
    }
    SessionHydrationMergeOutcome::Applied
}

fn restore_reasoning_after_hydration(chat: &ChatSessionSignals, aid: &str, nonce_at_start: u64) {
    if chat.session_hydrate_nonce.get_untracked() != nonce_at_start {
        return;
    }
    let preserved = chat.reasoning_preserved.get_untracked();
    #[cfg(debug_assertions)]
    web_sys::console::log_1(
        &format!(
            "[hydration] restoring {} reasoning_text entries, aid={}",
            preserved.len(),
            aid
        )
        .into(),
    );
    if preserved.is_empty() {
        return;
    }
    let mut restored: Vec<(String, usize)> = Vec::new();
    chat.update_sessions_hydration(|list| {
        // 规则在 `crate::domain::session`（可 host 单测）；日志挪到闭包外 ——
        // 控制台副作用一旦留在闭包里，这条路径就又变回「只能靠 e2e 兜」。
        restored = restore_reasoning_texts(list, aid, &preserved);
    });
    #[cfg(debug_assertions)]
    for (mid, len) in &restored {
        web_sys::console::log_1(
            &format!("[hydration] restored reasoning_text len={len} for mid={mid}").into(),
        );
    }
    // release 下这份列表只为拿到上面的返回值而存在
    #[cfg(not(debug_assertions))]
    let _ = restored;
    chat.reasoning_preserved
        .update(|map| map.retain(|k, _| !preserved.contains_key(k)));
}

pub(in crate::app::chat) fn apply_saved_revision_if_same_conversation(
    chat: &ChatSessionSignals,
    cid: &str,
    revision: u64,
) {
    chat.session_sync.update(|st| {
        if st.conversation_id.as_deref().map(str::trim) == Some(cid) {
            st.apply_saved_revision(revision);
        }
    });
}

/// [`wire_session_hydration`] 的 Effect **同步段**解析结果：进入 `spawn_local` 后只读此快照与信号句柄，避免与响应式订阅交错。
pub(crate) struct HydrationWireSnapshot {
    aid: String,
    cid: String,
    nonce_at_start: u64,
    locale: Locale,
}

fn try_hydration_wire_snapshot(
    chat: ChatSessionSignals,
    locale: Locale,
) -> Option<HydrationWireSnapshot> {
    if chat.defers_conversation_hydration_untracked() {
        return None;
    }
    let aid = chat.active_id.get();
    if aid.is_empty() {
        return None;
    }
    let nonce_at_start = chat.session_hydrate_nonce.get();
    let cid = chat.sessions.with_untracked(|list| {
        list.iter()
            .find(|s| s.id == aid)
            .and_then(conversation_server_id_if_hydratable_for_wire)
    })?;
    Some(HydrationWireSnapshot {
        aid,
        cid,
        nonce_at_start,
        locale,
    })
}

/// 水合写回时所需的角色/模式信号与错误条（缩短 [`conversation_hydration_cycle::run`] 形参）。
#[derive(Clone)]
pub(crate) struct ConversationHydrationApplyCtx {
    chat: ChatSessionSignals,
    selected_agent_role: RwSignal<Option<String>>,
    agent_role_user_override: RwSignal<bool>,
    selected_session_mode: RwSignal<String>,
    session_mode_user_override: RwSignal<bool>,
    default_agent_role_id: Option<String>,
    status_err: RwSignal<Option<String>>,
}

fn set_conversation_hydration_failure(
    chat: ChatSessionSignals,
    status_err: RwSignal<Option<String>>,
    msg: String,
) {
    status_err.set(Some(msg.clone()));
    chat.conversation_hydration_err.set(Some(msg));
}

fn clear_conversation_hydration_failure(
    chat: ChatSessionSignals,
    status_err: RwSignal<Option<String>>,
) {
    status_err.set(None);
    chat.conversation_hydration_err.set(None);
}

/// 将 [`run_conversation_hydration_cycle`] 主体收拢为可单测对照的 FSM 式模块。
pub(crate) mod conversation_hydration_cycle {
    use leptos::prelude::*;

    use crate::api::fetch_conversation_messages;
    use crate::app::chat::hydrate::conversation::{
        ConversationMessagesResponse, stored_messages_for_hydration_or_parse_failed,
    };
    use crate::chat_session_state::{ChatSessionSignals, ConversationPromptTokenHydrate};
    use crate::i18n::Locale;

    use super::{
        ConversationHydrationApplyCtx, HydrationWireSnapshot, MergeHydrationIntoActiveSessionArgs,
        apply_saved_revision_if_same_conversation, clear_conversation_hydration_failure,
        merge_hydration_into_active_session, restore_reasoning_after_hydration,
        set_conversation_hydration_failure,
    };

    /// 自动水合拉取结果：成功清错误条；`CONVERSATION_NOT_FOUND` 软忽略；其余钉状态栏。
    fn take_hydrate_fetch_or_set_status_err(
        apply: &ConversationHydrationApplyCtx,
        locale: Locale,
        result: Result<ConversationMessagesResponse, String>,
    ) -> Option<ConversationMessagesResponse> {
        match result {
            Ok(r) => {
                clear_conversation_hydration_failure(apply.chat, apply.status_err);
                Some(r)
            }
            Err(e) => {
                // 过期或 mock 流假 id：保留本地时间线，勿钉状态栏（否则挡「就绪」）。
                if !crate::i18n::conversation_messages_err_is_not_found(&e) {
                    set_conversation_hydration_failure(
                        apply.chat,
                        apply.status_err,
                        crate::i18n::api_err_conversation_messages_fetch_failed(locale, &e),
                    );
                }
                None
            }
        }
    }

    pub(crate) async fn run(
        snap: HydrationWireSnapshot,
        chat: ChatSessionSignals,
        apply: ConversationHydrationApplyCtx,
    ) {
        let HydrationWireSnapshot {
            aid,
            cid,
            nonce_at_start,
            locale,
        } = snap;
        let Some(resp) = take_hydrate_fetch_or_set_status_err(
            &apply,
            locale,
            fetch_conversation_messages(
                &crate::api::connection_scope::active_holder(),
                &cid,
                crate::app::chat::hydrate::messages_page::ConversationMessagesFetchParams::tail_page(),
                locale,
            )
            .await,
        ) else {
            return;
        };

        if chat.session_hydrate_nonce.get_untracked() != nonce_at_start {
            return;
        }
        if chat.defers_conversation_hydration_untracked() {
            return;
        }

        let msgs = match stored_messages_for_hydration_or_parse_failed(&resp) {
            Ok(m) => m,
            Err(diag) => {
                set_conversation_hydration_failure(
                    apply.chat,
                    apply.status_err,
                    crate::i18n::api_err_conversation_messages_parse_failed(
                        locale,
                        diag.raw_count,
                        diag.revision,
                        diag.conversation_id.as_str(),
                        &diag.sample_roles,
                    ),
                );
                return;
            }
        };

        let mut applied_hydration = false;
        chat.update_sessions_hydration(|list| {
            let active = chat.active_id.get_untracked();
            let cur_nonce = chat.session_hydrate_nonce.get_untracked();
            if chat.defers_conversation_hydration_untracked() {
                return;
            }
            let Some(s) = list.iter_mut().find(|x| x.id == aid) else {
                return;
            };
            let merge_outcome =
                merge_hydration_into_active_session(MergeHydrationIntoActiveSessionArgs {
                    session: s,
                    aid: &aid,
                    cid: cid.as_str(),
                    hydrated: msgs,
                    resp: &resp,
                    nonce_at_start,
                    current_nonce: cur_nonce,
                    active_id: &active,
                    selected_agent_role: apply.selected_agent_role,
                    agent_role_user_override: apply.agent_role_user_override,
                    selected_session_mode: apply.selected_session_mode,
                    session_mode_user_override: apply.session_mode_user_override,
                    default_agent_role_id: apply.default_agent_role_id.as_deref(),
                });
            applied_hydration |= merge_outcome.is_applied();
        });

        if !applied_hydration {
            return;
        }
        if chat.session_hydrate_nonce.get_untracked() != nonce_at_start {
            return;
        }

        if let Some(snap) = resp.tiktoken_prompt_tokens.clone() {
            crate::app::chat::hydrate::prompt_tokens_apply::apply_conversation_prompt_tokens_from_sse(
                chat,
                cid.as_str(),
                snap,
            );
        } else {
            chat.conversation_prompt_tokens
                .set(Some(ConversationPromptTokenHydrate {
                    conversation_id: cid.clone(),
                    tiktoken: None,
                }));
        }

        restore_reasoning_after_hydration(&chat, &aid, nonce_at_start);
        apply_saved_revision_if_same_conversation(&chat, cid.as_str(), resp.revision);
        // 水合是收尾点（#762 I6）：整段重建那一帧不留到下一个通道回调。
        chat.flush_transcript_frame_or_arm();
    }
}

async fn run_conversation_hydration_cycle(
    snap: HydrationWireSnapshot,
    chat: ChatSessionSignals,
    apply: ConversationHydrationApplyCtx,
) {
    let _stream_lane = chat.stream_lane_overlay_phase_untracked();
    conversation_hydration_cycle::run(snap, chat, apply).await;
}

fn clear_conversation_prompt_tokens_if_no_server_conversation(chat: ChatSessionSignals) {
    let aid = chat.active_id.get_untracked();
    if aid.is_empty() {
        chat.conversation_prompt_tokens.set(None);
        return;
    }
    let Some(sess) = chat
        .sessions
        .with_untracked(|list| list.iter().find(|s| s.id == aid).cloned())
    else {
        chat.conversation_prompt_tokens.set(None);
        return;
    };
    if messages_have_any_loading(&sess.messages) {
        return;
    }
    if sess.trimmed_server_conversation_id().is_none() {
        chat.conversation_prompt_tokens.set(None);
    }
}

/// 滚动到顶附近时由 UI 按钮拉取更早一页（须已绑定 `server_conversation_id` 且 `history_has_older`）。
pub(crate) fn try_load_older_messages_for_active_session(
    chat: ChatSessionSignals,
    locale: Locale,
    scroll_shell: super::super::scroll::shell::ChatScrollShellSignals,
    status_err: RwSignal<Option<String>>,
) {
    if chat.history_loading_older.get_untracked() {
        return;
    }
    let Some(snap) = try_hydration_wire_snapshot(chat, locale) else {
        return;
    };
    let Some(window_start) = chat.sessions.with_untracked(|list| {
        list.iter()
            .find(|s| s.id == snap.aid)
            .and_then(|s| s.history_window_start)
    }) else {
        return;
    };
    let has_older = chat.sessions.with_untracked(|list| {
        list.iter()
            .find(|s| s.id == snap.aid)
            .is_some_and(|s| s.history_has_older_flag())
    });
    if !has_older {
        return;
    }
    chat.history_loading_older.set(true);
    let prepend_snap = scroll_shell.capture_prepend_snapshot();
    let chat2 = chat;
    spawn_local(async move {
        let resp = match crate::api::fetch_conversation_messages(
            &crate::api::connection_scope::active_holder(),
            &snap.cid,
            crate::app::chat::hydrate::messages_page::ConversationMessagesFetchParams::older_before(
                window_start,
            ),
            snap.locale,
        )
        .await
        {
            Ok(r) => {
                clear_conversation_hydration_failure(chat2, status_err);
                r
            }
            Err(e) => {
                status_err.set(Some(i18n::api_err_conversation_messages_fetch_failed(
                    snap.locale,
                    &e,
                )));
                chat2
                    .conversation_hydration_err
                    .set(status_err.get_untracked());
                chat2.history_loading_older.set(false);
                return;
            }
        };
        if chat2.session_hydrate_nonce.get_untracked() != snap.nonce_at_start {
            chat2.history_loading_older.set(false);
            return;
        }
        let msgs = match stored_messages_for_hydration_or_parse_failed(&resp) {
            Ok(m) => m,
            Err(diag) => {
                let msg = i18n::api_err_conversation_messages_parse_failed(
                    snap.locale,
                    diag.raw_count,
                    diag.revision,
                    diag.conversation_id.as_str(),
                    &diag.sample_roles,
                );
                status_err.set(Some(msg.clone()));
                chat2.conversation_hydration_err.set(Some(msg));
                chat2.history_loading_older.set(false);
                return;
            }
        };
        chat2.update_sessions_hydration(|list| {
            let Some(s) = list.iter_mut().find(|x| x.id == snap.aid) else {
                return;
            };
            if s.trimmed_server_conversation_id() != Some(snap.cid.as_str()) {
                return;
            }
            prepend_older_page_into_session(s, msgs, &resp);
        });
        scroll_shell.compensate_after_prepend(prepend_snap);
        chat2.history_loading_older.set(false);
    });
}

/// 递增水合触发计数（会话列表就绪、流式收尾等），驱动下方 Effect 拉取 `GET /conversation/messages`。
pub(crate) fn bump_session_hydrate_nonce(chat: ChatSessionSignals) {
    chat.session_hydrate_nonce
        .update(|n| *n = n.wrapping_add(1));
}

/// `wire_session_hydration` 入参（避免超长形参列表）。
#[derive(Clone, Copy)]
pub struct WireSessionHydrationArgs {
    pub initialized: RwSignal<bool>,
    pub web_ui_config_loaded: RwSignal<bool>,
    pub chat: ChatSessionSignals,
    pub locale: RwSignal<Locale>,
    pub selected_agent_role: RwSignal<Option<String>>,
    pub agent_role_user_override: RwSignal<bool>,
    pub selected_session_mode: RwSignal<String>,
    pub session_mode_user_override: RwSignal<bool>,
    pub status_tasks: StatusTasksSignals,
    /// 水合 / 拉取更早消息失败时写入状态栏错误条。
    pub status_err: RwSignal<Option<String>>,
}

/// 订阅 `session_hydrate_nonce` 与 `active_id`：拉取服务端快照并写回当前会话（含 tiktoken 用量）。
///
/// **勿**订阅 `sessions`：水合写回会更新消息列表，若再触发本 Effect 会在每轮生成新 `h_*` id 并重复追加工具行。
///
/// 门闸与 [`crate::app::app_bootstrap_phase::AppBootstrapPhase::hydration_effects_enabled`] 一致（`initialized` + `web_ui_config_loaded`）。
pub fn wire_session_hydration(args: WireSessionHydrationArgs) {
    let WireSessionHydrationArgs {
        initialized,
        web_ui_config_loaded,
        chat,
        locale,
        selected_agent_role,
        agent_role_user_override,
        selected_session_mode,
        session_mode_user_override,
        status_tasks,
        status_err,
    } = args;
    Effect::new({
        let chat = chat;
        let locale_sig = locale;
        let selected_agent_role = selected_agent_role;
        let agent_role_user_override = agent_role_user_override;
        let selected_session_mode = selected_session_mode;
        let session_mode_user_override = session_mode_user_override;
        let status_tasks = status_tasks;
        move |_| {
            if !AppBootstrapPhase::derive(initialized.get(), web_ui_config_loaded.get())
                .hydration_effects_enabled()
            {
                return;
            }
            let _ = chat.active_id.get();
            let _ = chat.session_hydrate_nonce.get();
            let loc = locale_sig.get_untracked();
            let default_agent_role_id = status_tasks
                .status_data
                .get_untracked()
                .and_then(|d| d.default_agent_role_id.clone());
            let Some(snap) = try_hydration_wire_snapshot(chat, loc) else {
                clear_conversation_prompt_tokens_if_no_server_conversation(chat);
                return;
            };
            spawn_local(run_conversation_hydration_cycle(
                snap,
                chat,
                ConversationHydrationApplyCtx {
                    chat,
                    selected_agent_role,
                    agent_role_user_override,
                    selected_session_mode,
                    session_mode_user_override,
                    default_agent_role_id,
                    status_err,
                },
            ));
        }
    });
}

#[cfg(test)]
#[path = "merge_tail_page_order_tests.rs"]
mod merge_tail_page_order_tests;

#[cfg(test)]
#[path = "conversation_server_id_for_hydrate_tests.rs"]
mod conversation_server_id_for_hydrate_tests;
