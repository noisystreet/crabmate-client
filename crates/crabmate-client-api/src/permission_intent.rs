//! 权限意图（permission level intent）的**写入守卫**与请求形状（纯判定，无 IO、无文案）。
//!
//! 同一套守卫写过三遍：TUI `tui_mode/permission_intent.rs::apply_permission_level`、
//! Desktop 底栏 chip（`app/shell/status/permission_chip.rs::apply_permission_level`）与
//! Desktop 设置页权限块（`app/settings/permission_block.rs::apply_level_selection`），
//! 注释里互相指认「与 TUI 是同一条守卫」。这里收「能不能换档」「要不要落盘」「落哪一列」
//! 「回包算不算确认」四件事 —— 文案、信号与 IO 仍留端。
//!
//! 展示配对（`意图 → 生效`）不在本模块：那是 [`crate::permission::perm_display_with`]
//! 的活，TUI 与 Desktop 都吃它。

use crate::conversation_state::{ConversationStateOutcome, ConversationStatePatch};

/// 选档之后**做什么**（端内据此出文案 / 发请求）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelWritePlan {
    /// 回合进行中：拒绝，且**不改意图**。
    ///
    /// 改了意图就把「被拒」变成「悄悄延后到下一轮生效」：本轮 `/chat` 早已带着开跑时的档位
    /// 发出去了，飞行中的工具不该在一轮内看到两个档位；而用户以为自己已经切好了。
    RefusedTurnRunning,
    /// 只写本地意图（下一条 `/chat` 里带上）：没有已持久化会话，服务端不做 upsert。
    IntentOnly,
    /// 写本地意图**并**立刻 `POST /conversation/state` 落盘。
    PersistNow,
}

/// 守卫顺序：**先看回合，再看有没有已持久化会话**。
///
/// 顺序不能换：回合中拒绝时连意图都不能写；没有会话时意图照写、只是不落盘
/// （服务端不做 upsert，写下去也是 404）。
#[must_use]
pub fn plan_level_write(turn_in_flight: bool, bound_conversation: bool) -> LevelWritePlan {
    if turn_in_flight {
        LevelWritePlan::RefusedTurnRunning
    } else if bound_conversation {
        LevelWritePlan::PersistNow
    } else {
        LevelWritePlan::IntentOnly
    }
}

/// 落盘请求体：**只发等级这一列**。
///
/// 服务端按部分更新处理：顺带回传 `session_mode` / `agent_role` 会把过期值写回去，
/// 或送一个未确认的角色直接吃 400。原先三处（TUI `serve/conversation.rs`、Desktop chip、
/// Desktop 设置页）各写一个同形字面量，注释还是同一句。
#[must_use]
pub fn permission_level_patch(conversation_id: &str, level: &str) -> ConversationStatePatch {
    ConversationStatePatch {
        conversation_id: Some(conversation_id.to_string()),
        permission_level: Some(level.to_string()),
        session_mode: None,
        agent_role: None,
    }
}

/// 这份写回包算不算「意图已被服务端确认」。
///
/// 只有 [`ConversationStateOutcome::Ok`] 算 —— 那时用回包自带的写后投影刷新生效档并清掉
/// `pending`。其余三态（`NotFound` 会话不在 / `Unsupported` 老 serve 没有这条路由 /
/// `Failed` 写失败，以及传输层错误）都**不算**：那份「生效档」已不代表此刻生效，两端都把
/// 投影折掉而让 `pending` 留着（界面继续显示 `~<意图>`，不挂一个假的 `意图→旧档`）。
///
/// 传输层错误不在这里：那是 `Result` 的 `Err` 分支，调用方按同一口径处理（不确认）。
#[must_use]
pub fn confirms_intent(outcome: &ConversationStateOutcome) -> bool {
    matches!(outcome, ConversationStateOutcome::Ok(_))
}

#[cfg(test)]
mod tests {
    use super::{LevelWritePlan, confirms_intent, permission_level_patch, plan_level_write};
    use crate::conversation_state::ConversationStateOutcome;

    #[test]
    fn a_running_turn_blocks_before_anything_else() {
        // 回合进行中：无论有没有会话都拒绝 —— 且调用方据此**不写意图**。
        assert_eq!(
            plan_level_write(true, true),
            LevelWritePlan::RefusedTurnRunning
        );
        assert_eq!(
            plan_level_write(true, false),
            LevelWritePlan::RefusedTurnRunning
        );
    }

    #[test]
    fn without_a_bound_conversation_the_intent_stays_local() {
        assert_eq!(plan_level_write(false, false), LevelWritePlan::IntentOnly);
        assert_eq!(plan_level_write(false, true), LevelWritePlan::PersistNow);
    }

    #[test]
    fn the_patch_carries_only_the_level_column() {
        let p = permission_level_patch("conv-1", "workspace");
        assert_eq!(p.conversation_id.as_deref(), Some("conv-1"));
        assert_eq!(p.permission_level.as_deref(), Some("workspace"));
        // 部分更新：这两列必须缺席，否则会把过期值写回会话。
        assert!(p.session_mode.is_none());
        assert!(p.agent_role.is_none());
    }

    #[test]
    fn only_the_ok_outcome_confirms_the_intent() {
        assert!(!confirms_intent(&ConversationStateOutcome::NotFound));
        assert!(!confirms_intent(&ConversationStateOutcome::Unsupported));
        assert!(!confirms_intent(&ConversationStateOutcome::Failed {
            status: 500,
            code: Some("CONVERSATION_STORE_ERROR".into()),
        }));
        // 成功那一支用 `classify` 造（`ConversationStateView` 字段多，手搭字面量只会引入噪音）。
        let body = serde_json::json!({
            "conversation_id": "c1",
            "active_permission_level": "workspace",
            "active_session_mode": "act",
            "permission": {
                "level": "read",
                "level_source": "persisted",
                "ceiling": "unrestricted",
                "ceiling_source": "derived_loopback",
                "available": ["chat", "read", "workspace"],
                "clamped_by": ["role"],
                "caps": {
                    "tool_visibility": "readonly",
                    "external_tools": "denied",
                    "path_scope": "session_root",
                    "command_scope": "none",
                    "net_scope": "prefixes",
                    "approval": "gate"
                }
            }
        })
        .to_string();
        let out = crate::conversation_state::classify_conversation_state_response(200, &body);
        assert!(confirms_intent(&out), "200 + 完整 body 才算确认：{out:?}");
    }
}
