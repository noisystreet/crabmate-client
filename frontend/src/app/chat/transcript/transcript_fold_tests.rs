//! transcript 折叠接线（issue #691 ②）的 host 回归：`plan_tui_sync` 产出的折叠差量与
//! `fold_sync` 的段戳语义。
//!
//! 从 `transcript_sync_tests.rs` 拆出（那边已到 920 行上限）。`#[path]` 挂在
//! `transcript_sync` 下，所以 `super` 就是它，`PlanTuiSyncArgs` / `TuiMountState` 等
//! 直接可见，不必再开放任何 `pub`。

use super::*;
use crate::storage::StoredMessageState;

fn message(id: &str, role: &str, text: &str) -> StoredMessage {
    StoredMessage {
        id: id.to_string(),
        role: role.to_string(),
        text: text.to_string(),
        reasoning_text: String::new(),
        image_urls: vec![],
        state: None,
        is_tool: false,
        tool_call_id: None,
        tool_name: None,
        created_at: 0,
    }
}

/// 带 `fold_expanded` 的同步（#691）：用户手动展开过的段以 `FoldRun::key` 记录。
fn sync_with_fold(
    prev: Option<&TuiMountState>,
    messages: &[StoredMessage],
    fold_expanded: &HashSet<String>,
) -> TuiSyncPlan {
    let tool_chunks = HashMap::new();
    let empty_jobs = HashMap::new();
    let empty_paths = HashMap::new();
    plan_tui_sync(PlanTuiSyncArgs {
        prev: prev.cloned(),
        messages,
        session_id: "s1",
        overlay: None,
        locale: Locale::ZhHans,
        apply_assistant_display_filters: false,
        markdown_render: true,
        show_turn_context_inject: false,
        tool_chunks: &tool_chunks,
        tool_jobs: &empty_jobs,
        tool_file_paths: &empty_paths,
        open_file_enabled: false,
        think_open: &HashSet::new(),
        fold_expanded,
    })
}

/// 一个「连续两条工具行 + 终答」的会话（一轮已收口 → 应折成一段）。
fn folded_turn_messages() -> Vec<StoredMessage> {
    let mut a = message("t1", "system", "read_file");
    a.is_tool = true;
    a.tool_call_id = Some("t1".to_string());
    a.tool_name = Some("read_file".to_string());
    let mut b = message("t2", "system", "list_dir");
    b.is_tool = true;
    b.tool_call_id = Some("t2".to_string());
    b.tool_name = Some("list_dir".to_string());
    vec![
        message("u1", "user", "跑两个工具"),
        a,
        b,
        message("a1", "assistant", "两个工具都跑完了。"),
    ]
}

#[test]
fn committed_turn_records_one_fold_stamp() {
    let msgs = folded_turn_messages();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    // 首帧是全量重建：折叠已内联进 HTML，所以**不发** op，只把段戳记进 next。
    assert!(
        first.fold_ops.is_empty(),
        "全量重建靠内联折叠，ops={:?}",
        first.fold_ops
    );
    assert_eq!(first.next.folded.len(), 1);

    // 同一内容再来一帧：不该有任何 DOM 操作（含 body 重建）。
    let again = sync_with_fold(Some(&first.next), &msgs, &HashSet::new());
    assert!(again.fold_ops.is_empty(), "ops={:?}", again.fold_ops);
    assert!(again.refresh_bodies.is_empty());
}

#[test]
fn expanding_a_folded_run_does_not_rebuild_bodies() {
    // 一次点击只该产生一条折叠操作。若 `live_unchanged` 因折叠变化而放行，就会掉进
    // `same_ids` 分支的 `plan_refresh_bodies`：对**全部**消息 ReplaceAll —— 重跑 Markdown、
    // 撤图片 blob，等于「点一下摘要重建整列气泡」。
    let msgs = folded_turn_messages();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    let key = first
        .next
        .folded
        .first()
        .map(|stamp| stamp.key.clone())
        .expect("首帧应记下一段折叠段戳");
    let mut expanded = HashSet::new();
    expanded.insert(key);
    let second = sync_with_fold(Some(&first.next), &msgs, &expanded);
    assert_eq!(second.fold_ops.len(), 1, "ops={:?}", second.fold_ops);
    assert!(
        second.refresh_bodies.is_empty(),
        "点开摘要不该重建其它气泡（{} 条）",
        second.refresh_bodies.len()
    );
}

#[test]
fn a_running_turn_freezes_fold_state_instead_of_unfolding() {
    // 新一轮开始后 `plan_runs` 返回空，若照常求差会把已折段全部 `Clear` —— 表现为
    // 「每发一条消息，整列折叠段展开一次、收口后再折回」。流式期间必须冻结折叠态。
    let msgs = folded_turn_messages();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    assert_eq!(first.next.folded.len(), 1);

    let mut running = msgs.clone();
    let mut live = message("a2", "assistant", "");
    live.state = Some(StoredMessageState::Loading);
    running.push(live);

    let second = sync_with_fold(Some(&first.next), &running, &HashSet::new());
    assert!(
        second.fold_ops.is_empty(),
        "流式期间不该改动折叠态：{:?}",
        second.fold_ops
    );
    assert_eq!(
        second.next.folded, first.next.folded,
        "折叠段戳必须原样保留"
    );
}

#[test]
fn fold_state_returns_once_the_turn_settles() {
    // 冻结只是延后：本轮收口后新段照样折。
    let msgs = folded_turn_messages();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    let mut running = msgs.clone();
    let mut live = message("a2", "assistant", "");
    live.state = Some(StoredMessageState::Loading);
    running.push(live);
    let during = sync_with_fold(Some(&first.next), &running, &HashSet::new());

    let settled = sync_with_fold(Some(&during.next), &msgs, &HashSet::new());
    assert_eq!(settled.next.folded, first.next.folded);
    assert!(settled.fold_ops.is_empty(), "同一内容不该反复发折叠操作");
}
#[test]
fn a_manually_expanded_run_stays_open_across_later_turns() {
    // sticky 全链路：用户点开第 1 轮的过程段 → 第 2 轮流式 → 第 2 轮收口，该段都不得被自动折回。
    // （domain 单测只钉「expanded 命中 → folded=false」；这里钉接线侧跨回合保持。）
    let msgs = folded_turn_messages();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    let key = first
        .next
        .folded
        .first()
        .map(|stamp| stamp.key.clone())
        .expect("首帧应记下一段折叠段戳");

    let mut expanded = HashSet::new();
    expanded.insert(key.clone());
    let opened = sync_with_fold(Some(&first.next), &msgs, &expanded);
    assert!(
        opened
            .fold_ops
            .iter()
            .any(|op| matches!(op, FoldOp::Set { folded: false, .. })),
        "点开应发一条 folded=false 的 op：{:?}",
        opened.fold_ops
    );

    // 第 2 轮正在跑。
    let mut running = msgs.clone();
    let mut live = message("a2", "assistant", "");
    live.state = Some(StoredMessageState::Loading);
    running.push(live);
    let during = sync_with_fold(Some(&opened.next), &running, &expanded);
    assert!(during.fold_ops.is_empty(), "流式期间不动折叠态");

    // 第 2 轮收口（同一条消息落地成终答）。
    let mut settled = running.clone();
    if let Some(last) = settled.last_mut() {
        last.state = None;
        last.text = "第二轮完成。".to_string();
    }
    let after = sync_with_fold(Some(&during.next), &settled, &expanded);
    let stamp = after
        .next
        .folded
        .iter()
        .find(|stamp| stamp.key == key)
        .expect("第 1 轮的段戳应保留");
    assert!(!stamp.folded, "用户展开过的段不该被后续回合自动折回");
    assert!(
        !after
            .fold_ops
            .iter()
            .any(|op| matches!(op, FoldOp::Set { folded: true, key: k, .. } if *k == key)),
        "不该给该段发折叠 op：{:?}",
        after.fold_ops
    );
}
