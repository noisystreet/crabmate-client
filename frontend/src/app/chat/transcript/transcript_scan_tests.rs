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
    };
    let messages = vec![
        message("u1", "user", "问题"),
        message("a1", "assistant", "答案"),
        // 空助手壳：不挂载（DOM 里没有 wrap）。
        message("h1", "assistant", ""),
    ];
    let prev = TuiMountState {
        session_id: "s1".to_string(),
        mounted_ids: vec!["u1".to_string(), "a1".to_string()],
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
