//! 工具名与一行说明（note）的重复判定与压平（#729）。
//!
//! 这套规则原先只在 TUI（`tui_mode/tool_summary.rs`）里，与 `title_signal_dedup` 的
//! 「标题 ↔ 旁侧信号」各写一份。搬到共享层后 TUI 工具行直接调用，改口径只改一处。
//!
//! 与 `title_signal_dedup` 的分工：那边判「卡片标题 ↔ 标题旁侧信号」（整段全等 /
//! `(working)` 这类括号尾），这边判「工具名 ↔ note 的**前缀**」（名字 + 分隔符收尾）。
//! 两种判定的输入与收尾条件都不同，故不合并成一套。
//!
//! 没有搬过来的一张表：TUI 原先的「名字已由 note 表达就省略名字」（`run_command` 只留命令）。
//! #729 让 TUI 与 Desktop 一样**总是**印人类可读工具名，省略与否不再分端，该表随之删除。

/// 归一化：小写 + `_` / `-` 转空格，便于比较 `read_file` 与 `read file: …`。
///
/// 连字符必须一起转：serve 的 summary 会把工具名写成 `search-replace (preview): …`，
/// 而工具名本身是 `search_replace`。只处理下划线时两者永远对不上，行里就会印成
/// `search_replace — search-replace (preview): …`——名字看着写了两遍。
fn normalized(s: &str) -> String {
    s.trim().to_lowercase().replace(['_', '-'], " ")
}

/// 工具名之后允许紧跟的分隔符。
///
/// 语义是「紧跟 name 的**那一个字符**」，所以用字符集合而不是拼字符串比较。
/// 够宽才不会印成 `search_replace — search_replace: …`（名字出现两次）：
/// `search_replace: …`、`search_replace(a.rs)`、`search_replace（a.rs）`、
/// `read file. …` 都算同一回事。但也不能放宽成「以名字开头就算」——
/// `exec` 与 `execute` 不是一回事，必须由分隔符收尾。
const NAME_SEPARATORS: [char; 13] = [
    ' ', ':', '：', '(', '（', '[', '【', '-', '—', '/', ',', '，', '.',
];

/// note 是否以与工具名等价的短语开头（name + 任一分隔符，或就是 name 本身）。
///
/// 只比较前缀：工具行常连着出现，而 `note` 可能是很长的 summary——没必要为了
/// 看前几个字符就把整段小写复制一遍。
#[must_use]
pub fn tool_note_repeats_name(name: &str, note: &str) -> bool {
    let name_n = normalized(name);
    if name_n.is_empty() {
        return false;
    }
    // 多取一个字符就够：要么恰好等于名字，要么是名字 + 一个分隔符。
    let head: String = note
        .trim()
        .chars()
        .take(name_n.chars().count() + 1)
        .collect();
    match normalized(&head).strip_prefix(name_n.as_str()) {
        Some("") => true,
        Some(rest) => rest
            .chars()
            .next()
            .is_some_and(|c| NAME_SEPARATORS.contains(&c)),
        None => false,
    }
}

/// 把多行 note 压成一行：丢掉空行、连续重复行，以及**只写了工具名**的行。
///
/// 服务端的 summary 常见形态是「工具名 \n 工具名: 详情」——首行没有信息量，留着
/// 就会印成 `search_replace — search_replace: …`，看着像名字写了两遍；而按前缀判重
/// 也判不出来，因为名字后面跟的是换行符而不是分隔符。
#[must_use]
pub fn flatten_tool_note(name: &str, note: &str) -> Option<String> {
    let name_n = normalized(name);
    let mut kept: Vec<&str> = Vec::new();
    for line in note.lines() {
        let t = line.trim();
        if t.is_empty() || normalized(t) == name_n {
            continue;
        }
        // 连续重复行去掉（`search_replace: 2 处` 出现两次只留一次）。
        if kept.last() == Some(&t) {
            continue;
        }
        kept.push(t);
    }
    (!kept.is_empty()).then(|| kept.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redundant_note_is_recognised() {
        assert!(tool_note_repeats_name("read_file", "read file: hello.cpp"));
        assert!(tool_note_repeats_name("read_file", "read_file：hello.cpp"));
        // 名字恰好就是 note（没有分隔符、没有说明）。
        assert!(tool_note_repeats_name("read_file", "read_file"));
        assert!(tool_note_repeats_name("read_file", "  read_file  "));
        // 不带分隔符收尾的相似前缀不是同一回事。
        assert!(!tool_note_repeats_name("exec", "execute something"));
        assert!(!tool_note_repeats_name("read_file", "a.rs"));
    }

    /// 名字后面跟括号、斜杠、逗号等各式分隔符时也要判为重复：否则印成
    /// `search_replace — search_replace: …`，工具名在一行里出现两次。
    #[test]
    fn name_prefix_recognises_common_separators() {
        for note in [
            "search_replace: 2 处替换",
            "search_replace（a.rs）",
            "search_replace(a.rs): 1",
            "search_replace, 2 处",
            "search_replace — 命中 3 行",
            "search_replace/说明",
        ] {
            assert!(
                tool_note_repeats_name("search_replace", note),
                "应判为重复：{note:?}"
            );
        }
    }

    /// serve 的 summary 可能用连字符写工具名（`search-replace (preview): …`），
    /// 而工具名本身是下划线（`search_replace`）：两者要视为同一回事。
    #[test]
    fn hyphen_and_underscore_are_equivalent() {
        assert!(tool_note_repeats_name(
            "search_replace",
            "search-replace (preview): 找到 1 处匹配"
        ));
        assert!(tool_note_repeats_name("read_file", "read-file: a.rs"));
        assert!(tool_note_repeats_name("read-file", "read_file: a.rs"));
    }

    /// 只比较前缀：很长的 summary 也要判对（且不该为看前几个字符复制整段）。
    #[test]
    fn long_note_is_compared_by_prefix_only() {
        let redundant = format!("search_replace: {}", "x".repeat(4096));
        assert!(tool_note_repeats_name("search_replace", &redundant));
        let distinct = format!("{}: …", "y".repeat(4096));
        assert!(!tool_note_repeats_name("search_replace", &distinct));
    }

    /// 多行 summary（首行只有工具名）压平后再判重：否则名字会印两遍。
    #[test]
    fn flatten_drops_name_only_lines_and_duplicates() {
        assert_eq!(
            flatten_tool_note("search_replace", "search_replace\nsearch_replace: 2 处替换")
                .as_deref(),
            Some("search_replace: 2 处替换")
        );
        // 首行是名字、次行是别的说明：只留说明。
        assert_eq!(
            flatten_tool_note("exec", "exec\n2 files changed").as_deref(),
            Some("2 files changed")
        );
        // 连续重复行只留一份，多段用 ` · ` 连接。
        assert_eq!(
            flatten_tool_note("exec", "exec\nexit 0\nexit 0\n耗时 3ms").as_deref(),
            Some("exit 0 · 耗时 3ms")
        );
        // 全是空行 / 只有工具名 → 没有可用 note。
        assert_eq!(flatten_tool_note("exec", "  \n exec \n"), None);
        assert_eq!(flatten_tool_note("exec", ""), None);
    }
}
