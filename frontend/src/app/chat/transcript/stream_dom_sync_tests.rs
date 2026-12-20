//! `stream_dom_sync` 的 host 回归（#741 ① 起从 `stream_dom_sync.rs` 拆出：那边已到 920 行上限）。
//!
//! `#[path]` 挂在 `stream_dom_sync` 下，`super` 就是它 —— `plan_touches_images` /
//! `TuiSyncPlan` 等直接可见，不必再开放任何 `pub`。

use super::super::line_markdown::TuiBodyChunks;
use super::super::transcript_sync::LiveBodyPlan;
use super::*;
use std::sync::Arc;

fn bare_plan() -> TuiSyncPlan {
    TuiSyncPlan {
        next: TuiMountState::default(),
        full_html: None,
        promote_id: None,
        append_sections: Vec::new(),
        insert_sections: Vec::new(),
        refresh_bodies: Vec::new(),
        refresh_actions: Vec::new(),
        live: None,
        fold_ops: Vec::new(),
    }
}

fn with_live(patch: TuiBodyPatch) -> TuiSyncPlan {
    let mut plan = bare_plan();
    plan.live = Some(LiveBodyPlan {
        message_id: "m1".to_string(),
        patch,
        markdown_render: true,
        loading: true,
        answer_hidden: None,
    });
    plan
}

fn replace_all_patch() -> TuiBodyPatch {
    TuiBodyPatch::ReplaceAll {
        chunks: TuiBodyChunks {
            think: None,
            closed: vec![],
            open_plain: None,
            markdown_render: true,
        },
    }
}

#[test]
fn image_scan_skips_text_only_live_patches() {
    // 纯文本增量（活跃块更新、无新闭合块）与工具行文案：不触发 img hydrate 扫描。
    for plan in [
        bare_plan(),
        with_live(TuiBodyPatch::Incremental {
            append_closed: vec![],
            open_plain: Some("abc".to_string()),
        }),
        with_live(TuiBodyPatch::Incremental {
            append_closed: vec![],
            open_plain: None,
        }),
        with_live(TuiBodyPatch::ThinkBody {
            think_append_closed: vec![],
            think_open_plain: Some("t".to_string()),
            append_closed: vec![],
            open_plain: Some("t".to_string()),
        }),
        with_live(TuiBodyPatch::ToolRow {
            status: "running".to_string(),
            status_label: "…".to_string(),
            one_line: "ls".to_string(),
            detail: None,
        }),
    ] {
        assert!(!plan_touches_images(&plan), "should skip scan");
    }
}

#[test]
fn image_scan_covers_rebuilds_and_new_closed_blocks() {
    for plan in [
        TuiSyncPlan {
            full_html: Some("<div/>".to_string()),
            ..bare_plan()
        },
        TuiSyncPlan {
            append_sections: vec!["<section/>".to_string()],
            ..bare_plan()
        },
        // #741 ①：中间插入的新段同样可能带工作区图（写盘工具卡的 diff 预览里有 img
        // 占位），必须扫描。
        TuiSyncPlan {
            insert_sections: vec![NewSection {
                before_id: "m9".to_string(),
                html: "<section/>".to_string(),
            }],
            ..bare_plan()
        },
        TuiSyncPlan {
            refresh_bodies: vec![LiveBodyPlan {
                message_id: "m1".to_string(),
                patch: replace_all_patch(),
                markdown_render: true,
                loading: false,
                answer_hidden: None,
            }],
            ..bare_plan()
        },
        with_live(replace_all_patch()),
        with_live(TuiBodyPatch::Incremental {
            append_closed: vec![Arc::new("<pre><code>x</code></pre>".to_string())],
            open_plain: Some("y".to_string()),
        }),
        with_live(TuiBodyPatch::ThinkBody {
            think_append_closed: vec![],
            think_open_plain: None,
            append_closed: vec![Arc::new("<pre><code>t</code></pre>".to_string())],
            open_plain: None,
        }),
        // 回归用例：终答侧无增量，但思考块新冻结的块带图 —— 必须扫描（append 出来的
        // `<img>` 节点的 hydrate 标记只能靠这一趟补上）。
        with_live(TuiBodyPatch::ThinkBody {
            think_append_closed: vec![Arc::new(
                "<p><img src=\"/workspace/file/raw?path=a.png\"></p>".to_string(),
            )],
            think_open_plain: None,
            append_closed: vec![],
            open_plain: None,
        }),
    ] {
        assert!(plan_touches_images(&plan), "should scan");
    }
}
