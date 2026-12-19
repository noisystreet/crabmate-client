//! `/chat/stream` 与消息 UI 共用的 **Loading 占位谓词**（普通助手 / 工具行 / attach 冲突扫描）。

use crate::i18n::{self, Locale};
use crate::storage::{StoredMessage, StoredMessageState};

/// 将仍处 `Loading` 的工具时间线占位收口时的文案/状态语义。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolLoadingFinalizeKind {
    /// 用户点击「停止」。
    UserStopped,
    /// 流已结束时仍残留的僵尸「执行中」（没等到它的 `tool_result`）。
    OrphanStreamEnded,
    /// 重启 / 从本地恢复时仍残留的僵尸「执行中」。
    ///
    /// 与 [`Self::OrphanStreamEnded`] 分档：收口时机不同，排查方向也不同 ——
    /// 前者对着 serve 日志的时间轴查「那一刻发生了什么」，这条多半是上一次会话留下的行。
    OrphanRestored,
}

impl ToolLoadingFinalizeKind {
    fn status_label(self, loc: Locale) -> &'static str {
        match self {
            Self::UserStopped => i18n::status_tool_stopped_user(loc),
            Self::OrphanStreamEnded | Self::OrphanRestored => {
                i18n::status_tool_interrupted_stale(loc)
            }
        }
    }

    fn reasoning_status_line(self) -> &'static str {
        match self {
            Self::UserStopped => "status: stopped (user)",
            Self::OrphanStreamEnded | Self::OrphanRestored => "status: interrupted (stale)",
        }
    }

    /// 「已中断」为什么中断的括注；用户停止那一档没有 —— 那是用户自己做的事。
    fn interrupted_note(self, loc: Locale) -> Option<&'static str> {
        match self {
            Self::UserStopped => None,
            Self::OrphanStreamEnded => Some(i18n::status_tool_interrupted_why_stream_ended(loc)),
            Self::OrphanRestored => Some(i18n::status_tool_interrupted_why_restored(loc)),
        }
    }

    /// 气泡上那行短标签，陈旧中断带「为什么」的括注（`已中断（流已结束仍未收到该工具的返回）`）。
    fn status_label_with_note(self, loc: Locale) -> String {
        match self.interrupted_note(loc) {
            Some(note) => format!("{}（{note}）", self.status_label(loc)),
            None => self.status_label(loc).to_string(),
        }
    }
}

/// 收口时替换/补写 reasoning 的 `status: running` 行（state 清空后靠它区分完成与中断）。
fn apply_tool_status_line(reasoning: &mut String, status_line: &str) {
    if reasoning.contains("status: running") {
        *reasoning = reasoning.replace("status: running", status_line);
    } else if !reasoning.contains("status: stopped (user)")
        && !reasoning.contains("status: interrupted (stale)")
    {
        if reasoning.trim().is_empty() {
            *reasoning = status_line.to_string();
        } else {
            *reasoning = format!("{}\n{status_line}", reasoning.trim_end());
        }
    }
}

/// 将仍处 `Loading` 的工具时间线占位收口（清 `Loading`、替换「执行中」文案与 `status: running`）。
pub fn finalize_loading_tool_placeholders(
    messages: &mut [StoredMessage],
    loc: Locale,
    kind: ToolLoadingFinalizeKind,
) {
    let running_label = i18n::status_tool_running(loc);
    let replacement = kind.status_label(loc);
    // 气泡上写带括注的那版（`已中断（流已结束仍未收到该工具的返回）`）：只说「已中断」
    // 看不出是流断了还是重启留下的 —— 上次排查就卡在这里。
    let label = kind.status_label_with_note(loc);
    let status_line = kind.reasoning_status_line();
    for m in messages.iter_mut() {
        if !is_loading_tool_message(m) {
            continue;
        }
        m.state = None;
        apply_tool_status_line(&mut m.reasoning_text, status_line);
        if m.text.contains(running_label) {
            m.text = m.text.replacen(running_label, &label, 1);
        } else if m.text.trim().is_empty() {
            // 用户停止写「已停止」；孤儿收口写带括注的「已中断（…）」，别读起来像用户停的。
            m.text = if kind == ToolLoadingFinalizeKind::UserStopped {
                i18n::stream_stopped_inline(loc).to_string()
            } else {
                label.clone()
            };
        } else if kind == ToolLoadingFinalizeKind::UserStopped {
            m.text.push_str(i18n::stream_stopped_suffix(loc));
        } else if !m.text.contains(replacement) {
            // 重启/孤儿收口：摘要行常见为「工具：http_fetch」，补短标签避免仍像进行中。
            m.text = format!("{label} · {}", m.text.trim());
        }
    }
}

#[inline]
#[must_use]
pub fn stored_message_is_loading(m: &StoredMessage) -> bool {
    m.state.as_ref().is_some_and(StoredMessageState::is_loading)
}

#[inline]
#[must_use]
pub fn is_plain_assistant_message(m: &StoredMessage) -> bool {
    m.role == "assistant" && !m.is_tool
}

#[inline]
#[must_use]
pub fn is_loading_plain_assistant(m: &StoredMessage) -> bool {
    is_plain_assistant_message(m) && stored_message_is_loading(m)
}

#[inline]
#[must_use]
pub fn is_loading_tool_message(m: &StoredMessage) -> bool {
    m.is_tool && stored_message_is_loading(m)
}

/// 任意工具 Loading，或 **非** `except_plain_assistant_id` 的普通助手 Loading（截断再生 attach 门闩）。
#[must_use]
pub fn is_stream_attach_loading_conflict(
    m: &StoredMessage,
    except_plain_assistant_id: &str,
) -> bool {
    if !stored_message_is_loading(m) {
        return false;
    }
    if m.is_tool {
        return true;
    }
    is_plain_assistant_message(m) && m.id != except_plain_assistant_id
}

#[must_use]
pub fn messages_have_any_loading(messages: &[StoredMessage]) -> bool {
    messages.iter().any(stored_message_is_loading)
}

#[must_use]
pub fn messages_have_loading_tool(messages: &[StoredMessage]) -> bool {
    messages.iter().any(is_loading_tool_message)
}

#[must_use]
pub fn is_loading_streaming_assistant_id(m: &StoredMessage, streaming_assistant_id: &str) -> bool {
    m.id == streaming_assistant_id && is_loading_plain_assistant(m)
}

/// post-tool 尾泡已去掉 `Loading` 但仍为普通助手行（peel / 过早 finalize 判定）。
#[must_use]
pub fn is_finalized_plain_assistant(m: &StoredMessage) -> bool {
    is_plain_assistant_message(m) && !stored_message_is_loading(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::storage::StoredMessageState;

    fn msg(role: &str, is_tool: bool, state: Option<StoredMessageState>) -> StoredMessage {
        StoredMessage {
            id: "m1".into(),
            role: role.into(),
            text: String::new(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state,
            is_tool,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        }
    }

    #[test]
    fn plain_assistant_loading_and_conflict_except() {
        let loading = msg("assistant", false, Some(StoredMessageState::Loading));
        assert!(is_loading_plain_assistant(&loading));
        assert!(!is_stream_attach_loading_conflict(&loading, "m1"));
        assert!(is_stream_attach_loading_conflict(&loading, "other"));
    }

    #[test]
    fn tool_loading_conflicts_regardless_of_except() {
        let tool = msg("system", true, Some(StoredMessageState::Loading));
        assert!(is_loading_tool_message(&tool));
        assert!(is_stream_attach_loading_conflict(&tool, "any"));
    }

    #[test]
    fn finalize_orphan_writes_status_line_when_missing_running() {
        let mut messages = vec![StoredMessage {
            id: "t".into(),
            role: "system".into(),
            text: "工具：http_fetch".into(),
            reasoning_text: "tool: http_fetch".into(),
            image_urls: vec![],
            state: Some(StoredMessageState::Loading),
            is_tool: true,
            tool_call_id: None,
            tool_name: Some("http_fetch".into()),
            created_at: 0,
        }];
        finalize_loading_tool_placeholders(
            &mut messages,
            Locale::ZhHans,
            ToolLoadingFinalizeKind::OrphanStreamEnded,
        );
        assert!(
            messages[0]
                .reasoning_text
                .contains("status: interrupted (stale)"),
            "{}",
            messages[0].reasoning_text
        );
    }

    /// （用户看到的「已中断」气泡）两种陈旧中断各带自己的括注 —— 只说「已中断」看不出是
    /// 流断了还是重启留下的（2026-12-19 排查 `reason=cancel` 那条命令时就卡在这儿）。
    #[test]
    fn interrupted_label_says_which_path_closed_it() {
        let loading = || StoredMessage {
            id: "t".into(),
            role: "system".into(),
            text: "工具执行中… · 工具：run_command".into(),
            reasoning_text: "tool: run_command\nstatus: running".into(),
            image_urls: vec![],
            state: Some(StoredMessageState::Loading),
            is_tool: true,
            tool_call_id: None,
            tool_name: Some("run_command".into()),
            created_at: 0,
        };
        let mut stream_ended = vec![loading()];
        finalize_loading_tool_placeholders(
            &mut stream_ended,
            Locale::ZhHans,
            ToolLoadingFinalizeKind::OrphanStreamEnded,
        );
        assert!(
            stream_ended[0]
                .text
                .contains("已中断（流已结束仍未收到该工具的返回）"),
            "{}",
            stream_ended[0].text
        );

        let mut restored = vec![loading()];
        finalize_loading_tool_placeholders(
            &mut restored,
            Locale::ZhHans,
            ToolLoadingFinalizeKind::OrphanRestored,
        );
        assert!(
            restored[0]
                .text
                .contains("已中断（恢复时该工具仍停在执行中）"),
            "{}",
            restored[0].text
        );

        let mut stopped = vec![loading()];
        finalize_loading_tool_placeholders(
            &mut stopped,
            Locale::ZhHans,
            ToolLoadingFinalizeKind::UserStopped,
        );
        assert!(!stopped[0].text.contains("已中断"), "{}", stopped[0].text);
    }
}
