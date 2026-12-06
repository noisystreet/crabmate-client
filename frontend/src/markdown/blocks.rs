//! 流式正文的**块切分**：只回答「块边界在哪、块属于哪类、围栏是否闭合」。
//!
//! 这里不产生任何 HTML、不依赖 `web-sys`，也**不接收 `markdown_render`** —— 那个开关只影响
//! 渲染侧的 Markdown 解析与纯文本转义，与「切到哪一行才该冻结」无关。
//! HTML 生成留在 `crate::app::chat::transcript::tui_line_markdown`，终端渲染留在 `crabmate-tui`。
//!
//! 迁自 `app/chat/transcript/tui_line_markdown.rs` 的 `BlockAbsorbState`（issue #600）：行为逐字不变，
//! 只是把「判定」与「`closed_md_html(..)`」拆开，使切分规则可以脱离 HTML 断言。

/// CommonMark 围栏：行首最多 3 空格 + 至少 3 个 `` ` `` 或 `~`。
#[must_use]
pub(crate) fn parse_fence_line(line: &str) -> Option<(u8, usize, &str)> {
    let t = line.trim_start();
    let indent = line.len() - t.len();
    if indent > 3 {
        return None;
    }
    let bytes = t.as_bytes();
    if bytes.len() < 3 {
        return None;
    }
    let ch = bytes[0];
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let mut run = 0usize;
    while run < bytes.len() && bytes[run] == ch {
        run += 1;
    }
    if run < 3 {
        return None;
    }
    let info = t[run..].trim();
    if ch == b'`' && info.contains('`') {
        return None;
    }
    Some((ch, run, info))
}

/// 还原围栏标记（至少 3 个字符，原样重复开围栏的字符与长度）。
#[must_use]
pub(crate) fn fence_marker_str(ch: u8, run: usize) -> String {
    (ch as char).to_string().repeat(run.max(3))
}

/// 可聚合的块类型：同一类型（或列表 / 段落的缩进续行）合并成一块。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockKind {
    Paragraph,
    Table,
    List,
    Blockquote,
}

/// 一个已闭合的块。**只有源文本**，长什么样由渲染侧决定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SealedBlock {
    /// 空行：渲染成占位行。
    Blank,
    /// 段落 / 列表 / 表格 / 引用 / 标题 / 分隔线：多行以 `\n` 连接。
    Markdown(String),
    /// 代码围栏：`ch` + `run` 还原围栏标记，`lang` 为 info 串，`body` 为块内正文（含换行）。
    Fence {
        ch: u8,
        run: usize,
        lang: String,
        body: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum FenceMode {
    #[default]
    Off,
    Open {
        ch: u8,
        run: usize,
        lang: String,
        body: String,
    },
}

fn is_table_line(line: &str) -> bool {
    // 启发式：行首 `|` 视为表行（「a | b」散文不会命中；`| note` 仍会进 Table）。
    line.trim_start().starts_with('|')
}

fn is_list_line(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        return true;
    }
    let mut chars = t.chars().peekable();
    let mut saw_digit = false;
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            saw_digit = true;
            chars.next();
            continue;
        }
        break;
    }
    if !saw_digit {
        return false;
    }
    match chars.next() {
        Some('.') | Some(')') => chars.next() == Some(' '),
        _ => false,
    }
}

fn is_atx_heading_line(line: &str) -> bool {
    let t = line.trim_start();
    let n = t.chars().take_while(|c| *c == '#').count();
    (1..=6).contains(&n) && t.as_bytes().get(n) == Some(&b' ')
}

fn is_thematic_break_line(line: &str) -> bool {
    let t = line.trim();
    if t.len() < 3 {
        return false;
    }
    let marker = t.as_bytes()[0];
    // 95 = b'_'；避免 byte char `b'_'`（lizard 会把后续函数 nloc 并进本函数）。
    if marker != b'-' && marker != b'*' && marker != 95 {
        return false;
    }
    for byte in t.bytes() {
        if byte != marker && byte != b' ' {
            return false;
        }
    }
    true
}

fn is_block_continuation(line: &str) -> bool {
    // 用 "\t" 而非 '\t'：后者会让 lizard 误判后续函数 nloc（fn-nloc ratchet）。
    line.starts_with("    ") || line.starts_with("\t")
}

fn is_blockquote_line(line: &str) -> bool {
    line.trim_start().starts_with('>')
}

fn classify_block_line(line: &str) -> BlockKind {
    if is_blockquote_line(line) {
        BlockKind::Blockquote
    } else if is_table_line(line) {
        BlockKind::Table
    } else if is_list_line(line) {
        BlockKind::List
    } else {
        BlockKind::Paragraph
    }
}

/// 该行是否与上一条属于同一可续块（同类型，或列表/段落的续行）。
fn same_block_continuation(prev: BlockKind, kind: BlockKind, line: &str) -> bool {
    prev == kind
        || (prev == BlockKind::List && is_block_continuation(line))
        || (prev == BlockKind::Paragraph && is_block_continuation(line))
}

/// ATX 标题或分隔线（整行直接闭合输出）。
fn is_atx_heading_or_thematic_line(line: &str) -> bool {
    is_atx_heading_line(line) || is_thematic_break_line(line)
}

fn push_pending_line(pending: &mut String, line: &str) {
    if !pending.is_empty() {
        pending.push('\n');
    }
    pending.push_str(line);
}

fn open_fence_plain_text(ch: u8, run: usize, lang: &str, body: &str, open_tail: &str) -> String {
    let mark = fence_marker_str(ch, run);
    let mut plain = String::new();
    plain.push_str(&mark);
    plain.push_str(lang);
    plain.push('\n');
    plain.push_str(body);
    plain.push_str(open_tail);
    plain
}

/// 块切分状态机：逐行吸收，把「已闭合的块」追加到调用方给的缓冲。
///
/// 用 `&mut Vec<SealedBlock>` 而不是返回值，是为了让调用方能复用同一块缓冲
/// （流式每帧要吸收很多行，其中多数行不产出块）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BlockSplitter {
    pending: String,
    pending_kind: Option<BlockKind>,
    fence: FenceMode,
}

impl BlockSplitter {
    fn flush_pending(&mut self, out: &mut Vec<SealedBlock>) {
        if self.pending.is_empty() {
            self.pending_kind = None;
            return;
        }
        out.push(SealedBlock::Markdown(std::mem::take(&mut self.pending)));
        self.pending_kind = None;
    }

    fn close_open_fence(&mut self, out: &mut Vec<SealedBlock>) {
        if let FenceMode::Open {
            ch,
            run,
            lang,
            body,
        } = std::mem::replace(&mut self.fence, FenceMode::Off)
        {
            out.push(SealedBlock::Fence {
                ch,
                run,
                lang,
                body,
            });
        }
    }

    /// 消息结束：把 pending / 未闭合围栏全部冻成块。
    pub(crate) fn seal(&mut self, out: &mut Vec<SealedBlock>) {
        self.flush_pending(out);
        self.close_open_fence(out);
    }

    fn open_fence_plain(&self, open_tail: &str) -> Option<String> {
        match &self.fence {
            FenceMode::Off => None,
            FenceMode::Open {
                ch,
                run,
                lang,
                body,
            } => Some(open_fence_plain_text(*ch, *run, lang, body, open_tail)),
        }
    }

    fn try_absorb_fence(&mut self, line: &str, out: &mut Vec<SealedBlock>) -> bool {
        if matches!(&self.fence, FenceMode::Open { .. }) {
            let closing = match &self.fence {
                FenceMode::Open { ch, run, .. } => parse_fence_line(line)
                    .is_some_and(|(c, r, info)| c == *ch && r >= *run && info.is_empty()),
                FenceMode::Off => false,
            };
            if closing {
                self.close_open_fence(out);
            } else if let FenceMode::Open { body, .. } = &mut self.fence {
                body.push_str(line);
                body.push('\n');
            }
            return true;
        }
        let Some((ch, run, info)) = parse_fence_line(line) else {
            return false;
        };
        self.flush_pending(out);
        self.fence = FenceMode::Open {
            ch,
            run,
            lang: info.to_string(),
            body: String::new(),
        };
        true
    }

    /// 吸收一条**完整行**（不含行尾换行）。
    pub(crate) fn absorb_line(&mut self, line: &str, out: &mut Vec<SealedBlock>) {
        if self.try_absorb_fence(line, out) {
            return;
        }
        if line.trim().is_empty() {
            self.flush_pending(out);
            out.push(SealedBlock::Blank);
            return;
        }
        if is_atx_heading_or_thematic_line(line) {
            self.flush_pending(out);
            out.push(SealedBlock::Markdown(line.to_string()));
            return;
        }
        let kind = classify_block_line(line);
        match self.pending_kind {
            None => {
                push_pending_line(&mut self.pending, line);
                self.pending_kind = Some(kind);
            }
            Some(prev) if same_block_continuation(prev, kind, line) => {
                push_pending_line(&mut self.pending, line);
            }
            Some(_) => {
                self.flush_pending(out);
                push_pending_line(&mut self.pending, line);
                self.pending_kind = Some(kind);
            }
        }
    }

    /// 活跃末块的**源文本**（`None` = 没有活跃块）；围栏缓冲整段还原为纯文本。
    #[must_use]
    pub(crate) fn open_plain(&self, open_line: Option<&str>) -> Option<String> {
        match open_line {
            Some(open) => Some(self.open_fence_plain(open).unwrap_or_else(|| {
                let mut buf = self.pending.clone();
                push_pending_line(&mut buf, open);
                buf
            })),
            None => self.open_fence_plain("").or_else(|| {
                if self.pending.is_empty() {
                    None
                } else {
                    Some(self.pending.clone())
                }
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split_lines(lines: &[&str], finalize: bool) -> Vec<SealedBlock> {
        let mut splitter = BlockSplitter::default();
        let mut out = Vec::new();
        for line in lines {
            splitter.absorb_line(line, &mut out);
        }
        if finalize {
            splitter.seal(&mut out);
        }
        out
    }

    #[test]
    fn blank_line_yields_blank_block() {
        assert_eq!(split_lines(&["", ""], false), vec![SealedBlock::Blank; 2]);
    }

    #[test]
    fn heading_freezes_as_its_own_block() {
        assert_eq!(
            split_lines(&["# Title", "more"], false),
            vec![SealedBlock::Markdown("# Title".into())]
        );
    }

    #[test]
    fn paragraph_continuation_stays_in_one_block() {
        assert_eq!(
            split_lines(&["one", "two", "", "three"], true),
            vec![
                SealedBlock::Markdown("one\ntwo".into()),
                SealedBlock::Blank,
                SealedBlock::Markdown("three".into()),
            ]
        );
    }

    #[test]
    fn list_does_not_merge_into_paragraph() {
        assert_eq!(
            split_lines(&["para", "- item"], true),
            vec![
                SealedBlock::Markdown("para".into()),
                SealedBlock::Markdown("- item".into()),
            ]
        );
    }

    #[test]
    fn table_lines_freeze_as_one_block() {
        assert_eq!(
            split_lines(&["| a | b |", "|---|---|", "| 1 | 2 |"], true),
            vec![SealedBlock::Markdown(
                "| a | b |\n|---|---|\n| 1 | 2 |".into()
            )]
        );
    }

    #[test]
    fn blockquote_does_not_merge_with_following_paragraph() {
        assert_eq!(
            split_lines(&["> quote", "", "para"], true),
            vec![
                SealedBlock::Markdown("> quote".into()),
                SealedBlock::Blank,
                SealedBlock::Markdown("para".into()),
            ]
        );
    }

    #[test]
    fn closed_fence_keeps_inner_blank_lines_in_one_block() {
        assert_eq!(
            split_lines(&["```rust", "", "let x = 1;", "```"], false),
            vec![SealedBlock::Fence {
                ch: b'`',
                run: 3,
                lang: "rust".into(),
                body: "\nlet x = 1;\n".into(),
            }]
        );
    }

    #[test]
    fn unclosed_fence_only_seals_on_finalize() {
        let mut splitter = BlockSplitter::default();
        let mut out = Vec::new();
        splitter.absorb_line("```", &mut out);
        splitter.absorb_line("let x = 1;", &mut out);
        assert!(out.is_empty(), "未闭合围栏不应产出块：{out:?}");
        assert_eq!(
            splitter.open_plain(None).as_deref(),
            Some("```\nlet x = 1;\n")
        );
        splitter.seal(&mut out);
        assert_eq!(
            out,
            vec![SealedBlock::Fence {
                ch: b'`',
                run: 3,
                lang: String::new(),
                body: "let x = 1;\n".into(),
            }]
        );
    }

    #[test]
    fn open_line_joins_pending_without_freezing() {
        let mut splitter = BlockSplitter::default();
        let mut out = Vec::new();
        splitter.absorb_line("one", &mut out);
        assert!(out.is_empty());
        assert_eq!(
            splitter.open_plain(Some("two")).as_deref(),
            Some("one\ntwo")
        );
    }

    #[test]
    fn thematic_break_freezes_as_its_own_block() {
        assert_eq!(
            split_lines(&["---", "x"], false),
            vec![SealedBlock::Markdown("---".into())]
        );
    }

    #[test]
    fn list_indented_continuation_stays_in_one_block() {
        assert_eq!(
            split_lines(&["- a", "    cont"], true),
            vec![SealedBlock::Markdown("- a\n    cont".into())]
        );
    }

    #[test]
    fn open_plain_is_none_without_pending_or_open_line() {
        assert_eq!(BlockSplitter::default().open_plain(None), None);
    }
}
