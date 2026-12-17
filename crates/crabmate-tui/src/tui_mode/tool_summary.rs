//! 工具行摘要文案（纯逻辑）：结束行补 `✓/✗/?`；左侧是**人类可读工具名**（与 Desktop 同源的
//! `tool_human_name`），说明文案本身以工具名开头（如 `read_file` + `read file: hello.cpp`）
//! 时省略标签，避免冗余重复。
//!
//! 判重与压平规则（名字前缀、分隔符集合、多行压平）自 #729 起在共享层
//! `crabmate_tool_card`（`note_dedup`）；本文件只留「标签 + 符号 + 拼装」——
//! `✓` / `✗` / `?` 与 `标签 — note` 这个形态是端内渲染选择（措辞与符号留端）。

use crabmate_client_api::message_card::ToolOutcome;
use crabmate_tool_card::{
    ToolCardLocale, flatten_tool_note, tool_human_name, tool_note_repeats_name,
};

/// 工具行的**人类可读名**（与 Desktop 同一张表，未映射的工具回落 id）。
///
/// 本端界面文案固定中文，故固定 `ZhHans`（同 `keymap` 的取舍：措辞留端，而这一端只讲中文）。
fn tool_label(tool_id: &str) -> String {
    tool_human_name(ToolCardLocale::ZhHans, tool_id)
}

/// `✓` / `✗` / `?` 标记。
///
/// `?` 表示「已结束，但服务端没给成败」——它与 `✓`/`✗` 同为 1 列，成败列因此
/// 始终对齐。曾经用 `(done)`（6 列）当这一档，既比另两个宽出一截，又容易被读成
/// 「完成」，而它实际说的是「结果不明」。
///
/// 结局词表来自共享层（`crabmate_client_api::message_card::ToolOutcome`，issue #727）；
/// 符号本身留端 —— TUI 是终端字形（`✓` / `✗` / `?`），Desktop 是 emoji（✅ / ⚠️）。
fn mark(outcome: ToolOutcome) -> &'static str {
    match outcome {
        ToolOutcome::Done => "✓",
        // 失败视觉档（`is_failure_like()` 的三态，同旧实现）。
        ToolOutcome::Failed | ToolOutcome::Stopped | ToolOutcome::Interrupted => "✗",
        // 结果不明；`Running` 没有结果标记可言 —— `tool_end_text` 只收结束态，
        // 真误调时画 `?` 也不会与 ✓/✗ 抢那一列。
        ToolOutcome::Unknown | ToolOutcome::Running => "?",
    }
}

/// 去掉控制字符（含 `\x1b`）。
///
/// note 来自命令文本 / 路径，可能夹带 ANSI 转义；原样进缓冲区会被终端当成控制序列
/// 执行（清屏、移动光标、伪造输出）。`ratatui` 不会替调用方拦这一层，只能在这里滤。
///
/// 刻意不换成 `crabmate_tool_card::strip_ansi_codes`：那个只剥 ANSI，`\t` / `\x07`
/// 之类仍会落进终端缓冲区（见 `note_control_chars_are_stripped`）。
pub(crate) fn strip_control_chars(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// 工具行正文（不含标记）：`标签 — note`；note 与工具 id 或人类名重复时只留 note。
///
/// **开始态与结束态共用**：工具一开始跑就该看到「要执行什么」
/// （`命令执行 — git status`），不必等结果回来再补。
#[must_use]
pub(super) fn tool_row_text(tool_id: &str, note: Option<&str>) -> String {
    let label = tool_label(tool_id);
    let body = match note.and_then(|n| flatten_tool_note(tool_id, n)) {
        Some(note)
            if tool_note_repeats_name(tool_id, &note) || tool_note_repeats_name(&label, &note) =>
        {
            note
        }
        Some(note) => format!("{label} — {note}"),
        None => label,
    };
    strip_control_chars(&body)
}

/// 工具结束行文案：`mark name — note`。
///
/// 标记一律**前置**：工具行常常连着出现，成败列对齐在同一列上才好扫——一眼看出
/// 哪几次失败。曾经「有 note」时标记落在工具名右边、「note 重复名字」时又跑到左边，
/// 同一屏里两种形态并存，反而看不出规律。
/// note 与标签重复时省略标签（`✓ read file: hello.cpp`）。
#[must_use]
pub(super) fn tool_end_text(tool_id: &str, ok: Option<bool>, note: Option<&str>) -> String {
    format!(
        "{} {}",
        mark(ToolOutcome::from_ok(ok)),
        tool_row_text(tool_id, note)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 判重规则本身在 `crabmate_tool_card::note_dedup` 有单测；这里只钉 TUI 的拼装结果。
    #[test]
    fn redundant_note_drops_name() {
        assert_eq!(
            tool_end_text("read_file", Some(true), Some("read file: hello.cpp")),
            "✓ read file: hello.cpp"
        );
        assert_eq!(
            tool_end_text("read_file", Some(true), Some("read file：hello.cpp")),
            "✓ read file：hello.cpp"
        );
        assert_eq!(
            tool_end_text("read_file", Some(false), Some("read file: denied")),
            "✗ read file: denied"
        );
    }

    /// 端到端：工具名只出现一次（分隔符覆盖留在共享层的用例里）。
    #[test]
    fn name_prefix_is_dropped_end_to_end() {
        assert_eq!(
            tool_end_text(
                "search_replace",
                Some(true),
                Some("search_replace: 2 处替换")
            ),
            "✓ search_replace: 2 处替换"
        );
    }

    /// 标签是**人类可读名**（与 Desktop 同一张 `tool_human_name` 表）；未映射的工具回落 id。
    ///
    /// 与 Desktop 统一之后 `run_command` 也印名字——原先 TUI 有张「note 已表达名字」的
    /// 省略表（`run_command` 只留命令），那让两端在同一状态下说两种话，已随之删除。
    ///
    /// 注：serve 的 run_command 摘要（`RunCommandArgs::summary_line`）返回的就是裸命令
    /// （`git add -A`），不带 `命令：` 前缀；`命令：…` 只出现在工具**输出正文**的多行格式里。
    #[test]
    fn row_label_is_the_human_tool_name() {
        assert_eq!(
            tool_row_text("run_command", Some("git add -A")),
            "命令执行 — git add -A"
        );
        assert_eq!(
            tool_end_text("run_command", Some(true), Some("git add -A")),
            "✓ 命令执行 — git add -A"
        );
        assert_eq!(tool_row_text("read_file", Some("a.rs")), "读取文件 — a.rs");
        // 没有人类名的工具原样用 id（同 Desktop 的回落）。
        assert_eq!(tool_row_text("exec", Some("a.rs")), "exec — a.rs");
    }

    /// note 用**人类名**写（`读取文件: …`）时同样省掉标签，与 id 写法一视同仁。
    #[test]
    fn note_matching_the_human_name_drops_the_label() {
        assert_eq!(
            tool_end_text("read_file", Some(true), Some("读取文件: a.rs")),
            "✓ 读取文件: a.rs"
        );
    }

    /// note 可能夹带 ANSI 转义（命令文本原样透传）：必须滤掉，否则终端会当控制序列执行。
    #[test]
    fn note_control_chars_are_stripped() {
        assert_eq!(
            tool_row_text("run_command", Some("git status\u{1b}[2J\u{7}")),
            "命令执行 — git status[2J"
        );
        assert_eq!(tool_row_text("run_command", Some("a\tb")), "命令执行 — ab");
    }

    /// serve 的 summary 可能用连字符写工具名（`search-replace (preview): …`），
    /// 而工具名本身是下划线（`search_replace`）：两者要视为同一回事。
    #[test]
    fn hyphen_and_underscore_are_equivalent() {
        assert_eq!(
            tool_end_text(
                "search_replace",
                Some(true),
                Some("search-replace (preview): 找到 1 处匹配")
            ),
            "✓ search-replace (preview): 找到 1 处匹配"
        );
    }

    /// 多行 summary（首行只有工具名）压平后再判重：否则名字会印两遍。
    #[test]
    fn multi_line_note_drops_name_only_line() {
        assert_eq!(
            tool_end_text(
                "search_replace",
                Some(true),
                Some("search_replace\nsearch_replace: 2 处替换")
            ),
            "✓ search_replace: 2 处替换"
        );
        // 首行是名字、次行是别的说明：只留说明。
        assert_eq!(
            tool_end_text("exec", Some(true), Some("exec\n2 files changed")),
            "✓ exec — 2 files changed"
        );
        // 连续重复行只留一份，多段用 ` · ` 连接。
        assert_eq!(
            tool_end_text("exec", Some(true), Some("exec\nexit 0\nexit 0\n耗时 3ms")),
            "✓ exec — exit 0 · 耗时 3ms"
        );
    }

    /// note 恰好就是工具名（没有分隔符、没有说明）时同样省掉重复的标签：整行只剩标签本身。
    #[test]
    fn note_equal_to_name_drops_name_too() {
        assert_eq!(
            tool_end_text("read_file", Some(true), Some("read_file")),
            "✓ 读取文件"
        );
    }

    #[test]
    fn distinct_note_keeps_name() {
        assert_eq!(
            tool_end_text("exec", Some(true), Some("exit 0")),
            "✓ exec — exit 0"
        );
        assert_eq!(
            tool_end_text("exec", Some(false), Some("rejected")),
            "✗ exec — rejected"
        );
    }

    #[test]
    fn no_note_just_mark() {
        assert_eq!(tool_end_text("exec", Some(true), None), "✓ exec");
        assert_eq!(tool_end_text("patch", None, None), "? patch");
    }

    /// 三档标记都占 1 列，成败列才能对齐（`(done)` 是 6 列，会把工具名推右 5 列）。
    #[test]
    fn every_mark_is_one_column() {
        for ok in [Some(true), Some(false), None] {
            let m = mark(ToolOutcome::from_ok(ok));
            assert_eq!(m.chars().count(), 1, "标记应占 1 列：{m:?}");
        }
    }

    /// 标记恒在行首：连续工具行的成败列必须对齐。曾经「有 note」时标记在工具名
    /// 右边、「note 重复名字」时又在左边，同一屏两种形态混排，看不出规律。
    #[test]
    fn mark_always_leads_the_line() {
        for (ok, note) in [
            (Some(true), None),
            (Some(false), Some("rejected")),
            (None, Some("read file: hello.cpp")),
            (Some(true), Some("exit 0")),
        ] {
            let text = tool_end_text("exec", ok, note);
            assert!(
                text.starts_with(mark(ToolOutcome::from_ok(ok))),
                "标记应前置：{text:?}"
            );
        }
    }
}
