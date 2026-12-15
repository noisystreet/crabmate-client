//! 思维链折叠块增量 patch 规划测试（自 `tui_line_markdown` 拆出，控制该文件行数）。
//!
//! 覆盖 [`crate::app::chat::transcript::line_markdown::TuiBodyPatch::ThinkBody`] 与 `think` 字段的
//! `plan_tui_body_patch` 分派：正文增长走定向 patch、冻结后终答走 Incremental、open 翻转/出现走 ReplaceAll。

use super::super::body_parse_cache::parse_think_chunks_full;
use super::*;

/// 用真实的块化路径造思考块：`body` 是**源文本**（与生产路径一致）。
fn think(open: bool, body: &str) -> ThinkBlock {
    let chunks = parse_think_chunks_full(body, false, true);
    ThinkBlock {
        open,
        summary_html: "<summary class=\"chat-tui-think-summary\">思考</summary>".to_string(),
        closed: chunks.closed,
        open_plain: chunks.open_plain,
        markdown_render: true,
    }
}

fn chunks(think: Option<ThinkBlock>, answer: &str) -> TuiBodyChunks {
    // finalize=false：模拟流式，末尾行留在 open_plain（与 transcript 增量路径一致）。
    let mut c = parse_tui_body_chunks(answer, false);
    c.think = think;
    c
}

#[test]
fn growing_think_body_uses_think_body_patch() {
    let a = chunks(Some(think(true, "第一")), "");
    let b = chunks(Some(think(true, "第一第二")), "");
    match plan_tui_body_patch(Some(&a), &b) {
        TuiBodyPatch::ThinkBody {
            think_append_closed,
            think_open_plain,
            append_closed,
            open_plain,
        } => {
            // 单行思考未到块边界：没有新冻结块，只换活跃尾块。
            assert!(think_append_closed.is_empty());
            assert_eq!(think_open_plain.as_deref(), Some("第一第二"));
            assert!(append_closed.is_empty());
            assert_eq!(open_plain, None);
        }
        other => panic!("expected ThinkBody, got {other:?}"),
    }
}

#[test]
fn think_block_freeze_appends_only_the_new_block() {
    // 思考跨过块边界（空行）后，只有新冻结的那块进 append；更早的块锁在缓存里不重渲（#711）。
    let a = chunks(Some(think(true, "第一段\n\n第二")), "");
    let b = chunks(Some(think(true, "第一段\n\n第二段\n\n第三")), "");
    match plan_tui_body_patch(Some(&a), &b) {
        TuiBodyPatch::ThinkBody {
            think_append_closed,
            think_open_plain,
            ..
        } => {
            assert_eq!(think_append_closed.len(), 1, "只应追加新冻结的一块");
            assert!(
                think_append_closed[0].contains("第二段"),
                "got {:?}",
                think_append_closed
            );
            assert_eq!(think_open_plain.as_deref(), Some("第三"));
        }
        other => panic!("expected ThinkBody, got {other:?}"),
    }
}

#[test]
fn frozen_think_growing_answer_uses_incremental() {
    let a = chunks(Some(think(true, "推理完毕")), "答");
    let b = chunks(Some(think(true, "推理完毕")), "答案二");
    match plan_tui_body_patch(Some(&a), &b) {
        TuiBodyPatch::Incremental {
            append_closed,
            open_plain,
        } => {
            assert!(append_closed.is_empty());
            assert_eq!(open_plain.as_deref(), Some("答案二"));
        }
        other => panic!("expected Incremental, got {other:?}"),
    }
}

#[test]
fn think_open_flip_uses_replace_all() {
    let a = chunks(Some(think(true, "推理完毕")), "答");
    let b = chunks(Some(think(false, "推理完毕")), "答");
    assert!(matches!(
        plan_tui_body_patch(Some(&a), &b),
        TuiBodyPatch::ReplaceAll { .. }
    ));
}

#[test]
fn think_appearing_uses_replace_all() {
    let a = chunks(None, "答");
    let b = chunks(Some(think(true, "推理")), "答");
    assert!(matches!(
        plan_tui_body_patch(Some(&a), &b),
        TuiBodyPatch::ReplaceAll { .. }
    ));
}

#[test]
fn think_block_to_details_html_embeds_open_and_body() {
    let t = think(true, "推理正文");
    let html = t.to_details_html();
    assert!(
        html.contains("<details class=\"chat-tui-think\" open>"),
        "got {html}"
    );
    assert!(html.contains("推理正文"), "got {html}");
    assert!(!html.contains("<think>"), "got {html}");
}
