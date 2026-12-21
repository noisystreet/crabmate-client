//! 思维链折叠块：展示拆分（思维链, 终答）与 `<details>` 折叠块数据组装。
//!
//! 从 `tui_transcript_sync` 拆出，控制该文件行数与函数形参数目（fn-param / fn-nloc ratchet）。

use std::sync::Arc;

use crate::i18n::Locale;
use crate::markdown::plaintext_to_safe_html;
use crate::storage::StoredMessage;
use crate::stream_text_overlay::{
    StreamTextOverlay, message_think_answer_for_display_including_stream_overlay,
};
use wasm_bindgen::JsCast;

use super::body_parse_cache::{
    TuiBodyParseCache, parse_think_chunks_full, parse_think_chunks_incremental,
};
use super::line_markdown::{THINK_TAIL_ATTR, ThinkBlock, render_open_active_html};
use crate::domain::answer_claim::{AnswerHide, answer_hide};

/// 与 [`crate::stream_text_overlay::message_text_for_display_including_stream_overlay`] 相同的
/// 合并规则，但返回拆分后的（思维链, 终答），供折叠思考块渲染。
pub(super) fn message_think_answer_display_text(
    message: &StoredMessage,
    session_id: &str,
    overlay: Option<&StreamTextOverlay>,
    locale: Locale,
    apply_assistant_display_filters: bool,
) -> (String, String) {
    message_think_answer_for_display_including_stream_overlay(
        message,
        overlay,
        session_id,
        locale,
        apply_assistant_display_filters,
    )
}

/// 组装思维链折叠块渲染数据（`summary_html` 带 i18n 标签，正文按块持有）。
///
/// 有缓存时只吸收新增行（[`parse_think_chunks_incremental`]），无缓存（历史消息 / 整段重建）
/// 走全量块解析 —— 两条路径产出**同一份** HTML（冻结块 + 活跃尾块）。
/// `summary_html` 稳定且不参与增量比较，避免每帧重渲整个 `<details>`。
pub(super) fn build_think_block(
    thinking: &str,
    open: bool,
    opts: ThinkBlockOpts,
    cache: Option<&mut TuiBodyParseCache>,
) -> ThinkBlock {
    let label = plaintext_to_safe_html(crate::i18n::chat_thinking_label(opts.locale));
    let (closed, open_plain) = think_body_chunks(thinking, opts, cache);
    ThinkBlock {
        open,
        summary_html: format!("<summary class=\"chat-tui-think-summary\">{label}</summary>"),
        closed,
        open_plain,
        markdown_render: opts.markdown_render,
    }
}

/// [`build_think_block`] 的渲染开关袋（避免形参超 frontend clippy 上限）。
#[derive(Clone, Copy)]
pub(super) struct ThinkBlockOpts {
    pub markdown_render: bool,
    /// 非 loading 消息：活跃末块也收口成冻结块（与整段 `to_safe_html` 同位）。
    pub finalize_open_block: bool,
    pub locale: Locale,
}

/// 思考正文的块化。`markdown_render=false` 时整段纯文本转义、**不切块**
/// —— 纯文本模式下换行靠 `<br />`，切块会把块间的换行吃掉。
fn think_body_chunks(
    thinking: &str,
    opts: ThinkBlockOpts,
    cache: Option<&mut TuiBodyParseCache>,
) -> (Vec<Arc<String>>, Option<String>) {
    if !opts.markdown_render {
        return (Vec::new(), Some(thinking.to_string()));
    }
    let chunks = match cache {
        Some(cache) => parse_think_chunks_incremental(cache, thinking, opts.finalize_open_block),
        None => parse_think_chunks_full(thinking, opts.finalize_open_block, opts.markdown_render),
    };
    (chunks.closed, chunks.open_plain)
}

/// 思维链流式正文的增量应用：追加新冻结块、只替换活跃尾块（[`THINK_TAIL_ATTR`] 锚点）。
///
/// 整段 `set_inner_html` 会把长思考的 DOM 每帧重建（#711），故与终答同型只做尾部追加。
pub(super) fn apply_think_body_tail(
    think_body: &web_sys::HtmlElement,
    append_closed: &[Arc<String>],
    open_plain: Option<&str>,
    markdown_render: bool,
) -> bool {
    let Some(tail) = ensure_think_tail(think_body) else {
        return false;
    };
    for chunk in append_closed {
        // 冻结块插在尾块**之前**，尾块恒为最后一个子节点。
        if tail
            .insert_adjacent_html("beforebegin", chunk.as_str())
            .is_err()
        {
            return false;
        }
    }
    let html = match open_plain {
        Some(plain) => render_open_active_html(plain, markdown_render),
        None => String::new(),
    };
    if tail.inner_html() != html {
        tail.set_inner_html(&html);
    }
    true
}

/// 定位 / 创建思考正文的尾块锚点（始终是 `.chat-tui-think-body` 的最后一个子节点）。
fn ensure_think_tail(think_body: &web_sys::HtmlElement) -> Option<web_sys::HtmlElement> {
    if let Some(existing) = think_body
        .query_selector(&format!("[{THINK_TAIL_ATTR}]"))
        .ok()
        .flatten()
        .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
    {
        return Some(existing);
    }
    let tail = think_body
        .owner_document()?
        .create_element("span")
        .ok()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    let _ = tail.set_attribute(THINK_TAIL_ATTR, "");
    let _ = think_body.append_child(&tail);
    Some(tail)
}

/// 思考段（独立气泡）section 的 class 标识。
pub(super) const THINK_SECTION_CLASS: &str = "chat-tui-turn--think";

/// 更新/创建回合 wrap 内的思考段；`None` 时移除思考段。
///
/// 仅被 `TuiBodyPatch::ReplaceAll`（结构变化：think 出现/消失、open 翻转、刷新）调用；
/// 流式正文走定向 `ThinkBody`（不经过此处）。返回是否成功。
pub(super) fn update_think_section(
    wrap: &web_sys::HtmlElement,
    block: Option<&ThinkBlock>,
) -> bool {
    let Some(block) = block else {
        if let Some(existing) = wrap.query_selector(".chat-tui-turn--think").ok().flatten() {
            existing.remove();
        }
        return true;
    };
    if let Some(existing) = wrap.query_selector(".chat-tui-turn--think").ok().flatten() {
        // 定向更新而非整段重建：思考完成收起 / 手动展开时只翻转 open 属性，
        // 避免 WebKit 下 set_inner_html 重建 <details> 造成的闪烁（消息块先消失再出现）。
        let Some(details) = existing
            .query_selector(".chat-tui-think")
            .ok()
            .flatten()
            .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
        else {
            // DOM 结构异常（缺 details）→ 整段重建兜底。
            existing.set_inner_html(&format!(
                "<div class=\"chat-tui-body chat-tui-body--think\">{}</div>",
                block.to_details_html()
            ));
            return true;
        };
        if block.open {
            let _ = details.set_attribute("open", "");
        } else {
            let _ = details.remove_attribute("open");
        }
        if let Some(summary) = details
            .query_selector(".chat-tui-think-summary")
            .ok()
            .flatten()
            .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            && summary.outer_html() != block.summary_html
        {
            // summary 变化（如 i18n 切换）时按需同步，通常不发生。
            summary.set_outer_html(&block.summary_html);
        }
        if let Some(body) = details
            .query_selector(".chat-tui-think-body")
            .ok()
            .flatten()
            .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
        {
            // 思考正文变化（刷新/重读）时按需更新；finalize 收起时通常与流式一致。
            // 这里只在整段重建路径上，按字节比较整份 HTML 是可接受的（非每帧）。
            let body_html = block.body_html();
            if body.inner_html() != body_html {
                body.set_inner_html(&body_html);
            }
        }
        return true;
    }
    // 首次插入（think 流式中途出现）：带上 data-tui-msg-id，保持点击/菜单定位一致。
    let id_attr = wrap
        .get_attribute("data-tui-wrap-id")
        .filter(|id| !id.is_empty())
        .map(|id| format!(" data-tui-msg-id=\"{}\"", plaintext_to_safe_html(&id)))
        .unwrap_or_default();
    let section_html = format!(
        "<section class=\"chat-tui-turn chat-tui-turn--assistant {THINK_SECTION_CLASS}\"{id_attr}>\
         <div class=\"chat-tui-body chat-tui-body--think\">{}</div>\
         </section>",
        block.to_details_html()
    );
    // 插到 role 块之后（正文段之前）。
    match wrap.query_selector(".chat-tui-role").ok().flatten() {
        Some(role) => role.insert_adjacent_html("afterend", &section_html).is_ok(),
        None => wrap
            .insert_adjacent_html("afterbegin", &section_html)
            .is_ok(),
    }
}

/// 这段 live 正文是否已由**本回合投影行**（旁白 `turn-commentary-*` / 终答 `turn-final-answer`）接管
/// → 本行 answer 段藏起来，不画第二遍（#795 / #798 s2-b / **#801 改身份判据**）。
///
/// 判据是**身份**不是文本：状态机在「把 overlay 正文移交给某条投影行」那一刻把接管方行 id
/// 写进 `ctx.answer_claim`（新段 / 工具批收尾 / 流结束清），这里只调
/// [`answer_hide`]。校验不过（换会话 / 换了 live 行 / 接管方行没了 / 正文空 / 非投影键）
/// 一律 `false` —— 宁可不藏（最坏回到「同文两个气泡」），也不能藏掉唯一那份正文（#796 的教训）。
///
/// 只读判定：不改状态、不清 overlay（清数据必须有接管方，见 #798 原则 3）。
pub(super) fn live_answer_owned_elsewhere(
    message: &StoredMessage,
    messages: &[StoredMessage],
    ctx: &super::transcript_sync::TuiRenderCtx<'_>,
) -> bool {
    let owned = matches!(
        answer_hide(
            messages,
            ctx.session_id,
            message.id.as_str(),
            ctx.answer_claim
        ),
        AnswerHide::HideOwned(_)
    );
    // #801 读数：claim 在、却判不出接管方（换会话 / 换了 live 行 / 接管方行没了或空了）
    // → 这一次是 fail-open 不藏。没有它，「为什么又画了两遍」只能靠读代码。
    if !owned && ctx.answer_claim.is_some() {
        crate::layout_debug_counters::note_answer_claim_ignored();
    }
    owned
}
