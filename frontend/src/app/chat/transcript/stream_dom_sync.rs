//! TUI 会话 DOM 同步执行域：把 [`TuiSyncPlan`] 应用到 transcript DOM，
//! 并提供每 token 合帧的同步 Effect 调度（组件只负责挂载与事件）。

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use leptos_dom::helpers::request_animation_frame;
use wasm_bindgen::JsCast;

use super::super::find::highlight::{
    FindRestoreScope, apply_chat_find_highlights, find_restore_scope,
    reapply_chat_find_highlight_on_wrap,
};
use super::super::handles::ChatFindOverlaySignals;
use super::super::hydrate::workspace_image::{
    revoke_workspace_image_blobs, schedule_workspace_image_hydrate,
};
use super::super::scroll::follow::follow_after_content_paint;
use super::super::scroll::shell::ChatScrollShellSignals;
use super::super::user_message_edit::{UserMessageEdit, mount_user_message_editor};
use super::body_dom::{apply_incremental_tail, find_answer_body, reconcile_answer_hidden};
use super::find_reveal::scroll_to_pending_find_hit;
use super::fold_sync::{apply_fold_ops, find_turn_wrap};
use super::line_markdown::TuiBodyPatch;
use super::transcript_sync::{
    LiveBodyPlan, PlanTuiSyncArgs, TuiMountState, TuiSyncPlan, TurnActionsPlan, plan_tui_sync,
};
use crate::app::session::search::normalize_search_query;
use crate::chat_session_state::ChatSessionSignals;
use crate::domain::transcript_fold::AbortedTurnAnchor;
use crate::i18n::Locale;
use crate::sse_dispatch::ToolJobState;
use crate::storage::ChatSession;
use crate::stream_text_overlay::StreamTextOverlay;
use crabmate_tool_card::{DetailSegment, split_detail_segments};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

struct PlanActiveSessionArgs<'a> {
    sessions: &'a [ChatSession],
    active_id: &'a str,
    /// 上一帧挂载状态（按值传入：调用方已从信号克隆，缓存可直接移出，避免再克隆一份）。
    prev: Option<TuiMountState>,
    overlay: Option<&'a StreamTextOverlay>,
    locale: Locale,
    apply_filters: bool,
    markdown_render: bool,
    show_turn_context_inject: bool,
    tool_chunks: &'a HashMap<String, String>,
    tool_jobs: &'a HashMap<String, ToolJobState>,
    tool_file_paths: &'a HashMap<String, String>,
    open_file_enabled: bool,
    think_open: &'a HashSet<String>,
    /// 用户手动展开过的过程段（`FoldRun::key` 集合）。
    fold_expanded: &'a HashSet<String>,
    /// 用户主动中断过的那些轮的定位戳（#705；空 = 没有中断事实）。
    aborted_anchors: &'a [AbortedTurnAnchor],
}

fn plan_for_active_session(args: PlanActiveSessionArgs<'_>) -> TuiSyncPlan {
    let PlanActiveSessionArgs {
        sessions,
        active_id,
        prev,
        overlay,
        locale,
        apply_filters,
        markdown_render,
        show_turn_context_inject,
        tool_chunks,
        tool_jobs,
        tool_file_paths,
        open_file_enabled,
        think_open,
        fold_expanded,
        aborted_anchors,
    } = args;
    match sessions.iter().find(|session| session.id == active_id) {
        None => plan_tui_sync(PlanTuiSyncArgs {
            prev,
            messages: &[],
            session_id: active_id,
            overlay: None,
            locale,
            apply_assistant_display_filters: apply_filters,
            markdown_render,
            show_turn_context_inject,
            tool_chunks,
            tool_jobs,
            tool_file_paths,
            open_file_enabled,
            think_open,
            fold_expanded,
            aborted_anchors,
        }),
        Some(session) => plan_tui_sync(PlanTuiSyncArgs {
            prev,
            messages: &session.messages,
            session_id: &session.id,
            overlay,
            locale,
            apply_assistant_display_filters: apply_filters,
            markdown_render,
            show_turn_context_inject,
            tool_chunks,
            tool_jobs,
            tool_file_paths,
            open_file_enabled,
            think_open,
            fold_expanded,
            aborted_anchors,
        }),
    }
}

fn detail_has_diff_segment(text: &str) -> bool {
    split_detail_segments(text)
        .into_iter()
        .any(|seg| matches!(seg, DetailSegment::Diff(_)))
}

fn apply_tool_row_patch(
    body: &web_sys::HtmlElement,
    status: &str,
    status_label: &str,
    one_line: &str,
    detail: Option<&str>,
) -> bool {
    let Some(status_el) = body
        .query_selector(".chat-tui-tool-status")
        .ok()
        .flatten()
        .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return false;
    };
    let Some(one_el) = body
        .query_selector(".chat-tui-tool-one-line")
        .ok()
        .flatten()
        .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return false;
    };
    status_el.set_text_content(Some(status));
    let _ = status_el.set_attribute("aria-label", status_label);
    let _ = status_el.set_attribute("title", status_label);
    one_el.set_text_content(Some(one_line));
    match detail {
        Some(text) => {
            // 含 diff 段的详情要逐行 `<span>` 着色；此处是纯文本写入，会把结构化段抹回原文，
            // 故直接要求上层整段重建（写盘工具的 diff 在结果落地后才出现，不会每帧触发）。
            if detail_has_diff_segment(text) {
                return false;
            }
            let Some(pre) = body
                .query_selector(".chat-tui-tool-detail-body")
                .ok()
                .flatten()
                .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
            else {
                // 需要 details 但 DOM 仍是无详情结构 → 交由全量重建
                return false;
            };
            pre.set_text_content(Some(text));
        }
        None => {
            if body
                .query_selector(".chat-tui-tool-details")
                .ok()
                .flatten()
                .is_some()
            {
                // DOM 仍有 details、计划已无 → 结构变化，重建
                return false;
            }
        }
    }
    true
}

fn apply_body_patch(
    wrap: &web_sys::HtmlElement,
    patch: TuiBodyPatch,
    markdown_render: bool,
) -> bool {
    match patch {
        TuiBodyPatch::ReplaceAll { chunks } => {
            // 思考段独立成段：先同步思考段（出现/消失/open 翻转），再整段替换正文段。
            if !super::thinking_block::update_think_section(wrap, chunks.think.as_ref()) {
                return false;
            }
            let Some(body) = find_answer_body(wrap) else {
                return false;
            };
            let answer_html = chunks.answer_to_inner_html();
            // 内容相同时跳过整段重建（finalize 时正文与流式末帧一致），避免 WebKit 闪烁。
            if body.inner_html() != answer_html {
                revoke_workspace_image_blobs(&body);
                body.set_inner_html(&answer_html);
            }
            reconcile_answer_hidden(wrap, answer_html.trim().is_empty());
            true
        }
        TuiBodyPatch::Incremental {
            append_closed,
            open_plain,
        } => {
            if append_closed.is_empty() && open_plain.is_none() {
                // 无正文增量：维持正文段现状（含 hidden 状态）。
                return true;
            }
            let Some(body) = find_answer_body(wrap) else {
                return false;
            };
            let applied = apply_incremental_tail(
                &body,
                &append_closed,
                open_plain.as_deref(),
                markdown_render,
            );
            if applied {
                // 增量路径正文只增不减：有增量即非空，解除隐藏（避免逐帧序列化 innerHTML）。
                reconcile_answer_hidden(wrap, false);
            }
            applied
        }
        TuiBodyPatch::ThinkBody {
            think_append_closed,
            think_open_plain,
            append_closed,
            open_plain,
        } => apply_think_body_patch(
            wrap,
            think_append_closed,
            think_open_plain,
            append_closed,
            open_plain,
            markdown_render,
        ),
        TuiBodyPatch::ToolRow {
            status,
            status_label,
            one_line,
            detail,
        } => {
            let Some(body) = find_answer_body(wrap) else {
                return false;
            };
            apply_tool_row_patch(&body, &status, &status_label, &one_line, detail.as_deref())
        }
    }
}

/// 思考正文增量：先应用思考尾部（追加冻结块 + 换活跃尾块），再按需应用终答尾部。
///
/// 独立成函数以控制 [`apply_body_patch`] 的圈复杂度（lizard CCN ≤ 10）。
fn apply_think_body_patch(
    wrap: &web_sys::HtmlElement,
    think_append_closed: Vec<Arc<String>>,
    think_open_plain: Option<String>,
    append_closed: Vec<Arc<String>>,
    open_plain: Option<String>,
    markdown_render: bool,
) -> bool {
    // 只追加思考段的新冻结块 + 换活跃尾块（open/summary 稳定，不重渲整个 details）。
    let Some(think_body) = wrap
        .query_selector(".chat-tui-body--think .chat-tui-think-body")
        .ok()
        .flatten()
        .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        // DOM 尚无思考段（结构已变）→ 交由全量重建
        return false;
    };
    if !super::thinking_block::apply_think_body_tail(
        &think_body,
        &think_append_closed,
        think_open_plain.as_deref(),
        markdown_render,
    ) {
        return false;
    }
    let Some(body) = find_answer_body(wrap) else {
        return false;
    };
    if append_closed.is_empty() && open_plain.is_none() {
        // 纯思考流式：正文尚未开始，维持隐藏状态（若有）。
        return true;
    }
    let applied = apply_incremental_tail(
        &body,
        &append_closed,
        open_plain.as_deref(),
        markdown_render,
    );
    if applied {
        // 同 Incremental：有正文增量即非空，解除隐藏。
        reconcile_answer_hidden(wrap, false);
    }
    applied
}

fn apply_actions_html(transcript: &web_sys::HtmlElement, message_id: &str, html: &str) -> bool {
    let Some(wrap) = find_turn_wrap(transcript, message_id) else {
        return false;
    };
    if let Some(existing) = wrap.query_selector(".chat-tui-turn-actions").ok().flatten() {
        existing.remove();
    }
    if html.is_empty() {
        return true;
    }
    wrap.insert_adjacent_html("beforeend", html).is_ok()
}

fn apply_tui_promote_and_appends(transcript: &web_sys::HtmlElement, plan: &TuiSyncPlan) -> bool {
    if let Some(promote_id) = &plan.promote_id
        && let Some(wrap) = find_turn_wrap(transcript, promote_id)
        && let Ok(sections) = wrap.query_selector_all("section.chat-tui-turn")
    {
        // 思考段 + 正文段同属一个 wrap，需一并摘掉 live/loading 标记。
        for i in 0..sections.length() {
            let Some(node) = sections.get(i) else {
                continue;
            };
            let Ok(section) = node.dyn_into::<web_sys::Element>() else {
                continue;
            };
            let _ = section.remove_attribute("data-tui-live");
            let _ = section.class_list().remove_1("chat-tui-turn--live");
            let _ = section.class_list().remove_1("is-loading");
        }
    }

    if plan.append_sections.is_empty() {
        return true;
    }
    if let Some(empty) = transcript.query_selector(".chat-tui-empty").ok().flatten() {
        empty.remove();
    }
    for section_html in &plan.append_sections {
        if transcript
            .insert_adjacent_html("beforeend", section_html)
            .is_err()
        {
            return false;
        }
    }
    true
}

fn apply_tui_body_and_action_patches(
    transcript: &web_sys::HtmlElement,
    live: Option<LiveBodyPlan>,
    refresh_bodies: Vec<LiveBodyPlan>,
    refresh_actions: Vec<TurnActionsPlan>,
) -> bool {
    if let Some(live) = live {
        let Some(wrap) = find_turn_wrap(transcript, &live.message_id) else {
            return false;
        };
        if !apply_body_patch(&wrap, live.patch, live.markdown_render) {
            return false;
        }
    }

    for refresh in refresh_bodies {
        let Some(wrap) = find_turn_wrap(transcript, &refresh.message_id) else {
            return false;
        };
        if !apply_body_patch(&wrap, refresh.patch, refresh.markdown_render) {
            return false;
        }
    }

    for actions in refresh_actions {
        if !apply_actions_html(transcript, &actions.message_id, &actions.html) {
            return false;
        }
    }
    true
}

/// plan 是否会写入可能携带工作区图 / `/uploads/` 附图的新 DOM（需要 hydrate 扫描）。
///
/// 流式每 token 的纯文本增量（活跃块 / 思考尾块更新）与工具行文案不含新 img；全量重建、
/// 新回合追加、body 重建（ReplaceAll）、携带新闭合块的增量以及思考块**新冻结的块**
/// （markdown 渲染下可含工作区图）需要扫描。
fn plan_touches_images(plan: &TuiSyncPlan) -> bool {
    if plan.full_html.is_some()
        || !plan.append_sections.is_empty()
        || !plan.refresh_bodies.is_empty()
    {
        return true;
    }
    let Some(live) = plan.live.as_ref() else {
        return false;
    };
    match &live.patch {
        TuiBodyPatch::ReplaceAll { .. } => true,
        // 新闭合块由 markdown 渲染（可能含 img）；活跃块未闭合不成图
        TuiBodyPatch::Incremental { append_closed, .. } => !append_closed.is_empty(),
        // 思考块新冻结的块可能带图（markdown 渲染出的 <img>），要重新扫描；
        // 活跃尾块是行内文本（`stream_inline_safe_html` 不出图），不必扫。
        TuiBodyPatch::ThinkBody {
            think_append_closed,
            append_closed,
            ..
        } => !append_closed.is_empty() || !think_append_closed.is_empty(),
        // 工具行只 set_text_content，绝不引入 img
        TuiBodyPatch::ToolRow { .. } => false,
    }
}

/// 应用计划：patch 按所有权移出（`take` / `mem::take`），避免每帧把思维链正文、
/// 闭合块列表等整份克隆一遍。
fn apply_tui_sync_plan(transcript: &web_sys::HtmlElement, plan: &mut TuiSyncPlan) -> bool {
    if let Some(html) = plan.full_html.take() {
        revoke_workspace_image_blobs(transcript);
        transcript.set_inner_html(&html);
        schedule_workspace_image_hydrate(transcript);
        return true;
    }
    if !apply_tui_promote_and_appends(transcript, plan) {
        return false;
    }
    // 折叠：必须在 promote / append 之后（成员 wrap 此时已在 DOM 里）、body patch 之前。
    if !apply_fold_ops(transcript, &plan.fold_ops) {
        return false;
    }
    // 图片判定要在移出 patch 之前完成。
    let touches_images = plan_touches_images(plan);
    let live = plan.live.take();
    let refresh_bodies = std::mem::take(&mut plan.refresh_bodies);
    let refresh_actions = std::mem::take(&mut plan.refresh_actions);
    if !apply_tui_body_and_action_patches(transcript, live, refresh_bodies, refresh_actions) {
        return false;
    }
    if touches_images {
        schedule_workspace_image_hydrate(transcript);
    }
    true
}

fn find_restore_scope_from_plan(plan: &TuiSyncPlan) -> FindRestoreScope {
    find_restore_scope(
        plan.full_html.is_some()
            || !plan.append_sections.is_empty()
            || plan.promote_id.is_some()
            || !plan.refresh_bodies.is_empty(),
        plan.live.is_some(),
    )
}

fn apply_or_rebuild_tui_mount(
    el: &web_sys::HtmlElement,
    mut plan: TuiSyncPlan,
    mount_state: RwSignal<Option<TuiMountState>>,
    rebuild: impl FnOnce() -> TuiSyncPlan,
) -> FindRestoreScope {
    let scope = find_restore_scope_from_plan(&plan);
    if apply_tui_sync_plan(el, &mut plan) {
        mount_state.set(Some(plan.next));
        return scope;
    }
    let mut forced = rebuild();
    if apply_tui_sync_plan(el, &mut forced) {
        mount_state.set(Some(forced.next));
        return FindRestoreScope::Full;
    }
    web_sys::console::warn_1(
        &"chat-tui: forced rebuild failed; keeping previous mount_state".into(),
    );
    FindRestoreScope::None
}

struct TuiStreamDisplayOpts {
    locale: Locale,
    apply_filters: bool,
    markdown_render: bool,
    show_turn_context_inject: bool,
    /// 宽屏判定（窄屏 / 移动远端无 IDE 布局，不注入「打开此文件」按钮）。
    open_file_enabled: bool,
}

/// 本帧的「手动展开 + 中断」视图状态：三个值都来自信号、只读，打包传以免形参超 clippy 上限。
///
/// - `think_open` / `fold_expanded`：用户手动展开的思维链块与过程段（#691 的 sticky）；
/// - `aborted_anchors`：用户主动中断过的那些轮的定位戳（#705，空 = 没有中断事实）。
struct TranscriptViewState<'a> {
    think_open: &'a HashSet<String>,
    fold_expanded: &'a HashSet<String>,
    aborted_anchors: &'a [AbortedTurnAnchor],
}

/// 兜底整段重建时交给 planner 的「上一帧状态」：**只带折叠段戳**。
///
/// 空 `session_id` 保证 `must_full_rebuild` 为真（真的走整段重建），而带上 `folded` 是
/// 为了让 live 期间的整段重建沿用上一帧的折叠态 —— 否则一次 apply 失败（或结构对不上）
/// 就会把已折好的过程段全部展开（见 `transcript_sync::frozen_fold_sets`）。
fn folded_only_prev(mount_state: RwSignal<Option<TuiMountState>>) -> Option<TuiMountState> {
    mount_state.get_untracked().map(|s| TuiMountState {
        folded: s.folded,
        ..TuiMountState::default()
    })
}

fn sync_chat_tui_stream_dom(
    chat: ChatSessionSignals,
    display: TuiStreamDisplayOpts,
    transcript_ref: NodeRef<leptos::html::Div>,
    mount_state: RwSignal<Option<TuiMountState>>,
    scroll_shell: ChatScrollShellSignals,
    view: &TranscriptViewState<'_>,
) -> (FindRestoreScope, Option<String>) {
    let active_id = chat.active_id.get();
    let prev = mount_state.get_untracked();
    chat.sessions.with(|sessions| {
        chat.stream_text_overlay.with(|overlay| {
            chat.tool_output_chunks.with(|tool_chunks| {
                chat.tool_job_states.with(|tool_jobs| {
                    chat.tool_file_paths.with(|tool_file_paths| {
                        // 嵌套 with 零拷贝借用：避免每 token 把整份 overlay（含累计正文/思维链）
                        // 与各工具 HashMap `.get()` 深克隆出来（O(累计文本)）。
                        //
                        // 约束：此借用块内只能**读**这些信号并把副作用限制在 DOM/滚动上；
                        // 若未来有代码在同一信号上 `update()`（会重入），必须先把数据拷出借用块。
                        let overlay = overlay.as_ref();
                        let live_id = overlay.map(|o| o.message_id.clone());
                        // plan 在 with 内先算：即使 transcript DOM 暂缺，Effect 也先建立对这些信号的
                        // 依赖，之后再取节点；DOM 容器在组件挂载时即存在，节点缺失仅是很窄的窗口。
                        let plan = plan_for_active_session(PlanActiveSessionArgs {
                            sessions,
                            active_id: &active_id,
                            prev,
                            overlay,
                            locale: display.locale,
                            apply_filters: display.apply_filters,
                            markdown_render: display.markdown_render,
                            show_turn_context_inject: display.show_turn_context_inject,
                            tool_chunks,
                            tool_jobs,
                            tool_file_paths,
                            open_file_enabled: display.open_file_enabled,
                            think_open: view.think_open,
                            fold_expanded: view.fold_expanded,
                            aborted_anchors: view.aborted_anchors,
                        });
                        let Some(node) = transcript_ref.get() else {
                            return (FindRestoreScope::None, live_id);
                        };
                        let Some(el) = node.dyn_ref::<web_sys::HtmlElement>() else {
                            return (FindRestoreScope::None, live_id);
                        };
                        let scope = apply_or_rebuild_tui_mount(el, plan, mount_state, || {
                            plan_for_active_session(PlanActiveSessionArgs {
                                sessions,
                                active_id: &active_id,
                                prev: folded_only_prev(mount_state),
                                overlay,
                                locale: display.locale,
                                apply_filters: display.apply_filters,
                                markdown_render: display.markdown_render,
                                show_turn_context_inject: display.show_turn_context_inject,
                                tool_chunks,
                                tool_jobs,
                                tool_file_paths,
                                open_file_enabled: display.open_file_enabled,
                                think_open: view.think_open,
                                fold_expanded: view.fold_expanded,
                                aborted_anchors: view.aborted_anchors,
                            })
                        });
                        follow_after_content_paint(scroll_shell);
                        (scope, live_id)
                    })
                })
            })
        })
    })
}

pub(super) fn transcript_html_el(
    transcript_ref: NodeRef<leptos::html::Div>,
) -> Option<web_sys::HtmlElement> {
    transcript_ref
        .get()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
}

pub(super) struct FindOverlaySnapshot {
    pub(super) query: String,
    match_ids: Vec<String>,
    pub(super) current_id: Option<String>,
    pub(super) open: bool,
}

pub(super) fn find_overlay_snapshot_tracked(find: ChatFindOverlaySignals) -> FindOverlaySnapshot {
    let match_ids = find.match_ids.get();
    let current_id = match_ids.get(find.cursor.get()).cloned();
    FindOverlaySnapshot {
        query: normalize_search_query(&find.query.get()),
        match_ids,
        current_id,
        open: find.panel_open.get(),
    }
}

fn find_overlay_snapshot_untracked(find: ChatFindOverlaySignals) -> FindOverlaySnapshot {
    let match_ids = find.match_ids.get_untracked();
    let current_id = match_ids.get(find.cursor.get_untracked()).cloned();
    FindOverlaySnapshot {
        query: normalize_search_query(&find.query.get_untracked()),
        match_ids,
        current_id,
        open: find.panel_open.get_untracked(),
    }
}

pub(super) fn apply_find_snapshot(el: &web_sys::HtmlElement, snap: &FindOverlaySnapshot) {
    if snap.open {
        apply_chat_find_highlights(
            el,
            snap.query.as_str(),
            &snap.match_ids,
            snap.current_id.as_deref(),
        );
    } else {
        apply_chat_find_highlights(el, "", &[], None);
    }
}

fn restore_overlays_after_tui_sync(
    transcript_ref: NodeRef<leptos::html::Div>,
    scope: FindRestoreScope,
    live_id: Option<&str>,
    editing: RwSignal<Option<UserMessageEdit>>,
    locale: Locale,
    find: ChatFindOverlaySignals,
) {
    let Some(el) = transcript_html_el(transcript_ref) else {
        return;
    };
    let snap = find_overlay_snapshot_untracked(find);
    match scope {
        FindRestoreScope::None => {}
        FindRestoreScope::LiveWrap => {
            if snap.open
                && let Some(id) = live_id
            {
                reapply_chat_find_highlight_on_wrap(
                    &el,
                    id,
                    snap.query.as_str(),
                    &snap.match_ids,
                    snap.current_id.as_deref(),
                );
            }
        }
        FindRestoreScope::Full => {
            mount_user_message_editor(&el, editing.get_untracked().as_ref(), locale);
            apply_find_snapshot(&el, &snap);
        }
    }
}

/// 主同步 Effect 的信号与句柄集合（打包传参以守 fn-param 上限）。
#[derive(Clone)]
pub(super) struct TuiStreamSyncSignals {
    pub(super) chat: ChatSessionSignals,
    pub(super) locale: RwSignal<Locale>,
    pub(super) apply_assistant_display_filters: RwSignal<bool>,
    pub(super) markdown_render: RwSignal<bool>,
    pub(super) show_turn_context_inject: RwSignal<bool>,
    pub(super) ide_narrow: RwSignal<bool>,
    pub(super) think_manually_open: RwSignal<HashSet<String>>,
    /// 用户手动展开过的过程段（`FoldRun::key` 集合；`plan_folds` 的 `expanded`）。
    pub(super) fold_manually_open: RwSignal<HashSet<String>>,
    /// 用户主动中断过的那些轮的定位戳（#705；`ChatSessionSignals::aborted_turn_anchors` 的句柄）。
    pub(super) aborted_turn_anchors: RwSignal<Vec<AbortedTurnAnchor>>,
    pub(super) transcript_ref: NodeRef<leptos::html::Div>,
    pub(super) mount_state: RwSignal<Option<TuiMountState>>,
    pub(super) scroll_shell: ChatScrollShellSignals,
    pub(super) editing_user_message: RwSignal<Option<UserMessageEdit>>,
    pub(super) find: ChatFindOverlaySignals,
    /// 已请求展开的查找命中（#704）：这一帧 `fold_ops` 落地后要补滚的那条命中消息 id。
    pub(super) pending_find_scroll: StoredValue<Option<String>>,
}

/// 执行一次 transcript DOM 同步 + overlay 恢复（rAF 合帧回调与失焦自愈共用）。
fn run_tui_stream_dom_sync_once(s: &TuiStreamSyncSignals) {
    let loc = s.locale.get_untracked();
    let opts = TuiStreamDisplayOpts {
        locale: loc,
        apply_filters: s.apply_assistant_display_filters.get_untracked(),
        markdown_render: s.markdown_render.get_untracked(),
        show_turn_context_inject: s.show_turn_context_inject.get_untracked(),
        open_file_enabled: !s.ide_narrow.get_untracked()
            && !crate::mobile_remote::mobile_remote_client(),
    };
    // untracked 快照：toggle 时 DOM 已原生生效，无需因此重渲染；仅在 body 重建时读取。
    let think_open = s.think_manually_open.get_untracked();
    // 折叠段同理：点击时只记集合，真正的 DOM 变更由下一次同步的差量 op 完成。
    let fold_expanded = s.fold_manually_open.get_untracked();
    let aborted_anchors = s.aborted_turn_anchors.get_untracked();
    let view = TranscriptViewState {
        think_open: &think_open,
        fold_expanded: &fold_expanded,
        aborted_anchors: aborted_anchors.as_slice(),
    };
    let (scope, live_id) = sync_chat_tui_stream_dom(
        s.chat,
        opts,
        s.transcript_ref,
        s.mount_state,
        s.scroll_shell,
        &view,
    );
    restore_overlays_after_tui_sync(
        s.transcript_ref,
        scope,
        live_id.as_deref(),
        s.editing_user_message,
        loc,
        s.find,
    );
    // 查找跳进折叠段（#704）：展开请求由查找 Effect 发出，这里在 `fold_ops` 落地后补滚。
    scroll_to_pending_find_hit(s);
}

/// 主同步 Effect：tracked 读建立依赖，同帧多次触发合并到一次 rAF 内做 DOM 同步。
/// 独立函数以隔离闭包复杂度（lizard CCN≤10），并保持组件函数轻量。
pub(super) fn wire_tui_stream_sync_effect(s: TuiStreamSyncSignals) {
    // 每 token 合帧：同帧多次触发只在 rAF 回调中执行最后一次 DOM 同步，
    // 避免每个 SSE token 各跑一次全量 plan + DOM patch + 贴底。
    let sync_scheduled = StoredValue::new(false);
    // 调度代次号：失焦自愈 Timeout 只复位自己所属的代，避免误复位新代标志。
    let sync_generation = StoredValue::new(0u32);
    Effect::new(move |_| {
        // tracked 读建立依赖；值在 rAF 回调中 untracked 重读，保证用同帧最新状态。
        let _ = s.chat.stream_overlay_revision.get();
        let _ = s.locale.get();
        let _ = s.apply_assistant_display_filters.get();
        let _ = s.markdown_render.get();
        let _ = s.show_turn_context_inject.get();
        // 折叠段集合变化（点摘要展开 / 折回）也必须触发一次同步：它不改 messages，
        // 只改 `fold_ops`，不在这里建立依赖的话点击就只改 DOM、与 mount_state 脱节。
        let _ = s.fold_manually_open.get();
        // 中断锚点同理（#705）：它不改 messages，但纯思考段的收尾词要靠它从「完成」变「已取消」。
        let _ = s.aborted_turn_anchors.get();
        // 宽屏才注入「打开此文件」；窄屏 / 移动远端无 IDE 布局。tracked 读取（有意）：
        // resize 跨阈值时按钮即时出现/消失，无需等下一个 token。
        let _ = s.ide_narrow.get();
        // rAF 合帧前必须显式 tracked 读全量依赖：sync_chat_tui_stream_dom 内部对这些信号的
        // 读取已随 DOM 同步移入 rAF 回调（非响应式上下文），若不在此建立依赖，
        // sessions / overlay / tool_* 更新将不再触发同步（transcript 停留在旧内容）。
        let _ = s.chat.active_id.get();
        s.chat.sessions.with(|_| ());
        s.chat.stream_text_overlay.with(|_| ());
        s.chat.tool_output_chunks.with(|_| ());
        s.chat.tool_job_states.with(|_| ());
        s.chat.tool_file_paths.with(|_| ());
        let _ = s.transcript_ref.get();
        if sync_scheduled.get_value() {
            return;
        }
        sync_scheduled.set_value(true);
        sync_generation.update_value(|g| {
            *g = g.wrapping_add(1);
        });
        let generation = sync_generation.get_value();
        // 失焦自愈：Tauri/WebKitGTK 失焦时 rAF 停摆，去重标志卡 true、合帧回调滞留，
        // 气泡会长期不更新（E2E raf-stall-repro）；setTimeout 失焦仍会触发，到期若
        // rAF 尚未执行则复位标志并直接兜底同步（与 scroll_follow 自愈同型）。
        // 携带代次号：本代已被 rAF 结束且又开启新调度时，旧自愈到期不得干扰新代。
        let s_heal = s.clone();
        Timeout::new(200, move || {
            if sync_generation.get_value() == generation && sync_scheduled.get_value() {
                sync_scheduled.set_value(false);
                run_tui_stream_dom_sync_once(&s_heal);
            }
        })
        .forget();
        let s_frame = s.clone();
        request_animation_frame(move || {
            sync_scheduled.set_value(false);
            run_tui_stream_dom_sync_once(&s_frame);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::super::line_markdown::TuiBodyChunks;
    use super::super::transcript_sync::LiveBodyPlan;
    use super::*;
    use std::sync::Arc;

    fn bare_plan() -> TuiSyncPlan {
        TuiSyncPlan {
            next: TuiMountState::default(),
            full_html: None,
            promote_id: None,
            append_sections: Vec::new(),
            refresh_bodies: Vec::new(),
            refresh_actions: Vec::new(),
            live: None,
            fold_ops: Vec::new(),
        }
    }

    fn with_live(patch: TuiBodyPatch) -> TuiSyncPlan {
        let mut plan = bare_plan();
        plan.live = Some(LiveBodyPlan {
            message_id: "m1".to_string(),
            patch,
            markdown_render: true,
        });
        plan
    }

    fn replace_all_patch() -> TuiBodyPatch {
        TuiBodyPatch::ReplaceAll {
            chunks: TuiBodyChunks {
                think: None,
                closed: vec![],
                open_plain: None,
                markdown_render: true,
            },
        }
    }

    #[test]
    fn image_scan_skips_text_only_live_patches() {
        // 纯文本增量（活跃块更新、无新闭合块）与工具行文案：不触发 img hydrate 扫描。
        for plan in [
            bare_plan(),
            with_live(TuiBodyPatch::Incremental {
                append_closed: vec![],
                open_plain: Some("abc".to_string()),
            }),
            with_live(TuiBodyPatch::Incremental {
                append_closed: vec![],
                open_plain: None,
            }),
            with_live(TuiBodyPatch::ThinkBody {
                think_append_closed: vec![],
                think_open_plain: Some("t".to_string()),
                append_closed: vec![],
                open_plain: Some("t".to_string()),
            }),
            with_live(TuiBodyPatch::ToolRow {
                status: "running".to_string(),
                status_label: "…".to_string(),
                one_line: "ls".to_string(),
                detail: None,
            }),
        ] {
            assert!(!plan_touches_images(&plan), "should skip scan");
        }
    }

    #[test]
    fn image_scan_covers_rebuilds_and_new_closed_blocks() {
        for plan in [
            TuiSyncPlan {
                full_html: Some("<div/>".to_string()),
                ..bare_plan()
            },
            TuiSyncPlan {
                append_sections: vec!["<section/>".to_string()],
                ..bare_plan()
            },
            TuiSyncPlan {
                refresh_bodies: vec![LiveBodyPlan {
                    message_id: "m1".to_string(),
                    patch: replace_all_patch(),
                    markdown_render: true,
                }],
                ..bare_plan()
            },
            with_live(replace_all_patch()),
            with_live(TuiBodyPatch::Incremental {
                append_closed: vec![Arc::new("<pre><code>x</code></pre>".to_string())],
                open_plain: Some("y".to_string()),
            }),
            with_live(TuiBodyPatch::ThinkBody {
                think_append_closed: vec![],
                think_open_plain: None,
                append_closed: vec![Arc::new("<pre><code>t</code></pre>".to_string())],
                open_plain: None,
            }),
            // 回归用例：终答侧无增量，但思考块新冻结的块带图 —— 必须扫描（append 出来的
            // `<img>` 节点的 hydrate 标记只能靠这一趟补上）。
            with_live(TuiBodyPatch::ThinkBody {
                think_append_closed: vec![Arc::new(
                    "<p><img src=\"/workspace/file/raw?path=a.png\"></p>".to_string(),
                )],
                think_open_plain: None,
                append_closed: vec![],
                open_plain: None,
            }),
        ] {
            assert!(plan_touches_images(&plan), "should scan");
        }
    }
}
