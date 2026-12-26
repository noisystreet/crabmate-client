//! 工具行**行内展开**的物理行（issue #849 第二半）。
//!
//! 小的工具输出（`crabmate_client_api::expand::inline_ok` 说可以的那种）直接贴在那一行
//! 下面，而不是开浮层；大的仍走 `/detail` 的浮层 —— 判定与阈值都在共享层，这里只管画。
//!
//! 每一行都挂 `BodyRow::content(idx, …)`，**`idx` 是那条工具行的下标**：点一下行内块就等于
//! 点那一行（于是再点一下就收起，与 `Enter` 同一条路）。块本身没有链接热区（`links` 空）。

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::super::palette::Palette;
use super::super::text::wrap_display;
use super::{BodyRow, truncate_display};

/// 行内块的沟槽：既错开正文列，也让它一眼不是正文（「这是上面那一行下面的东西」）。
const GUTTER: &str = "   │ ";

/// 一块最多画多少物理行（防御）：源文本已被 `inline_ok` 限在 6 行 / 每行 100 字符，
/// 但**窄终端折行**之后可以很多行 —— 超过就收口并说明还有多少行。
const INLINE_ROW_CAP: usize = 24;

/// 一条工具行的行内详情 → 若干 `BodyRow`（都挂 `idx`）。
///
/// 空文本不出行（调用方只在该行确实有详情时才把 `Some` 递进来）。
pub(super) fn inline_rows(idx: usize, text: &str, width: usize, pal: &Palette) -> Vec<BodyRow> {
    let body_w = width.saturating_sub(GUTTER.chars().count()).max(1);
    let style = Style::new().fg(pal.muted);
    let mut rows: Vec<BodyRow> = Vec::new();
    let mut cut = 0usize;
    for raw in text.lines() {
        for piece in wrap_display(raw, body_w) {
            if rows.len() >= INLINE_ROW_CAP {
                cut += 1;
                continue;
            }
            rows.push(BodyRow::content(
                idx,
                Line::from(vec![
                    Span::styled(GUTTER.to_string(), style),
                    Span::styled(piece, style),
                ]),
                Vec::new(),
            ));
        }
    }
    if cut > 0 {
        let more = format!("{GUTTER}… 还有 {cut} 行（/detail 看全文）");
        rows.push(BodyRow::content(
            idx,
            Line::from(Span::styled(truncate_display(&more, width), style)),
            Vec::new(),
        ));
    }
    rows
}

#[cfg(test)]
#[path = "inline_tests.rs"]
mod inline_tests;
