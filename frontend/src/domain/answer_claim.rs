//! live 正文**归属**判据（#801）：这段 live 正文该画在哪条气泡上。
//!
//! # 为什么不是「文本相等」
//!
//! #795 / #798 的去重判据是「本回合投影行里有 fuzzy 同文」
//! （`crate::message_dedupe::finalized_assistant_owner`）——于是**本回合两行真同文**
//! （旁白与终答一字不差）时，live 行会被判成「已被持有」而**少显示**。这里改成
//! **身份**：状态机在「把 overlay 正文移交给某条投影行」的那一刻给出
//! [`AnswerClaim`]，渲染只按 `claim.owner_row_id` 判，**不比较文本**。
//!
//! 「这行算不算候选接管方」只认一个谓词 —— [`crate::storage::is_turn_projection_row_id`]
//! （旁白 `turn-commentary-*` / 终答 `turn-final-answer`），不再复制第二份行键规则。
//!
//! # advisory：校验不过就不藏
//!
//! claim 会失效（接管方行被 demote / 消失、换会话、换 live 行）。所以判定**只**在全部
//! 校验通过时返回 [`AnswerHide::HideOwned`]，否则 [`AnswerHide::Show`] —— 宁可不藏
//! （最坏回到「同文两个气泡」），也不能藏掉唯一那份正文（#796 的教训）。
//!
//! 纯规则：不碰 DOM / 信号 / 时钟 / id（`scripts/check-domain-purity.sh`），可 host 单测
//! （`make test-frontend`）。

use crate::storage::{StoredMessage, is_turn_projection_row_id};

/// 「这段 live 正文已由哪条投影行接管」——状态机在**移交那一刻**写下的唯一记录。
///
/// 三个字段都是身份，不是文本：会话（跨会话不认）、被接管的 live 行（换行不认）、
/// 接管方行 id（必须是本回合投影键）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnswerClaim {
    pub session_id: String,
    /// 被接管的 live 行（loading 尾泡）id。
    pub live_row_id: String,
    /// 接管方行 id；只认 `turn-commentary-*` / `turn-final-answer`。
    pub owner_row_id: String,
}

/// live 行 answer 段这一帧的处置。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerHide {
    /// 本行自己画（没有 claim，或 claim 校验不过）。
    Show,
    /// 已被本回合某条投影行接管（带接管方行 id）→ 藏本行 answer 段，不画第二遍。
    HideOwned(String),
}

/// live 行 answer 段该不该藏 —— 唯一判据。
///
/// 校验（任一不过 → [`AnswerHide::Show`]，fail-open）：
///
/// 1. 有 claim，且 `session_id` 与 `live_row_id` 与本次渲染的那一行一致；
/// 2. `owner_row_id` 是**本回合投影键**（认普通助手行会把「上一轮恰好同一句」误判成接管方）；
/// 3. `owner_row_id != live_row_id`（self-claim 无效：不能靠自己把自己藏了）；
/// 4. 接管方行**在 `messages` 里**且正文非空（行没了 / 空了就没人接着画）。
///
/// # 隐性前提
///
/// 第 4 条用的是「存不存在 + 非空」，不是「主列会不会画它」（`tui_should_render_message`）。
/// 对**本回合投影键**这两者当下等价：投影行都 `state: None`，而主列的几条隐藏判据分别要
/// `state == CommentaryBeforeTools` / `state.is_local_timeline_snapshot_row()` 才命中。
/// 一旦这条等价不成立（投影行有了会被主列过滤的状态），这里必须改成调那个谓词 ——
/// 否则会藏掉 live 行、而接管方又不画 → 正文整段不可见。
#[must_use]
pub fn answer_hide(
    messages: &[StoredMessage],
    session_id: &str,
    live_row_id: &str,
    claim: Option<&AnswerClaim>,
) -> AnswerHide {
    let Some(claim) = claim else {
        return AnswerHide::Show;
    };
    if claim.session_id != session_id || claim.live_row_id != live_row_id {
        return AnswerHide::Show;
    }
    let owner = claim.owner_row_id.as_str();
    if owner == live_row_id || !is_turn_projection_row_id(owner) {
        return AnswerHide::Show;
    }
    let owner_shows_text = messages
        .iter()
        .any(|m| m.id == owner && !m.text.trim().is_empty());
    if owner_shows_text {
        AnswerHide::HideOwned(owner.to_string())
    } else {
        AnswerHide::Show
    }
}

/// #801：一次「清 overlay」算不算**移交** —— 只有 overlay 真有正文才交出接管方。
///
/// `overlay_has_text == false` 时 `clear_overlay` 同样为 true（`loading_preview_for_messages`
/// 返回空），那不是移交；此时若把 `owner` 记下来，本行之后流进来的正文会全算在上一条投影行
/// 名下。`sync_turn_projection` 用它决定记不记 claim。
#[must_use]
pub fn handoff_owner(overlay_has_text: bool, owner: Option<String>) -> Option<String> {
    if overlay_has_text { owner } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, text: &str) -> StoredMessage {
        StoredMessage {
            id: id.into(),
            role: "assistant".into(),
            text: text.into(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        }
    }

    fn claim(session: &str, live: &str, owner: &str) -> AnswerClaim {
        AnswerClaim {
            session_id: session.into(),
            live_row_id: live.into(),
            owner_row_id: owner.into(),
        }
    }

    /// 表驱动：`(场景, messages, claim, 期望)`。
    #[test]
    fn answer_hide_table() {
        let commentary = vec![
            row("turn-commentary-tc1", "旁白正文。"),
            row("load_row", ""),
        ];
        let final_row = vec![row("turn-final-answer", "终答正文。"), row("load_row", "")];
        let plain_history = vec![row("s_prev_1", "同一句话。"), row("load_row", "")];
        let empty_owner = vec![row("turn-commentary-tc1", "  "), row("load_row", "")];

        let cases: Vec<(&str, &[StoredMessage], Option<AnswerClaim>, AnswerHide)> = vec![
            ("没有 claim → 自己画", &commentary, None, AnswerHide::Show),
            (
                "旁白接管（校验全过）",
                &commentary,
                Some(claim("s1", "load_row", "turn-commentary-tc1")),
                AnswerHide::HideOwned("turn-commentary-tc1".into()),
            ),
            (
                "终答接管（校验全过）",
                &final_row,
                Some(claim("s1", "load_row", "turn-final-answer")),
                AnswerHide::HideOwned("turn-final-answer".into()),
            ),
            (
                "别会话的 claim → 不藏",
                &commentary,
                Some(claim("s2", "load_row", "turn-commentary-tc1")),
                AnswerHide::Show,
            ),
            (
                "claim 指的是上一条 live 行 → 不藏",
                &commentary,
                Some(claim("s1", "load_old", "turn-commentary-tc1")),
                AnswerHide::Show,
            ),
            (
                "self-claim → 不藏",
                &commentary,
                Some(claim("s1", "load_row", "load_row")),
                AnswerHide::Show,
            ),
            (
                "接管方是普通助手行（即便同文）→ 不藏",
                &plain_history,
                Some(claim("s1", "load_row", "s_prev_1")),
                AnswerHide::Show,
            ),
            (
                "接管方行不在 messages → 不藏",
                &commentary,
                Some(claim("s1", "load_row", "turn-commentary-gone")),
                AnswerHide::Show,
            ),
            (
                "接管方行正文为空 → 不藏（没人接着画）",
                &empty_owner,
                Some(claim("s1", "load_row", "turn-commentary-tc1")),
                AnswerHide::Show,
            ),
        ];
        for (name, messages, claim, want) in cases {
            assert_eq!(
                answer_hide(messages, "s1", "load_row", claim.as_ref()),
                want,
                "场景：{name}"
            );
        }
    }

    /// 本回合两条投影行**真同文**：claim 指谁就由谁显示 live 那段，另一条照画
    /// （身份判据不看文本 → 不会因为「同文」把任何一条藏掉）。
    #[test]
    fn same_text_projection_rows_both_keep_painting() {
        let messages = vec![
            row("turn-commentary-tc1", "一字不差的一句话。"),
            row("turn-final-answer", "一字不差的一句话。"),
            row("load_row", ""),
        ];
        let claim = claim("s1", "load_row", "turn-commentary-tc1");
        assert_eq!(
            answer_hide(&messages, "s1", "load_row", Some(&claim)),
            AnswerHide::HideOwned("turn-commentary-tc1".into())
        );
        // 同文不是判据：claim 指向另一条投影行时，接管方就是那一条。
        let other = claim_owner("turn-final-answer");
        assert_eq!(
            answer_hide(&messages, "s1", "load_row", Some(&other)),
            AnswerHide::HideOwned("turn-final-answer".into())
        );
    }

    fn claim_owner(owner: &str) -> AnswerClaim {
        claim("s1", "load_row", owner)
    }

    /// 表驱动：**只有 overlay 真有正文**那次才算移交（#801，F1 修正的判据）。
    #[test]
    fn handoff_owner_table() {
        let some = || Some("turn-commentary-tc1".to_string());
        let cases: Vec<(&str, bool, Option<String>, Option<String>)> = vec![
            ("overlay 有正文 + 有接管方 → 记", true, some(), some()),
            ("overlay 有正文但指不出接管方 → 不记", true, None, None),
            (
                "overlay 本来就空 → 不记（哪怕 reconcile 报了 owner）",
                false,
                some(),
                None,
            ),
            ("overlay 空 + 无 owner → 不记", false, None, None),
        ];
        for (name, has_text, owner, want) in cases {
            assert_eq!(handoff_owner(has_text, owner), want, "场景：{name}");
        }
    }
}
