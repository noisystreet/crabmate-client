//! 助手正文 fuzzy 比较（normalize 空白后比较）；Phase 7 P1 起写/读路径不再全表 dedupe，本模块供 snapshot 判定与单测保留。

/// 折叠空白便于比较排版略有差异的重复终答/旁注。
#[must_use]
pub fn normalize_assistant_text_for_dedupe(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 「这段 live 正文该由哪条**成稿**助手行显示」——单一收口（#798 s2-a）。
///
/// 成稿行 = 非工具 / 非 loading 尾泡 / 正文非空；比较走 [`assistant_texts_fuzzy_duplicate`]
/// （空白归一化后再比）。返回 `Some` 表示「已有成稿行持有这段正文」，渲染侧据此**只画那一行**。
///
/// 注意：这里只做**读侧判定**，不负责清任何数据 —— 清 overlay 必须另有接管方（#798 原则 3）。
#[must_use]
pub fn finalized_assistant_owner<'a>(
    messages: &'a [StoredMessage],
    live_text: &str,
) -> Option<&'a StoredMessage> {
    let live = live_text.trim();
    if live.is_empty() {
        return None;
    }
    messages.iter().find(|m| {
        m.role == "assistant"
            && !m.is_tool
            && !crate::message_loading::is_loading_plain_assistant(m)
            && assistant_texts_fuzzy_duplicate(m.text.as_str(), live)
    })
}

use crate::storage::StoredMessage;

/// 两段助手正文是否语义重复（相等，或较长段包含较短段且短段足够长）。
#[must_use]
pub fn assistant_texts_fuzzy_duplicate(a: &str, b: &str) -> bool {
    let a = normalize_assistant_text_for_dedupe(a.trim());
    let b = normalize_assistant_text_for_dedupe(b.trim());
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let (long, short) = if a.len() >= b.len() {
        (a.as_str(), b.as_str())
    } else {
        (b.as_str(), a.as_str())
    };
    short.len() > 40 && long.contains(short)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_collapses_whitespace() {
        assert_eq!(normalize_assistant_text_for_dedupe("a\n\nb  c"), "a b c");
    }

    #[test]
    fn fuzzy_duplicate_detects_compact_vs_expanded() {
        let expanded = "当前目录下有三个压缩包：\n\n1. **A** — x\n\n2. **B** — y";
        let compact = "当前目录下有三个压缩包：\n1. **A** — x\n2. **B** — y";
        assert!(assistant_texts_fuzzy_duplicate(expanded, compact));
    }

    fn row(id: &str, text: &str, loading: bool) -> StoredMessage {
        use crate::storage::StoredMessageState;
        StoredMessage {
            id: id.into(),
            role: "assistant".into(),
            text: text.into(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: loading.then_some(StoredMessageState::Loading),
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        }
    }

    #[test]
    fn finalized_owner_table() {
        // 成稿旁白持有同文（空白归一化后相等）→ 认它
        let c = vec![row("c1", "旁白 正文。", false)];
        assert_eq!(
            finalized_assistant_owner(&c, "旁白\n正文。").map(|m| m.id.as_str()),
            Some("c1")
        );
        // loading 尾泡不算 owner
        let l = vec![row("load", "旁白 正文。", true)];
        assert!(finalized_assistant_owner(&l, "旁白 正文。").is_none());
        // 空 live 文本不判
        assert!(finalized_assistant_owner(&c, "  ").is_none());
        // 不同文本 → 无 owner
        assert!(finalized_assistant_owner(&c, "这段正文。").is_none());
    }
}
