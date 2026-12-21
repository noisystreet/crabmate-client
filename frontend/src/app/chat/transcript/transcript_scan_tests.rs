//! #712（回合收尾只重建变了 body / 帧扫描不重算历史）的 host 回归。
//!
//! 从 `transcript_sync_tests.rs` 拆出（那边已到 920 行上限，口径同 `transcript_fold_tests.rs`）。
//! `#[path]` 挂在 `transcript_sync` 下，`super` 就是它 —— `plan_tui_sync` / `TuiMountState` /
//! `plan_refresh_bodies` 直接可见，不必再开放任何 `pub`。

use super::*;
use crate::storage::StoredMessageState;
use std::collections::{HashMap, HashSet};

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

fn assistant_with_reasoning(id: &str, reasoning: &str, text: &str, loading: bool) -> StoredMessage {
    let mut m = message(id, "assistant", text);
    m.reasoning_text = reasoning.to_string();
    m.state = if loading {
        Some(StoredMessageState::Loading)
    } else {
        None
    };
    m
}

fn sync(
    prev: Option<&TuiMountState>,
    messages: &[StoredMessage],
    session_id: &str,
    overlay: Option<&StreamTextOverlay>,
    tool_chunks: &HashMap<String, String>,
) -> TuiSyncPlan {
    let empty_jobs = HashMap::new();
    let empty_paths = HashMap::new();
    plan_tui_sync(PlanTuiSyncArgs {
        prev: prev.cloned(),
        messages,
        session_id,
        overlay,
        locale: Locale::ZhHans,
        apply_assistant_display_filters: false,
        markdown_render: true,
        show_turn_context_inject: false,
        tool_chunks,
        tool_jobs: &empty_jobs,
        tool_file_paths: &empty_paths,
        open_file_enabled: false,
        think_open: &HashSet::new(),
        fold_expanded: &HashSet::new(),
        aborted_anchors: &[],
        answer_claim: None,
    })
}

/// #712 验收 1：回合收尾只重建**变了**的消息 body（历史 3 条，只改末条 → 1 条 refresh）。
#[test]
fn turn_end_refreshes_only_the_changed_message_body() {
    let mut messages = vec![
        message("u1", "user", "第一轮问题"),
        message("a1", "assistant", "第一轮答案"),
        message("u2", "user", "第二轮问题"),
        message("a2", "assistant", "第二轮答案"),
        message("u3", "user", "第三轮问题"),
        message("a3", "assistant", "第三轮答案"),
    ];
    let empty = HashMap::new();
    let plan1 = sync(None, &messages, "s1", None, &empty);
    assert!(plan1.full_html.is_some(), "first frame builds the column");
    assert_eq!(plan1.next.body_fingerprints.len(), 6);

    // 只改末条正文（长度变 → committed_key 变 → 走 refresh 分支）。
    messages[5].text = "第三轮答案（重写过，长度也变了）".to_string();
    let plan2 = sync(Some(&plan1.next), &messages, "s1", None, &empty);
    assert!(
        plan2.full_html.is_none(),
        "history must not be rebuilt: {plan2:?}"
    );
    let ids: Vec<&str> = plan2
        .refresh_bodies
        .iter()
        .map(|p| p.message_id.as_str())
        .collect();
    assert_eq!(ids, vec!["a3"], "only the changed turn is rebuilt");

    // 再跑一帧、内容不变 → 一条也不用重建。
    let plan3 = sync(Some(&plan2.next), &messages, "s1", None, &empty);
    assert!(plan3.full_html.is_none());
    assert!(
        plan3.refresh_bodies.is_empty(),
        "unchanged frame refreshes nothing"
    );
}

/// #712：`plan_refresh_bodies` 的三条收窄 —— 未挂载 / 指纹未变的消息都不重建。
#[test]
fn refresh_plan_skips_unmounted_and_unchanged_messages() {
    let empty = HashMap::new();
    let jobs = HashMap::new();
    let paths = HashMap::new();
    let think_open = HashSet::new();
    let fold_expanded = HashSet::new();
    let ctx = TuiRenderCtx {
        session_id: "s1",
        overlay: None,
        locale: Locale::ZhHans,
        apply_filters: false,
        markdown_render: true,
        show_turn_context_inject: false,
        tool_chunks: &empty,
        tool_jobs: &jobs,
        tool_file_paths: &paths,
        open_file_enabled: false,
        think_open: &think_open,
        fold_expanded: &fold_expanded,
        aborted_anchors: &[],
        answer_claim: None,
    };
    let messages = vec![
        message("u1", "user", "问题"),
        message("a1", "assistant", "答案"),
        // 空助手壳：不挂载（DOM 里没有 wrap）。
        message("h1", "assistant", ""),
    ];
    let prev = TuiMountState {
        session_id: "s1".to_string(),
        mounted_ids: std::sync::Arc::new(vec!["u1".to_string(), "a1".to_string()]),
        body_fingerprints: vec![
            Some(message_body_fingerprint(&messages[0])),
            Some(message_body_fingerprint(&messages[1])),
        ],
        ..Default::default()
    };
    assert!(
        plan_refresh_bodies(&prev, &messages, None, None, &ctx).is_empty(),
        "content unchanged → no body rebuild"
    );

    // 只改 a1，同时让那个没挂载的空壳也有内容：它依旧不该进 refresh。
    let mut changed = messages.clone();
    changed[1].text = "答案（改）".to_string();
    changed[2].text = "空壳后来有字了".to_string();
    let ids: Vec<String> = plan_refresh_bodies(&prev, &changed, None, None, &ctx)
        .into_iter()
        .map(|p| p.message_id)
        .collect();
    assert_eq!(ids, vec!["a1".to_string()]);
}

/// #712 验收 2：流式帧不重扫历史 —— 形状键命中上一帧缓存时 `committed_key` 原样沿用
/// （毒化过的值没被重算覆写，就证明没重跑 `mountable_turns` / `committed_fingerprint`）。
#[test]
fn streaming_frame_reuses_the_scan_memo_instead_of_rescanning_history() {
    let mut messages: Vec<StoredMessage> = Vec::new();
    for i in 0..15 {
        messages.push(message(&format!("u{i}"), "user", "问题"));
        messages.push(message(&format!("a{i}"), "assistant", "答案正文"));
    }
    let mut live = message("live", "assistant", "");
    live.state = Some(StoredMessageState::Loading);
    messages.push(live);
    let empty = HashMap::new();
    let overlay = |answer: &str| StreamTextOverlay {
        session_id: "s1".to_string(),
        message_id: "live".to_string(),
        answer: answer.to_string(),
        reasoning: String::new(),
    };
    let plan1 = sync(None, &messages, "s1", Some(&overlay("甲")), &empty);
    assert!(plan1.full_html.is_some());
    let mut prev = plan1.next.clone();
    let mut memo = prev.scan.clone().expect("first frame records a scan memo");
    memo.committed_key = 0xdead_beef;
    prev.scan = Some(memo);

    let plan2 = sync(
        Some(&prev),
        &messages,
        "s1",
        Some(&overlay("甲乙丙")),
        &empty,
    );
    assert!(plan2.full_html.is_none());
    assert_eq!(
        plan2.next.committed_key, 0xdead_beef,
        "streaming frame must reuse the scan memo, not rescan every message"
    );
}

/// #712：overlay 正文变长（流式每帧）**不换**形状键 —— 这是扫描能短路的前提；
/// 消息本身的长度一变，键就必须换，否则会一直复用一个陈旧的扫描结果。
#[test]
fn scan_shape_key_is_stable_while_the_live_answer_grows() {
    let messages = vec![
        message("u1", "user", "问题"),
        assistant_with_reasoning("a1", "推理", "", true),
    ];
    let overlay = |answer: &str| StreamTextOverlay {
        session_id: "s1".to_string(),
        message_id: "a1".to_string(),
        answer: answer.to_string(),
        reasoning: String::new(),
    };
    assert_eq!(
        scan_shape_key(&messages, "s1", Some(&overlay("甲")), false, Some("a1")),
        scan_shape_key(
            &messages,
            "s1",
            Some(&overlay("甲乙丙丁戊")),
            false,
            Some("a1")
        ),
    );
    let mut grown = messages.clone();
    grown[0].text = "问题（更长）".to_string();
    assert_ne!(
        scan_shape_key(&messages, "s1", Some(&overlay("甲")), false, Some("a1")),
        scan_shape_key(&grown, "s1", Some(&overlay("甲")), false, Some("a1")),
    );
}

/// #712 复核补充：追加上去的回合（section 已按当前内容渲染）在收尾帧**不该**被白重建 ——
/// tool 密集的一轮里，本轮每个 tool 行都会因此重跑一次 Markdown。
#[test]
fn appended_rows_are_certified_and_not_rebuilt_at_turn_end() {
    let empty = HashMap::new();
    let first = vec![
        message("u1", "user", "问题一"),
        message("a1", "assistant", "答案一"),
    ];
    let plan1 = sync(None, &first, "s1", None, &empty);
    assert!(plan1.full_html.is_some());

    // 第二轮：u2 / a2 走 append 分支（不是全量重建）。
    let mut msgs = first.clone();
    msgs.push(message("u2", "user", "问题二"));
    msgs.push(message("a2", "assistant", "答案二"));
    let plan2 = sync(Some(&plan1.next), &msgs, "s1", None, &empty);
    assert!(plan2.full_html.is_none());
    assert_eq!(plan2.append_sections.len(), 2);
    assert!(
        plan2.next.body_fingerprints.iter().all(Option::is_some),
        "append frame must certify the rows it just rendered: {:?}",
        plan2.next.body_fingerprints
    );

    // 收尾只改 a2 → refresh 只有 a2（u2 没变，不重建）。
    msgs[3].text = "答案二（收尾，更长一些）".to_string();
    let plan3 = sync(Some(&plan2.next), &msgs, "s1", None, &empty);
    assert!(plan3.full_html.is_none());
    let ids: Vec<&str> = plan3
        .refresh_bodies
        .iter()
        .map(|p| p.message_id.as_str())
        .collect();
    assert_eq!(ids, vec!["a2"]);
}

/// #712：memo 的失效边界 —— 形状键的其余入参（会话、注入开关、overlay 有无）也必须换键，
/// 否则扫描结果会被一直复用。
#[test]
fn scan_shape_key_changes_with_session_pref_and_overlay_presence() {
    let messages = vec![
        message("u1", "user", "问题"),
        message("a1", "assistant", "答案"),
    ];
    let overlay = StreamTextOverlay {
        session_id: "s1".to_string(),
        message_id: "a1".to_string(),
        answer: "流式".to_string(),
        reasoning: String::new(),
    };
    let base = scan_shape_key(&messages, "s1", None, false, None);
    assert_ne!(
        base,
        scan_shape_key(&messages, "s2", None, false, None),
        "session switch must change the key"
    );
    assert_ne!(
        base,
        scan_shape_key(&messages, "s1", None, true, None),
        "turn-context-inject pref flip must change the key"
    );
    assert_ne!(
        base,
        scan_shape_key(&messages, "s1", Some(&overlay), false, None),
        "overlay appearing must change the key"
    );
    assert_ne!(
        scan_shape_key(&messages, "s1", Some(&overlay), false, None),
        scan_shape_key(&messages, "s1", Some(&overlay), false, Some("a1")),
        "live id must change the key"
    );
}

/// #741 ①：新增段的形状判定 —— 追加（锚点 `None`）与「锚在 live 尾泡」的中间插入都认。
///
/// 轮内声明工具调用正是后一种：工具行 push 进 messages 后 `pin_loading_tail_in_messages`
/// 把 loading 尾泡挪到末尾，已挂载 id 不再是前缀（#741 之前 ⇒ 整段重建）。
#[test]
fn new_section_shape_accepts_append_and_live_anchored_insert() {
    let empty = HashMap::new();
    // 追加：已挂载是前缀 → 新段锚点为 None。
    let base = vec![message("u1", "user", "hi")];
    let prev = sync(None, &base, "s1", None, &empty).next;
    let appended = vec![
        message("u1", "user", "hi"),
        message("a1", "assistant", "yo"),
    ];
    assert_eq!(
        plan_new_sections_shape(&prev, &turns_of(&appended, "s1"), "s1", None),
        Some(vec![(1, None)])
    );

    // 中间插入：工具行插在 live 尾泡之前 → 锚点是那条尾泡。
    let mut tail = message("a2", "assistant", "已经有一段正文");
    tail.state = Some(StoredMessageState::Loading);
    let running = vec![
        message("u1", "user", "hi"),
        message("a1", "assistant", "上一轮答案"),
        tail.clone(),
    ];
    let prev2 = sync(None, &running, "s1", None, &empty).next;
    assert_eq!(
        prev2.mounted_ids.as_ref(),
        &vec!["u1".to_string(), "a1".to_string(), "a2".to_string()]
    );
    let mut t9 = message("t9", "system", "read_file");
    t9.is_tool = true;
    let declared = vec![
        message("u1", "user", "hi"),
        message("a1", "assistant", "上一轮答案"),
        t9,
        tail,
    ];
    assert_eq!(
        plan_new_sections_shape(&prev2, &turns_of(&declared, "s1"), "s1", Some("a2")),
        Some(vec![(2, Some("a2".to_string()))]),
        "工具行锚在 live 尾泡之前"
    );
    // 同一个形状，但没有 live 尾泡（锚点不认）→ 交回整段重建。
    assert!(
        plan_new_sections_shape(&prev2, &turns_of(&declared, "s1"), "s1", None).is_none(),
        "锚点不是 live 尾泡就不认"
    );
}

/// #741 ①：形状不认的四种 —— 已挂载行变少 / 顺序换 / 换会话 / 向前插一页（锚点不是 live）。
#[test]
fn new_section_shape_rejects_shrinking_reordering_other_session_and_prepend() {
    let empty = HashMap::new();
    let base = vec![
        message("u1", "user", "hi"),
        message("a1", "assistant", "yo"),
        message("u2", "user", "then"),
    ];
    let prev = sync(None, &base, "s1", None, &empty).next;

    let shrunk = vec![message("u1", "user", "hi"), message("u2", "user", "then")];
    assert!(
        plan_new_sections_shape(&prev, &turns_of(&shrunk, "s1"), "s1", None).is_none(),
        "已挂载行被过滤 → 整段重建"
    );
    let reordered = vec![
        message("a1", "assistant", "yo"),
        message("u1", "user", "hi"),
        message("u2", "user", "then"),
    ];
    assert!(
        plan_new_sections_shape(&prev, &turns_of(&reordered, "s1"), "s1", None).is_none(),
        "顺序错乱 → 整段重建"
    );
    assert!(
        plan_new_sections_shape(&prev, &turns_of(&base, "s1"), "s2", None).is_none(),
        "换会话 → 整段重建"
    );

    // 水合向前插一页：新行锚在已有的第一行之前，而那不是 live 尾泡。
    let older = vec![message("u0", "user", "更早的一页")];
    let mut prepended = older.clone();
    prepended.extend(base.clone());
    assert!(
        plan_new_sections_shape(&prev, &turns_of(&prepended, "s1"), "s1", None).is_none(),
        "向前插页仍走整段重建"
    );
}

fn turns_of<'a>(messages: &'a [StoredMessage], session: &str) -> Vec<(usize, &'a StoredMessage)> {
    mountable_turns(messages, session, None, false)
}

/// #741 ①：插入帧同时带着**已挂载行**的内容变化 → 那一行必须**同一帧**就 refresh。
///
/// 旧码在这种形状下走整段重建，顺带把改过的旧行也刷了；只插一节之后得自己补回来，
/// 并且本帧后要把「DOM 已全是当前内容」逐条重新认证（否则下一帧还要白重建一次）。
#[test]
fn insert_frame_also_refreshes_a_changed_mounted_row() {
    let empty = HashMap::new();
    let mut msgs = vec![
        message("u1", "user", "hi"),
        message("a1", "assistant", "上一轮答案"),
    ];
    let first = sync(None, &msgs, "s1", None, &empty);
    assert!(first.full_html.is_some(), "首帧整列构建");

    let mut tail = message("a2", "assistant", "已经有一段正文");
    tail.state = Some(StoredMessageState::Loading);
    msgs.push(tail);
    let during = sync(Some(&first.next), &msgs, "s1", None, &empty);
    assert!(during.full_html.is_none());
    assert_eq!(
        during.next.mounted_ids.as_ref(),
        &vec!["u1".to_string(), "a1".to_string(), "a2".to_string()]
    );

    // 同一帧里：改 a1 的正文 + 把工具行插到 live 尾泡之前。
    msgs[1].text = "上一轮答案（被改写，更长了一些）".to_string();
    let mut t9 = message("t9", "system", "read_file");
    t9.is_tool = true;
    msgs.insert(2, t9);
    let plan = sync(Some(&during.next), &msgs, "s1", None, &empty);
    assert!(plan.full_html.is_none(), "插入不该整段重建");
    assert_eq!(plan.insert_sections.len(), 1, "只插工具行那一节");
    let ids: Vec<&str> = plan
        .refresh_bodies
        .iter()
        .map(|p| p.message_id.as_str())
        .collect();
    assert_eq!(ids, vec!["a1"], "同帧内容变化的已挂载行必须同帧刷新");
    assert!(
        plan.next.body_fingerprints.iter().all(Option::is_some),
        "本帧之后每一行都已按当前内容认证：{:?}",
        plan.next.body_fingerprints
    );
}

/// #741 ④：同 id 的相邻两帧**不重建** `mounted_ids`（`Arc` 共享），`ScanMemo::indices` 同理 ——
/// 否则每帧要 clone N 个 `String` + 一个 `Vec<usize>`。
#[test]
fn same_turn_ids_frame_shares_mounted_ids_and_scan_indices() {
    let msgs = vec![
        message("u1", "user", "你好"),
        message("a1", "assistant", "好的"),
    ];
    let empty = HashMap::new();

    let first = sync(None, &msgs, "s1", None, &empty);
    let second = sync(Some(&first.next), &msgs, "s1", None, &empty);
    assert!(second.full_html.is_none());

    assert!(
        std::sync::Arc::ptr_eq(&first.next.mounted_ids, &second.next.mounted_ids),
        "同 id 帧必须复用上一帧那份 mounted_ids"
    );
    let i1 = first.next.scan.expect("第一帧带扫描 memo").indices;
    let i2 = second.next.scan.expect("第二帧带扫描 memo").indices;
    assert!(
        std::sync::Arc::ptr_eq(&i1, &i2),
        "形状键命中时 ScanMemo::indices 必须共享同一份"
    );
}

/// #741 ②：整段重建帧（形状被拒）里，开关没变、内容也没变的段**复用**上一帧渲染出的 HTML
/// （`Arc::ptr_eq`）—— 换会话 / 水合前插一页不必把整段历史重跑一遍 Markdown。
#[test]
fn full_rebuild_frame_reuses_cached_section_html() {
    let msgs = vec![
        message("u1", "user", "你好"),
        message("a1", "assistant", "第一段"),
        message("u2", "user", "再来"),
        message("a2", "assistant", "第二段"),
    ];
    let empty = HashMap::new();
    let first = sync(None, &msgs, "s1", None, &empty);
    assert!(first.full_html.is_some());

    // 末尾少一条 → 已挂载回退 → 形状被拒 → 整段重建；渲染开关没变 → 前三段该复用缓存。
    let second = sync(Some(&first.next), &msgs[..3], "s1", None, &empty);
    assert!(second.full_html.is_some(), "已挂载回退要整段重建");
    let before = first
        .next
        .section_html_cache
        .html_of("u1")
        .expect("首帧应留下 u1 的缓存条目");
    let after = second
        .next
        .section_html_cache
        .html_of("u1")
        .expect("重建帧也该留下 u1 的条目");
    assert!(
        std::sync::Arc::ptr_eq(before, after),
        "内容与开关都没变 → 该复用上一帧渲染出的那一段 HTML"
    );
    assert!(
        second.next.section_html_cache.html_of("a2").is_none(),
        "这一轮已经不存在的 id 不该继续占着缓存"
    );
}

/// 工具结果落定后，管这条消息的计划必须带上 `loading = false`。
///
/// 回归锁：`<section>` 上的 `is-loading`（呼吸灯）只由 promote 那一击摘过，而 body 补丁不碰
/// class —— 于是「Loading 时挂上、随后只走 refresh」的工具行 class 会永远留在 DOM 上：已经
/// 完成的工具行还在呼吸，和后面的思考气泡一起亮。
#[test]
fn a_finished_tool_row_plans_loading_false() {
    let empty = HashMap::new();
    let mut tool = message("t1", "system", "运行命令…");
    tool.is_tool = true;
    tool.tool_call_id = Some("tc1".to_string());
    tool.state = Some(StoredMessageState::Loading);
    let mut messages = vec![message("u1", "user", "问题"), tool];

    let plan1 = sync(None, &messages, "s1", None, &empty);
    assert!(plan1.full_html.is_some(), "首帧建列");

    // 工具结果落定：state 换成时间线 JSON（不再 Loading），文案也变。
    messages[1].text = "运行命令: ok".to_string();
    messages[1].state = Some(crate::timeline_scan::timeline_state_tool("t1", true));
    let plan2 = sync(Some(&plan1.next), &messages, "s1", None, &empty);
    let carrier = plan2
        .live
        .iter()
        .chain(plan2.refresh_bodies.iter())
        .find(|p| p.message_id == "t1")
        .expect("完成后的工具行这一帧要有人管（live 或 refresh）");
    assert!(
        !carrier.loading,
        "完成的工具行不能再带 is-loading（呼吸灯）"
    );
}
