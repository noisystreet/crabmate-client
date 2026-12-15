//! 流式正文的增量解析：只吸收新增行，已冻结块不重跑 Markdown（pulldown-cmark + ammonia）。
//!
//! 终答与思维链各持一条独立状态（[`StreamParse`]）—— 两条流的文本与块边界不同，
//! 但**同一份** [`TuiBodyParseCache`] 跟着 live 消息走，transcript 的挂载状态不必再多一个字段。

use super::line_markdown::{BlockAbsorbState, BlockRenderMode, TuiBodyChunks};

/// 一条流（终答 / 思维链）的增量解析状态。
#[derive(Clone, Debug, PartialEq, Eq)]
struct StreamParse {
    /// 上一帧完整源文本，仅用于校验「新文本仍以旧文本为前缀」。
    source: String,
    /// 已吸收进 `state` 的字节偏移（必为行边界）。
    absorbed: usize,
    state: BlockAbsorbState,
    markdown_render: bool,
    mode: BlockRenderMode,
}

impl StreamParse {
    fn new(markdown_render: bool, mode: BlockRenderMode) -> Self {
        Self {
            source: String::new(),
            absorbed: 0,
            state: BlockAbsorbState::new(markdown_render, mode),
            markdown_render,
            mode,
        }
    }

    /// 回到「从未解析」状态（文本被改写 / 清空时兜底）。
    fn reset(&mut self) {
        self.source.clear();
        self.absorbed = 0;
        self.state = BlockAbsorbState::new(self.markdown_render, self.mode);
    }
}

/// 流式正文的**增量解析缓存**：记住已吸收到行边界的前缀与块状态。
///
/// 流式正文只追加，因此每帧只需把 `source[absorbed..]` 的新行喂给 [`BlockAbsorbState`]，
/// 已冻结块不再重跑 Markdown（pulldown-cmark + ammonia）。终答与思维链各一份 [`StreamParse`]。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TuiBodyParseCache {
    message_id: String,
    markdown_render: bool,
    answer: StreamParse,
    think: StreamParse,
}

impl TuiBodyParseCache {
    #[must_use]
    pub(crate) fn new(message_id: &str, markdown_render: bool) -> Self {
        Self {
            message_id: message_id.to_string(),
            markdown_render,
            answer: StreamParse::new(markdown_render, BlockRenderMode::Answer),
            think: StreamParse::new(markdown_render, BlockRenderMode::Think),
        }
    }

    #[must_use]
    pub(crate) fn message_id(&self) -> &str {
        &self.message_id
    }

    #[must_use]
    pub(crate) fn markdown_render(&self) -> bool {
        self.markdown_render
    }
}

/// 增量吸收：把 `text[absorbed..]` 的完整行喂给切分状态机；
/// 返回 `(活跃末行起始偏移, 是否以换行收束)`。
///
/// 文本不是上一帧的前缀（被改写 / 重载）时自动回退为从头吸收，结果与全量解析完全一致。
fn absorb_growth(parse: &mut StreamParse, text: &str) -> (usize, bool) {
    if !text.starts_with(parse.source.as_str()) {
        parse.reset();
    }
    let ends_with_nl = text.ends_with('\n');
    let tail_start = if ends_with_nl {
        text.len()
    } else {
        text.rfind('\n').map_or(0, |i| i + 1)
    };
    // 行边界之间吸收完整行（含空行）；末尾未闭合行留给 open_plain。
    for line in text[parse.absorbed..tail_start].split_terminator('\n') {
        parse.state.absorb_complete_line(line);
    }
    parse.absorbed = tail_start;
    parse.source.clear();
    parse.source.push_str(text);
    (tail_start, ends_with_nl)
}

/// 增量解析一条流。`finalize_open_block` 只影响活跃末行，且**不推进**缓存状态
/// （消息完成后不再 live，避免把收口状态带入下一次渲染）。
fn parse_stream_incremental(
    parse: &mut StreamParse,
    text: &str,
    finalize_open_block: bool,
) -> TuiBodyChunks {
    if text.is_empty() {
        parse.reset();
        return TuiBodyChunks::default();
    }
    let (tail_start, ends_with_nl) = absorb_growth(parse, text);
    let open_line = if ends_with_nl {
        None
    } else {
        Some(&text[tail_start..])
    };
    if finalize_open_block && let Some(open) = open_line {
        let mut state = parse.state.clone();
        state.absorb_complete_line(open);
        state.seal_for_finalize();
        return TuiBodyChunks {
            think: None,
            closed: state.closed,
            open_plain: None,
            markdown_render: parse.markdown_render,
        };
    }
    TuiBodyChunks {
        think: None,
        closed: parse.state.closed.clone(),
        open_plain: parse.state.open_plain(open_line),
        markdown_render: parse.markdown_render,
    }
}

/// 终答流的增量解析：`closed` 是带 `chat-tui-line` 包装的块。
#[must_use]
pub(crate) fn parse_tui_body_chunks_incremental(
    cache: &mut TuiBodyParseCache,
    text: &str,
    finalize_open_block: bool,
) -> TuiBodyChunks {
    parse_stream_incremental(&mut cache.answer, text, finalize_open_block)
}

/// 思维链流的增量解析：`closed` 是扁平块 HTML（与整段 `to_safe_html` 同序拼接，#711）。
#[must_use]
pub(crate) fn parse_think_chunks_incremental(
    cache: &mut TuiBodyParseCache,
    text: &str,
    finalize_open_block: bool,
) -> TuiBodyChunks {
    parse_stream_incremental(&mut cache.think, text, finalize_open_block)
}

/// 无缓存路径的思维链块解析（历史消息 / 整段重建）：与增量路径产出同一份结果。
#[must_use]
pub(crate) fn parse_think_chunks_full(
    text: &str,
    finalize_open_block: bool,
    markdown_render: bool,
) -> TuiBodyChunks {
    let mut parse = StreamParse::new(markdown_render, BlockRenderMode::Think);
    parse_stream_incremental(&mut parse, text, finalize_open_block)
}

#[cfg(test)]
mod tests {
    use super::super::line_markdown::parse_tui_body_chunks_with;
    use super::*;

    #[test]
    fn incremental_matches_full_parse_on_every_growth_prefix() {
        let src = "# Title\n\npara one\nline two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n\
                   ```rust\nlet x = 1;\n```\n\ntail **bold** 与中文";
        let mut cache = TuiBodyParseCache::new("m1", true);
        for end in 1..=src.len() {
            if !src.is_char_boundary(end) {
                continue;
            }
            let text = &src[..end];
            assert_eq!(
                parse_tui_body_chunks_incremental(&mut cache, text, false),
                parse_tui_body_chunks_with(text, false, true),
                "mismatch at byte {end}: {text:?}"
            );
        }
    }

    #[test]
    fn incremental_matches_full_parse_with_markdown_off() {
        let src = "# Title\n\npara\n\n```\ncode\n```\n\ntail **bold**";
        let mut cache = TuiBodyParseCache::new("m2", false);
        for end in 1..=src.len() {
            if !src.is_char_boundary(end) {
                continue;
            }
            let text = &src[..end];
            assert_eq!(
                parse_tui_body_chunks_incremental(&mut cache, text, false),
                parse_tui_body_chunks_with(text, false, false),
                "mismatch at byte {end}: {text:?}"
            );
        }
    }

    #[test]
    fn incremental_finalize_matches_full_parse_and_stays_stable() {
        let src = "```rust\nlet x = 1;";
        let mut cache = TuiBodyParseCache::new("m3", true);
        let streaming = parse_tui_body_chunks_incremental(&mut cache, src, false);
        assert_eq!(streaming, parse_tui_body_chunks_with(src, false, true));
        let finalized = parse_tui_body_chunks_incremental(&mut cache, src, true);
        assert_eq!(finalized, parse_tui_body_chunks_with(src, true, true));
        assert_eq!(
            parse_tui_body_chunks_incremental(&mut cache, src, true),
            finalized
        );
    }

    #[test]
    fn incremental_falls_back_when_prefix_changes() {
        let mut cache = TuiBodyParseCache::new("m4", true);
        let first = parse_tui_body_chunks_incremental(&mut cache, "alpha\n\nbeta", false);
        assert_eq!(
            first,
            parse_tui_body_chunks_with("alpha\n\nbeta", false, true)
        );
        let rewritten = parse_tui_body_chunks_incremental(&mut cache, "ALPHA\n\nbeta", false);
        assert_eq!(
            rewritten,
            parse_tui_body_chunks_with("ALPHA\n\nbeta", false, true)
        );
    }

    #[test]
    fn incremental_empty_text_resets_cache() {
        let mut cache = TuiBodyParseCache::new("m5", true);
        let _ = parse_tui_body_chunks_incremental(&mut cache, "a\n\nb", false);
        let empty = parse_tui_body_chunks_incremental(&mut cache, "", false);
        assert_eq!(empty, TuiBodyChunks::default());
        let again = parse_tui_body_chunks_incremental(&mut cache, "a\n\nb", false);
        assert_eq!(again, parse_tui_body_chunks_with("a\n\nb", false, true));
    }

    /// 思维链增量解析必须与「同一文本的思维链全量块解析」逐字节相等（口径与终答一致）。
    #[test]
    fn think_incremental_matches_full_parse_on_every_growth_prefix() {
        let src = "先看目录\n\n- 列表项一\n- 列表项二\n\n```rust\nlet x = 1;\n```\n\n收尾 **粗体**";
        let mut cache = TuiBodyParseCache::new("m6", true);
        for end in 1..=src.len() {
            if !src.is_char_boundary(end) {
                continue;
            }
            let text = &src[..end];
            assert_eq!(
                parse_think_chunks_incremental(&mut cache, text, false),
                parse_think_chunks_full(text, false, true),
                "mismatch at byte {end}: {text:?}"
            );
        }
    }

    /// 思考块收口后与整段 `to_safe_html` 同位（空行不占位、不套 `chat-tui-line` 包装 → 视觉不变）。
    #[test]
    fn finalized_think_html_matches_whole_segment_render() {
        let src = "第一段\n\n第二段";
        let chunks = parse_think_chunks_full(src, true, true);
        assert!(chunks.open_plain.is_none(), "收口后不应留活跃尾块");
        let html: String = chunks.closed.iter().map(|c| c.as_str()).collect();
        assert_eq!(html, crate::markdown::to_safe_html(src));
    }
}
