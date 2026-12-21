//! transcript 折叠接线（issue #691 ②）的 host 回归：`plan_tui_sync` 产出的折叠差量与
//! `fold_sync` 的段戳语义。
//!
//! 从 `transcript_sync_tests.rs` 拆出（那边已到 920 行上限）。`#[path]` 挂在
//! `transcript_sync` 下，所以 `super` 就是它，`PlanTuiSyncArgs` / `TuiMountState` 等
//! 直接可见，不必再开放任何 `pub`。

use super::*;
use crate::storage::StoredMessageState;
// `FoldOp` 原先是经 `transcript_sync` 的 `use` 进来的；#712 把计划类型搬去 `mount_state` 后
// 这里改为直接引（`fold_sync` 是 `transcript` 组的兄弟模块）。
use super::super::fold_sync::FoldOp;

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
    sync_with_fold_abort(prev, messages, fold_expanded, &[])
}

/// 同上 + 用户中断锚点（#705）。`session_id` 固定 `s1`：`plan_runs` 按会话过滤锚点，
/// 所以锚点的 `session_id` 换成别的会话时整条事实不生效。
fn sync_with_fold_abort(
    prev: Option<&TuiMountState>,
    messages: &[StoredMessage],
    fold_expanded: &HashSet<String>,
    aborted_anchors: &[AbortedTurnAnchor],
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
        aborted_anchors,
        answer_claim: None,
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
fn tool_declared_while_live_inserts_one_section_and_keeps_the_fold() {
    // 新轮声明工具调用时 `insert_declared_tool` 把工具行 push 进 messages、再把 loading
    // 尾泡挪到末尾 ⇒ 上一帧的 `mounted_ids` 不再是前缀。**#741 ① 之前**这会走整段重建
    // （每声明一次工具 = 全量 Markdown 解析 + 全 DOM 替换）；现在只把工具行那一节插到
    // 尾泡 wrap 之前，折叠段戳原样保留。
    let msgs = folded_turn_messages();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    let key = first
        .next
        .folded
        .first()
        .map(|stamp| stamp.key.clone())
        .expect("首帧应记下一段折叠段戳");

    // ① 发送：用户行 + loading 尾泡追加（这一帧还是增量，折叠态冻结）。
    let mut running = msgs.clone();
    running.push(message("u2", "user", "再来一轮"));
    let mut tail = message("a2", "assistant", "再读一个文件。");
    tail.state = Some(StoredMessageState::Loading);
    running.push(tail.clone());
    let during = sync_with_fold(Some(&first.next), &running, &HashSet::new());
    assert!(during.fold_ops.is_empty(), "流式期间不动折叠态");
    assert!(during.full_html.is_none(), "追加两行不该整段重建");

    // ② 声明工具调用：工具行插在 loading 尾泡之前（尾泡被挪到末尾）。
    let mut declared = msgs.clone();
    declared.push(message("u2", "user", "再来一轮"));
    let mut t9 = message("t9", "system", "read_file");
    t9.is_tool = true;
    t9.tool_call_id = Some("t9".to_string());
    t9.tool_name = Some("read_file".to_string());
    declared.push(t9);
    declared.push(tail);

    let plan = sync_with_fold(Some(&during.next), &declared, &HashSet::new());
    assert!(plan.full_html.is_none(), "工具行插入不该整段重建（#741 ①）");
    assert_eq!(plan.insert_sections.len(), 1, "只插工具行那一节");
    assert_eq!(
        plan.insert_sections[0].before_id, "a2",
        "插在 live 尾泡之前"
    );
    assert!(plan.append_sections.is_empty(), "尾泡已在 DOM 里，不再追加");
    assert!(
        plan.insert_sections[0]
            .html
            .contains("data-tui-wrap-id=\"t9\""),
        "插的必须是工具行那一节"
    );
    assert!(
        plan.fold_ops.is_empty(),
        "live 期间折叠态冻结：{:?}",
        plan.fold_ops
    );
    assert_eq!(
        plan.next.folded, first.next.folded,
        "折叠段戳必须原样沿用（不是清空重算）"
    );
    assert!(
        plan.next.folded.iter().any(|stamp| stamp.key == key),
        "摘要段键在重建后的段戳表里仍在"
    );
    let ids: Vec<&str> = plan.next.mounted_ids.iter().map(String::as_str).collect();
    let t9_at = ids.iter().position(|id| *id == "t9").expect("工具行已挂载");
    let a2_at = ids.iter().position(|id| *id == "a2").expect("尾泡仍挂载");
    assert!(t9_at < a2_at, "工具行排在尾泡之前：{ids:?}");
}

#[test]
fn a_full_rebuild_while_live_keeps_the_folded_run() {
    // 形状认不出时（这里：已挂载的 u2 被过滤掉）仍走**整段重建**。live 期间
    // `plan_runs` 按设计返回空（正在跑的那轮不折），若整段重建照它算，摘要节点与
    // `--folded` 会一起消失 —— 就是「发一轮新消息，上一轮折好的过程段自己展开、收口
    // 又折回」。整段重建必须沿用上一帧的折叠段戳。
    let msgs = folded_turn_messages();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    let key = first
        .next
        .folded
        .first()
        .map(|stamp| stamp.key.clone())
        .expect("首帧应记下一段折叠段戳");

    let mut running = msgs.clone();
    running.push(message("u2", "user", "再来一轮"));
    let mut tail = message("a2", "assistant", "再读一个文件。");
    tail.state = Some(StoredMessageState::Loading);
    running.push(tail);
    let during = sync_with_fold(Some(&first.next), &running, &HashSet::new());

    // 已挂载的 u2 被过滤 → 形状不认（#741 ① 只认「追加 / 锚在 live 尾泡的插入」）。
    let filtered: Vec<StoredMessage> = running.iter().filter(|m| m.id != "u2").cloned().collect();
    let plan = sync_with_fold(Some(&during.next), &filtered, &HashSet::new());
    let html = plan.full_html.expect("已挂载行消失 ⇒ 应当走整段重建");
    assert!(
        html.contains(&format!("data-tui-fold-key=\"{key}\"")),
        "整段重建丢了摘要节点"
    );
    assert!(
        html.contains("chat-tui-turn-wrap--folded"),
        "整段重建丢了成员折叠类（旧折叠段被展开）"
    );
    assert_eq!(
        plan.next.folded, first.next.folded,
        "折叠段戳必须原样沿用（不是清空重算）"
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

/// 一轮「纯思考段 + 助手尾泡」的形状（用户按停止之后就长这样）：`a1` 是锚点行。
fn aborted_think_turn() -> Vec<StoredMessage> {
    let mut t1 = message("turn-think-t1", "assistant", "");
    t1.reasoning_text = "先想一想".to_string();
    let mut t2 = message("turn-think-t2", "assistant", "");
    t2.reasoning_text = "再想一想".to_string();
    vec![
        message("u1", "user", "说说你的想法"),
        t1,
        t2,
        message("a1", "assistant", "已终止"),
    ]
}

fn anchor(session_id: &str, anchor_id: &str) -> AbortedTurnAnchor {
    AbortedTurnAnchor {
        session_id: session_id.to_string(),
        anchor_id: anchor_id.to_string(),
    }
}

#[test]
fn aborted_turn_turns_a_think_only_summary_into_cancelled() {
    let msgs = aborted_think_turn();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    let before = first.next.folded.first().expect("纯思考段应折").clone();
    assert!(before.label.ends_with("完成"), "label={}", before.label);

    let a = anchor("s1", "a1");
    let aborted = sync_with_fold_abort(
        Some(&first.next),
        &msgs,
        &HashSet::new(),
        std::slice::from_ref(&a),
    );
    assert_eq!(
        aborted.fold_ops.len(),
        1,
        "只有那一段的文案该变：{:?}",
        aborted.fold_ops
    );
    let after = aborted.next.folded.first().expect("段戳仍在");
    assert!(after.label.ends_with("已取消"), "label={}", after.label);
    assert!(
        aborted.refresh_bodies.is_empty(),
        "改一条摘要文案不该重建任何气泡"
    );
}

#[test]
fn abort_anchor_only_applies_to_its_own_session() {
    // 切会话后这个信号还在：不能把别的会话的纯思考段也标成「已取消」。
    let msgs = aborted_think_turn();
    let first = sync_with_fold(None, &msgs, &HashSet::new());
    let other = anchor("s2", "a1");
    let plan = sync_with_fold_abort(
        Some(&first.next),
        &msgs,
        &HashSet::new(),
        std::slice::from_ref(&other),
    );
    assert!(plan.fold_ops.is_empty(), "ops={:?}", plan.fold_ops);
    assert!(plan.next.folded[0].label.ends_with("完成"));
}

#[test]
fn a_later_turn_keeps_the_old_abort_and_its_own_summary_done() {
    // 锚点不靠「下次收口置 false」：下一轮把行追加在锚点之后，旧轮保持「已取消」。
    let mut msgs = aborted_think_turn();
    msgs.push(message("u2", "user", "再来一轮"));
    let mut t3 = message("turn-think-t3", "assistant", "");
    t3.reasoning_text = "再想".to_string();
    let mut t4 = message("turn-think-t4", "assistant", "");
    t4.reasoning_text = "还想".to_string();
    msgs.push(t3);
    msgs.push(t4);
    msgs.push(message("a2", "assistant", "第二轮答案"));

    let a = anchor("s1", "a1");
    let plan = sync_with_fold_abort(None, &msgs, &HashSet::new(), std::slice::from_ref(&a));
    let labels: Vec<&str> = plan.next.folded.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels.len(), 2, "两轮各一段：{labels:?}");
    assert!(labels[0].ends_with("已取消"), "旧取消保持：{labels:?}");
    assert!(
        labels[1].ends_with("完成"),
        "下一轮自己正常收口：{labels:?}"
    );
}

#[test]
fn two_aborted_turns_in_one_session_both_read_cancelled() {
    // 同会话中断过两轮：锚点是**列表**（`aborted_turn_anchors`），两轮的纯思考段各自保持
    //「已取消」——只记最近一个锚点会把上一轮翻回「完成」。
    let mut msgs = aborted_think_turn();
    msgs.push(message("u2", "user", "再来一轮"));
    let mut t3 = message("turn-think-t3", "assistant", "");
    t3.reasoning_text = "再想".to_string();
    let mut t4 = message("turn-think-t4", "assistant", "");
    t4.reasoning_text = "还想".to_string();
    msgs.push(t3);
    msgs.push(t4);
    msgs.push(message("a2", "assistant", "已终止"));

    let anchors = vec![anchor("s1", "a1"), anchor("s1", "a2")];
    let plan = sync_with_fold_abort(None, &msgs, &HashSet::new(), &anchors);
    let labels: Vec<&str> = plan.next.folded.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels.len(), 2, "两轮各一段：{labels:?}");
    assert!(
        labels[0].ends_with("已取消"),
        "第 1 轮仍是已取消的：{labels:?}"
    );
    assert!(
        labels[1].ends_with("已取消"),
        "第 2 轮也是已取消的：{labels:?}"
    );
}

#[test]
fn aborted_turn_with_tools_keeps_its_summary_done() {
    // 带工具行的段收尾词由工具结果自证：整轮被中断也不改口（#705 非目标）。
    let mut t1 = message("t1", "system", "read_file");
    t1.is_tool = true;
    t1.tool_call_id = Some("t1".to_string());
    t1.tool_name = Some("read_file".to_string());
    let mut t2 = message("t2", "system", "list_dir");
    t2.is_tool = true;
    t2.tool_call_id = Some("t2".to_string());
    t2.tool_name = Some("list_dir".to_string());
    let msgs = vec![
        message("u1", "user", "跑两个工具"),
        t1,
        t2,
        message("a1", "assistant", "已终止"),
    ];
    let a = anchor("s1", "a1");
    let plan = sync_with_fold_abort(None, &msgs, &HashSet::new(), std::slice::from_ref(&a));
    let label = &plan.next.folded[0].label;
    assert!(label.ends_with("完成"), "工具自证完成：{label}");
}
