//! `render::inline` 的用例（issue #849 第二半）：行内展开的物理行。
//!
//! 挂在这里而不是 `render/tests.rs`：那个文件已经贴着 lizard 的 200 nloc 上限
//! （它会把整个 `mod tests` 并成一只「函数」）。

use super::super::super::state::{LineKind, ToolDetail, UiState};
use super::super::body_rows;
use unicode_width::UnicodeWidthStr;

/// 行内展开（issue #849 第二半）：小的工具详情贴在**那一行下面**，收起后还原；
/// 行内块的每一行都挂那条工具行的 log 下标（点它就等于点那一行）。
#[test]
fn an_expanded_tool_row_renders_its_detail_below() {
    let mut st = UiState::new();
    st.set_palette(super::Palette::default());
    st.push_line(LineKind::Tool, "✓ exec");
    let uid = st.lines[0].uid();
    st.tool_details.insert(
        uid,
        ToolDetail {
            text: "a\nb".to_string(),
            truncated: false,
        },
    );
    st.detail_chars = 3;

    let width = 80;
    let before = body_rows(&st, width);
    assert!(st.toggle_inline_detail(0), "第一次是展开");

    let after = body_rows(&st, width);
    assert_eq!(after.len(), before.len() + 2, "两行详情多出两行");
    let text: String = after.iter().map(|r| r.line.to_string()).collect();
    assert!(
        text.contains("│ a") && text.contains("│ b"),
        "详情内容：{text:?}"
    );
    let inline: Vec<_> = after.iter().filter(|r| r.log_index == Some(0)).collect();
    assert!(
        inline.len() >= 3,
        "行内块与工具行同挂 idx=0（点它 = 点那一行）"
    );
    for r in &after {
        assert!(
            UnicodeWidthStr::width(r.line.to_string().as_str()) <= width,
            "行内块也不许超宽：{:?}",
            r.line.to_string()
        );
    }

    assert!(!st.toggle_inline_detail(0), "再翻一次收起");
    assert_eq!(body_rows(&st, width).len(), before.len(), "收起后回到原样");
}

/// 折叠进摘要的工具行不画行内块（`line_rows` 对 hidden 早退），`inline_open` 留着不影响。
#[test]
fn a_hidden_tool_row_renders_no_inline_block() {
    let mut st = UiState::new();
    st.set_palette(super::Palette::default());
    st.push_line(LineKind::Tool, "✓ a");
    st.push_line(LineKind::Tool, "✓ b");
    let uid = st.lines[0].uid();
    st.tool_details.insert(
        uid,
        ToolDetail {
            text: "a".to_string(),
            truncated: false,
        },
    );
    assert!(st.toggle_inline_detail(0));
    st.fold_process_runs(None);
    let text: String = body_rows(&st, 80)
        .iter()
        .map(|r| r.line.to_string())
        .collect();
    assert!(
        !text.contains("│ a"),
        "折进摘要里的工具行不该画行内块：{text:?}"
    );
}
