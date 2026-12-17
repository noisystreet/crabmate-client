//! 过程段折叠的 DOM 计划与应用（issue #691 ②）。
//!
//! 规则层在 [`crate::domain::transcript_fold`]（纯函数、host 可测）：它给出「这一帧有哪些
//! 可折段、每段该不该折」。本模块只做两件事：
//!
//! 1. 把「上一帧的段戳」与「本帧的段」求差 → 最小 DOM 操作；
//! 2. 把操作应用到 transcript（插 / 更新摘要节点、切成员 wrap 的隐藏类）。
//!
//! **不整段重绘**：每轮一次 `set_inner_html` 会掉滚动位置、撤图片 blob、全量 Markdown
//! 重解析（`stream_dom_sync` 的 `plan_touches_images` 也为此分档）。
//!
//! # 两条不能踩的线
//!
//! - 摘要节点**不进** `TuiMountState::mounted_ids`：`plan_new_sections_shape` 靠它判
//!   「哪些已挂载、哪些是新段」，混进一个非回合节点会让后续的追加 / 插入整体错位。
//! - 成员隐藏用独立的 [`FOLDED_WRAP_CLASS`]，**不要**复用 `chat-tui-turn--hidden` ——
//!   那个由 `body_dom::reconcile_answer_hidden` 按「正文是否为空」管，两者会互相覆盖。
//!
//! # 滚动
//!
//! 折叠让上方内容变矮时，浏览器原生 scroll anchoring 会补 `scrollTop`（实测 chromium 与
//! webkit 都补完整），所以这里**不做** TUI 那套 `reanchor_log`。只有「用户正盯着被折掉的
//! 那几行」会跳，而那时内容本就该变。回归守卫在 `e2e/specs/mock-turn-process-fold.spec.ts`。

use std::collections::{HashMap, HashSet};

use crabmate_client_api::message_card::ProcessRunSummary;
use wasm_bindgen::JsCast;

use crate::domain::transcript_fold::{AbortedTurnAnchor, FoldRun, plan_folds};
use crate::i18n::{self, Locale};
use crate::markdown::plaintext_to_safe_html;
use crate::storage::StoredMessage;

/// 成员 wrap 的隐藏类（见模块文档「两条不能踩的线」）。
pub(super) const FOLDED_WRAP_CLASS: &str = "chat-tui-turn-wrap--folded";
/// 摘要按钮的类（`check-css-contract` 要求同 scope 有对应规则）。
pub(super) const SUMMARY_CLASS: &str = "chat-tui-fold-summary";
/// 摘要的段键属性（`{first_id}#{occurrence}`）。
pub(super) const SUMMARY_KEY_ATTR: &str = "data-tui-fold-key";

/// 上一帧某个段的快照：键 + 成员 + 已渲染的文案。
///
/// 文案也进快照，这样 i18n 切换 / 收尾词变化会重发一次 op（幂等，代价只有一次
/// `outerHTML` 比较），不必额外记 locale。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FoldStamp {
    pub key: String,
    pub member_ids: Vec<String>,
    pub label: String,
    pub folded: bool,
}

/// 一次同步要做的折叠变更（只发差集）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FoldOp {
    /// 设某段的状态：必要时先插摘要节点，再切 caret、`aria-expanded` 与成员可见性。
    Set {
        key: String,
        /// 段首成员的消息 id：摘要插在它的 wrap 之前。
        first_id: String,
        member_ids: Vec<String>,
        label: String,
        folded: bool,
    },
    /// 该段不再可折（不足 2 行 / 出现 loading / 消息被过滤）：删摘要 + 成员恢复可见。
    Clear {
        key: String,
        member_ids: Vec<String>,
    },
}

/// 段的摘要文案（`12 步 · 12 个工具 · 完成`）。
///
/// 读数 / 收尾结构档都是共享类型（issue #727）：打成 `ProcessRunSummary` 交给 i18n 翻。
#[must_use]
pub(super) fn summary_label(run: &FoldRun, locale: Locale) -> String {
    i18n::chat_process_summary(
        locale,
        ProcessRunSummary::new(run.steps, run.tools, run.tail),
    )
}

/// 求差：把「上一帧段戳」与「本帧段」比成最小操作集合，并产出本帧段戳。
#[must_use]
pub(super) fn plan_fold_ops(
    prev: &[FoldStamp],
    runs: &[FoldRun],
    locale: Locale,
) -> (Vec<FoldOp>, Vec<FoldStamp>) {
    let mut ops = Vec::new();
    let mut next = Vec::with_capacity(runs.len());
    for run in runs {
        let label = summary_label(run, locale);
        let stamp = FoldStamp {
            key: run.key.clone(),
            member_ids: run.member_ids.clone(),
            label: label.clone(),
            folded: run.folded,
        };
        // 键、成员、文案、折叠态全一样才跳过：任一变化都要重设（幂等）。
        let unchanged = prev.contains(&stamp);
        if !unchanged {
            ops.push(FoldOp::Set {
                key: run.key.clone(),
                first_id: run.first_id.clone(),
                member_ids: run.member_ids.clone(),
                label,
                folded: run.folded,
            });
        }
        next.push(stamp);
    }
    for p in prev {
        if !runs.iter().any(|run| run.key == p.key) {
            ops.push(FoldOp::Clear {
                key: p.key.clone(),
                member_ids: p.member_ids.clone(),
            });
        }
    }
    (ops, next)
}

/// 摘要节点的 HTML（`▸` 收起 / `▾` 已展开，与思维链摘要同一写法）。
fn summary_node_html(key: &str, label: &str, folded: bool) -> String {
    let (caret, expanded) = if folded {
        ("▸", "false")
    } else {
        ("▾", "true")
    };
    format!(
        "<button type=\"button\" class=\"{class}\" {key_attr}=\"{key}\" aria-expanded=\"{expanded}\">\
         <span class=\"chat-tui-fold-caret\" aria-hidden=\"true\">{caret}</span>\
         <span class=\"chat-tui-fold-text\">{label}</span></button>",
        class = SUMMARY_CLASS,
        key_attr = SUMMARY_KEY_ATTR,
        key = plaintext_to_safe_html(key),
        label = plaintext_to_safe_html(label),
    )
}

/// 全量重建时用的摘要节点 HTML（`build_tui_transcript_html` 拼串路径）。
#[must_use]
pub(super) fn summary_html_for(run: &FoldRun, locale: Locale) -> String {
    summary_node_html(&run.key, &summary_label(run, locale), run.folded)
}

/// 用段戳里**已渲染好的文案**生成摘要节点。
///
/// 整段重建期间沿用上一帧折叠段时用它（live 期间 `plan_runs` 返回空，没有 `FoldRun`
/// 可算文案）：文案在上一帧已经定稿，按 i18n / 收尾词重算只会在重建那一刻换词。
#[must_use]
pub(super) fn summary_html_from_stamp(stamp: &FoldStamp) -> String {
    summary_node_html(&stamp.key, &stamp.label, stamp.folded)
}

/// 本帧的可折段：只有「会话里没有 Loading 行」（= 这轮已收口）才折。
///
/// Desktop 没有「轮」的数据结构，这是最接近 TUI `fold_after_turn` 的近似（issue #691）。
/// 「本轮被用户中断」由 [`AbortedTurnAnchor`] 列表供给（#705）：只有**锚点所属会话 + 锚点前
/// 那一轮**里的段听到 `Aborted`，其余一律 `Finished`。换会话后同一批锚点还在，所以这里
/// 必须比 `session_id`（否则别人的纯思考段会被标成「已取消」）；同会话里中断过多轮时
/// 命中多个锚点，各轮各自保持「已取消」。
pub(super) fn plan_runs(
    turns: &[(usize, &StoredMessage)],
    live_id: Option<&str>,
    session_id: &str,
    expanded: &HashSet<String>,
    aborted_anchors: &[AbortedTurnAnchor],
) -> Vec<FoldRun> {
    if live_id.is_some() {
        return Vec::new();
    }
    let anchors: Vec<&str> = aborted_anchors
        .iter()
        .filter(|a| a.session_id == session_id)
        .map(|a| a.anchor_id.as_str())
        .collect();
    plan_folds(turns, &anchors, expanded)
}

/// 整段重建时内联的折叠段：`(段首 msg_idx → 摘要节点 HTML, 要隐藏的成员 id)`。
pub(super) type FoldSets = (HashMap<usize, String>, HashSet<String>);

/// 由 `plan_folds` 的段算出内联折叠所需的两个集合（非 live 路径）。
pub(super) fn run_fold_sets(runs: &[FoldRun], locale: Locale) -> FoldSets {
    let mut summary_at = HashMap::new();
    let mut folded_ids = HashSet::new();
    for run in runs {
        summary_at.insert(run.first_index, summary_html_for(run, locale));
        if run.folded {
            folded_ids.extend(run.member_ids.iter().cloned());
        }
    }
    (summary_at, folded_ids)
}

/// live 期间整段重建用的折叠段：**沿用上一帧的段戳**。
///
/// `plan_runs` 在会话里有 Loading 行时按设计返回空（正在跑的那一轮不折），于是整段
/// 重建照它算会把上一轮折好的段连摘要带 `--folded` 一起丢掉。会走到整段重建的
/// 形状（#741 ① 之后少了「工具行插入」那条）：水合向前插一页、消息被过滤、
/// 顺序错乱 —— `plan_new_sections_shape` 不认的形状。症状是「发一轮新消息，上一轮
/// 折好的过程段自己展开、收口又折回」。语义与增量路径的「live 期间冻结折叠态」同一个
/// （见 `plan_tui_sync` 里那段注释）。
///
/// 段首已不在屏幕上的段戳直接丢掉（消息被过滤 / 会话被清）。
pub(super) fn frozen_fold_sets(
    turns: &[(usize, &StoredMessage)],
    stamps: &[FoldStamp],
) -> FoldSets {
    let mut summary_at = HashMap::new();
    let mut folded_ids = HashSet::new();
    for stamp in stamps {
        let Some(first_id) = stamp.member_ids.first() else {
            continue;
        };
        let Some(msg_idx) = turns
            .iter()
            .find(|(_, m)| m.id == *first_id)
            .map(|(idx, _)| *idx)
        else {
            continue;
        };
        summary_at.insert(msg_idx, summary_html_from_stamp(stamp));
        if stamp.folded {
            folded_ids.extend(stamp.member_ids.iter().cloned());
        }
    }
    (summary_at, folded_ids)
}

fn query_html(element: &web_sys::HtmlElement, selector: &str) -> Option<web_sys::HtmlElement> {
    element
        .query_selector(selector)
        .ok()
        .flatten()
        .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
}

/// 段（或任意回合）的 wrap 节点。
///
/// `data-tui-wrap-id` 就是消息 id：流式与全量重建两条路径都设了它。
pub(super) fn find_turn_wrap(
    transcript: &web_sys::HtmlElement,
    message_id: &str,
) -> Option<web_sys::HtmlElement> {
    let selector = format!(".chat-tui-turn-wrap[data-tui-wrap-id=\"{message_id}\"]");
    query_html(transcript, &selector)
}

/// 命中若落在某个**已折**段里，返回该段的键（`FoldRun::key`）—— 查找跳转借
/// `fold_manually_open` 请求展开时用它定位段（#704）。
///
/// 只看段戳（`TuiMountState::folded`）不看 DOM：`--folded` 只是渲染结果，而展开请求要的
/// 是**段键** —— `data-tui-fold-key` 只在摘要按钮上，成员 wrap 上拿不到。已展开的段
/// （`folded == false`）返回 `None`：命中本来可见，无需动作。
#[must_use]
pub(super) fn folded_run_key_for_member<'a>(
    stamps: &'a [FoldStamp],
    msg_id: &str,
) -> Option<&'a str> {
    stamps
        .iter()
        .find(|s| s.folded && s.member_ids.iter().any(|m| m == msg_id))
        .map(|s| s.key.as_str())
}

fn set_members_folded(transcript: &web_sys::HtmlElement, member_ids: &[String], folded: bool) {
    for id in member_ids {
        let Some(wrap) = find_turn_wrap(transcript, id) else {
            continue;
        };
        let classes = wrap.class_list();
        let _ = if folded {
            classes.add_1(FOLDED_WRAP_CLASS)
        } else {
            classes.remove_1(FOLDED_WRAP_CLASS)
        };
    }
}

fn apply_set(
    transcript: &web_sys::HtmlElement,
    key: &str,
    first_id: &str,
    member_ids: &[String],
    label: &str,
    folded: bool,
) -> bool {
    let Some(first_wrap) = find_turn_wrap(transcript, first_id) else {
        // 段首还没挂载（DOM 与 plan 之间有极窄的窗口）：让调用方走兜底重建。
        return false;
    };
    let html = summary_node_html(key, label, folded);
    let existing = query_html(transcript, &format!("[{SUMMARY_KEY_ATTR}=\"{key}\"]"));
    match existing {
        // 用 `outerHTML` 比较再决定是否重写：文案 / caret / aria 任一变化都会命中，
        // 而流式每 token 的常见情形是「完全没变」，这里只剩一次字符串比较。
        Some(node) => {
            if node.outer_html() != html {
                node.set_outer_html(&html);
            }
        }
        None => {
            if first_wrap
                .insert_adjacent_html("beforebegin", &html)
                .is_err()
            {
                return false;
            }
        }
    }
    set_members_folded(transcript, member_ids, folded);
    true
}

fn apply_clear(transcript: &web_sys::HtmlElement, key: &str, member_ids: &[String]) {
    if let Some(node) = query_html(transcript, &format!("[{SUMMARY_KEY_ATTR}=\"{key}\"]")) {
        node.remove();
    }
    set_members_folded(transcript, member_ids, false);
}

/// 应用折叠操作；返回 `false` 表示 DOM 与计划不一致（调用方应走全量重建兜底）。
pub(super) fn apply_fold_ops(transcript: &web_sys::HtmlElement, ops: &[FoldOp]) -> bool {
    for op in ops {
        match op {
            FoldOp::Set {
                key,
                first_id,
                member_ids,
                label,
                folded,
            } => {
                if !apply_set(transcript, key, first_id, member_ids, label, *folded) {
                    return false;
                }
            }
            FoldOp::Clear { key, member_ids } => apply_clear(transcript, key, member_ids),
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::domain::transcript_fold::ProcessRunTail;

    fn run(key: &str, first_id: &str, member_ids: &[&str], tools: usize, folded: bool) -> FoldRun {
        FoldRun {
            key: key.to_string(),
            first_index: 0,
            first_id: first_id.to_string(),
            member_ids: member_ids.iter().map(|s| (*s).to_string()).collect(),
            steps: member_ids.len(),
            tools,
            tail: ProcessRunTail::Done,
            folded,
        }
    }

    #[test]
    fn first_frame_folds_every_run() {
        let runs = vec![run("a#0", "a", &["a", "b"], 2, true)];
        let (ops, stamps) = plan_fold_ops(&[], &runs, Locale::ZhHans);
        assert_eq!(ops.len(), 1);
        assert!(matches!(&ops[0], FoldOp::Set { folded: true, .. }));
        assert_eq!(stamps.len(), 1);
        assert_eq!(stamps[0].label, "2 个工具 · 完成");
    }

    #[test]
    fn unchanged_frame_emits_no_ops() {
        let runs = vec![run("a#0", "a", &["a", "b"], 2, true)];
        let (_, stamps) = plan_fold_ops(&[], &runs, Locale::ZhHans);
        let (ops, next) = plan_fold_ops(&stamps, &runs, Locale::ZhHans);
        assert!(ops.is_empty(), "同帧重复同步不该产生 DOM 操作");
        assert_eq!(next, stamps);
    }

    #[test]
    fn expanding_a_run_emits_one_set_op() {
        let prev = vec![FoldStamp {
            key: "a#0".into(),
            member_ids: vec!["a".into(), "b".into()],
            label: "2 个工具 · 完成".into(),
            folded: true,
        }];
        let runs = vec![run("a#0", "a", &["a", "b"], 2, false)];
        let (ops, stamps) = plan_fold_ops(&prev, &runs, Locale::ZhHans);
        assert_eq!(ops.len(), 1);
        assert!(matches!(&ops[0], FoldOp::Set { folded: false, .. }));
        assert!(!stamps[0].folded);
    }

    #[test]
    fn vanished_run_is_cleared() {
        let prev = vec![FoldStamp {
            key: "a#0".into(),
            member_ids: vec!["a".into(), "b".into()],
            label: "2 个工具 · 完成".into(),
            folded: true,
        }];
        let (ops, stamps) = plan_fold_ops(&prev, &[], Locale::ZhHans);
        assert_eq!(ops.len(), 1);
        assert_eq!(
            ops[0],
            FoldOp::Clear {
                key: "a#0".into(),
                member_ids: vec!["a".into(), "b".into()]
            }
        );
        assert!(stamps.is_empty());
    }

    #[test]
    fn locale_switch_rewrites_the_label() {
        let runs = vec![run("a#0", "a", &["a", "b"], 2, true)];
        let (_, zh) = plan_fold_ops(&[], &runs, Locale::ZhHans);
        let (ops, _) = plan_fold_ops(&zh, &runs, Locale::En);
        assert_eq!(ops.len(), 1, "文案变了要重写摘要");
        assert!(matches!(&ops[0], FoldOp::Set { label, .. } if label == "2 tools · done"));
    }

    #[test]
    fn summary_label_follows_the_three_tui_shapes() {
        let (a, b) = (
            run("a#0", "a", &["a", "b"], 2, true),
            run("c#0", "c", &["c"], 0, true),
        );
        // 纯工具段：只讲「个工具」
        assert_eq!(summary_label(&a, Locale::ZhHans), "2 个工具 · 完成");
        // 纯思考段：只讲「段思考」
        assert_eq!(summary_label(&b, Locale::ZhHans), "1 段思考 · 完成");
        // 混合段：步 + 工具
        let mixed = run("d#0", "d", &["d", "e", "f"], 1, true);
        assert_eq!(
            summary_label(&mixed, Locale::ZhHans),
            "3 步 · 1 个工具 · 完成"
        );
        // 英文口径（`tools == 1` 用单数）
        assert_eq!(summary_label(&mixed, Locale::En), "3 steps · 1 tool · done");
    }

    #[test]
    fn summary_html_carries_key_and_aria_state() {
        let folded = summary_node_html("a#0", "2 个工具 · 完成", true);
        assert!(folded.contains("data-tui-fold-key=\"a#0\""));
        assert!(folded.contains("aria-expanded=\"false\""));
        assert!(folded.contains("▸"));
        let open = summary_node_html("a#0", "2 个工具 · 完成", false);
        assert!(open.contains("aria-expanded=\"true\""));
        assert!(open.contains("▾"));
    }

    #[test]
    fn folded_run_key_lookup_skips_expanded_runs() {
        let folded = FoldStamp {
            key: "a#0".into(),
            member_ids: vec!["a".into(), "b".into()],
            label: "2 个工具 · 完成".into(),
            folded: true,
        };
        let open = FoldStamp {
            key: "c#0".into(),
            member_ids: vec!["c".into()],
            label: "1 段思考 · 完成".into(),
            folded: false,
        };
        let stamps = [folded, open];
        assert_eq!(folded_run_key_for_member(&stamps, "b"), Some("a#0"));
        assert_eq!(
            folded_run_key_for_member(&stamps, "c"),
            None,
            "已展开的段不该再被请求展开"
        );
        assert_eq!(folded_run_key_for_member(&stamps, "zz"), None);
    }
}
