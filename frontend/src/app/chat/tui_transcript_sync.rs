//! TUI transcript：每回合独立 wrap（section + 操作条）；工具为一行摘要；流式只对 live 按块 patch（闭合冻结、活跃块行内增强）。

use std::collections::{HashMap, HashSet};

use crate::i18n::Locale;
use crate::markdown::plaintext_to_safe_html;
use crate::sse_dispatch::ToolJobState;
use crate::storage::{StoredMessage, StoredMessageState};
use crate::stream_text_overlay::StreamTextOverlay;

use super::tui_body_chunks::{message_body_chunks, message_body_chunks_cached, tool_live_overlay};
use super::tui_body_parse_cache::TuiBodyParseCache;
use super::tui_line_markdown::{TuiBodyChunks, TuiBodyPatch, plan_tui_body_patch};
use super::tui_thinking_block::THINK_SECTION_CLASS;
use super::tui_tool_process::tool_row_live_fields;
use crate::visible_messages::tui_should_render_message;

/// 可挂载回合（跳过空助手壳；保留原始下标供操作条）。
fn mountable_turns<'a>(
    messages: &'a [StoredMessage],
    session_id: &str,
    overlay: Option<&StreamTextOverlay>,
    show_turn_context_inject: bool,
) -> Vec<(usize, &'a StoredMessage)> {
    messages
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            tui_should_render_message(m, messages, session_id, overlay, show_turn_context_inject)
        })
        .collect()
}

/// 上一帧挂载状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuiMountState {
    pub session_id: String,
    /// 已挂载回合 id（顺序与 DOM 一致）。
    pub mounted_ids: Vec<String>,
    pub committed_key: u64,
    pub live_id: Option<String>,
    pub live_body: Option<TuiBodyChunks>,
    /// live 终答的增量解析缓存（已冻结块不重跑 Markdown）；随 session / live id 失效。
    pub live_parse: Option<TuiBodyParseCache>,
    /// live 工具行是否已挂载 details（用于决定 ToolRow vs ReplaceAll）。
    pub live_tool_has_details: Option<bool>,
}

/// 一次 Effect 的 DOM 计划（可组合：先 promote/append，再 live / refresh patch）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TuiSyncPlan {
    pub next: TuiMountState,
    /// 非空则整段替换 transcript，忽略其余局部字段。
    pub full_html: Option<String>,
    pub promote_id: Option<String>,
    pub append_sections: Vec<String>,
    /// 同结构下刷新已挂载回合 body（不拆 section）。
    pub refresh_bodies: Vec<LiveBodyPlan>,
    /// 刷新回合下方操作条（状态变化：loading→done / error）。
    pub refresh_actions: Vec<TurnActionsPlan>,
    pub live: Option<LiveBodyPlan>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveBodyPlan {
    pub message_id: String,
    pub patch: TuiBodyPatch,
    /// Incremental 应用时读取（与 [`TuiBodyChunks::markdown_render`] 同源，不放在 patch 里重复）。
    pub markdown_render: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TurnActionsPlan {
    pub message_id: String,
    pub html: String,
}

/// 工具名 / 卡片名写在过程行内；不重复角色标签（对齐气泡）。
fn tui_role_label(message: &StoredMessage, locale: Locale) -> String {
    if message.is_tool
        || crate::timeline_scan::is_skill_inject_timeline_message(message)
        || crate::timeline_scan::is_context_trim_timeline_message(message)
    {
        return String::new();
    }
    crate::app::session::ops::message_role_label(message, locale).to_string()
}

fn tui_turn_role_class(message: &StoredMessage) -> &'static str {
    if message.is_tool {
        return "chat-tui-turn--tool";
    }
    if crate::timeline_scan::is_skill_inject_timeline_message(message) {
        return "chat-tui-turn--skill";
    }
    if crate::timeline_scan::is_context_trim_timeline_message(message) {
        return "chat-tui-turn--trim";
    }
    match message.role.as_str() {
        "user" => "chat-tui-turn--user",
        "assistant" => "chat-tui-turn--assistant",
        "system" => "chat-tui-turn--system",
        _ => "chat-tui-turn--other",
    }
}

#[must_use]
pub(crate) fn live_message_id(
    messages: &[StoredMessage],
    overlay: Option<&StreamTextOverlay>,
) -> Option<String> {
    if let Some(overlay) = overlay
        && messages.iter().any(|message| {
            message.id == overlay.message_id
                && message
                    .state
                    .as_ref()
                    .is_some_and(StoredMessageState::is_loading)
        })
    {
        return Some(overlay.message_id.clone());
    }
    messages
        .iter()
        .rev()
        .find(|message| {
            message
                .state
                .as_ref()
                .is_some_and(StoredMessageState::is_loading)
        })
        .map(|message| message.id.clone())
}

#[must_use]
pub(crate) fn committed_fingerprint(
    mountable: &[(usize, &StoredMessage)],
    live_id: Option<&str>,
) -> u64 {
    let mut fingerprint = mountable.len() as u64;
    for (_, message) in mountable {
        if live_id.is_some_and(|id| id == message.id) {
            continue;
        }
        fingerprint = fingerprint.wrapping_mul(41);
        fingerprint = fingerprint.wrapping_add(message.id.len() as u64);
        fingerprint = fingerprint.wrapping_add(message.text.len() as u64);
        fingerprint = fingerprint.wrapping_add(message.reasoning_text.len() as u64);
        fingerprint = fingerprint.wrapping_add(u64::from(message.is_tool));
        fingerprint = fingerprint.wrapping_add(message.image_urls.len() as u64);
        for url in &message.image_urls {
            fingerprint = fingerprint.wrapping_add(url.len() as u64);
            for ch in url.bytes() {
                fingerprint = fingerprint.wrapping_mul(31).wrapping_add(u64::from(ch));
            }
        }
        if let Some(state) = &message.state {
            fingerprint = fingerprint.wrapping_add(state.to_wire().len() as u64);
        }
        for ch in message.id.bytes() {
            fingerprint = fingerprint.wrapping_mul(31).wrapping_add(u64::from(ch));
        }
    }
    fingerprint
}

struct TurnSectionArgs<'a> {
    message: &'a StoredMessage,
    msg_idx: usize,
    is_live: bool,
    ctx: &'a TuiRenderCtx<'a>,
}

fn turn_section_html(args: TurnSectionArgs<'_>) -> String {
    let TurnSectionArgs {
        message,
        msg_idx,
        is_live,
        ctx,
    } = args;
    let locale = ctx.locale;
    let role = tui_role_label(message, locale);
    let chunks = message_body_chunks(message, ctx);
    let role_class = tui_turn_role_class(message);
    let live_class = if is_live { " chat-tui-turn--live" } else { "" };
    let loading_class = if message
        .state
        .as_ref()
        .is_some_and(StoredMessageState::is_loading)
    {
        " is-loading"
    } else {
        ""
    };
    let live_attr = if is_live { " data-tui-live=\"1\"" } else { "" };
    let role_block = if role.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"chat-tui-role\"><span class=\"chat-tui-role-label\">{}</span></div>",
            plaintext_to_safe_html(&role)
        )
    };
    let id_esc = plaintext_to_safe_html(&message.id);
    // 思考块单独成段（独立气泡），正文段紧随其后；无思考时保持单段。
    let sections = if let Some(think) = &chunks.think {
        let answer_html = chunks.answer_to_inner_html();
        // 展示层去重可能剥空正文：正文段保留 DOM（供流式/增量定位）但隐藏，避免空气泡。
        let answer_hidden = if answer_html.trim().is_empty() {
            " chat-tui-turn--hidden"
        } else {
            ""
        };
        format!(
            "<section class=\"chat-tui-turn {role_class} {THINK_SECTION_CLASS}{live_class}{loading_class}\" \
             data-tui-msg-id=\"{id_esc}\"{live_attr}>\
             <div class=\"chat-tui-body chat-tui-body--think\">{}</div>\
             </section>\
             <section class=\"chat-tui-turn {role_class}{live_class}{loading_class}{answer_hidden}\" \
             data-tui-msg-id=\"{id_esc}\"{live_attr}>\
             <div class=\"chat-tui-body chat-tui-body--answer\">{}</div>\
             </section>",
            think.to_details_html(),
            answer_html,
        )
    } else {
        let answer_html = chunks.answer_to_inner_html();
        // 无思考且正文为空（如模型仅输出推理）时同样整段隐藏，避免空卡片。
        let answer_hidden = if answer_html.trim().is_empty() {
            " chat-tui-turn--hidden"
        } else {
            ""
        };
        format!(
            "<section class=\"chat-tui-turn {role_class}{live_class}{loading_class}{answer_hidden}\" data-tui-msg-id=\"{id_esc}\"{live_attr}>\
             <div class=\"chat-tui-body chat-tui-body--answer\">{}</div>\
             </section>",
            answer_html,
        )
    };
    let wrap_align = if role_class == "chat-tui-turn--user" {
        " chat-tui-turn-wrap--user"
    } else {
        ""
    };
    // 操作改为右键 / 长按菜单；idx 供菜单分发 regen/branch。
    format!(
        "<div class=\"chat-tui-turn-wrap{wrap_align}\" data-tui-wrap-id=\"{id_esc}\" \
         data-tui-msg-idx=\"{msg_idx}\">{role_block}{sections}</div>"
    )
}

#[must_use]
fn build_tui_transcript_html(messages: &[StoredMessage], ctx: &TuiRenderCtx<'_>) -> String {
    let turns = mountable_turns(
        messages,
        ctx.session_id,
        ctx.overlay,
        ctx.show_turn_context_inject,
    );
    if turns.is_empty() {
        return empty_transcript_html(ctx.locale);
    }
    let live_id = live_message_id(messages, ctx.overlay);
    let mut html = String::new();
    for &(msg_idx, message) in &turns {
        let is_live = live_id.as_deref() == Some(message.id.as_str());
        html.push_str(&turn_section_html(TurnSectionArgs {
            message,
            msg_idx,
            is_live,
            ctx,
        }));
    }
    html
}

fn empty_transcript_html(locale: Locale) -> String {
    format!(
        "<div class=\"chat-tui-empty\">{}</div>",
        plaintext_to_safe_html(crate::i18n::chat_tui_empty(locale))
    )
}

fn ids_prefix(mounted: &[String], turns: &[(usize, &StoredMessage)]) -> bool {
    if mounted.len() > turns.len() {
        return false;
    }
    mounted
        .iter()
        .zip(turns.iter())
        .all(|(id, (_, message))| id == &message.id)
}

fn live_tool_has_details_flag(
    messages: &[StoredMessage],
    live_id: Option<&str>,
    locale: Locale,
    tool_chunks: &HashMap<String, String>,
) -> Option<bool> {
    let id = live_id?;
    let message = messages.iter().find(|m| m.id == id)?;
    if !message.is_tool {
        return None;
    }
    let live = tool_live_overlay(message, tool_chunks);
    // `wants_details()` 只依赖 detail（用未剥离的 summary 计算），与「打开此文件」路径无关，故不传路径。
    Some(tool_row_live_fields(message, locale, live, None).wants_details())
}

fn full_rebuild_plan(messages: &[StoredMessage], ctx: &TuiRenderCtx<'_>) -> TuiSyncPlan {
    let turns = mountable_turns(
        messages,
        ctx.session_id,
        ctx.overlay,
        ctx.show_turn_context_inject,
    );
    let live_id = live_message_id(messages, ctx.overlay);
    let committed_key = committed_fingerprint(&turns, live_id.as_deref());
    let mounted_ids: Vec<String> = turns.iter().map(|(_, m)| m.id.clone()).collect();
    let mut live_parse = None;
    let live_body = live_id.as_ref().and_then(|id| {
        // 仅当 live 已可挂载时缓存 body（空壳未挂载则无 live_body）
        let message = turns.iter().find(|(_, m)| m.id == *id).map(|(_, m)| *m)?;
        let cache =
            live_parse.get_or_insert_with(|| TuiBodyParseCache::new(id, ctx.markdown_render));
        Some(message_body_chunks_cached(message, ctx, Some(cache)))
    });
    let live_tool_has_details =
        live_tool_has_details_flag(messages, live_id.as_deref(), ctx.locale, ctx.tool_chunks);
    TuiSyncPlan {
        next: TuiMountState {
            session_id: ctx.session_id.to_string(),
            mounted_ids,
            committed_key,
            live_id,
            live_body,
            live_parse,
            live_tool_has_details,
        },
        full_html: Some(build_tui_transcript_html(messages, ctx)),
        promote_id: None,
        append_sections: Vec::new(),
        refresh_bodies: Vec::new(),
        refresh_actions: Vec::new(),
        live: None,
    }
}

fn must_full_rebuild(
    prev: &TuiMountState,
    turns: &[(usize, &StoredMessage)],
    session_id: &str,
) -> bool {
    prev.session_id != session_id
        || (turns.is_empty() && !prev.mounted_ids.is_empty())
        || !ids_prefix(&prev.mounted_ids, turns)
        || prev.mounted_ids.len() > turns.len()
}

fn same_turn_ids(prev: &TuiMountState, turns: &[(usize, &StoredMessage)]) -> bool {
    prev.mounted_ids.len() == turns.len()
        && prev
            .mounted_ids
            .iter()
            .zip(turns.iter())
            .all(|(id, (_, message))| id == &message.id)
}

/// DOM 渲染上下文（字段对 [`super::tui_body_chunks`] 开放）。
pub(crate) struct TuiRenderCtx<'a> {
    pub(crate) session_id: &'a str,
    pub(crate) overlay: Option<&'a StreamTextOverlay>,
    pub(crate) locale: Locale,
    pub(crate) apply_filters: bool,
    pub(crate) markdown_render: bool,
    pub(crate) show_turn_context_inject: bool,
    pub(crate) tool_chunks: &'a HashMap<String, String>,
    pub(crate) tool_jobs: &'a HashMap<String, ToolJobState>,
    /// 写盘工具卡「打开此文件」目标（tool_call_id → 工作区相对路径；SSE 期捕获）。
    pub(crate) tool_file_paths: &'a HashMap<String, String>,
    /// 宽屏判定（窄屏 / 移动远端无 IDE 布局，不注入按钮）。
    pub(crate) open_file_enabled: bool,
    /// 用户**手动展开**的思维链折叠块（message id 集合；`refresh` 重建 body 时保持展开）。
    pub(crate) think_open: &'a HashSet<String>,
}

impl<'a> TuiRenderCtx<'a> {
    /// 写盘工具卡「打开此文件」目标路径（窄屏 / 非写盘工具 / 重载水合后无运行时路径 → `None`）。
    /// 全量 body 与增量 patch 两条路径共用，保证 one-line 去重口径一致。
    pub(crate) fn tool_open_file_path(&self, message: &StoredMessage) -> Option<&'a str> {
        if !self.open_file_enabled {
            return None;
        }
        message
            .tool_call_id
            .as_deref()
            .and_then(|tid| self.tool_file_paths.get(tid))
            .map(String::as_str)
    }
}

fn append_new_turn_sections(
    prev: &TuiMountState,
    turns: &[(usize, &StoredMessage)],
    live_id: Option<&str>,
    ctx: &TuiRenderCtx<'_>,
) -> Vec<String> {
    turns
        .iter()
        .skip(prev.mounted_ids.len())
        .map(|&(msg_idx, message)| {
            turn_section_html(TurnSectionArgs {
                message,
                msg_idx,
                is_live: live_id == Some(message.id.as_str()),
                ctx,
            })
        })
        .collect()
}

fn promote_id_from(prev: &TuiMountState, live_id: Option<&str>) -> Option<String> {
    prev.live_id
        .as_ref()
        .filter(|prev_live| live_id != Some(prev_live.as_str()))
        .cloned()
}

fn live_body_plan(message_id: &str, markdown_render: bool, patch: TuiBodyPatch) -> LiveBodyPlan {
    LiveBodyPlan {
        message_id: message_id.to_string(),
        patch,
        markdown_render,
    }
}

fn plan_live_tool_patch(
    prev: &TuiMountState,
    message: &StoredMessage,
    id: &str,
    next_chunks: &TuiBodyChunks,
    ctx: &TuiRenderCtx<'_>,
) -> LiveBodyPlan {
    let live = tool_live_overlay(message, ctx.tool_chunks);
    let fields = tool_row_live_fields(message, ctx.locale, live, ctx.tool_open_file_path(message));
    let prev_has = prev.live_tool_has_details.unwrap_or(false);
    // 结构未变：只改 status / one-line 文案，避免 ReplaceAll 抖高。
    let md = next_chunks.markdown_render;
    if prev_has == fields.wants_details() {
        return live_body_plan(
            id,
            md,
            TuiBodyPatch::ToolRow {
                status: fields.status,
                status_label: fields.status_label,
                one_line: fields.one_line,
                detail: fields.detail,
            },
        );
    }
    live_body_plan(
        id,
        md,
        TuiBodyPatch::ReplaceAll {
            chunks: next_chunks.clone(),
        },
    )
}

fn plan_live_text_patch(
    prev: &TuiMountState,
    id: &str,
    next_chunks: &TuiBodyChunks,
) -> LiveBodyPlan {
    let prev_chunks = prev
        .live_body
        .as_ref()
        .filter(|_| prev.live_id.as_deref() == Some(id));
    let md = next_chunks.markdown_render;
    let patch = plan_tui_body_patch(prev_chunks, next_chunks);
    live_body_plan(id, md, patch)
}

fn plan_promote_body_patch(
    prev: &TuiMountState,
    messages: &[StoredMessage],
    promote_id: &str,
    ctx: &TuiRenderCtx<'_>,
) -> Option<LiveBodyPlan> {
    let message = messages.iter().find(|m| m.id == promote_id)?;
    let chunks = message_body_chunks(message, ctx);
    // 结束回合时用增量收口末块，避免整 body ReplaceAll 抖动。
    let prev_chunks = prev
        .live_body
        .as_ref()
        .filter(|_| prev.live_id.as_deref() == Some(promote_id));
    let md = chunks.markdown_render;
    let patch = plan_tui_body_patch(prev_chunks, &chunks);
    Some(live_body_plan(promote_id, md, patch))
}

fn plan_live_patch(
    prev: &TuiMountState,
    messages: &[StoredMessage],
    live_id: Option<&str>,
    promote_id: Option<&str>,
    live_chunks: Option<&TuiBodyChunks>,
    ctx: &TuiRenderCtx<'_>,
) -> Option<LiveBodyPlan> {
    if let Some(id) = live_id {
        let message = messages.iter().find(|m| m.id == id)?;
        if !prev.mounted_ids.iter().any(|mid| mid == id) {
            return None;
        }
        // chunks 由调用方算好传入：plan_tui_sync 与 next_mount_state 共用同一次解析，
        // 避免流式每 token 对同一 live 消息重复跑 markdown/块解析（O(累计正文)）。
        let next_chunks = live_chunks?;
        if message.is_tool && prev.live_id.as_deref() == Some(id) {
            return Some(plan_live_tool_patch(prev, message, id, next_chunks, ctx));
        }
        return Some(plan_live_text_patch(prev, id, next_chunks));
    }
    plan_promote_body_patch(prev, messages, promote_id?, ctx)
}

fn plan_refresh_bodies(
    messages: &[StoredMessage],
    live_id: Option<&str>,
    promote_id: Option<&str>,
    ctx: &TuiRenderCtx<'_>,
) -> Vec<LiveBodyPlan> {
    messages
        .iter()
        .filter(|message| live_id != Some(message.id.as_str()))
        .filter(|message| promote_id != Some(message.id.as_str()))
        .map(|message| {
            let chunks = message_body_chunks(message, ctx);
            let md = chunks.markdown_render;
            live_body_plan(&message.id, md, TuiBodyPatch::ReplaceAll { chunks })
        })
        .collect()
}

fn plan_refresh_actions(
    _messages: &[StoredMessage],
    _live_id: Option<&str>,
    _locale: Locale,
) -> Vec<TurnActionsPlan> {
    // 操作已迁至右键/长按菜单，不再刷新下方操作条 DOM。
    Vec::new()
}

fn actions_for_promote(
    _messages: &[StoredMessage],
    _promote_id: Option<&str>,
    _locale: Locale,
) -> Vec<TurnActionsPlan> {
    Vec::new()
}

fn next_mount_state(
    turns: &[(usize, &StoredMessage)],
    messages: &[StoredMessage],
    live_id: Option<String>,
    committed_key: u64,
    live_chunks: Option<TuiBodyChunks>,
    live_parse: Option<TuiBodyParseCache>,
    ctx: &TuiRenderCtx<'_>,
) -> TuiMountState {
    // live chunks 由调用方算好传入（与 plan_live_patch 共用一次解析）；
    // 仅当 live 消息确实可挂载时才采用，保持与旧实现（turns 内查找）一致的边界。
    let live_body = live_id
        .as_ref()
        .filter(|id| turns.iter().any(|(_, m)| m.id == **id))
        .and(live_chunks)
        .or_else(|| {
            live_id.as_ref().and_then(|id| {
                turns
                    .iter()
                    .find(|(_, m)| m.id == *id)
                    .map(|(_, m)| message_body_chunks(m, ctx))
            })
        });
    let live_tool_has_details =
        live_tool_has_details_flag(messages, live_id.as_deref(), ctx.locale, ctx.tool_chunks);
    TuiMountState {
        session_id: ctx.session_id.to_string(),
        mounted_ids: turns.iter().map(|(_, m)| m.id.clone()).collect(),
        committed_key,
        live_id,
        live_body,
        live_parse,
        live_tool_has_details,
    }
}

/// 解析 live 正文并维护增量缓存：同一 live 消息原位复用（只吸收新增行），换消息时原位替换。
fn live_chunks_with_cache(
    prev: &mut TuiMountState,
    messages: &[StoredMessage],
    live_id: Option<&str>,
    ctx: &TuiRenderCtx<'_>,
) -> Option<TuiBodyChunks> {
    let id = live_id?;
    let message = messages.iter().find(|m| m.id == id)?;
    let cache = if prev.live_id.as_deref() == Some(id) {
        prev.live_parse
            .get_or_insert_with(|| TuiBodyParseCache::new(id, ctx.markdown_render))
    } else {
        prev.live_parse
            .insert(TuiBodyParseCache::new(id, ctx.markdown_render))
    };
    Some(message_body_chunks_cached(message, ctx, Some(cache)))
}

fn take_live_parse(prev: &mut TuiMountState, live_id: Option<&str>) -> Option<TuiBodyParseCache> {
    prev.live_parse
        .take()
        .filter(|cache| live_id == Some(cache.message_id()))
}

/// [`plan_tui_sync`] 入参袋（避免形参超 frontend clippy 上限）。
pub(crate) struct PlanTuiSyncArgs<'a> {
    pub prev: Option<TuiMountState>,
    pub messages: &'a [StoredMessage],
    pub session_id: &'a str,
    pub overlay: Option<&'a StreamTextOverlay>,
    pub locale: Locale,
    pub apply_assistant_display_filters: bool,
    pub markdown_render: bool,
    pub show_turn_context_inject: bool,
    pub tool_chunks: &'a HashMap<String, String>,
    pub tool_jobs: &'a HashMap<String, ToolJobState>,
    /// 写盘工具卡「打开此文件」目标（tool_call_id → 工作区相对路径）。
    pub tool_file_paths: &'a HashMap<String, String>,
    /// 宽屏判定（窄屏 / 移动远端无 IDE 布局，不注入按钮）。
    pub open_file_enabled: bool,
    /// 用户**手动展开**的思维链折叠块（message id 集合）。
    pub think_open: &'a HashSet<String>,
}

/// 规划 transcript DOM 更新。
#[must_use]
pub(crate) fn plan_tui_sync(args: PlanTuiSyncArgs<'_>) -> TuiSyncPlan {
    let PlanTuiSyncArgs {
        prev,
        messages,
        session_id,
        overlay,
        locale,
        apply_assistant_display_filters,
        markdown_render,
        show_turn_context_inject,
        tool_chunks,
        tool_jobs,
        tool_file_paths,
        open_file_enabled,
        think_open,
    } = args;
    let turns = mountable_turns(messages, session_id, overlay, show_turn_context_inject);
    let ctx = TuiRenderCtx {
        session_id,
        overlay,
        locale,
        apply_filters: apply_assistant_display_filters,
        markdown_render,
        show_turn_context_inject,
        tool_chunks,
        tool_jobs,
        tool_file_paths,
        open_file_enabled,
        think_open,
    };
    let Some(mut prev) = prev else {
        return full_rebuild_plan(messages, &ctx);
    };
    if must_full_rebuild(&prev, &turns, session_id) {
        return full_rebuild_plan(messages, &ctx);
    }

    let live_id = live_message_id(messages, overlay);
    let committed_key = committed_fingerprint(&turns, live_id.as_deref());
    // live body chunks 只解析一次：plan_live_patch 与 next_mount_state 共用，
    // 流式每 token 省去一次对同一 live 消息的重复 markdown/块解析。
    // 缓存按值持有（调用方已拥有上一帧状态），同一 live 消息原位复用，只吸收新增行；
    // 换消息时原位替换，避免每帧克隆整份缓存（source + 已冻结块 HTML）。
    let live_chunks = live_chunks_with_cache(&mut prev, messages, live_id.as_deref(), &ctx);
    let append_sections = append_new_turn_sections(&prev, &turns, live_id.as_deref(), &ctx);
    let promote_id = promote_id_from(&prev, live_id.as_deref());
    let live = plan_live_patch(
        &prev,
        messages,
        live_id.as_deref(),
        promote_id.as_deref(),
        live_chunks.as_ref(),
        &ctx,
    );
    // 结构判定在移出缓存前完成：移出后不能再整体借用 prev。
    let structural_noop = append_sections.is_empty() && promote_id.is_none();
    let same_ids = same_turn_ids(&prev, &turns);
    let live_unchanged =
        structural_noop && prev.committed_key == committed_key && prev.live_id == live_id;
    let live_parse = take_live_parse(&mut prev, live_id.as_deref());
    let next = next_mount_state(
        &turns,
        messages,
        live_id.clone(),
        committed_key,
        live_chunks,
        live_parse,
        &ctx,
    );

    if live_unchanged {
        return TuiSyncPlan {
            next,
            full_html: None,
            promote_id: None,
            append_sections: Vec::new(),
            refresh_bodies: Vec::new(),
            refresh_actions: Vec::new(),
            live,
        };
    }

    if same_ids && append_sections.is_empty() {
        let refresh_bodies =
            plan_refresh_bodies(messages, live_id.as_deref(), promote_id.as_deref(), &ctx);
        let mut refresh_actions = plan_refresh_actions(messages, live_id.as_deref(), locale);
        refresh_actions.extend(actions_for_promote(messages, promote_id.as_deref(), locale));
        return TuiSyncPlan {
            next,
            full_html: None,
            promote_id,
            append_sections: Vec::new(),
            refresh_bodies,
            refresh_actions,
            live,
        };
    }

    let refresh_actions = actions_for_promote(messages, promote_id.as_deref(), locale);
    TuiSyncPlan {
        next,
        full_html: None,
        promote_id,
        append_sections,
        refresh_bodies: Vec::new(),
        refresh_actions,
        live,
    }
}

#[cfg(test)]
#[path = "tui_transcript_sync_tests.rs"]
mod tests;
