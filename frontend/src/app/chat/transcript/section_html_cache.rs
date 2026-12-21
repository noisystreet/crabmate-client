//! 全量重建时 section-HTML 的跨帧缓存（#741 ②）。
//!
//! 整段重建最贵的一段是「对每个回合重跑 Markdown 解析 + 拼 HTML」：换会话、水合前插一页、
//! 过滤变化都会对**全部**历史回合重来一次（`transcript_sync::build_tui_transcript_html`）。
//! 这里按 message id 记住上一帧渲染出的 wrap HTML，只有「内容指纹 + 渲染开关 + 这一段的
//! 变形键（下标 / 折叠 / 思考块展开）」全一致才复用。
//!
//! 换开关（locale / `markdown_render` / 三张 tool 表 / …）→ 整表作废：不同开关渲染出的
//! HTML 不一样，混用就是陈旧 DOM。**live 那条消息不进缓存**（每帧都在变，见调用点）。

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::i18n::Locale;
use crate::storage::StoredMessage;

use super::mount_state::message_body_fingerprint;
use super::transcript_sync::TuiRenderCtx;

/// 全量重建时 section-HTML 的跨帧缓存。
///
/// `Arc` 共享：普通帧只 `Arc::clone` 上一帧那张（不复制表），只有整段重建那一帧才
/// `seeded` 出一张新表。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SectionHtmlCache {
    /// 渲染开关指纹（[`render_switches_key`]）：不一致 → 旧条目一条都不继承。
    switches: u64,
    /// message id → 上一次渲染的 wrap HTML。
    entries: HashMap<String, CachedSection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedSection {
    /// 这一条消息的变形键（[`section_cache_key`]）。
    key: u64,
    html: Arc<str>,
}

impl SectionHtmlCache {
    /// 从上一帧那张表开一张新表：开关一致就继承它的条目（`Arc<str>` 克隆，不重解析），
    /// 不一致就空表（= 全部重渲染，安全侧）。
    #[must_use]
    pub(crate) fn seeded(prev: &SectionHtmlCache, switches: u64) -> Self {
        if prev.switches == switches {
            Self {
                switches,
                entries: prev.entries.clone(),
            }
        } else {
            Self::empty(switches)
        }
    }

    /// 空表（第一帧 / 没有上一帧可继承）。
    #[must_use]
    pub(crate) fn empty(switches: u64) -> Self {
        Self {
            switches,
            entries: HashMap::new(),
        }
    }

    /// 只保留这一轮出现过的 id：早先快照（别的会话 / 已删消息）的条目留着就是占着 HTML 内存。
    pub(crate) fn retain_ids<'a>(&mut self, ids: impl Iterator<Item = &'a str>) {
        let keep: std::collections::HashSet<&str> = ids.collect();
        self.entries.retain(|id, _| keep.contains(id.as_str()));
    }

    /// `id` 的缓存 HTML（只有测试在看：断言「重建帧复用的是同一份 `Arc`」）。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn html_of(&self, id: &str) -> Option<&Arc<str>> {
        self.entries.get(id).map(|e| &e.html)
    }

    /// 这条消息的 wrap HTML：`key` 对得上就复用上一帧的，否则调 `render` 并记下。
    pub(crate) fn get_or_render(
        &mut self,
        id: &str,
        key: u64,
        render: impl FnOnce() -> String,
    ) -> Arc<str> {
        if let Some(e) = self.entries.get(id)
            && e.key == key
        {
            return Arc::clone(&e.html);
        }
        let html: Arc<str> = Arc::from(render());
        self.entries.insert(
            id.to_string(),
            CachedSection {
                key,
                html: Arc::clone(&html),
            },
        );
        html
    }
}

/// `message` 是不是当前 overlay 的目标（`body_chunks` 会把 overlay 正文拼进它的 HTML）。
///
/// 缓存 key 里**没有** overlay 内容，所以这条消息不能进缓存 —— 而 `live_message_id` 只在它
/// 处于 `Loading` 时才选它，两者并不等价（过渡窗口里 overlay 可能还挂在非 Loading 消息上）。
#[must_use]
pub(crate) fn is_overlay_target(message: &StoredMessage, ctx: &TuiRenderCtx<'_>) -> bool {
    ctx.overlay
        .is_some_and(|o| o.session_id == ctx.session_id && o.message_id == message.id)
}

/// 一条消息的变形键：内容指纹 + 写进 HTML 的那几样位置/状态（下标、折叠、思考块展开）。
///
/// 内容指纹口径同 `message_body_fingerprint`（长度 / 标志 / 状态 / role / 工具标识）——
/// 正文同长度改写是既有盲区，本缓存不扩大它。
#[must_use]
pub(crate) fn section_cache_key(
    message: &StoredMessage,
    msg_idx: usize,
    folded: bool,
    ctx: &TuiRenderCtx<'_>,
) -> u64 {
    let mut h = DefaultHasher::new();
    message_body_fingerprint(message).hash(&mut h);
    msg_idx.hash(&mut h);
    folded.hash(&mut h);
    ctx.think_open.contains(&message.id).hash(&mut h);
    h.finish()
}

/// 把渲染开关压成一个指纹（每次整段重建算一次 —— 重建本来就不频繁）。
///
/// 三张表（`tool_chunks` / `tool_jobs` / `tool_file_paths`）的迭代顺序不定 → 逐项 hash
/// 再累加（顺序无关）。`tool_jobs` 的 `ToolJobState` 没有 `Hash`，用 `Debug` 文本兜底。
/// `overlay` 只算「挂在谁身上」：它的**正文**只影响 live 那条消息，而 live 不进缓存。
#[must_use]
pub(crate) fn render_switches_key(ctx: &TuiRenderCtx<'_>) -> u64 {
    let mut h = DefaultHasher::new();
    ctx.session_id.hash(&mut h);
    // `Locale` 没派 `Hash`：两态映射成 bool。
    matches!(ctx.locale, Locale::En).hash(&mut h);
    ctx.apply_filters.hash(&mut h);
    ctx.markdown_render.hash(&mut h);
    ctx.show_turn_context_inject.hash(&mut h);
    ctx.open_file_enabled.hash(&mut h);
    ctx.overlay
        .map(|o| (o.session_id.as_str(), o.message_id.as_str()))
        .hash(&mut h);
    let mut acc: u64 = 0;
    for (k, v) in ctx.tool_chunks {
        acc = acc.wrapping_add(str_pair_hash(k, v));
    }
    for (k, v) in ctx.tool_file_paths {
        acc = acc.wrapping_add(str_pair_hash(k, v));
    }
    for (k, job) in ctx.tool_jobs {
        acc = acc.wrapping_add(str_pair_hash(k, &format!("{job:?}")));
    }
    acc.hash(&mut h);
    h.finish()
}

fn str_pair_hash(k: &str, v: &str) -> u64 {
    let mut h = DefaultHasher::new();
    k.hash(&mut h);
    v.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlay_of(session: &str, message: &str) -> crate::stream_text_overlay::StreamTextOverlay {
        crate::stream_text_overlay::StreamTextOverlay {
            session_id: session.to_string(),
            message_id: message.to_string(),
            answer: "x".to_string(),
            reasoning: String::new(),
        }
    }

    fn msg(id: &str) -> StoredMessage {
        StoredMessage {
            id: id.to_string(),
            role: "assistant".to_string(),
            text: "t".to_string(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        }
    }

    /// overlay 目标是被「拼了 overlay 正文」的那条 —— 与 `live_message_id`（还要求 Loading）不等价，
    /// 所以缓存排除条件必须按 overlay 目标判，不能只看 `is_live`。
    #[test]
    fn overlay_target_is_that_message_only() {
        let chunks: HashMap<String, String> = HashMap::new();
        let jobs: HashMap<String, crate::sse_dispatch::ToolJobState> = HashMap::new();
        let paths: HashMap<String, String> = HashMap::new();
        let think: std::collections::HashSet<String> = std::collections::HashSet::new();
        let fold: std::collections::HashSet<String> = std::collections::HashSet::new();
        let ov = overlay_of("s1", "a1");
        let ctx = TuiRenderCtx {
            session_id: "s1",
            overlay: Some(&ov),
            locale: Locale::ZhHans,
            apply_filters: false,
            markdown_render: true,
            show_turn_context_inject: false,
            tool_chunks: &chunks,
            tool_jobs: &jobs,
            tool_file_paths: &paths,
            open_file_enabled: false,
            think_open: &think,
            fold_expanded: &fold,
            aborted_anchors: &[],
            answer_claim: None,
        };

        assert!(is_overlay_target(&msg("a1"), &ctx));
        assert!(
            !is_overlay_target(&msg("a2"), &ctx),
            "别的消息不该被当成 overlay 目标"
        );
    }

    #[test]
    fn same_key_reuses_html_and_a_new_key_rerenders() {
        let mut cache = SectionHtmlCache::empty(1);
        let mut renders = 0usize;
        let a = cache.get_or_render("m1", 7, || {
            renders += 1;
            "<div>甲</div>".to_string()
        });
        let b = cache.get_or_render("m1", 7, || {
            renders += 1;
            "<div>乙</div>".to_string()
        });
        assert_eq!(renders, 1, "同一个 key 不该重渲染");
        assert_eq!(&*a, "<div>甲</div>");
        assert_eq!(a, b);

        // 变形键变了（下标 / 折叠 / 内容）→ 必须重渲染。
        let c = cache.get_or_render("m1", 8, || {
            renders += 1;
            "<div>丙</div>".to_string()
        });
        assert_eq!(renders, 2);
        assert_eq!(&*c, "<div>丙</div>");
    }

    #[test]
    fn seeded_inherits_only_when_switches_match() {
        let mut cache = SectionHtmlCache::empty(0xaa);
        let _ = cache.get_or_render("m1", 1, || "<div/>".to_string());

        // 同一组开关：继承（不重渲染）。
        let mut same = SectionHtmlCache::seeded(&cache, 0xaa);
        assert_eq!(
            same.get_or_render("m1", 1, || panic!("继承的条目不该重渲染")),
            std::sync::Arc::from("<div/>")
        );

        // 开关变了：旧条目全丢，必须重渲染。
        let mut other = SectionHtmlCache::seeded(&cache, 0xbb);
        assert_eq!(
            &*other.get_or_render("m1", 1, || "<div>新</div>".to_string()),
            "<div>新</div>"
        );
    }
}
