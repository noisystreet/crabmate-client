//! SSE 帧切分（S6e / #599）：把「按 `\n\n` 切块 + 取 `id:` + join `data:` 行」收敛成一份。
//!
//! 只做 L2：**不含任何回调、不含 IO**（`scripts/check-boundaries.sh` 保证 client-api 不碰
//! `web-sys` / `reqwest` / `tokio`）。帧怎么分发给 UI 仍留各端（L3）。
//!
//! **不持有跨块状态**：`last_event_id` 归调用方维护（两端的上报时机不同 —— Web 要回调
//! `on_last_sse_event_id`，TUI 只写 `outcome`），这里只产出事实（[`SseBlock`]）。
//!
//! 为什么值得共用：坏帧、跨 chunk 半行、一次读到多个事件、尾部无 `\n\n`、`id:` 续传
//! 这些边界，过去要两端各修一次、各测一次。

use crabmate::cm_sse_protocol::{join_sse_data_lines, parse_sse_event_id};

/// SSE 单帧分类：区分「任意有效负载」与「正文 delta」，供空闲 / 空回复判定使用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SseFrameKind {
    Ignored,
    Control,
    TextDelta,
    StreamEnded,
}

impl SseFrameKind {
    /// 是否算「有意义的帧」（`Ignored` 之外都算）。
    #[must_use]
    pub fn counts_as_meaningful(self) -> bool {
        !matches!(self, Self::Ignored)
    }

    /// 是否是正文 delta（用于「有没有真的吐字」的判定）。
    #[must_use]
    pub fn counts_as_text_delta(self) -> bool {
        matches!(self, Self::TextDelta)
    }
}

/// 一个已切成的事件块。只携带**事实**，不持有跨块状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseBlock {
    /// 原始块正文（已去掉分隔用的 `\n\n`，未 join data 行）。
    pub raw: String,
    /// 块内的 `id:` 值；块内没有 `id:` 时为 `None`（调用方据此决定是否上报续传序号）。
    pub id: Option<u64>,
    /// `join_sse_data_lines` 的结果；块内没有 `data:` 行（注释 / 坏帧）时为 `None`。
    pub data: Option<String>,
}

impl SseBlock {
    /// 该块是否全空白。
    ///
    /// 只给判定、不给动作：跳过它之前是否还要做别的（Web 仍要记 `id`）由调用方决定 ——
    /// 这里替它跳过会把「只带 `id:` 的空块」也一并吞掉，那正是续传序号最容易丢的地方。
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.raw.trim().is_empty()
    }
}

/// 切出缓冲里的**下一个**完整块（`\n\n` 分隔），**不解析** `id:` / `data:`。
///
/// 给「本来就要自己解析」的调用方用（Web 的 `handle_sse_block` 还要回调
/// `on_last_sse_event_id`）：它们拿原文即可，不必为一份用不上的 `SseBlock` 多扫两遍。
///
/// 就地移除已消费前缀（`drain`），避免对剩余缓冲整段重建。
pub fn next_sse_block_raw(buffer: &mut String) -> Option<String> {
    let pos = buffer.find("\n\n")?;
    let raw = buffer[..pos].to_string();
    buffer.drain(..pos + 2);
    Some(raw)
}

/// 切出下一个完整块并解析成 [`SseBlock`]（`id:` / `data:` 一次取好）。
pub fn next_sse_block(buffer: &mut String) -> Option<SseBlock> {
    next_sse_block_raw(buffer).map(sse_block_from_raw)
}

fn sse_block_from_raw(raw: String) -> SseBlock {
    let id = parse_sse_event_id(&raw);
    let data = join_sse_data_lines(&raw);
    SseBlock { raw, id, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 两个完整事件（含 UTF-8 正文）。
    const STREAM: &str = concat!(
        "id: 1\n",
        "data: {\"type\":\"TEXT_MESSAGE_CONTENT\",\"delta\":\"你好\"}\n",
        "\n",
        "id: 2\n",
        "data: {\"type\":\"RUN_FINISHED\"}\n",
        "\n",
    );

    /// 按给定切法喂完整条流，返回切出的块。
    ///
    /// 尾部残余由**调用方**各自收（TUI 补 `\n\n` 再切；Web 直接把残余当一块交给
    /// `handle_sse_block`），共享层不再提供「取尾部」—— 两端在这一点上语义不同，
    /// 下沉只会改掉某一端的行为。这里用 TUI 的做法收尾，顺带锚住这条路径。
    fn split_with(chunks: &[String]) -> Vec<SseBlock> {
        let mut buf = String::new();
        let mut out = Vec::new();
        for c in chunks {
            buf.push_str(c);
            while let Some(b) = next_sse_block(&mut buf) {
                out.push(b);
            }
        }
        if !buf.trim().is_empty() {
            if !buf.ends_with("\n\n") {
                buf.push_str("\n\n");
            }
            while let Some(b) = next_sse_block(&mut buf) {
                out.push(b);
            }
        }
        out
    }

    #[test]
    fn whole_stream_yields_two_blocks_with_ids() {
        let blocks = split_with(&[STREAM.to_string()]);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].id, Some(1));
        assert_eq!(blocks[1].id, Some(2));
        assert!(
            blocks[0]
                .data
                .as_deref()
                .is_some_and(|d| d.contains("你好")),
            "正文要完整取出来"
        );
        assert!(blocks.iter().all(|b| !b.is_blank()));
    }

    /// **本模块存在的理由**：同一事件流按任意 char 边界切，输出必须一致。
    ///
    /// 网络分片可以在任何位置断开（WASM 的 `body_reader` 只把「完整码点前缀」交进来，
    /// 所以 char 边界就是最碎的真实切法）。
    #[test]
    fn any_chunk_boundary_yields_the_same_blocks() {
        let reference = split_with(&[STREAM.to_string()]);

        let bytewise: Vec<String> = STREAM.chars().map(|c| c.to_string()).collect();
        assert_eq!(split_with(&bytewise), reference, "逐字符切分");

        // 正好切在 `\n\n` 中间（半行 + 半空行），这是最容易写错的位置。
        let mid = STREAM.find("\n\n").expect("样本里应有分隔符") + 1;
        let halves = [STREAM[..mid].to_string(), STREAM[mid..].to_string()];
        assert_eq!(split_with(&halves), reference, "切在分隔符中间");

        // 每 3 个字符切一次（奇数长度，跨块边界不整齐）。
        let threes: Vec<String> = STREAM
            .chars()
            .collect::<Vec<_>>()
            .chunks(3)
            .map(|c| c.iter().collect())
            .collect();
        assert_eq!(split_with(&threes), reference, "固定 3 字符切分");
    }

    /// 尾部没有 `\n\n` 收尾时，残余也要能被取出来。
    #[test]
    fn a_tail_without_a_trailing_separator_is_still_returned() {
        let tail = format!("{STREAM}id: 3\ndata: {{}}");
        let blocks = split_with(&[tail]);
        assert_eq!(blocks.len(), 3, "两个完整块 + 一个尾部残余");
        assert_eq!(blocks[2].id, Some(3));
        assert!(!blocks[2].is_blank());
    }

    /// 只有 `id:` 没有 `data:` 的块：id 要留下（续传序号不能丢），data 为 `None`。
    #[test]
    fn a_block_without_data_lines_keeps_its_id() {
        let blocks = split_with(&["id: 7\n\n".to_string()]);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].id, Some(7), "只有 id 的块也要记下序号");
        assert!(blocks[0].data.is_none(), "没有 data 行时不编造空串");
    }

    /// 多行 `data:` 要按 SSE 规则合并成一条。
    #[test]
    fn multiple_data_lines_are_joined() {
        let blocks = split_with(&["data: alpha\ndata: beta\n\n".to_string()]);
        let joined = blocks[0].data.as_deref().expect("应有 data");
        assert!(
            joined.contains("alpha") && joined.contains("beta"),
            "两行都要在：{joined}"
        );
    }

    /// 全空白块只报「是空白」，**不替调用方丢弃** —— 丢弃策略两端不同。
    #[test]
    fn a_blank_block_is_reported_as_blank_not_swallowed() {
        let blocks = split_with(&["   \n\n".to_string()]);
        assert_eq!(blocks.len(), 1, "空白块也要产出，交给调用方决定");
        assert!(blocks[0].is_blank());
    }

    #[test]
    fn kind_predicates_match_the_two_questions_callers_ask() {
        assert!(!SseFrameKind::Ignored.counts_as_meaningful());
        assert!(!SseFrameKind::Ignored.counts_as_text_delta());
        assert!(SseFrameKind::Control.counts_as_meaningful());
        assert!(!SseFrameKind::Control.counts_as_text_delta());
        assert!(SseFrameKind::TextDelta.counts_as_text_delta());
        assert!(SseFrameKind::StreamEnded.counts_as_meaningful());
    }
}
