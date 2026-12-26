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

/// 光标停在**小输出**的工具行上按 `Enter`：开的是**行内**那一档（再按一次收起），
/// 不动浮层（issue #849 第二半）。
#[test]
fn enter_on_a_small_tool_row_toggles_the_inline_block() {
    let mut st = UiState::new();
    let a = push_tool(&mut st, Some("a-out"));
    let b = push_tool(&mut st, Some("b-out"));

    st.fold_cursor = Some(0);
    assert!(st.fold_nav_key(&key(KeyCode::Enter)));
    assert!(st.inline_open.is_open(&a), "开的是光标那一行");
    assert!(!st.inline_open.is_open(&b), "不是最近一条");
    assert!(st.detail.is_none(), "小输出不该开浮层");

    // 再按一次：收起。
    assert!(st.fold_nav_key(&key(KeyCode::Enter)));
    assert!(!st.inline_open.is_open(&a), "再按一次收起");

    // 换一条：开的是那一行。
    st.fold_cursor = Some(1);
    assert!(st.fold_nav_key(&key(KeyCode::Enter)));
    assert!(st.inline_open.is_open(&b));
}

/// **大输出**（超过共享阈值 `inline_ok`）仍开浮层 —— 判定在共享层，不在这里现算。
#[test]
fn enter_on_a_big_tool_row_still_opens_the_overlay() {
    let mut st = UiState::new();
    let big = ["字"; BIG_LINES].join("\n");
    push_tool(&mut st, Some(&big));

    st.fold_cursor = Some(0);
    assert!(st.fold_nav_key(&key(KeyCode::Enter)));

    assert!(st.detail.is_some(), "大输出开浮层");
    assert!(st.inline_open.is_empty(), "不该同时开行内");
}

/// `/detail n` 是「我要看全文」的显式命令：小输出也直接开浮层。
#[test]
fn the_detail_command_always_opens_the_overlay() {
    let mut st = UiState::new();
    push_tool(&mut st, Some("small"));

    st.open_detail_command(None);

    assert!(st.detail.is_some(), "/detail 不看阈值");
    assert!(st.inline_open.is_empty());
}

/// 超过共享阈值那么多行（`INLINE_MAX_LINES + 1`）。
pub(super) const BIG_LINES: usize = crabmate_client_api::expand::INLINE_MAX_LINES + 1;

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
