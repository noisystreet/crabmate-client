//! TUI transcript：每回合独立 wrap（section + 操作条）；工具为一行摘要；流式只对 live 按块 patch（闭合冻结、活跃块行内增强）。

use std::collections::{HashMap, HashSet};

use crate::i18n::Locale;
use crate::markdown::plaintext_to_safe_html;
use crate::sse_dispatch::ToolJobState;
use crate::storage::{StoredMessage, StoredMessageState};
use crate::stream_text_overlay::StreamTextOverlay;

use super::body_chunks::{message_body_chunks, message_body_chunks_cached, tool_live_overlay};
use super::body_parse_cache::TuiBodyParseCache;
use super::fold_sync::{
    FOLDED_WRAP_CLASS, FoldStamp, plan_fold_ops, summary_html_for, summary_html_from_stamp,
};
use super::line_markdown::{TuiBodyChunks, TuiBodyPatch, plan_tui_body_patch};
use super::thinking_block::THINK_SECTION_CLASS;
use super::tool_process::tool_row_live_fields;
use crate::domain::transcript_fold::{AbortedTurnAnchor, FoldRun, plan_folds};

pub(crate) use super::mount_state::{LiveBodyPlan, TuiMountState, TuiSyncPlan, TurnActionsPlan};
use super::mount_state::{
    ScanMemo, all_body_fingerprints, carried_body_fingerprints, certified_fingerprints,
    message_body_fingerprint, mountable_turns, scan_shape_key, scan_turns,
};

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

struct TurnSectionArgs<'a> {
    message: &'a StoredMessage,
    msg_idx: usize,
    is_live: bool,
    /// 该行是某个折叠段的成员（成员隐藏，但 DOM 保留 → 展开即逐字还原）。
    folded: bool,
    ctx: &'a TuiRenderCtx<'a>,
}

fn turn_section_html(args: TurnSectionArgs<'_>) -> String {
    let TurnSectionArgs {
        message,
        msg_idx,
        is_live,
        folded,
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
    // 折叠段成员：整块 wrap 隐藏（DOM 保留，展开即逐字还原）。类名不能复用
    // `chat-tui-turn--hidden`（那个由 `reconcile_answer_hidden` 管，见 fold_sync 文档）。
    let wrap_fold = if folded {
        format!(" {FOLDED_WRAP_CLASS}")
    } else {
        String::new()
    };
    // 操作改为右键 / 长按菜单；idx 供菜单分发 regen/branch。
    format!(
        "<div class=\"chat-tui-turn-wrap{wrap_align}{wrap_fold}\" data-tui-wrap-id=\"{id_esc}\" \
         data-tui-msg-idx=\"{msg_idx}\">{role_block}{sections}</div>"
    )
}

/// 本帧的可折段：只有「会话里没有 Loading 行」（= 这轮已收口）才折。
///
/// Desktop 没有「轮」的数据结构，这是最接近 TUI `fold_after_turn` 的近似（issue #691）。
/// 「本轮被用户中断」由 [`AbortedTurnAnchor`] 列表供给（#705）：只有**锚点所属会话 + 锚点前
/// 那一轮**里的段听到 `Aborted`，其余一律 `Finished`。换会话后同一批锚点还在，所以这里
/// 必须比 `session_id`（否则别人的纯思考段会被标成「已中断」）；同会话里中断过多轮时
/// 命中多个锚点，各轮各自保持「已中断」。
fn plan_runs(
    turns: &[(usize, &StoredMessage)],
    live_id: Option<&str>,
    session_id: &str,
    expanded: &HashSet<String>,
    aborted_anchors: &[AbortedTurnAnchor],
) -> Vec<FoldRun> {
    if live_id.is_some() {
        return Vec::new();
    }
    let anchors: Vec<&str> = aborted_anchors
        .iter()
        .filter(|a| a.session_id == session_id)
        .map(|a| a.anchor_id.as_str())
        .collect();
    plan_folds(turns, &anchors, expanded)
}

/// 整段重建时内联的折叠段：`(段首 msg_idx → 摘要节点 HTML, 要隐藏的成员 id)`。
type FoldSets = (HashMap<usize, String>, HashSet<String>);

/// 由 `plan_folds` 的段算出内联折叠所需的两个集合（非 live 路径）。
fn run_fold_sets(runs: &[FoldRun], locale: Locale) -> FoldSets {
    let mut summary_at = HashMap::new();
    let mut folded_ids = HashSet::new();
    for run in runs {
        summary_at.insert(run.first_index, summary_html_for(run, locale));
        if run.folded {
            folded_ids.extend(run.member_ids.iter().cloned());
        }
    }
    (summary_at, folded_ids)
}

/// live 期间整段重建用的折叠段：**沿用上一帧的段戳**。
///
/// `plan_runs` 在会话里有 Loading 行时按设计返回空（正在跑的那一轮不折），于是整段
/// 重建照它算会把上一轮折好的段连摘要带 `--folded` 一起丢掉。这条路径真会发生：
/// 新轮一声明工具调用，`insert_declared_tool` 把工具行 push 进 messages 再把 loading
/// 尾泡挪到末尾 ⇒ 已挂载前缀被破坏 ⇒ `must_full_rebuild` ⇒ live 期间的整段重建。
/// 症状是「发一轮新消息，上一轮折好的过程段自己展开、收口又折回」。语义与增量路径的
/// 「live 期间冻结折叠态」同一个（见 `plan_tui_sync` 里那段注释）。
///
/// 段首已不在屏幕上的段戳直接丢掉（消息被过滤 / 会话被清）。
fn frozen_fold_sets(turns: &[(usize, &StoredMessage)], stamps: &[FoldStamp]) -> FoldSets {
    let mut summary_at = HashMap::new();
    let mut folded_ids = HashSet::new();
    for stamp in stamps {
        let Some(first_id) = stamp.member_ids.first() else {
            continue;
        };
        let Some(msg_idx) = turns
            .iter()
            .find(|(_, m)| m.id == *first_id)
            .map(|(idx, _)| *idx)
        else {
            continue;
        };
        summary_at.insert(msg_idx, summary_html_from_stamp(stamp));
        if stamp.folded {
            folded_ids.extend(stamp.member_ids.iter().cloned());
        }
    }
    (summary_at, folded_ids)
}

#[must_use]
fn build_tui_transcript_html(
    messages: &[StoredMessage],
    ctx: &TuiRenderCtx<'_>,
    frozen: &[FoldStamp],
) -> String {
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
    let runs = plan_runs(
        &turns,
        live_id.as_deref(),
        ctx.session_id,
        ctx.fold_expanded,
        ctx.aborted_anchors,
    );
    // 摘要插在段首 wrap **之前**（按 `first_index` 对齐本循环里的 `msg_idx`）。
    // 展开过的段也在这里插摘要（`▾` 态）：摘要行必须一直在，用户才能点它折回。
    let (summary_at, folded_ids) = if live_id.is_some() {
        frozen_fold_sets(&turns, frozen)
    } else {
        run_fold_sets(&runs, ctx.locale)
    };
    let mut html = String::new();
    for &(msg_idx, message) in &turns {
        if let Some(summary_html) = summary_at.get(&msg_idx) {
            html.push_str(summary_html);
        }
        let is_live = live_id.as_deref() == Some(message.id.as_str());
        html.push_str(&turn_section_html(TurnSectionArgs {
            message,
            msg_idx,
            is_live,
            folded: folded_ids.contains(&message.id),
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

/// 全量重建：可挂载回合 / 提交指纹 / 扫描缓存由调用方（本帧已算好的那份）传入。
///
/// `frozen` 是上一帧的折叠段戳：live 期间整段重建要沿用它（见 [`frozen_fold_sets`]）。
fn full_rebuild_plan(
    messages: &[StoredMessage],
    ctx: &TuiRenderCtx<'_>,
    turns: Vec<(usize, &StoredMessage)>,
    memo: ScanMemo,
    frozen: &[FoldStamp],
) -> TuiSyncPlan {
    let live_id = live_message_id(messages, ctx.overlay);
    let committed_key = memo.committed_key;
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
    // 全量重建的 HTML 里已经带上了摘要节点与成员隐藏类，故这里只需把段戳记进 next；
    // `fold_ops` 留空（否则会对刚重建的 DOM 再做一次等价操作）。
    let runs = plan_runs(
        &turns,
        live_id.as_deref(),
        ctx.session_id,
        ctx.fold_expanded,
        ctx.aborted_anchors,
    );
    let (_, stamps) = plan_fold_ops(&[], &runs, ctx.locale);
    // live 期间 `plan_runs` 返回空（正在跑的那一轮不折）⇒ 段戳必须沿用上一帧的冻结态，
    // 否则整段重建会把已折段丢掉（见 `frozen_fold_sets`）。
    let folded = if live_id.is_some() {
        frozen.to_vec()
    } else {
        stamps
    };
    TuiSyncPlan {
        next: TuiMountState {
            session_id: ctx.session_id.to_string(),
            mounted_ids,
            committed_key,
            live_id,
            live_body,
            live_parse,
            live_tool_has_details,
            folded,
            // 全量重建把每个挂载回合的 body 都按当前内容重写了一遍 → 逐条认证。
            body_fingerprints: all_body_fingerprints(&turns),
            scan: Some(memo),
        },
        full_html: Some(build_tui_transcript_html(messages, ctx, frozen)),
        promote_id: None,
        append_sections: Vec::new(),
        refresh_bodies: Vec::new(),
        refresh_actions: Vec::new(),
        live: None,
        fold_ops: Vec::new(),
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

/// DOM 渲染上下文（字段对 [`super::body_chunks`] 开放）。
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
    /// 用户**手动展开**的过程段（`FoldRun::key` 集合，即 `plan_folds` 的 `expanded`）。
    pub(crate) fold_expanded: &'a HashSet<String>,
    /// 用户主动中断过的那些轮的定位戳（#705）；`plan_runs` 按 `session_id` 过滤后
    /// 转成 `plan_folds` 的锚点。空切片 = 没有中断事实。
    pub(crate) aborted_anchors: &'a [AbortedTurnAnchor],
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
                // 新追加的 wrap 先按可见渲染，随后的 `fold_ops` 会在同一帧把它折起来
                // （同一帧内应用，不会闪）。
                folded: false,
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

/// 同结构帧里要重建 body 的回合（#712）。
///
/// 只挑**已挂载**、且指纹对不上上一帧认证值的消息：内容是同一份就跳过 —— 此前这里对
/// **全部**历史消息 `ReplaceAll`，历史每轮的终答与思维链都要重跑 Markdown 净化。
fn plan_refresh_bodies(
    prev: &TuiMountState,
    messages: &[StoredMessage],
    live_id: Option<&str>,
    promote_id: Option<&str>,
    ctx: &TuiRenderCtx<'_>,
) -> Vec<LiveBodyPlan> {
    let mounted: HashSet<&str> = prev.mounted_ids.iter().map(String::as_str).collect();
    let certified = certified_fingerprints(prev);
    messages
        .iter()
        // 没挂载的消息在 DOM 里没有 wrap（重建会白跑一次并回落到全量重建）。
        .filter(|message| mounted.contains(message.id.as_str()))
        .filter(|message| live_id != Some(message.id.as_str()))
        .filter(|message| promote_id != Some(message.id.as_str()))
        .filter(|message| {
            certified.get(message.id.as_str()) != Some(&message_body_fingerprint(message))
        })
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

/// [`next_mount_state`] 入参袋（避免形参超 frontend clippy 上限）。
struct NextMountStateArgs<'a> {
    turns: &'a [(usize, &'a StoredMessage)],
    messages: &'a [StoredMessage],
    live_id: Option<String>,
    committed_key: u64,
    live_chunks: Option<TuiBodyChunks>,
    live_parse: Option<TuiBodyParseCache>,
    folded: Vec<FoldStamp>,
    /// 逐回合 body 指纹（#712；`None` = 未认证）。
    body_fingerprints: Vec<Option<u64>>,
    /// 本帧扫描结果（#712；下一帧据此短路）。
    scan: Option<ScanMemo>,
    ctx: &'a TuiRenderCtx<'a>,
}

fn next_mount_state(args: NextMountStateArgs<'_>) -> TuiMountState {
    let NextMountStateArgs {
        turns,
        messages,
        live_id,
        committed_key,
        live_chunks,
        live_parse,
        folded,
        body_fingerprints,
        scan,
        ctx,
    } = args;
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
        folded,
        body_fingerprints,
        scan,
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
    /// 用户**手动展开**的过程段（`FoldRun::key` 集合）。
    pub fold_expanded: &'a HashSet<String>,
    /// 用户主动中断过的那些轮的定位戳（#705；[`AbortedTurnAnchor`]）。空切片 = 没有中断事实。
    pub aborted_anchors: &'a [AbortedTurnAnchor],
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
        fold_expanded,
        aborted_anchors,
    } = args;
    let live_id = live_message_id(messages, overlay);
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
        fold_expanded,
        aborted_anchors,
    };
    // 每帧扫描（`mountable_turns` + `committed_fingerprint`）命中形状键就短路（#712）：
    // 流式帧只动 live 正文，而形状键只读长度 / 标志 / 状态 → 键不变。
    let shape = scan_shape_key(
        messages,
        session_id,
        overlay,
        show_turn_context_inject,
        live_id.as_deref(),
    );
    let memo = scan_turns(
        prev.as_ref().and_then(|p| p.scan.as_ref()),
        shape,
        messages,
        session_id,
        overlay,
        show_turn_context_inject,
        live_id.as_deref(),
    );
    let turns = memo.turns(messages);
    let committed_key = memo.committed_key;
    let Some(mut prev) = prev else {
        return full_rebuild_plan(messages, &ctx, turns, memo, &[]);
    };
    if must_full_rebuild(&prev, &turns, session_id) {
        return full_rebuild_plan(messages, &ctx, turns, memo, &prev.folded);
    }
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
    // 折叠差量要在 prev 仍完整时算。
    //
    // 有 live 行（本轮正在跑）时**冻结**折叠态：既不再折新段，也不把已折段展开。后者是必需的
    // —— `plan_runs` 在 live 期间返回空 runs，若照常求差会把每个已折段发一条 `Clear`，于是
    // 用户每发一条消息，整列折叠段就展开一次、收口后再折回（大段布局抖动）。冻结只需保持
    // `prev.folded` 原样，代价是流式期间新出现的过程段要等收口那帧才折（本来也该如此）。
    let (fold_ops, folded) = if live_id.is_some() {
        (Vec::new(), prev.folded.clone())
    } else {
        let runs = plan_runs(&turns, None, session_id, fold_expanded, aborted_anchors);
        plan_fold_ops(&prev.folded, &runs, locale)
    };
    // 注意：`live_unchanged` **不能**把 `fold_ops` 纳入 —— 那个分支返回的计划本身就带
    // `fold_ops`，DOM 仍会应用它。若在这里因折叠变化而放行，就会掉进下面 `same_ids` 分支的
    // `plan_refresh_bodies`（+ 图片 blob 回收 / hydrate 重扫），即「点一下摘要白跑一趟」。
    // #712 起 refresh 只重建内容真的变了的消息，折叠变化自然落到空集 —— 但放行仍要付那两步
    // 判定与 `plan_touches_images`，所以照旧不放行。
    let live_unchanged =
        structural_noop && prev.committed_key == committed_key && prev.live_id == live_id;
    let live_parse = take_live_parse(&mut prev, live_id.as_deref());
    let mut next = next_mount_state(NextMountStateArgs {
        turns: &turns,
        messages,
        live_id: live_id.clone(),
        committed_key,
        live_chunks,
        live_parse,
        folded,
        // 默认只继承「指纹对得上」的认证（#712）；下面的 refresh 分支会整体重认证。
        body_fingerprints: carried_body_fingerprints(&prev, &turns),
        scan: Some(memo),
        ctx: &ctx,
    });

    if live_unchanged {
        return TuiSyncPlan {
            next,
            full_html: None,
            promote_id: None,
            append_sections: Vec::new(),
            refresh_bodies: Vec::new(),
            refresh_actions: Vec::new(),
            live,
            fold_ops,
        };
    }

    if same_ids && append_sections.is_empty() {
        // 这一帧的 DOM 就是当前内容（重建的 + 没变的都在内）→ 逐条重新认证。
        next.body_fingerprints = all_body_fingerprints(&turns);
        let refresh_bodies = plan_refresh_bodies(
            &prev,
            messages,
            live_id.as_deref(),
            promote_id.as_deref(),
            &ctx,
        );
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
            fold_ops,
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
        fold_ops,
    }
}

#[cfg(test)]
#[path = "transcript_sync_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "transcript_fold_tests.rs"]
mod fold_tests;

#[cfg(test)]
#[path = "transcript_scan_tests.rs"]
mod scan_tests;
