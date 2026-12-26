//! 「按行打开详情」的入口用例（issue #849）：折叠导航的 `Enter` 与左键点工具行。
//!
//! 与 `detail_tests.rs` 分开：那边测参数解析 / 选行 / 滚动夹取，这边测**新的入口**
//! —— 光标停在工具行上按 `Enter` 是不是真的把那一行的详情打开了。

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::state::{LineKind, ToolDetail, UiState};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// 一条工具行；`detail` 为 `Some` 时挂上详情。返回那一行的 uid。
fn push_tool(st: &mut UiState, detail: Option<&str>) -> u64 {
    st.push_line(LineKind::Tool, "✓ exec");
    let uid = st.lines.last().expect("刚推的行").uid();
    if let Some(text) = detail {
        st.tool_details.insert(
            uid,
            ToolDetail {
                text: text.to_string(),
                truncated: false,
            },
        );
        st.detail_chars += text.chars().count();
    }
    uid
}

/// 光标停在带详情的工具行上按 `Enter`：打开的是**那一行**的详情。
#[test]
fn enter_on_a_tool_row_opens_its_detail() {
    let mut st = UiState::new();
    let a = push_tool(&mut st, Some("a-out"));
    let b = push_tool(&mut st, Some("b-out"));

    st.fold_cursor = Some(0);
    assert!(st.fold_nav_key(&key(KeyCode::Enter)));
    assert_eq!(
        st.detail.as_ref().map(|d| d.uid),
        Some(a),
        "打开的是光标那一行，不是最近一条"
    );

    // 再挪到下面那条，Enter 换一条。
    st.fold_cursor = Some(1);
    assert!(st.fold_nav_key(&key(KeyCode::Enter)));
    assert_eq!(st.detail.as_ref().map(|d| d.uid), Some(b));
}

/// 光标停在**没有详情**的工具行上按 `Enter`：说一句原因，不开空壳。
#[test]
fn enter_on_a_tool_row_without_detail_explains() {
    let mut st = UiState::new();
    push_tool(&mut st, None);

    st.fold_cursor = Some(0);
    assert!(st.fold_nav_key(&key(KeyCode::Enter)));

    assert!(st.detail.is_none(), "没有详情就不该开浮层");
    assert!(
        st.lines
            .last()
            .expect("提示行")
            .text()
            .contains("没有可展开的详情"),
        "要说出为什么：{}",
        st.lines.last().expect("提示行").text()
    );
}

/// 折叠进摘要里的工具行**不可见** —— 光标不能停到看不见的行上（`↑/↓` 不该「空跳」）。
#[test]
fn the_cursor_skips_tool_rows_hidden_by_a_fold() {
    let mut st = UiState::new();
    push_tool(&mut st, Some("a"));
    push_tool(&mut st, Some("b"));
    st.fold_process_runs(None);
    let summary = st
        .lines
        .iter()
        .position(|l| l.kind() == LineKind::Process)
        .expect("应有摘要行");

    st.begin_fold_nav();
    assert_eq!(
        st.fold_cursor,
        Some(summary),
        "落点是摘要，不是藏起来的工具行"
    );
    assert!(st.fold_nav_key(&key(KeyCode::Up)));
    assert_eq!(st.fold_cursor, Some(summary), "上面没有别的可见行可停");
}
