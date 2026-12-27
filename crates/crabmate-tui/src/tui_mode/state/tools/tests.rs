//! `/detail` 数据侧表（issue #428 第 3 条）的用例：写入、截断、预算淘汰、前插不平移。
//!
//! 只覆盖**数据**这一层（侧表怎么填、什么时候丢）。浮层的按键与折行在
//! `detail_tests.rs`，两者分开是因为这里不需要构造渲染环境。
//!
//! 侧表的键是**行的 uid**（issue #849），不是行号：`/older` 前插只动行号、不动 uid。

use super::super::{DetailOverlay, LineKind, ToolDetail, UiState};
use super::*;

/// 推一条工具行并给它挂一份详情，返回那一行的 uid（`/detail` 侧表的键）。
fn tool_line_with_detail(st: &mut UiState, text: &str) -> u64 {
    st.push_line(LineKind::Tool, "✓ exec");
    let uid = st.lines.last().expect("刚推的行").uid();
    st.tool_details.insert(
        uid,
        ToolDetail {
            text: text.to_string(),
            truncated: false,
        },
    );
    st.detail_chars += text.chars().count();
    uid
}

/// 一个开着的浮层（标题随便给一份，测的是它指着哪一行）。
fn overlay(uid: u64, scroll: usize) -> DetailOverlay {
    DetailOverlay {
        uid,
        title: "✓ exec".to_string(),
        scroll,
    }
}

/// 结果带的 `detail` 全文要落到**工具那一行**上，且不参与行文本。
#[test]
fn tool_end_stores_the_full_output() {
    let mut st = UiState::new();
    st.tool_start("c1", "run_command", Some("ls"));
    st.tool_end("c1", "run_command", Some(true), Some("ls"), Some("a\nb\nc"));

    let row = 0;
    let uid = st.lines[row].uid();
    let detail = st.tool_details.get(&uid).expect("详情应落在工具行上");
    assert_eq!(detail.text, "a\nb\nc", "换行要原样保留（摘要才是一行）");
    assert!(!detail.truncated);
    assert_eq!(
        st.lines[row].text(),
        "✓ 命令执行: ls",
        "行文本仍是摘要，不被全文改写"
    );
}

/// 空 / 纯空白输出不建条目：那会让 `/detail` 出现「打开了但什么都没有」的条目。
#[test]
fn empty_output_builds_no_entry() {
    let mut st = UiState::new();
    st.tool_start("c1", "exec", None);
    st.tool_end("c1", "exec", Some(true), None, Some("  \n "));
    assert!(st.tool_details.is_empty());
    assert_eq!(st.detail_chars, 0);
}

/// 单条超过上限时截断并置 `truncated`（浮层尾行据此说明「不一定全部」）。
#[test]
fn single_detail_is_capped_and_flagged() {
    let mut st = UiState::new();
    let long = "字".repeat(DETAIL_MAX_CHARS + 10);
    st.tool_start("c1", "exec", None);
    st.tool_end("c1", "exec", Some(true), None, Some(&long));

    let uid = st.lines[0].uid();
    let detail = st.tool_details.get(&uid).expect("详情");
    assert_eq!(
        detail.text.chars().count(),
        DETAIL_MAX_CHARS,
        "按字符截断（不是字节）"
    );
    assert!(detail.truncated);
}

/// 没有 start 可对的第二个结果（续流中段重发）：按既有语义另起一行，
/// 两条详情各占一行、预算各算一次 —— 不覆盖、也不双计。
#[test]
fn second_result_without_start_gets_its_own_row() {
    let mut st = UiState::new();
    st.tool_start("c1", "exec", None);
    st.tool_end("c1", "exec", Some(true), None, Some("first"));
    st.tool_end("c1", "exec", Some(true), None, Some("second"));

    let first = st.lines[0].uid();
    let second = st.lines[1].uid();
    assert_eq!(
        st.tool_details.get(&first).map(|d| d.text.as_str()),
        Some("first")
    );
    assert_eq!(
        st.tool_details.get(&second).map(|d| d.text.as_str()),
        Some("second")
    );
    assert_eq!(
        st.detail_chars,
        "first".chars().count() + "second".chars().count()
    );
}

/// 总量到顶时先丢**最旧**的（行序最早的；`/detail` 默认落点是最近一条）。
#[test]
fn budget_evicts_the_oldest_rows_first() {
    let mut st = UiState::new();
    let uids: Vec<u64> = (0..3)
        .map(|_| tool_line_with_detail(&mut st, &"x".repeat(1000)))
        .collect();
    st.detail_chars = DETAIL_TOTAL_CHARS;

    st.evict_details(1);

    assert!(!st.tool_details.contains_key(&uids[0]), "最旧的一条先走");
    assert!(st.tool_details.contains_key(&uids[2]), "最近的留着");
    assert_eq!(st.tool_details.len(), 2);
    assert_eq!(st.detail_chars, DETAIL_TOTAL_CHARS - 1000);
}

/// 淘汰按**行序**而不是 uid 序：`/older` 前插进来的行 uid 更大（构造得更晚），
/// 直接 `pop_first()` 会把本轮刚跑完的详情先丢掉（issue #849 的反面用例）。
#[test]
fn eviction_follows_row_order_not_uid_order() {
    let mut st = UiState::new();
    let recent = tool_line_with_detail(&mut st, &"y".repeat(1000));
    st.prepend_replayed(vec![(
        LineKind::User,
        "老问题".to_string(),
        None,
        None,
        None,
    )]);
    st.push_line(LineKind::Tool, "✓ old");
    let older = st.lines[0].uid();
    assert!(older > recent, "前插进来的更早的行拿到的是更大的 uid");

    st.tool_details.insert(
        older,
        ToolDetail {
            text: "z".repeat(1000),
            truncated: false,
        },
    );
    st.detail_chars = DETAIL_TOTAL_CHARS;

    st.evict_details(1);

    assert!(
        !st.tool_details.contains_key(&older),
        "行序更早的那条先走（不是 uid 更小的那条）"
    );
    assert!(st.tool_details.contains_key(&recent), "最近那条留着");
}

/// `/older` 前插只动行号：侧表按 uid 作键、**不用平移**，浮层也还指着同一行（issue #849）。
#[test]
fn prepend_leaves_uid_keyed_details_and_the_overlay_alone() {
    let mut st = UiState::new();
    let uid = tool_line_with_detail(&mut st, "out");
    st.detail = Some(overlay(uid, 3));

    st.prepend_replayed(vec![(
        LineKind::User,
        "老问题".to_string(),
        None,
        None,
        None,
    )]);

    assert!(st.tool_details.contains_key(&uid), "侧表键是 uid，不该变");
    assert_eq!(st.lines[1].uid(), uid, "那一行还在，只是行号变了");
    assert_eq!(
        st.detail.as_ref().map(|d| (d.uid, d.scroll)),
        Some((uid, 3)),
        "浮层还指着那一行，滚动位置也没被重置"
    );
}

/// 切会话清空 transcript 时，侧表与浮层必须一起作废。
#[test]
fn reset_transcript_drops_details_and_the_overlay() {
    let mut st = UiState::new();
    let uid = tool_line_with_detail(&mut st, "out");
    st.detail = Some(overlay(uid, 0));

    st.reset_transcript();

    assert!(st.tool_details.is_empty());
    assert_eq!(st.detail_chars, 0);
    assert!(st.detail.is_none());
}

/// 起点记下的**参数侧**路径（issue #845）不能被「结果那帧没给路径」抹掉：
/// `remember_tool_path` 对 `None` 是 no-op（没路径的行就不该有这一条），所以
/// 工具跑完之后那一行仍然指得出文件。反过来，结果给了 `primary_path` 就是它说了算。
#[test]
fn start_side_tool_path_survives_a_result_without_one() {
    let mut st = UiState::new();
    // `tool_start` 返回行号：调用方（`on_msg` 的 `ToolStart` 臂）拿它写侧表。
    let row = st.tool_start("c1", "modify_file", Some("改 src/a.rs"));
    st.remember_tool_path(row, Some("src/a.rs"));
    let uid = st.lines[row].uid();

    st.tool_end("c1", "modify_file", Some(true), Some("改好了"), None);
    assert_eq!(
        st.tool_paths.get(&uid).map(String::as_str),
        Some("src/a.rs"),
        "结果那帧没有路径 → 起点那条要留着"
    );

    st.remember_tool_path(row, Some("src/b.rs"));
    assert_eq!(
        st.tool_paths.get(&uid).map(String::as_str),
        Some("src/b.rs"),
        "结果给了 primary_path 就覆写（结果信封是最终事实）"
    );
}
