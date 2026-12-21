//! #801 的渲染层不变量（DOM 计划级）：`AnswerClaim` 生效时，live 段与投影行不重复画同一段正文。
//!
//! 从 `transcript_sync_tests.rs` 拆出（那边已到 920 行上限）。`#[path]` 挂在
//! `transcript_sync` 下，所以 `super` 就是它：`build_tui_transcript_html` / `TuiRenderCtx` /
//! `SectionHtmlCache` 直接可见，不必再放开任何 `pub`。

use super::*;
use crate::storage::StoredMessageState;
use crate::stream_text_overlay::StreamTextOverlay;
use std::collections::{HashMap, HashSet};

/// 与 `transcript_sync_tests.rs` 的同名构造同形（那边是私有 fn，这里要自己来一份）。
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

/// 带 `AnswerClaim` 渲染一帧（#801 的 DOM 不变量断言用）。
fn html_with_claim(
    messages: &[StoredMessage],
    overlay: Option<&StreamTextOverlay>,
    claim: Option<&crate::domain::answer_claim::AnswerClaim>,
) -> String {
    let tool_chunks = HashMap::new();
    let tool_jobs = HashMap::new();
    let tool_file_paths = HashMap::new();
    build_tui_transcript_html(
        messages,
        &TuiRenderCtx {
            session_id: "s1",
            overlay,
            locale: Locale::ZhHans,
            apply_filters: false,
            markdown_render: true,
            show_turn_context_inject: false,
            tool_chunks: &tool_chunks,
            tool_jobs: &tool_jobs,
            tool_file_paths: &tool_file_paths,
            open_file_enabled: false,
            think_open: &HashSet::new(),
            fold_expanded: &HashSet::new(),
            aborted_anchors: &[],
            answer_claim: claim,
        },
        &[],
        &mut SectionHtmlCache::empty(0),
    )
}

/// 主列里**可见的 answer 段**：`(折叠空白后的正文, 是否 live 段)`。
///
/// 跳过 think / tool / user / hidden 段 —— 那几类不是「助手正文」。
fn visible_answer_sections(html: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for chunk in html.split("<section").skip(1) {
        let Some(end) = chunk.find("</section>") else {
            continue;
        };
        let seg = &chunk[..end];
        // 起始标签到 `>` 为止；正文是它之后的部分（别把 class / 属性当成正文）。
        let Some(gt) = seg.find('>') else {
            continue;
        };
        let (open_tag, body) = (&seg[..gt], &seg[gt + 1..]);
        let cls_at = match open_tag.find("class=\"") {
            Some(i) => i + 7,
            None => continue,
        };
        let cls_rest = &open_tag[cls_at..];
        let cls_end = cls_rest.find('"').unwrap_or(0);
        let cls = &cls_rest[..cls_end];
        if ["--think", "--tool", "--user", "--hidden"]
            .iter()
            .any(|s| cls.contains(s))
        {
            continue;
        }
        let text = strip_tags(body);
        if text.is_empty() {
            continue;
        }
        out.push((text, open_tag.contains("data-tui-live=\"1\"")));
    }
    out
}

fn strip_tags(html: &str) -> String {
    let mut raw = String::new();
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => raw.push(c),
            _ => {}
        }
    }
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn live_row(id: &str) -> StoredMessage {
    let mut m = message(id, "assistant", "");
    m.state = Some(StoredMessageState::Loading);
    m
}

fn claim_for(live: &str, owner: &str) -> crate::domain::answer_claim::AnswerClaim {
    crate::domain::answer_claim::AnswerClaim {
        session_id: "s1".to_string(),
        live_row_id: live.to_string(),
        owner_row_id: owner.to_string(),
    }
}

/// #795 / #801 的 DOM 不变量：**live 段的正文不得同时出现在另一条可见 answer 段上**。
///
/// 「本回合两条投影行真同文」不算违例 —— 那是两行落盘内容，不是重复渲染。
fn assert_no_live_answer_duplicate(html: &str) {
    let sections = visible_answer_sections(html);
    for (text, live) in &sections {
        if !live {
            continue;
        }
        let others = sections
            .iter()
            .filter(|(t, other_live)| !other_live && t == text)
            .count();
        assert_eq!(
            others, 0,
            "live 段与其它 {others} 个可见 answer 段同文：{text}\n{html}"
        );
    }
}

/// #801：`AnswerClaim` 把 live 段的 answer 藏起来 → 这段正文只剩接管方那一份。
///
/// 没有 claim 时 fail-open（两条都画）—— 宁可重复，也不藏掉唯一那份正文（#796 的教训）。
#[test]
fn answer_claim_hides_live_answer_so_the_text_shows_once() {
    let messages = vec![
        message("turn-commentary-tc1", "assistant", "同一段正文。"),
        live_row("load"),
    ];
    let overlay = StreamTextOverlay {
        session_id: "s1".to_string(),
        message_id: "load".to_string(),
        answer: "同一段正文。".to_string(),
        reasoning: String::new(),
    };
    let claim = claim_for("load", "turn-commentary-tc1");

    let html = html_with_claim(&messages, Some(&overlay), Some(&claim));
    assert_no_live_answer_duplicate(&html);
    assert_eq!(
        visible_answer_sections(&html).len(),
        1,
        "claim 生效时只该剩接管方那一份：{html}"
    );

    // 无 claim（水合后 / claim 被清）→ fail-open，两条都画。
    let html = html_with_claim(&messages, Some(&overlay), None);
    assert_eq!(
        visible_answer_sections(&html).len(),
        2,
        "没有 claim 时宁可画两遍：{html}"
    );
}

/// #801 验收 3：本回合**两条投影行真同文**（旁白与终答一字不差）→ 两条都画，live 段仍藏。
#[test]
fn same_text_projection_rows_are_both_visible() {
    let messages = vec![
        message("turn-commentary-tc1", "assistant", "一字不差的一句话。"),
        message("turn-final-answer", "assistant", "一字不差的一句话。"),
        live_row("load"),
    ];
    let overlay = StreamTextOverlay {
        session_id: "s1".to_string(),
        message_id: "load".to_string(),
        answer: "一字不差的一句话。".to_string(),
        reasoning: String::new(),
    };
    let claim = claim_for("load", "turn-commentary-tc1");

    let html = html_with_claim(&messages, Some(&overlay), Some(&claim));
    assert_no_live_answer_duplicate(&html);
    let sections = visible_answer_sections(&html);
    assert_eq!(sections.len(), 2, "两条投影行都得画（live 段不算）：{html}");
    assert!(
        sections
            .iter()
            .all(|(t, live)| !live && t == "一字不差的一句话。"),
        "可见的两条就是那两条投影行：{:?}",
        sections
    );
}
