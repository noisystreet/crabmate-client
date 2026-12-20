//! 终端流按**块** Markdown：已闭合块做安全 HTML（冻结，增量只 append）；
//! 活跃末块做**流式安全**行内增强（成对 `**` / `*` / `` ` `` / `~~` / `[text](url)` 才着色；半截标记保持字面量）；
//! 未闭合围栏仍纯文本。段落/表格/列表/引用在空行或块类型切换时才冻结，避免终态全文重渲抖动。

use std::sync::Arc;

use crate::markdown::blocks::{BlockSplitter, SealedBlock, fence_marker_str, parse_fence_line};
use crate::markdown::{plaintext_to_safe_html, stream_inline_safe_html, to_safe_html};

/// 活跃块是否为未闭合围栏缓冲（须 `textContent`，禁止行内 HTML）。
#[must_use]
pub fn open_block_is_fence_buffer(text: &str) -> bool {
    let first = text.split('\n').next().unwrap_or(text);
    parse_fence_line(first).is_some()
}

/// 活跃块写入 DOM / `to_inner_html`。
///
/// `markdown_render=false` 时全程纯文本转义（含活跃块，对齐 `CM_WEB_DISABLE_MARKDOWN`）。
#[must_use]
pub fn render_open_active_html(text: &str, markdown_render: bool) -> String {
    if !markdown_render || open_block_is_fence_buffer(text) {
        return plaintext_to_safe_html(text);
    }
    if !text.contains('\n') {
        return stream_inline_safe_html(text);
    }
    let mut out = String::with_capacity(text.len().saturating_mul(2));
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str("<br />");
        }
        out.push_str(&stream_inline_safe_html(line));
    }
    out
}

/// 活跃块 DOM class（围栏 / 关 MD → plain；否则 active）。
#[must_use]
pub fn open_active_block_class(text: &str, markdown_render: bool) -> &'static str {
    if !markdown_render || open_block_is_fence_buffer(text) {
        "chat-tui-line chat-tui-line--plain"
    } else {
        "chat-tui-line chat-tui-line--active"
    }
}

fn blank_line_html() -> String {
    "<div class=\"chat-tui-line chat-tui-line--blank\"><br /></div>".to_string()
}

fn wrap_closed_html(inner: &str) -> String {
    if inner.is_empty() {
        return blank_line_html();
    }
    format!("<div class=\"chat-tui-line chat-tui-line--block msg-md-prose\">{inner}</div>")
}

fn md_or_plain(src: &str, markdown_render: bool) -> String {
    if markdown_render {
        to_safe_html(src)
    } else {
        plaintext_to_safe_html(src)
    }
}

fn closed_md_html(src: &str, markdown_render: bool) -> String {
    wrap_closed_html(&md_or_plain(src, markdown_render))
}

/// 还原围栏源码（`body` 不以换行收束时补一个）。
fn fenced_source(ch: u8, run: usize, lang: &str, body: &str) -> String {
    let mark = fence_marker_str(ch, run);
    let mut fenced = String::with_capacity(body.len() + lang.len() + mark.len() * 2 + 8);
    fenced.push_str(&mark);
    fenced.push_str(lang);
    fenced.push('\n');
    fenced.push_str(body);
    if !body.is_empty() && !body.ends_with('\n') {
        fenced.push('\n');
    }
    fenced.push_str(&mark);
    fenced
}

fn fence_html(ch: u8, run: usize, lang: &str, body: &str, markdown_render: bool) -> String {
    let html = md_or_plain(&fenced_source(ch, run, lang, body), markdown_render);
    format!("<div class=\"chat-tui-line chat-tui-line--fence msg-md-prose\">{html}</div>")
}

/// 思维链活跃尾块的 DOM 锚点属性（`<span>` 不带 class，故不进 CSS 契约门禁）。
pub(super) const THINK_TAIL_ATTR: &str = "data-tui-think-tail";

/// 思维链折叠块（`<details>`）渲染数据：`open` 默认折叠，`summary_html` 携带 i18n 标签；
/// 正文与终答同型**按块**持有（`closed` 已冻结块 + `open_plain` 活跃末块源文本）。
///
/// 流式只追加冻结块、只替换活跃尾块（[`TuiBodyPatch::ThinkBody`]）：整段 `to_safe_html`
/// 每帧重跑会把长思考的渲染变成二次方（#711）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThinkBlock {
    pub open: bool,
    pub summary_html: String,
    /// 已冻结正文块 HTML（扁平，与整段 `to_safe_html` 的输出同序拼接）。
    pub closed: Vec<Arc<String>>,
    /// 活跃末块源文本（尚未到块边界）；`None` = 全部已冻结。
    pub open_plain: Option<String>,
    /// 解析时的 Markdown 开关（活跃尾块渲染读它）。
    pub markdown_render: bool,
}

impl ThinkBlock {
    /// 活跃尾块的 HTML：`<span data-tui-think-tail>` 内联渲染；`None` 时是空 span（占位稳定，
    /// 让流式追加的冻结块永远插在它之前）。
    #[must_use]
    pub fn tail_html(&self) -> String {
        let inner = match &self.open_plain {
            Some(plain) => render_open_active_html(plain, self.markdown_render),
            None => String::new(),
        };
        format!("<span {THINK_TAIL_ATTR}=\"\">{inner}</span>")
    }

    /// 思考正文完整 HTML（冻结块 + 活跃尾块）；整块重建与 `details` 拼接走这里。
    #[must_use]
    pub fn body_html(&self) -> String {
        let mut out = String::new();
        for chunk in &self.closed {
            out.push_str(chunk);
        }
        out.push_str(&self.tail_html());
        out
    }

    /// 完整 `<details>` 元素 HTML（`to_inner_html` 用）。
    #[must_use]
    pub fn to_details_html(&self) -> String {
        let open_attr = if self.open { " open" } else { "" };
        format!(
            "<details class=\"chat-tui-think\"{open_attr}>{}\
             <div class=\"chat-tui-think-body msg-md-prose\">{}</div>\
             </details>",
            self.summary_html,
            self.body_html()
        )
    }
}

/// 按块解析结果：思维链折叠块 + 闭合块 HTML 列表（冻结）+ 可选活跃块**源文本**（渲染见 [`render_open_active_html`]）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TuiBodyChunks {
    /// 思维链折叠块（`<details>`）；无思考时为 `None`。
    pub think: Option<ThinkBlock>,
    /// 已冻结块 HTML。`Arc` 让每帧的新 `TuiBodyChunks` 与上一帧 / 增量缓存共享同一份块字符串，
    /// 只复制指针，不复制整段 HTML（挂载状态进 Leptos 信号，必须 `Send + Sync`，故不用 `Rc`）。
    pub closed: Vec<Arc<String>>,
    /// 活跃块源文本；围栏缓冲以 \`\`\` / `~~~`（可带最多 3 空格缩进）开头。DOM 用 [`render_open_active_html`] 写入。
    pub open_plain: Option<String>,
    /// 与解析时 `markdown_render` 一致；活跃块与 Incremental 渲染均读此标志（patch 不再另带一份）。
    pub markdown_render: bool,
}

impl Default for TuiBodyChunks {
    fn default() -> Self {
        Self {
            think: None,
            closed: Vec::new(),
            open_plain: None,
            markdown_render: true,
        }
    }
}

impl TuiBodyChunks {
    /// 完整 HTML（思维链折叠块 + 终答）。思考块单独成段后 lib 不再使用，仅测试断言旧组合输出。
    #[must_use]
    #[cfg(test)]
    pub fn to_inner_html(&self) -> String {
        let mut out = String::new();
        if let Some(think) = &self.think {
            out.push_str(&think.to_details_html());
        }
        out.push_str(&self.answer_to_inner_html());
        out
    }

    /// 仅终答部分（闭合块 + 活跃块，不含思维链折叠块）。
    ///
    /// 思考块单独成段渲染（独立气泡）时，正文段用此输出。
    #[must_use]
    pub fn answer_to_inner_html(&self) -> String {
        let mut out = String::new();
        for chunk in &self.closed {
            out.push_str(chunk);
        }
        if let Some(plain) = &self.open_plain {
            out.push_str("<div class=\"");
            out.push_str(open_active_block_class(plain, self.markdown_render));
            out.push_str("\">");
            out.push_str(&render_open_active_html(plain, self.markdown_render));
            out.push_str("</div>");
        }
        out
    }
}

/// live body 增量：优先 append **冻结**闭合块 + 只改活跃块；工具行改 status/one-line；否则整 body 替换。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TuiBodyPatch {
    ReplaceAll {
        chunks: TuiBodyChunks,
    },
    Incremental {
        append_closed: Vec<Arc<String>>,
        /// 活跃块源文本（非 HTML）；`None` 表示移除活跃块节点。
        open_plain: Option<String>,
    },
    /// 思维链流式：冻结块只**追加**、活跃尾块只**替换**（不重渲整个 `.chat-tui-think-body`）；
    /// 若同帧还有终答侧的新闭合块/活跃块则一并应用（思维链冻结与终答开头的过渡帧）。
    ThinkBody {
        /// 思考正文新冻结的块（插到尾部锚点之前）。
        think_append_closed: Vec<Arc<String>>,
        /// 思考活跃尾块源文本（`None` = 尾块清空，如收尾冻结）。
        think_open_plain: Option<String>,
        append_closed: Vec<Arc<String>>,
        open_plain: Option<String>,
    },
    /// 工具折叠行：只改文案，不重写 HTML（高度与结构保持不变）。
    ToolRow {
        status: String,
        status_label: String,
        one_line: String,
        /// 若 DOM 已有 details，同步更新详情正文；`None` 表示无详情块。
        detail: Option<String>,
    },
}

/// 冻结块渲染风格。
///
/// - [`BlockRenderMode::Answer`]：每块套 `chat-tui-line` 包装，供 DOM 增量追加定位；
/// - [`BlockRenderMode::Think`]：**扁平**块 HTML（空行不占位、无包装），与整段 `to_safe_html`
///   的输出逐字一致 —— 思考块的视觉不因改成按块解析而变化（#711）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BlockRenderMode {
    Answer,
    Think,
}

/// 切分状态机 + 已冻结块的 HTML。判定在 [`BlockSplitter`]，这里只负责把块渲染成 HTML。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BlockAbsorbState {
    splitter: BlockSplitter,
    /// 已冻结块 HTML（`Arc` 让相邻两帧共享同一份块字符串）。
    pub(super) closed: Vec<Arc<String>>,
    markdown_render: bool,
    mode: BlockRenderMode,
    /// 复用缓冲：每行产出的块先落这里，避免每行分配一次 `Vec`。
    ///
    /// **不变量**：只在 `absorb_complete_line` / `seal_for_finalize` 内部非空，返回前必被 drain ——
    /// 该字段参与 `PartialEq`（`TuiBodyParseCache` 用它比较状态），残留内容会让两份等价状态不等。
    scratch: Vec<SealedBlock>,
}

impl BlockAbsorbState {
    pub(super) fn new(markdown_render: bool, mode: BlockRenderMode) -> Self {
        Self {
            splitter: BlockSplitter::default(),
            closed: Vec::new(),
            markdown_render,
            mode,
            scratch: Vec::new(),
        }
    }

    /// 把 `scratch` 里已切好的块渲染成 HTML 追加到 `closed`。
    fn render_scratch_into_closed(&mut self) {
        if self.scratch.is_empty() {
            return;
        }
        let markdown_render = self.markdown_render;
        let think = self.mode == BlockRenderMode::Think;
        for block in self.scratch.drain(..) {
            let html = if think {
                render_sealed_think(&block, markdown_render)
            } else {
                render_sealed(&block, markdown_render)
            };
            // 思维链的空行不占位（与整段 `to_safe_html` 一致）→ 空串块不进 `closed`。
            if html.is_empty() {
                continue;
            }
            self.closed.push(Arc::new(html));
        }
    }

    pub(super) fn absorb_complete_line(&mut self, line: &str) {
        self.splitter.absorb_line(line, &mut self.scratch);
        self.render_scratch_into_closed();
    }

    /// 消息结束：把 pending / 未闭合围栏全部冻进 closed。
    pub(super) fn seal_for_finalize(&mut self) {
        self.splitter.seal(&mut self.scratch);
        self.render_scratch_into_closed();
    }

    /// 活跃末块的源文本；判定全在 [`BlockSplitter`]，这里只做转发。
    pub(super) fn open_plain(&self, open_line: Option<&str>) -> Option<String> {
        self.splitter.open_plain(open_line)
    }
}

/// 切分产出的块 → 终答 HTML（「规则」落脚到「标记」的唯一一处）。
///
/// 保持自由函数而不是方法：`render_scratch_into_closed` 在 `self.scratch.drain(..)`
/// 期间同时借用 `self.closed`（字段级分离借用），改成 `&mut self` 方法会立刻借用冲突。
fn render_sealed(block: &SealedBlock, markdown_render: bool) -> String {
    match block {
        SealedBlock::Blank => blank_line_html(),
        SealedBlock::Markdown(src) => closed_md_html(src, markdown_render),
        SealedBlock::Fence {
            ch,
            run,
            lang,
            body,
        } => fence_html(*ch, *run, lang, body, markdown_render),
    }
}

/// 切分产出的块 → 思维链 HTML：**不加**包装、空行不占位，与整段 `to_safe_html` 输出逐字一致。
fn render_sealed_think(block: &SealedBlock, markdown_render: bool) -> String {
    match block {
        SealedBlock::Blank => String::new(),
        SealedBlock::Markdown(src) => md_or_plain(src, markdown_render),
        SealedBlock::Fence {
            ch,
            run,
            lang,
            body,
        } => md_or_plain(&fenced_source(*ch, *run, lang, body), markdown_render),
    }
}

/// 将正文解析为可挂载的 closed / open 块。
///
/// `markdown_render=false` 时闭合块与围栏均走纯文本转义（对齐 `CM_WEB_DISABLE_MARKDOWN`）。
#[must_use]
pub fn parse_tui_body_chunks_with(
    text: &str,
    finalize_open_block: bool,
    markdown_render: bool,
) -> TuiBodyChunks {
    if text.is_empty() {
        return TuiBodyChunks::default();
    }

    let ends_with_nl = text.ends_with('\n');
    let raw: Vec<&str> = text.split('\n').collect();
    let (complete, open_line): (&[&str], Option<&str>) = if ends_with_nl {
        let n = raw.len().saturating_sub(1);
        (&raw[..n], None)
    } else if raw.is_empty() {
        (&[], None)
    } else {
        let last = raw.len() - 1;
        (&raw[..last], Some(raw[last]))
    };

    let mut state = BlockAbsorbState::new(markdown_render, BlockRenderMode::Answer);
    for line in complete {
        state.absorb_complete_line(line);
    }

    let open_plain = match open_line {
        Some(open) if finalize_open_block => {
            state.absorb_complete_line(open);
            state.seal_for_finalize();
            None
        }
        // 完整行已到、尚无空行收束：留在 open，避免提前冻结导致后续同段续写时 ReplaceAll。
        other => state.open_plain(other),
    };

    TuiBodyChunks {
        think: None,
        closed: state.closed,
        open_plain,
        markdown_render,
    }
}

/// 对比上一帧 closed 前缀：可增量则 append，否则整段替换。
///
/// Incremental / ThinkBody 不携带 `markdown_render`；应用侧从 [`TuiBodyChunks::markdown_render`]（`next`）读取。
/// 思维链：`open` 与 `summary_html` 稳定、冻结块是上一帧的前缀时，正文变化走定向
/// [`TuiBodyPatch::ThinkBody`]（只追加冻结块 + 换活跃尾块，**不**整块重渲）；`open` 翻转
/// （回合结束收起）、思考出现/消失、冻结块被改写等结构变化仍整段替换。
#[must_use]
pub fn plan_tui_body_patch(prev: Option<&TuiBodyChunks>, next: &TuiBodyChunks) -> TuiBodyPatch {
    let Some(prev) = prev else {
        return TuiBodyPatch::ReplaceAll {
            chunks: next.clone(),
        };
    };
    if !answer_tail_is_incremental(prev, next)
        || !think_head_match(prev.think.as_ref(), next.think.as_ref())
        || answer_emptied(prev, next)
    {
        return TuiBodyPatch::ReplaceAll {
            chunks: next.clone(),
        };
    }
    let append_closed = next.closed[prev.closed.len()..].to_vec();
    let open_plain = next.open_plain.clone();
    match (prev.think.as_ref(), next.think.as_ref()) {
        (Some(prev_think), Some(next_think)) => think_body_patch(ThinkBodyPatchArgs {
            prev: prev_think,
            next: next_think,
            chunks: next,
            append_closed,
            open_plain,
        }),
        // (None, None) = 没有思考块；思考出现/消失已被 `think_head_match` 拦成 ReplaceAll。
        _ => TuiBodyPatch::Incremental {
            append_closed,
            open_plain,
        },
    }
}

/// 正文从「有」变成「空」（overlay 被清 / preview 置空）→ 必须整段替换。
///
/// 增量分支在「无正文增量」时是**维持现状**（`append_closed` 空 + `open_plain=None`
/// → `return true` 不动 DOM），所以正文被清掉这一方向不走 ReplaceAll 就会把旧正文
/// 留在 DOM 上：状态里 `textlen=0`、overlay 空，屏上却还画着那段（#795 的第二现场：
/// 已定稿行 + 尾泡同文）。
fn answer_emptied(prev: &TuiBodyChunks, next: &TuiBodyChunks) -> bool {
    let empty = |c: &TuiBodyChunks| {
        c.closed.is_empty() && c.open_plain.as_deref().is_none_or(str::is_empty)
    };
    !empty(prev) && empty(next)
}

/// 终答侧可增量：开关未翻转且 `prev.closed` 是 `next.closed` 的前缀。
fn answer_tail_is_incremental(prev: &TuiBodyChunks, next: &TuiBodyChunks) -> bool {
    next.markdown_render == prev.markdown_render
        && next.closed.len() >= prev.closed.len()
        && next.closed[..prev.closed.len()] == prev.closed[..]
}

/// 思考折叠块的「头」（`open` / `summary_html`）未变 → 正文可定向更新。
fn think_head_match(prev: Option<&ThinkBlock>, next: Option<&ThinkBlock>) -> bool {
    match (prev, next) {
        (Some(p), Some(n)) => p.open == n.open && p.summary_html == n.summary_html,
        (None, None) => true,
        _ => false,
    }
}

/// [`plan_tui_body_patch`] 的思维链入参袋（避免形参超 frontend clippy 上限）。
struct ThinkBodyPatchArgs<'a> {
    prev: &'a ThinkBlock,
    next: &'a ThinkBlock,
    chunks: &'a TuiBodyChunks,
    append_closed: Vec<Arc<String>>,
    open_plain: Option<String>,
}

/// 思考正文增量：冻结块前缀一致则只追加 + 换尾块；被改写则整段重建。
fn think_body_patch(args: ThinkBodyPatchArgs<'_>) -> TuiBodyPatch {
    let ThinkBodyPatchArgs {
        prev,
        next,
        chunks,
        append_closed,
        open_plain,
    } = args;
    if prev.closed.len() > next.closed.len() || next.closed[..prev.closed.len()] != prev.closed[..]
    {
        return TuiBodyPatch::ReplaceAll {
            chunks: chunks.clone(),
        };
    }
    let think_append_closed = next.closed[prev.closed.len()..].to_vec();
    if think_append_closed.is_empty() && prev.open_plain == next.open_plain {
        return TuiBodyPatch::Incremental {
            append_closed,
            open_plain,
        };
    }
    TuiBodyPatch::ThinkBody {
        think_append_closed,
        think_open_plain: next.open_plain.clone(),
        append_closed,
        open_plain,
    }
}

/// 将助手/用户正文转为可写入 `innerHTML` 的按块流式 HTML。
#[must_use]
#[cfg(test)]
pub fn render_tui_block_markdown(text: &str, finalize_open_block: bool) -> String {
    parse_tui_body_chunks_with(text, finalize_open_block, true).to_inner_html()
}

#[cfg(test)]
fn parse_tui_body_chunks(text: &str, finalize_open_block: bool) -> TuiBodyChunks {
    parse_tui_body_chunks_with(text, finalize_open_block, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_bold_line_renders_strong() {
        let h = render_tui_block_markdown("**你好**\n", false);
        assert!(h.contains("<strong>") || h.contains("<b>"), "got {h}");
        assert!(!h.contains("**你好**"), "got {h}");
    }

    #[test]
    fn closed_markdown_block_reuses_msg_md_prose() {
        let h = render_tui_block_markdown("# Title\n\n", true);
        assert!(
            h.contains("chat-tui-line--block") && h.contains("msg-md-prose"),
            "closed transcript blocks should share changelist prose, got {h}"
        );
        assert!(!h.contains("chat-tui-line--active"), "got {h}");
    }

    #[test]
    fn active_line_does_not_use_msg_md_prose() {
        let h = render_tui_block_markdown("**第一段", false);
        assert!(h.contains("chat-tui-line--active"), "got {h}");
        assert!(!h.contains("msg-md-prose"), "got {h}");
    }

    #[test]
    fn incomplete_bold_stays_plain_while_streaming() {
        let h = render_tui_block_markdown("**第一段", false);
        assert!(h.contains("**第一段"), "got {h}");
        assert!(!h.contains("<strong>"), "got {h}");
        assert!(
            h.contains("chat-tui-line--active"),
            "active line class, got {h}"
        );
    }

    #[test]
    fn complete_inline_bold_in_active_line_while_streaming() {
        let h = render_tui_block_markdown("见 **粗体** 与尾", false);
        assert!(h.contains("<strong>"), "got {h}");
        assert!(h.contains("粗体"), "got {h}");
        assert!(!h.contains("**粗体**"), "got {h}");
    }

    #[test]
    fn complete_inline_italic_and_link_in_active_line() {
        let h = render_tui_block_markdown("见 *斜体* 与 [site](https://example.com)", false);
        assert!(h.contains("<em>斜体</em>"), "got {h}");
        assert!(h.contains("href=\"https://example.com\""), "got {h}");
        assert!(h.contains(">site</a>"), "got {h}");
    }

    #[test]
    fn balanced_then_incomplete_bold_in_active_line() {
        let h = stream_inline_safe_html("**ok** and **no");
        assert!(h.contains("<strong>ok</strong>"), "got {h}");
        assert!(h.contains("**no"), "got {h}");
        assert_eq!(h.matches("<strong>").count(), 1, "got {h}");
    }

    #[test]
    fn active_inline_code_and_escape() {
        let h = stream_inline_safe_html("用 `a<b>` 与 x");
        assert!(h.contains("<code>a&lt;b&gt;</code>"), "got {h}");
    }

    #[test]
    fn active_bare_url_becomes_link() {
        let h = stream_inline_safe_html("见 https://example.com 与尾");
        assert!(h.contains("href=\"https://example.com\""), "got {h}");
        assert!(h.contains("target=\"_blank\""), "got {h}");
        assert!(!h.contains("https://example.com 与尾"), "got {h}");
    }

    #[test]
    fn finalize_renders_open_line_as_markdown() {
        let h = render_tui_block_markdown("**第一段，第二段**", true);
        assert!(h.contains("<strong>") || h.contains("<b>"), "got {h}");
    }

    #[test]
    fn open_fence_stays_plain_until_closed() {
        let h = render_tui_block_markdown("```rust\nlet x = 1;\n", false);
        assert!(h.contains("let x = 1;"), "got {h}");
        assert!(
            !h.contains("<code"),
            "open fence should stay plain, got {h}"
        );
        assert!(
            h.contains("chat-tui-line--plain"),
            "fence buffer class, got {h}"
        );
    }

    #[test]
    fn closed_fence_renders_code() {
        let h = render_tui_block_markdown("```rust\nlet x = 1;\n```\n", false);
        assert!(h.contains("<code") || h.contains("<pre"), "got {h}");
        assert!(h.contains("let x = 1;"), "got {h}");
    }

    #[test]
    fn closed_prefix_frozen_when_active_grows() {
        let a = parse_tui_body_chunks("done\n\n**a", false);
        let b = parse_tui_body_chunks("done\n\n**ab", false);
        assert_eq!(a.closed, b.closed, "closed chunks must stay identical");
        assert!(!a.closed.is_empty(), "blank should freeze prior paragraph");
        match plan_tui_body_patch(Some(&a), &b) {
            TuiBodyPatch::Incremental {
                append_closed,
                open_plain,
            } => {
                assert!(append_closed.is_empty());
                assert_eq!(open_plain.as_deref(), Some("**ab"));
            }
            other => panic!("expected Incremental, got {other:?}"),
        }
    }

    #[test]
    fn answer_emptied_forces_replace_all() {
        // 正文从「有」变「空」（overlay 被清 / preview 置空）：增量分支会「维持现状」，
        // 旧正文就留在 DOM 上 —— 必须回落 ReplaceAll（#795 的第二现场）。
        let a = parse_tui_body_chunks("hello", false);
        let b = parse_tui_body_chunks("", false);
        assert!(b.closed.is_empty());
        assert!(
            b.open_plain.as_deref().is_none_or(str::is_empty),
            "got {:?}",
            b.open_plain
        );
        match plan_tui_body_patch(Some(&a), &b) {
            TuiBodyPatch::ReplaceAll { .. } => {}
            other => panic!("expected ReplaceAll when the answer empties, got {other:?}"),
        }
    }

    #[test]
    fn streaming_open_line_growth_is_incremental_text_only() {
        let a = parse_tui_body_chunks("**a", false);
        let b = parse_tui_body_chunks("**ab", false);
        match plan_tui_body_patch(Some(&a), &b) {
            TuiBodyPatch::Incremental {
                append_closed,
                open_plain,
            } => {
                assert!(append_closed.is_empty());
                assert_eq!(open_plain.as_deref(), Some("**ab"));
            }
            other => panic!("expected Incremental, got {other:?}"),
        }
    }

    #[test]
    fn prose_newline_stays_in_open_until_blank() {
        let a = parse_tui_body_chunks("hello", false);
        let b = parse_tui_body_chunks("hello\nworld", false);
        assert!(a.closed.is_empty());
        assert!(b.closed.is_empty(), "no blank yet, got {:?}", b.closed);
        assert_eq!(b.open_plain.as_deref(), Some("hello\nworld"));
        match plan_tui_body_patch(Some(&a), &b) {
            TuiBodyPatch::Incremental {
                append_closed,
                open_plain,
            } => {
                assert!(append_closed.is_empty());
                assert_eq!(open_plain.as_deref(), Some("hello\nworld"));
            }
            other => panic!("expected Incremental, got {other:?}"),
        }
    }

    #[test]
    fn blank_line_freezes_paragraph_block() {
        let a = parse_tui_body_chunks("hello\nworld", false);
        let b = parse_tui_body_chunks("hello\nworld\n\nnext", false);
        match plan_tui_body_patch(Some(&a), &b) {
            TuiBodyPatch::Incremental {
                append_closed,
                open_plain,
            } => {
                assert!(
                    append_closed.iter().any(|c| c.contains("hello")),
                    "got {append_closed:?}"
                );
                assert_eq!(open_plain.as_deref(), Some("next"));
            }
            other => panic!("expected Incremental, got {other:?}"),
        }
    }

    #[test]
    fn table_block_freezes_as_one_chunk() {
        let src = "|a|b|\n|---|---|\n|1|2|\n\n";
        let chunks = parse_tui_body_chunks(src, false);
        assert!(
            chunks
                .closed
                .iter()
                .any(|c| c.contains("<table") || c.contains("<th") || c.contains("<td")),
            "got {:?}",
            chunks.closed
        );
        assert!(chunks.open_plain.is_none());
    }

    #[test]
    fn markdown_off_escapes_instead_of_strong() {
        let chunks = parse_tui_body_chunks_with("**x**\n\n", true, false);
        let html = chunks.to_inner_html();
        assert!(!html.contains("<strong>"), "got {html}");
        assert!(
            html.contains("**x**") || html.contains("&#42;"),
            "got {html}"
        );
    }

    #[test]
    fn markdown_off_active_open_line_skips_inline_strong() {
        let h = render_open_active_html("见 **粗体**", false);
        assert!(!h.contains("<strong>"), "got {h}");
        assert!(h.contains("**粗体**") || h.contains("&#42;"), "got {h}");
    }

    #[test]
    fn markdown_off_active_line_skips_autolink() {
        let h = render_open_active_html("见 https://example.com", false);
        assert!(!h.contains("<a "), "got {h}");
        assert!(h.contains("https://example.com"), "got {h}");
    }

    #[test]
    fn prose_pipe_is_not_table_block() {
        let chunks = parse_tui_body_chunks("use a | b as or\n\n", false);
        assert!(
            chunks.closed.iter().all(|c| !c.contains("<table")),
            "got {:?}",
            chunks.closed
        );
    }

    #[test]
    fn heading_line_freezes_immediately() {
        let a = parse_tui_body_chunks("# Title\nmore", false);
        assert!(
            a.closed.iter().any(|c| c.contains("Title")),
            "heading should freeze, got {:?}",
            a.closed
        );
        assert_eq!(a.open_plain.as_deref(), Some("more"));
    }

    #[test]
    fn open_tilde_fence_stays_plain_until_closed() {
        let h = render_tui_block_markdown("~~~\nlet x = 1;\n", false);
        assert!(h.contains("let x = 1;"), "got {h}");
        assert!(
            !h.contains("<code"),
            "open tilde fence should stay plain, got {h}"
        );
        assert!(h.contains("chat-tui-line--plain"), "got {h}");
    }

    #[test]
    fn closed_tilde_fence_renders_code() {
        let h = render_tui_block_markdown("~~~\nlet x = 1;\n~~~\n", false);
        assert!(h.contains("<code") || h.contains("<pre"), "got {h}");
        assert!(h.contains("let x = 1;"), "got {h}");
    }

    #[test]
    fn blockquote_does_not_merge_with_following_paragraph() {
        let chunks = parse_tui_body_chunks("> quote\n\npara\n\n", true);
        assert!(
            chunks.closed.iter().any(|c| c.contains("<blockquote")),
            "got {:?}",
            chunks.closed
        );
        assert!(
            chunks
                .closed
                .iter()
                .any(|c| c.contains("para") && !c.contains("<blockquote")),
            "paragraph should be its own block, got {:?}",
            chunks.closed
        );
    }
}

#[cfg(test)]
#[path = "line_markdown_tests.rs"]
mod think_patch_tests;
