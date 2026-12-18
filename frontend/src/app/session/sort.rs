//! 侧栏与会话列表的展示顺序：置顶 > 收藏 > `updated_at` 降序（同刻按 `id` 稳定）。
//!
//! 排序键对 `ChatSession` 与 [`SessionRow`] 共用一份实现（[`SessionOrderKey`]）—— 两份口径迟早分叉。

use crate::storage::ChatSession;

/// 侧栏 / 会话列表一行要显示的字段（#741 ⑥）。
///
/// 以前这两处直接 `sessions.get()` + `sorted_sessions_clone`：克隆的是 `Vec<ChatSession>` ——
/// 每个会话还带着**全部消息正文**（O(总文本)），而一行只画得出这几个字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub id: String,
    pub title: String,
    pub message_count: usize,
    pub updated_at: i64,
    pub pinned: bool,
    pub starred: bool,
}

impl SessionRow {
    #[must_use]
    pub fn from_session(session: &ChatSession) -> Self {
        Self {
            id: session.id.clone(),
            title: session.title.clone(),
            message_count: session.messages.len(),
            updated_at: session.updated_at,
            pinned: session.pinned,
            starred: session.starred,
        }
    }
}

/// 排序口径读到的四个值（置顶 / 收藏 / 更新时间 / id）。
trait SessionOrderKey {
    fn order_key(&self) -> (bool, bool, i64, &str);
}

impl SessionOrderKey for ChatSession {
    fn order_key(&self) -> (bool, bool, i64, &str) {
        (self.pinned, self.starred, self.updated_at, self.id.as_str())
    }
}

impl SessionOrderKey for SessionRow {
    fn order_key(&self) -> (bool, bool, i64, &str) {
        (self.pinned, self.starred, self.updated_at, self.id.as_str())
    }
}

fn sort_by_display_order<T: SessionOrderKey>(rows: &mut [T]) {
    rows.sort_by(|a, b| {
        let (ap, as_, at, aid) = a.order_key();
        let (bp, bs, bt, bid) = b.order_key();
        match (ap, bp) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => match (as_, bs) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                _ => match bt.cmp(&at) {
                    std::cmp::Ordering::Equal => aid.cmp(bid),
                    o => o,
                },
            },
        }
    });
}

/// 排序后的展示行（不改 `sessions` 本身的顺序）。
#[must_use]
pub fn sorted_session_rows(sessions: &[ChatSession]) -> Vec<SessionRow> {
    let mut rows: Vec<SessionRow> = sessions.iter().map(SessionRow::from_session).collect();
    sort_by_display_order(&mut rows);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(id: &str, updated: i64, pinned: bool, starred: bool) -> ChatSession {
        ChatSession {
            id: id.to_string(),
            layout_schema_version: crate::storage::CURRENT_LAYOUT_SCHEMA_VERSION,
            title: id.to_string(),
            draft: String::new(),
            messages: vec![],
            updated_at: updated,
            pinned,
            starred,
            server_conversation_id: None,
            server_revision: None,
            workspace_root: None,
            history_total: None,
            history_window_start: None,
            history_has_older: None,
        }
    }

    #[test]
    fn pinned_before_starred_before_time() {
        let v = vec![
            s("a", 100, false, false),
            s("b", 200, false, true),
            s("c", 50, true, false),
            s("d", 300, false, false),
        ];
        let rows = sorted_session_rows(&v);
        assert_eq!(rows[0].id, "c");
        assert_eq!(rows[1].id, "b");
        assert_eq!(rows[2].id, "d");
        assert_eq!(rows[3].id, "a");
    }

    /// #741 ⑥：展示行只带标量字段 —— `messages` 不跟着被克隆（克隆整份 `ChatSession` 是 O(总文本)）。
    #[test]
    fn session_row_carries_scalars_not_messages() {
        let mut sess = s("x", 1, true, false);
        sess.title = "会话标题".to_string();
        sess.messages = vec![
            crate::storage::StoredMessage {
                id: "m1".to_string(),
                role: "user".to_string(),
                text: "一".to_string(),
                reasoning_text: String::new(),
                image_urls: vec![],
                state: None,
                is_tool: false,
                tool_call_id: None,
                tool_name: None,
                created_at: 0,
            },
            crate::storage::StoredMessage {
                id: "m2".to_string(),
                role: "assistant".to_string(),
                text: "二".to_string(),
                reasoning_text: String::new(),
                image_urls: vec![],
                state: None,
                is_tool: false,
                tool_call_id: None,
                tool_name: None,
                created_at: 0,
            },
        ];

        let rows = sorted_session_rows(std::slice::from_ref(&sess));
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.id, "x");
        assert_eq!(row.title, "会话标题");
        assert_eq!(row.message_count, 2);
        assert_eq!(row.updated_at, 1);
        assert!(row.pinned && !row.starred);
    }
}
