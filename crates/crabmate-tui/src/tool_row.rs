//! 工具行「一行文案 + 详情」的统一入口（#731 / #733）：实时 SSE 与历史回放都从这里拿。
//!
//! 生成器是共享层 `crabmate-tool-card` 的 `tool_card_compact_text`（一行）与
//! `tool_detail_text`（多行详情）—— **Desktop 用的同一份**。此前 TUI 直接印 serve 的
//! `summary`（英文、未重写）与 raw output，两端在同一状态下说两种话；#731 起一行文案、
//! #733 起详情，来源各只剩一个。
//!
//! 回退仍留在调用方：生成器给不出内容（空 name / 空摘要）时用 serve 的 `summary`
//! 或输出首行 —— 老 serve 的纯文本结果没有信封，也得有东西可画。

use crabmate_tool_card::{
    ToolCardInput, ToolCardLocale, compact_one_line, tool_card_compact_text, tool_detail_text,
    tool_signal_beside_tool, tool_signal_from_output,
};
/// 工具卡语言：TUI 界面文案固定中文（同 `keymap` 的取舍：措辞留端）。
const CARD_LOCALE: ToolCardLocale = ToolCardLocale::ZhHans;

// SSE `tool_result` 载荷 → 工具卡展示输入（字段一一对应），以及执行中（`TOOL_CALL_START`）那一态：
// **搬运单源在共享层**（`crabmate_client_api::tool_card_input`，#737 ③）。Desktop 的
// `message_format` 与本文件此前各写一份逐字段字面量，现在都取这一份（本文件只是转出旧名，
// 调用点不动）；运行态的 `goal_id` / `tool_call_id` 只有 Desktop 拿得到，TUI 传 `None`。
pub(crate) use crabmate_client_api::tool_card_input::{
    tool_card_input_from_result as card_input_from_result, tool_card_input_running,
};

/// 一行文案的**旁侧信号**：`compact_one_line(tool_card_compact_text(..))` → 再用
/// `tool_signal_beside_tool` 把「标签已经承担的名字」剥掉。
///
/// 取信号而不是整串 compact：TUI 的标签槽（`tool_label`）与 Desktop 的 chip 槽是同一件
/// 事，所以旁侧只要说明本身 —— 整串塞进 note 会印成 `命令执行 命令执行 git status`（去重
/// 之后则是 `命令执行 git status`，丢掉了 TUI 一贯的 `标签: 说明` 形态）。
///
/// `None` = 没有可读的说明（空 name、空摘要、compact 只有标题）：调用方据此回退到
/// serve 的 `summary` / 输出首行。
pub(crate) fn row_signal(input: &ToolCardInput) -> Option<String> {
    if input.name.trim().is_empty() {
        return None;
    }
    let compact = compact_one_line(&tool_card_compact_text(input, CARD_LOCALE));
    tool_signal_beside_tool(&input.name, &compact, CARD_LOCALE)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 没有 serve `summary` 时的旁侧信号：仍是**共享生成器**从工具输出正文推导的那一份
/// （`crabmate_tool_card::tool_signal_from_output`）—— `run_command` 正文首行
/// `命令：git status` 折成 `git status`。
///
/// 不走这一步就只能退回输出首行，而那一行自带字段名 `命令：`、标签槽又已经印了人类名
/// → 行会读成 `命令执行: 命令：git status`（同一个命令说两遍）。
pub(crate) fn row_signal_from_output(input: &ToolCardInput) -> Option<String> {
    tool_signal_from_output(input, CARD_LOCALE)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 详情文本（`/detail`）：与 Desktop 同一个出口（`tool_detail_text` = `tool_card_text`
/// → 机器状态行剥离 → 与行文案去重，#733）。
///
/// `one_line` 传工具行上显示的那串旁侧信号（`note`）：详情首行若与它重复会被剥掉。
/// 剥行之后不再需要判「详情 == 行文案」—— `strip_leading_one_line_prefix` 会把整段相同
/// 的文本剥成空串，空判已经盖住那种退化情形。
/// `None` = 没有可展开的东西（空 name，或剥完就空了），调用方回退 raw output。
///
/// `loading` 固定 `false`：TUI 的详情只在 `tool_end` 那一帧写，恒为「已结束」——
/// `status: running` 那时已经只是残留，该剥。
///
/// **口径差（已知）**：Desktop 传的是截到 `COMPACT_MAX_CHARS`（180 字符 + `…`）的信号，
/// TUI 传未截断的原值（`row_signal` 的输出）—— 信号超 180 字符时，两端对详情首行
/// 「剥与不剥」可能判得不同。TUI 自己的实时与回放是**同一个输入**（都是未截断的信号）。
pub(crate) fn row_detail(input: &ToolCardInput, one_line: &str) -> Option<String> {
    if input.name.trim().is_empty() {
        return None;
    }
    let detail = tool_detail_text(input, one_line, CARD_LOCALE, false);
    let trimmed = detail.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 执行中那一行也取**旁侧信号**：名字由标签承担，信号只留命令本身。
    #[test]
    fn running_signal_uses_the_derived_summary() {
        let input = tool_card_input_running("run_command", "", Some("git status"), None, None);
        assert_eq!(row_signal(&input).as_deref(), Some("git status"));
    }

    /// 空 name / 空摘要时没有可读信号 —— 调用方据此回退到 serve 的 summary。
    #[test]
    fn blank_inputs_have_no_signal() {
        assert_eq!(
            row_signal(&tool_card_input_running("  ", "x", None, None, None)),
            None
        );
        assert_eq!(
            row_signal(&tool_card_input_running("read_file", "", None, None, None)),
            None
        );
    }

    /// 没有 serve `summary` 时：信号仍来自**共享生成器**从输出正文推导的那一份，
    /// 而不是输出首行整行 —— 否则工具行会读成 `命令执行: 命令：git status`。
    #[test]
    fn output_derived_signal_drops_the_command_field_label() {
        let mut input = tool_card_input_running("run_command", "", None, None, None);
        input.output = "命令：git status\n退出码：0\n标准输出：\n  on main".to_string();
        assert_eq!(
            row_signal_from_output(&input).as_deref(),
            Some("git status")
        );
        // 输出没有可推导形状的工具：仍是 `None`，调用方照旧回退输出首行。
        let mut plain = tool_card_input_running("exec", "", None, None, None);
        plain.output = "line1\nline2".to_string();
        assert_eq!(row_signal_from_output(&plain), None);
    }

    /// #733：详情走共享出口（与 Desktop 同一份）——带输出时是多行，不再只是 serve 的
    /// 英文 summary。
    #[test]
    fn detail_comes_from_the_shared_generator() {
        let mut input = tool_card_input_running("run_command", "", Some("git status"), None, None);
        input.summary = Some("git status".to_string());
        input.output = "命令：git status\n退出码：0\n标准输出：\n  on main".to_string();
        input.ok = Some(true);
        let detail = row_detail(&input, "git status").expect("详情");
        assert!(detail.contains("on main"), "got {detail:?}");
        assert!(detail.contains("退出码：0"), "got {detail:?}");
    }

    /// 剥完就空（没有比行文案更多的内容）时不产生详情：`/detail` 不该打开一个只重复
    /// 工具行的浮层。一条走「`$ <cmd>` 被当行文案的回声剥掉」，一条走「详情与行文案
    /// 逐字相同，被 `strip_leading_one_line_prefix` 整段剥掉」。
    #[test]
    fn detail_equal_to_the_row_is_dropped() {
        let mut input = tool_card_input_running("run_command", "", Some("git status"), None, None);
        input.summary = Some("git status".to_string());
        input.ok = Some(true);
        assert_eq!(
            row_detail(&input, "git status"),
            None,
            "只有 `$ git status` 一行，剥完就空"
        );

        let mut read = tool_card_input_running("read_file", "", Some("a.rs"), None, None);
        read.summary = Some("read file: a.rs".to_string());
        read.ok = Some(true);
        let detail = row_detail(&read, "a.rs").expect("不传行文案时详情非空");
        assert_eq!(
            row_detail(&read, &detail),
            None,
            "行文案就是这串详情时整段被剥掉"
        );
    }
}
