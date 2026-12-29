//! 思维链标签剥离主循环与内联 `content` 拆分。

use super::scan::{
    REDACTED_LIKE_PAIRS, REDACTED_TAG_INNER_ASCII_LOWER, THINK_LIKE_PAIRS,
    THINK_TAG_INNER_ASCII_LOWER, find_earliest_redacted_close_span,
    find_earliest_redacted_open_span, find_earliest_think_close_span,
    find_earliest_think_open_span, strip_trailing_partial_open_generic,
};
use crate::message_format::plain::collapse_consecutive_blank_lines;

fn filter_tag_blocks_for_display(
    raw: &str,
    streaming: bool,
    pairs: &[(&str, &str)],
    tag_inner_lower: &[u8],
    find_open: fn(&str) -> Option<(usize, usize)>,
    find_close: fn(&str) -> Option<(usize, usize)>,
) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    while i < raw.len() {
        let rest = &raw[i..];
        let Some((o_start, o_end)) = find_open(rest) else {
            let tail = strip_trailing_partial_open_generic(rest, streaming, pairs, tag_inner_lower);
            out.push_str(tail);
            break;
        };
        let open_start = i + o_start;
        out.push_str(&raw[i..open_start]);
        let after_open = i + o_end;
        if after_open > raw.len() {
            break;
        }
        let close_rest = &raw[after_open..];
        if let Some((_, c_end)) = find_close(close_rest) {
            i = after_open + c_end;
            continue;
        }
        if streaming {
            return out;
        }
        return out;
    }
    out
}

/// 移除 redacted_thinking 块（plain / 反引号包裹 / 开闭标签 ASCII 大小写不敏感）；流式时未闭合开标签之后截断。
pub(crate) fn filter_redacted_thinking_for_display(raw: &str, streaming: bool) -> String {
    filter_tag_blocks_for_display(
        raw,
        streaming,
        REDACTED_LIKE_PAIRS,
        REDACTED_TAG_INNER_ASCII_LOWER,
        find_earliest_redacted_open_span,
        find_earliest_redacted_close_span,
    )
}

fn filter_think_for_display(raw: &str, streaming: bool) -> String {
    filter_tag_blocks_for_display(
        raw,
        streaming,
        THINK_LIKE_PAIRS,
        THINK_TAG_INNER_ASCII_LOWER,
        find_earliest_think_open_span,
        find_earliest_think_close_span,
    )
}

/// 助手正文展示：先剥 `redacted_thinking` 再剥 `think`（Qwen 等），二者均支持多段与流式半段前缀；最后压缩连续空行。
pub(crate) fn filter_assistant_thinking_markers_for_display(raw: &str, streaming: bool) -> String {
    let stripped = filter_think_for_display(
        &filter_redacted_thinking_for_display(raw, streaming),
        streaming,
    );
    collapse_consecutive_blank_lines(&stripped)
}

/// 部分网关把思维链塞进 **`content`**，用闭合标记与终答分隔（Qwen / vLLM 等）；与 SSE `reasoning_text` 分轨互补。
const INLINE_THINKING_CLOSE_TAGS: &[&str] = &[
    concat!("</", "think", ">"),
    concat!("</", "redacted", "_", "thinking", ">"),
];

const INLINE_THINKING_OPEN_PREFIXES: &[&str] = &[
    concat!("`", "<", "think", ">", "`"),
    concat!("`<", "think", ">"),
    concat!("<", "think", ">"),
    concat!("`", "<", "redacted", "_", "thinking", ">", "`"),
    concat!("`<", "redacted", "_", "thinking", ">"),
    concat!("<", "redacted", "_", "thinking", ">"),
];

fn first_inline_thinking_close(raw: &str) -> Option<(usize, &'static str)> {
    let mut best: Option<(usize, &'static str)> = None;
    for tag in INLINE_THINKING_CLOSE_TAGS {
        if let Some(i) = raw.find(tag) {
            best = match best {
                None => Some((i, *tag)),
                Some((bi, _bt)) if i < bi => Some((i, *tag)),
                Some((bi, bt)) if i == bi && tag.len() > bt.len() => Some((i, *tag)),
                o => o,
            };
        }
    }
    best
}

/// 最早出现的内联思考开标签跨度（`<think>` / 反引号包裹等变体）。
fn first_inline_thinking_open_span(raw: &str) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for pre in INLINE_THINKING_OPEN_PREFIXES {
        if let Some(i) = raw.find(pre) {
            let end = i + pre.len();
            best = match best {
                None => Some((i, end)),
                Some((bi, _be)) if i < bi => Some((i, end)),
                Some((bi, be)) if i == bi && end > be => Some((i, end)),
                o => o,
            };
        }
    }
    best
}

fn trim_inline_thinking_openers(mut s: &str) -> &str {
    s = s.trim();
    loop {
        let mut stripped = false;
        for pre in INLINE_THINKING_OPEN_PREFIXES {
            if let Some(rest) = s.strip_prefix(pre) {
                s = rest.trim();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    s
}

fn is_thematic_break_line(line: &str) -> bool {
    let t = line.trim();
    if t.len() < 3 {
        return false;
    }
    let marker = t.as_bytes()[0];
    if marker != b'-' && marker != b'*' && marker != b'_' {
        return false;
    }
    t.bytes().all(|b| b == marker || b == b' ')
}

/// `#{1,6}` 开头的标题行 → 级别；`#` 后面必须是空白或行尾（`#hashtag` 不是标题）。
fn markdown_heading_level(line: &str) -> Option<u8> {
    let t = line.trim_start();
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &t[hashes..];
    if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return None;
    }
    Some(hashes as u8)
}

/// 标题文字是否在说「思考过程」：容忍 `**…**`、结尾冒号与 ASCII 大小写。
fn is_echo_heading_text(s: &str) -> bool {
    let core = s.trim().trim_matches('*').trim();
    let core = core
        .trim_end_matches(['：', ':'])
        .trim()
        .trim_matches('*')
        .trim();
    core == "思考过程" || core.eq_ignore_ascii_case("thinking")
}

/// 模型在 `content` 里回显思考章节的标题行 → 它的 markdown 标题级别
/// （`#{1,6}` 任意级别；`**思考过程**` / `思考过程：` 这类无 `#` 的写法算 0 级）。
///
/// 为什么不再用固定前缀表：原先 `ECHO_SECTION_HEADINGS` 只列了 5 个字面量
/// （`### 思考过程` / `### Thinking` / `**思考过程**` / `**Thinking**` / `思考过程：`），
/// 于是 `## 思考过程`（二级标题）整类都不认（#882：glm-5.4 实测正文以 `## 思考过程` 开头）。
fn echo_heading_level(line: &str) -> Option<u8> {
    let t = line.trim();
    match markdown_heading_level(t) {
        Some(level) => is_echo_heading_text(t[level as usize..].trim()).then_some(level),
        None => is_echo_heading_text(t).then_some(0),
    }
}

/// 这一行是否把回显章节截断：同级或更高级的标题（开篇是无 `#` 的粗体 / 冒号形态时，
/// 任意 markdown 标题都算）。`---` 分隔行由 [`echo_section_bounds`] 先判。
fn line_closes_echo_section(line: &str, opened_level: u8) -> bool {
    let level = echo_heading_level(line).or_else(|| markdown_heading_level(line));
    match level {
        Some(level) => opened_level == 0 || level == 0 || level <= opened_level,
        None => false,
    }
}

/// 回显章节正文的结束行 + 「剥除后剩余内容」的起始行。
///
/// 先遇到 `---` 主题分隔行 → 章节在它之前结束、**分隔行一并剥掉**；否则先遇到同级或更高级
/// 的标题（`### 思考过程` → `### 最终答案`）→ 章节截在那个标题之前、**标题保留**；
/// 两者都没有 → 章节到正文末尾（剩余为空）。
fn echo_section_bounds(lines: &[&str], body_start: usize, opened_level: u8) -> (usize, usize) {
    for (offset, line) in lines[body_start..].iter().enumerate() {
        let at = body_start + offset;
        if is_thematic_break_line(line) {
            return (at, at + 1);
        }
        if line_closes_echo_section(line, opened_level) {
            return (at, at);
        }
    }
    (lines.len(), lines.len())
}

/// **展示层去重**：终答开头若为与 `thinking` 内容一致的「思考回显」章节，则剥除该段，
/// 避免 `reasoning_text` 与正文回显重复展示。只影响展示，不改存储。
///
/// 保守判定：标题须是（trim 后）正文的第一行；章节正文须与 `thinking` 模糊一致
/// （[`crate::message_dedupe::assistant_texts_fuzzy_duplicate`]）—— 不一致就原样返回，
/// 宁可重复展示，也别把模型自己写的正文吞掉。边界规则见 [`echo_section_bounds`]
/// （#882 起**不再强制** `---`：`### 思考过程` 后直接跟 `### 最终答案` 也算）。
pub(crate) fn strip_echoed_thinking_section(answer: &str, thinking: &str) -> String {
    if thinking.trim().is_empty() {
        return answer.to_string();
    }
    let lines: Vec<&str> = answer.lines().collect();
    let Some(first) = lines.iter().position(|line| !line.trim().is_empty()) else {
        return answer.to_string();
    };
    let Some(level) = echo_heading_level(lines[first]) else {
        return answer.to_string();
    };
    let (body_end, rest_start) = echo_section_bounds(&lines, first + 1, level);
    let section_body = lines[first + 1..body_end].join("\n");
    if !crate::message_dedupe::assistant_texts_fuzzy_duplicate(&section_body, thinking) {
        return answer.to_string();
    }
    lines[rest_start..].join("\n").trim_start().to_string()
}

/// 优先已存 `reasoning_text`；否则尝试从 `text` 中按内联闭合标记拆出思维链与终答原文（供 Markdown 与折叠长度用）。
///
/// `streaming=true` 时未闭合 `<think>` 开标签视为思维链残片（归入思维链，不泄漏裸标签）；
/// 非流式（终态）畸形输入按旧行为整体进终答，避免丢失开标签前的正文。
pub(crate) fn assistant_thinking_body_and_answer_raw<'a>(
    reasoning_text_stored: &'a str,
    text_stored: &'a str,
    split_inline_thinking: bool,
    streaming: bool,
) -> (&'a str, &'a str) {
    let rs = reasoning_text_stored.trim();
    if !rs.is_empty() {
        return (rs, text_stored);
    }
    if !split_inline_thinking {
        return ("", text_stored);
    }
    let Some((idx, tag)) = first_inline_thinking_close(text_stored) else {
        // 流式残片：闭合标记未到但开标签已出现 → 剩余全部视为思维链，
        // 避免裸 `<think>` 标签泄漏进终答正文（气泡折叠块继续流式显示思考）。
        if streaming && let Some((_, o_end)) = first_inline_thinking_open_span(text_stored) {
            return (text_stored[o_end..].trim_start(), "");
        }
        return ("", text_stored);
    };
    let after = text_stored[idx + tag.len()..].trim_start();
    if after.is_empty() {
        return ("", text_stored);
    }
    let thinking = trim_inline_thinking_openers(&text_stored[..idx]);
    (thinking, after)
}
