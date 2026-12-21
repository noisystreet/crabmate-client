//! transcript 挂载状态、DOM 计划类型与帧扫描缓存（从 `transcript_sync` 搬出，#712）。
//!
//! 为什么单独成文件：`transcript_sync.rs` 已顶到 920 行单文件硬帽，而 #712 要往挂载状态里加
//! 「per-message body 指纹」（收窄 `plan_refresh_bodies`）与「帧扫描缓存」（每帧不再重跑
//! `mountable_turns` + `committed_fingerprint`）两个字段。
//!
//! 两个指纹的**口径与 `committed_fingerprint` 一致**：只读标量（id / 长度 / 标志 / 状态），
//! **不读正文**。因此「同长度的正文改写」既不 bump `committed_key`、也不换 body 指纹 ——
//! 这是既有盲区，本模块不扩大它（正文流式增长一定会改长度）。

use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use super::body_parse_cache::TuiBodyParseCache;
use super::fold_sync::{FoldOp, FoldStamp};
use super::line_markdown::{TuiBodyChunks, TuiBodyPatch};
use super::section_html_cache::SectionHtmlCache;
use crate::storage::{StoredMessage, StoredMessageState};
use crate::stream_text_overlay::StreamTextOverlay;
use crate::visible_messages::tui_should_render_message;

/// 上一帧挂载状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuiMountState {
    pub session_id: String,
    /// 已挂载回合 id（顺序与 DOM 一致）。
    ///
    /// `Arc` 共享：帧之间 id 没变就直接复用上一帧这份（否则每帧 clone N 个 `String`，#741 ④）。
    pub mounted_ids: Arc<Vec<String>>,
    pub committed_key: u64,
    pub live_id: Option<String>,
    pub live_body: Option<TuiBodyChunks>,
    /// live 终答的增量解析缓存（已冻结块不重跑 Markdown）；随 session / live id 失效。
    pub live_parse: Option<TuiBodyParseCache>,
    /// live 工具行是否已挂载 details（用于决定 ToolRow vs ReplaceAll）。
    pub live_tool_has_details: Option<bool>,
    /// 上一帧已渲染的折叠段（差量同步的基准；`plan_fold_ops` 用它算最小操作集）。
    pub folded: Vec<FoldStamp>,
    /// 每个已挂载回合 body 的「已认证内容指纹」（与 `mounted_ids` 同序，#712）。
    ///
    /// `Some(fp)` = 该回合 DOM 里的 body 就是 `fp` 对应的那份内容；`None` = 未认证
    /// （下一次 `plan_refresh_bodies` 必重建）。靠它把「换一帧就重建全部历史 body」
    /// 收窄成「只重建内容真的变了的消息」。
    pub body_fingerprints: Vec<Option<u64>>,
    /// 帧扫描（`mountable_turns` + `committed_fingerprint`）的缓存（#712）。
    pub scan: Option<ScanMemo>,
    /// 全量重建时 section-HTML 的跨帧缓存（#741 ②）。`Arc` 共享：普通帧只克隆指针。
    pub section_html_cache: Arc<SectionHtmlCache>,
}

/// 一次 Effect 的 DOM 计划（可组合：先 promote / 插入 / 追加，再 live / refresh patch）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TuiSyncPlan {
    pub next: TuiMountState,
    /// 非空则整段替换 transcript，忽略其余局部字段。
    pub full_html: Option<String>,
    pub promote_id: Option<String>,
    pub append_sections: Vec<String>,
    /// 插进 transcript **中间**的新回合段（#741 ①）。与 [`Self::append_sections`] 分开：
    /// 那边是「追加到末尾」（顺序天然对），这边带锚点，落地时插在锚点 wrap 之前。
    pub insert_sections: Vec<NewSection>,
    /// 同结构下刷新已挂载回合 body（不拆 section）。
    pub refresh_bodies: Vec<LiveBodyPlan>,
    /// 刷新回合下方操作条（状态变化：loading→done / error）。
    pub refresh_actions: Vec<TurnActionsPlan>,
    pub live: Option<LiveBodyPlan>,
    /// 过程段折叠的增量操作（在 promote/append 之后、body patch 之前应用）。
    pub fold_ops: Vec<FoldOp>,
}

/// 一个要插进 transcript 中间的新回合段（#741 ①）。
///
/// 为什么不是直接「追加 + 重排」：轮内声明工具调用时 `insert_declared_tool` 把工具行 push
/// 进 messages、再 `pin_loading_tail_in_messages` 把 loading 尾泡挪到末尾，顺序从
/// `[…, 尾泡]` 变 `[…, 工具行, 尾泡]` —— 已挂载 id 不再是前缀。落地只插工具行那一节
/// （`insertAdjacentHTML("beforebegin", …)` 到锚点 wrap 之前），尾泡原地不动。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NewSection {
    /// 插在这条已挂载消息的 wrap 之前（`fold_sync::find_turn_wrap` 的锚）。
    pub before_id: String,
    pub html: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveBodyPlan {
    pub message_id: String,
    pub patch: TuiBodyPatch,
    /// Incremental 应用时读取（与 [`TuiBodyChunks::markdown_render`] 同源，不放在 patch 里重复）。
    pub markdown_render: bool,
    /// 答案段该不该藏（#795 / #798 s2-b）：这段 live 正文已由某条**成稿**助手行持有 →
    /// 尾泡的 answer 段加 `chat-tui-turn--hidden`，**不动任何状态**。`None` = 本帧不判定。
    pub answer_hidden: Option<bool>,
    /// 这条消息此刻**仍是 `Loading`** 吗（→ `<section>` 上的 `is-loading` 呼吸灯该不该留）。
    ///
    /// body 补丁只换 `.chat-tui-body` 的内容，**不碰** section 的 class；此前只有 promote
    /// 那一击会摘 `is-loading`。于是「Loading 时挂上、随后只走 refresh」的那一行 —— 工具结果
    /// 落定就走这条 —— class 会永远留在 DOM 上：已经完成的工具行还在呼吸，和后面的思考气泡
    /// 一起亮。
    pub loading: bool,
}

/// 只填 `message_id` / `markdown_render` / `patch` 三个入参的 [`LiveBodyPlan`] 构造。
///
/// 与 [`LiveBodyPlan::loading`] 一起放在这里（而不是留 `transcript_sync`）：那个文件顶到
/// 920 行硬帽，而这两样都是「计划长什么样」的纯值构造。
pub(crate) fn live_body_plan(
    message_id: &str,
    markdown_render: bool,
    patch: TuiBodyPatch,
    loading: bool,
    answer_hidden: Option<bool>,
) -> LiveBodyPlan {
    LiveBodyPlan {
        message_id: message_id.to_string(),
        patch,
        markdown_render,
        loading,
        answer_hidden,
    }
}

/// 上一帧的 live 行、这一帧不再是 live → 它是本帧的 promote 目标（要摘 live / loading 标记）。
pub(crate) fn promote_id_from(prev: &TuiMountState, live_id: Option<&str>) -> Option<String> {
    prev.live_id
        .as_ref()
        .filter(|prev_live| live_id != Some(prev_live.as_str()))
        .cloned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TurnActionsPlan {
    pub message_id: String,
    pub html: String,
}

/// 一次 `mountable_turns` + `committed_fingerprint` 扫描的结果，带形状键（#712）。
///
/// `key` 命中上一帧就复用 `indices` / `committed_key`：流的每一帧只动 live 消息与 overlay
/// 的正文，而形状键只读长度 / 标志 / 状态 —— 所以流式期间它是**常量**。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScanMemo {
    /// [`scan_shape_key`] 的结果。
    pub key: u64,
    /// 可挂载回合的原始下标（`mounted_ids` 与 `mounted_turns` 的来源）。
    /// `Arc` 共享：形状键命中时整份 `ScanMemo` 的 clone 只多一个引用计数（#741 ④）。
    pub indices: Arc<Vec<usize>>,
    /// 非 live 消息的提交指纹（`committed_fingerprint` 的结果）。
    pub committed_key: u64,
}

impl ScanMemo {
    /// 把缓存的下标还原成 `mountable_turns` 的形态（沿用既有调用点）。
    ///
    /// 形状键已含 `messages.len()`，所以 `get` 落空只会出现在缓存被外部拼错时 —— 按「没这个回合」
    /// 处理，不 panic。
    #[must_use]
    pub(crate) fn turns<'a>(
        &self,
        messages: &'a [StoredMessage],
    ) -> Vec<(usize, &'a StoredMessage)> {
        self.indices
            .iter()
            .filter_map(|&idx| messages.get(idx).map(|m| (idx, m)))
            .collect()
    }
}

/// 单条消息的 body 内容指纹（#712）：`plan_refresh_bodies` 只重建指纹变了的消息。
///
/// 口径 = `committed_fingerprint` 的逐条版本（长度 / 标志 / 状态），另带 role 与工具标识：
/// body 的渲染结果由它们决定。
#[must_use]
pub(crate) fn message_body_fingerprint(message: &StoredMessage) -> u64 {
    let mut h = DefaultHasher::new();
    message.id.hash(&mut h);
    message.role.hash(&mut h);
    message.text.len().hash(&mut h);
    message.reasoning_text.len().hash(&mut h);
    message.is_tool.hash(&mut h);
    message.image_urls.len().hash(&mut h);
    message.tool_call_id.hash(&mut h);
    message.tool_name.hash(&mut h);
    state_key(message).hash(&mut h);
    h.finish()
}

/// 每帧扫描的廉价形状键（#712）：只读标量（长度 / 标志 / 状态），不碰正文、不解析 JSON。
///
/// 覆盖 `mountable_turns` 与 `committed_fingerprint` 的全部入参 —— 含
/// `tui_empty_shell_has_overlay_text` 只看的那一个布尔（overlay 是否带非空正文），
/// 所以 overlay 正文再长也不会让键失效。
#[must_use]
pub(crate) fn scan_shape_key(
    messages: &[StoredMessage],
    session_id: &str,
    overlay: Option<&StreamTextOverlay>,
    show_turn_context_inject: bool,
    live_id: Option<&str>,
) -> u64 {
    let mut h = DefaultHasher::new();
    session_id.hash(&mut h);
    show_turn_context_inject.hash(&mut h);
    live_id.hash(&mut h);
    match overlay {
        Some(o) => {
            1u8.hash(&mut h);
            o.session_id.hash(&mut h);
            o.message_id.hash(&mut h);
            overlay_has_text(o).hash(&mut h);
        }
        None => 0u8.hash(&mut h),
    }
    messages.len().hash(&mut h);
    for m in messages {
        m.id.hash(&mut h);
        m.role.hash(&mut h);
        m.text.len().hash(&mut h);
        m.reasoning_text.len().hash(&mut h);
        m.is_tool.hash(&mut h);
        // 图片 URL 只算长度：`committed_fingerprint` 会逐字节哈希，这里留个便宜的替身。
        m.image_urls.len().hash(&mut h);
        for url in &m.image_urls {
            url.len().hash(&mut h);
        }
        m.tool_call_id.hash(&mut h);
        m.tool_name.hash(&mut h);
        state_key(m).hash(&mut h);
    }
    h.finish()
}

/// overlay 是否带（trim 后）非空正文 —— 与 `visible_messages::tui_empty_shell_has_overlay_text`
/// 同一判据（那边是私有函数，这里只需布尔，不复用它）。
fn overlay_has_text(o: &StreamTextOverlay) -> bool {
    !o.answer.trim().is_empty() || !o.reasoning.trim().is_empty()
}

/// 消息状态的稳定标识（`None` / `to_wire()`），两个指纹共用的口径。
fn state_key(message: &StoredMessage) -> Option<String> {
    message.state.as_ref().map(StoredMessageState::to_wire)
}

/// 当前 live（loading 尾泡）行 id：overlay 指的那条若还在（且是 loading）就是它，
/// 否则取最后一条 loading 助手行。
///
/// 从 `transcript_sync` 搬入（#801）：那里顶到 920 行硬帽，而这条判定与
/// [`mountable_turns`] / [`scan_turns`] 同属「帧扫描」口径。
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

/// 可挂载回合（跳过空助手壳；保留原始下标供操作条）。
///
/// 与 `committed_fingerprint` 一样属于「帧扫描」：从 `transcript_sync` 搬入（#712），
/// 好让扫描的缓存（[`scan_turns`]）与它俩就近。
pub(crate) fn mountable_turns<'a>(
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

/// 非 live 消息的提交指纹：长度 / 标志 / 状态 / 图片 URL 字节，任一变化即换值。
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

/// 上一帧**已认证**的 body 指纹表（id → 指纹；`None` 项不进表）。
pub(crate) fn certified_fingerprints(prev: &TuiMountState) -> HashMap<&str, u64> {
    prev.mounted_ids
        .iter()
        .zip(prev.body_fingerprints.iter())
        .filter_map(|(id, fp)| fp.map(|fp| (id.as_str(), fp)))
        .collect()
}

/// 所有已挂载回合都按**当前内容**认证（全量重建 / refresh 两种「DOM 已按当前内容写」的路径）。
pub(crate) fn all_body_fingerprints(turns: &[(usize, &StoredMessage)]) -> Vec<Option<u64>> {
    turns
        .iter()
        .map(|(_, m)| Some(message_body_fingerprint(m)))
        .collect()
}

/// 逐回合的 body 指纹账本。
///
/// - 上一帧认证过、且内容指纹没变 → 继续认证；
/// - **本帧新增**的回合 → 认证（`new_turn_sections` 的 section 就是按当前内容渲染的，
///   不认证就会在收尾帧把它白重建一次 —— tool 密集的一轮里每行都白跑一遍 Markdown）；
/// - 其余留 `None`（内容变了 / 未认证 → 下一次 `plan_refresh_bodies` 必重建）。
///
/// 前提：形状判定（[`plan_new_sections_shape`]，它 `None` 时走整段重建）已保证
/// `prev.mounted_ids` 是 `turns` 的**子序列**，所以「不在 `prev.mounted_ids` 里」⟺
/// 「本帧被 `new_turn_sections` 渲染（追加到末尾 或 插进中间）」。
///
/// #712：帧与帧之间不再「全列认账」—— 只有指纹对得上的回合才继承上一帧的认证。
///
/// #741 ④：实现按这条子序列**顺次扫**（不建 HashMap / HashSet）。代价是前提一旦被破坏会
/// **静默错配**（`j` 不前进 → 后面的回合拿到错位的上一帧指纹），不是「按 id 查不到就当新行」；
/// 要改调用顺序，先看 [`plan_new_sections_shape`] 的保证还在不在。
pub(crate) fn carried_body_fingerprints(
    prev: &TuiMountState,
    turns: &[(usize, &StoredMessage)],
) -> Vec<Option<u64>> {
    // `prev.mounted_ids` 是 `turns` 的子序列（形状判定 `plan_new_sections_shape` 已保证）：
    // 顺次走一遍即可 —— 不必每帧建 HashMap（id → 指纹）+ HashSet（已挂载 id）再逐条查（#741 ④）。
    let mut out: Vec<Option<u64>> = Vec::with_capacity(turns.len());
    let mut j = 0usize;
    for (_, m) in turns {
        let fp = message_body_fingerprint(m);
        if j < prev.mounted_ids.len() && prev.mounted_ids[j] == m.id {
            // 上一帧挂载过：只有指纹对得上才继承认证。
            let prev_fp = prev.body_fingerprints.get(j).copied().flatten();
            out.push(match prev_fp {
                Some(prev_fp) if prev_fp == fp => Some(fp),
                _ => None,
            });
            j += 1;
        } else {
            // 不在上一帧的已挂载集合里 → 本帧新增的 section（就是按当前内容渲染的）→ 认证。
            out.push(Some(fp));
        }
    }
    out
}

/// 本帧的已挂载 id：`same_turn_ids` 时复用上一帧那份（`Arc` 共享），否则按 `turns` 重建（#741 ④）。
pub(crate) fn mounted_ids_for_frame(
    prev: &TuiMountState,
    turns: &[(usize, &StoredMessage)],
    same_ids: bool,
) -> Arc<Vec<String>> {
    if same_ids {
        Arc::clone(&prev.mounted_ids)
    } else {
        Arc::new(turns.iter().map(|(_, m)| m.id.clone()).collect())
    }
}

/// 帧扫描（#712）：形状键命中上一帧缓存就复用，不再逐消息跑 `tui_should_render_message`
/// （内含 `timeline_scan` 的 contains / JSON 试探）与 [`committed_fingerprint`]
/// （含 `image_urls` 逐字节哈希）。流式每帧只动 live 正文 → 键不变 → 整个扫描被跳过。
///
/// 副作用提醒：命中缓存时 `tui_should_render_message` 里的
/// `layout_debug_counters::note_empty_shell_skip()` 也不会被调用（空壳跳过计数会少记）——
/// 纯调试计数，不影响判定。
pub(crate) fn scan_turns(
    prev: Option<&ScanMemo>,
    key: u64,
    messages: &[StoredMessage],
    session_id: &str,
    overlay: Option<&StreamTextOverlay>,
    show_turn_context_inject: bool,
    live_id: Option<&str>,
) -> ScanMemo {
    if let Some(prev) = prev
        && prev.key == key
    {
        return prev.clone();
    }
    let turns = mountable_turns(messages, session_id, overlay, show_turn_context_inject);
    ScanMemo {
        key,
        committed_key: committed_fingerprint(&turns, live_id),
        indices: Arc::new(turns.iter().map(|(idx, _)| *idx).collect()),
    }
}

/// 本帧「新增回合段」的形状判定（#741 ①）：`Some` 时给出**每个新段**的
/// `(turns 下标, 锚点)`，锚点 `None` = 追加到末尾、`Some(id)` = 插在该已挂载消息的 wrap 之前。
///
/// 认的形状 =「`prev.mounted_ids` 是 `turns` 的**子序列**（顺序不变），且**中间插入**的锚点
/// 只能是 live 尾泡 `live_id`」。为什么只认这一个：轮内声明工具调用时
/// `insert_declared_tool` 把工具行 push 进 messages、再 `pin_loading_tail_in_messages` 把
/// loading 尾泡挪到末尾，顺序由 `[…, 尾泡]` 变 `[…, 工具行, 尾泡]` —— 已挂载 id 不再是
/// 前缀，而这每声明一次工具就来一次（整段重建的常客）。
///
/// `None` 覆盖了旧的 `must_full_rebuild` 全部判据（换会话 / 已挂载回退 / 长度缩水 / 前缀破坏），
/// 也包含「中间插入但锚点不是 live 尾泡」这种形状（水合向前插一页、消息被过滤、顺序错乱）——
/// 那些照旧走整段重建。
#[must_use]
pub(crate) fn plan_new_sections_shape(
    prev: &TuiMountState,
    turns: &[(usize, &StoredMessage)],
    session_id: &str,
    live_id: Option<&str>,
) -> Option<Vec<(usize, Option<String>)>> {
    if prev.session_id != session_id {
        return None;
    }
    let mounted: HashSet<&str> = prev.mounted_ids.iter().map(String::as_str).collect();
    let mut j = 0usize;
    let mut out = Vec::new();
    for (idx, (_, message)) in turns.iter().enumerate() {
        if j < prev.mounted_ids.len() && prev.mounted_ids[j] == message.id {
            j += 1;
            continue;
        }
        // 已挂载的 id 出现在不该在的位置（顺序错乱 / 重复）→ 不认。
        if mounted.contains(message.id.as_str()) {
            return None;
        }
        let anchor = prev.mounted_ids.get(j).cloned();
        if let Some(a) = &anchor
            && live_id != Some(a.as_str())
        {
            return None;
        }
        out.push((idx, anchor));
    }
    // 还有已挂载的回合没被新的 turns 覆盖（消息被过滤 / 会话被清）→ 不认。
    if j != prev.mounted_ids.len() {
        return None;
    }
    Some(out)
}
