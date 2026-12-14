//! 一轮结束后把「过程行」折成一条摘要的**纯规则**（issue #691）。
//!
//! 口径对齐 TUI 的 `crates/crabmate-tui/src/tui_mode/state/fold/mod.rs`（#369）：
//! `MIN_RUN = 2`、收尾词按**段内**事实判、终答 / 用户消息 / system 提示永不进段。
//!
//! # 折叠单元是「连续的过程行段」
//!
//! 不是「第 N 轮到第 M 轮」：区间在补历史（往前插消息）后全错位，而连续段在实时与
//! 水合里是同一个定义（同 TUI 的取舍）。段由 [`is_process_row`] 切分，段长不足
//! [`MIN_RUN`] 不折 —— 一条工具行折成一条摘要只是换个说法，还多出一次「这里折了
//! 什么」的困惑。
//!
//! # 与 TUI 的唯一刻意差异
//!
//! **段内还有 `Loading` 的整段不折**。TUI 有 `fold_after_turn` 这个明确触发点，运行中
//! 的段不会被看到；Web / Desktop 没有「轮」的数据结构，只能用「会话里没有 Loading 行」
//! 近似，所以这条规则必须自己兜住「别把正在跑的过程折起来」——否则流式途中摘要会盖住
//! 实时工具行与 thinking 流。
//!
//! # 工具行 id 是双形状
//!
//! 流式落库的工具行用裸 `tool_call_id`，会话水合会改写成 `turn-tool-{id}`
//! （`crabmate_client_api::layout_projection`）。因此**判工具行一律用 `is_tool` 标志，
//! 不靠 id 前缀**；按 `first_id` 粘住的展开态在刷新后会失效，刷新后由本规则重新自动折
//! 一次即可（issue #691 的非目标）。
//!
//! 本模块只吃 `&StoredMessage`：不碰 DOM / 信号 / 时钟 / id 生成，故可 host 测
//! （`make test-frontend`）。渲染、增量同步与「用户展开过就别折」的信号状态都在
//! `app/chat/transcript/` 的接线侧。
//!
//! # 段键：`{first_id}#{occurrence}`
//!
//! 摘要段需要一个「这一轮的这一段」的稳定键。两条单因子候选各有硬伤：
//!
//! - **只按消息 id**（[`FoldRun::first_id`]）：`turn-think-{tool_call_id}` 与
//!   `turn-commentary-{tool_call_id}` 以 `tool_call_id` 为键，而模型**会跨回合复用同一个
//!   `tool_call_id`**（`turn_row_queue` 的 `reused_tool_call_id_across_turns_*` 用例即为此设）。
//!   用裸 `first_id` 当 `expanded` 键时，用户展开第 1 段会让**同一 id 的第 2 段也从计划里
//!   消失**（`expanded_key_on_first_run_does_not_hide_second_run` 用例钉住）。
//! - **只按挂载后下标**（[`FoldRun::first_index`]）：会话内唯一，但往前补历史会让它整体漂移，
//!   已经「展开过」的段在补历史后对不上。
//!
//! 结论：键取 `{first_id}#{occurrence}`（[`FoldRun::key`]），`occurrence` 是该 `first_id`
//! 在**全部过程段**里的序号 —— 不是「已折段」的序号，否则用户展开一段会让后一段的键跟着
//! 变。这既解决同 id 误抑制，也不随补历史漂移。代价：水合会把工具行 id 改写成
//! `turn-tool-{id}`，键随 `first_id` 变化，展开态在刷新后失效 —— 刷新后由本规则重新自动
//! 折一次即可（issue #691 的非目标）。

use std::collections::{HashMap, HashSet};

use crate::storage::{
    StoredMessage, StoredMessageState, V2_COMMENTARY_ROW_ID_PREFIX, V2_THINK_ROW_ID_PREFIX,
};
// 纯函数（只解析 `state` 里的时间线 JSON），不是 IO：复用它是为了不出现第二份
// 「工具结果 ok 与否」的判定（`tool_process::tool_row_outcome` 同源）。
use crate::timeline_scan::timeline_tool_ok;

/// 少于这么多条过程行就不折（对齐 TUI 的 `MIN_RUN`）。
pub const MIN_RUN: usize = 2;

/// 段收尾词。② 刀把它交给 i18n 渲染成 `完成` / `有失败` / `已中断`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunTail {
    Done,
    Failed,
    /// 段内**没有工具行**、且整轮被中断：纯思考段自己看不出成败，只能听整轮的
    /// （同 TUI `run_tail` 的 `!any_tool` 分支）。
    Stopped,
}

/// 整轮结局。
///
/// Desktop 没有「轮」的数据结构，调用方（② 刀的接线）从 abort 状态给出最接近的近似；
/// 纯规则层只把它当成「段内自证不足时的兜底」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnOutcome {
    Finished,
    Aborted,
}

/// 段的稳定键：`{first_id}#{occurrence}`。
///
/// `occurrence` 是该 `first_id` 在全部过程段里的序号（0 起）。用复合键而不是裸
/// `first_id`，因为模型会跨回合复用同一个 `tool_call_id`（见模块文档「段键」）。
#[must_use]
pub fn fold_run_key(first_id: &str, occurrence: usize) -> String {
    format!("{first_id}#{occurrence}")
}

/// 一段可折的过程行段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldRun {
    /// 段的稳定键（`{first_id}#{occurrence}`）：摘要节点的 DOM 键与 `expanded` 粘住键。
    pub key: String,
    /// 段首行在**挂载后 turns** 里的下标（不是 `messages` 下标：中间被过滤掉的行不计）。
    ///
    /// 接线侧建 DOM 时用它兜「wrap 找不到」的顺序定位；它会随「往前补历史」整体漂移，
    /// 所以**不要**拿它当持久键。
    pub first_index: usize,
    /// 段首行的消息 id：直接对应段首 wrap 的 `data-tui-wrap-id`。
    pub first_id: String,
    /// 段内成员的消息 id（顺序与屏幕一致；展开时逐字还原用）。
    pub member_ids: Vec<String>,
    /// 段内行数。
    pub steps: usize,
    /// 段内工具行数。
    pub tools: usize,
    pub tail: RunTail,
    /// 本帧是否应当折叠。用户手动展开过的段仍然**留在计划里**（摘要行要一直在，点它才能
    /// 折回），只是 `folded = false`；这正是 TUI `sticky` 的语义。
    pub folded: bool,
}

impl FoldRun {
    /// 整段只有思考（文案讲「N 段思考」）。
    #[must_use]
    pub fn think_only(&self) -> bool {
        self.tools == 0
    }

    /// 整段只有工具（文案讲「M 个工具」，无「步」——同 TUI 的三成分口径）。
    #[must_use]
    pub fn tool_only(&self) -> bool {
        self.tools == self.steps
    }
}

/// 是否是「执行过程」行（可被折叠）。
///
/// **工具行必须 `is_tool` 优先判**：生产里工具行的 `role` 是 `"system"`
/// （`diff_render::tests::tool_msg` 与 `turn_row_queue_tests` 都这么构造），
/// 先过下面的 `user` / `system` 守卫就永远折不到任何工具行。
///
/// 前置 `is_tool` 之后，`role` 守卫只兜住「命中 id 前缀但其实是用户消息 / system 提示」
/// 这种将来才会出现的形状，让新增行类型默认落在「不折」这一侧。
#[must_use]
pub fn is_process_row(m: &StoredMessage) -> bool {
    if m.is_tool {
        return true;
    }
    if matches!(m.role.as_str(), "user" | "system") {
        return false;
    }
    m.id.starts_with(V2_THINK_ROW_ID_PREFIX)
        || m.id.starts_with(V2_COMMENTARY_ROW_ID_PREFIX)
        || matches!(
            m.state.as_ref(),
            Some(StoredMessageState::CommentaryBeforeTools)
        )
}

/// 行是否仍在加载（流式占位）。段内有任何一行加载中就整段不折。
fn row_loading(m: &StoredMessage) -> bool {
    m.state.as_ref().is_some_and(StoredMessageState::is_loading)
}

/// 单条工具行的结局（逐支对应 `tool_process::tool_row_outcome`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolTrace {
    Ok,
    Failed,
    /// 被用户停表或被判为陈旧中断：段摘要该说「已中断」，而不是「完成」。
    Stopped,
}

/// 一条工具行的结局。
///
/// 判定顺序**逐支对齐** `app/chat/transcript/tool_process.rs` 的 `tool_row_outcome`。
/// 那份实现还要产出 UI 文案（`aria-label` / 状态标记），不能直接搬过来，所以这里是
/// 一份**镜像**：两边的任何一支改动都必须同时改这里，`tool_trace_mirrors_every_outcome_branch`
/// 那条用例是最小护栏（它不是「同源」，别再写「复用即同源」这种话）。
fn tool_trace(m: &StoredMessage) -> ToolTrace {
    if let Some(s) = m.state.as_ref()
        && (s.is_error() || timeline_tool_ok(s) == Some(false))
    {
        return ToolTrace::Failed;
    }
    // 流收口 / 进程重启后 `state` 已清，只剩 reasoning 里的 status 行能区分完成与中断。
    if m.reasoning_text.contains("status: stopped (user)")
        || m.reasoning_text.contains("status: interrupted (stale)")
    {
        return ToolTrace::Stopped;
    }
    if compact_looks_failed(m) {
        return ToolTrace::Failed;
    }
    ToolTrace::Ok
}

/// 无时间线 `ok` 时的兜底：失败标题前缀或非 0 `(exit=N)`
/// （镜像 `tool_process::tool_compact_looks_failed`；标题是本地化字符串，故逐条列出）。
fn compact_looks_failed(m: &StoredMessage) -> bool {
    let text = m.text.trim();
    if text.is_empty() {
        return false;
    }
    let name = m
        .tool_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("tool");
    if text.starts_with(&format!("{name}失败"))
        || text.starts_with(&format!("{name} failed"))
        || text.starts_with("命令执行失败")
        || text.starts_with("Command run failed")
    {
        return true;
    }
    non_zero_exit_in_parens(text)
}

/// `...(exit=N)` 里 `N` 非 0。
fn non_zero_exit_in_parens(text: &str) -> bool {
    let Some(rest) = text.split_once("(exit=").map(|(_, r)| r) else {
        return false;
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return false;
    }
    digits.parse::<i32>().is_ok_and(|n| n != 0)
}

/// 一段的收尾词：**按段内事实**判，不把整轮结局一刀切到每一段。
///
/// 一轮里可能有几段（模型的中途答案会把过程行断开），而取消只打断最后那一段。
/// 失败优先于中断（同 `tool_row_outcome`：`Failed` 分支在 `StoppedUser` 之前）。
fn segment_tail(members: &[&StoredMessage], outcome: TurnOutcome) -> RunTail {
    let mut tools = 0usize;
    let mut failed = false;
    let mut stopped = false;
    for m in members.iter().filter(|m| m.is_tool) {
        tools += 1;
        match tool_trace(m) {
            ToolTrace::Failed => failed = true,
            ToolTrace::Stopped => stopped = true,
            ToolTrace::Ok => {}
        }
    }
    if failed {
        return RunTail::Failed;
    }
    if stopped {
        return RunTail::Stopped;
    }
    if tools == 0 {
        // 纯思考段自己看不出成败，只能听整轮的（同 TUI `run_tail` 的 `!any_tool` 分支）。
        return match outcome {
            TurnOutcome::Aborted => RunTail::Stopped,
            TurnOutcome::Finished => RunTail::Done,
        };
    }
    // 工具有了结果就自证完成，无论整轮后来为什么结束（同 TUI）。
    RunTail::Done
}

/// 算出当前应该折成摘要的段。
///
/// `turns` 必须是**挂载后**的行（`mountable_turns` 的产物，`(原下标, 消息)`）——折的
/// 只能是屏幕上存在的行，用原始 `messages` 会把被过滤掉的行也算进段长。
///
/// `expanded` 是用户手动展开过的 [`FoldRun::key`] 集合：命中时该段**仍留在计划里**，
/// 只是 `folded = false` —— 摘要行必须一直在，用户才能点它折回（同 TUI 的 `sticky`）。
#[must_use]
pub fn plan_folds(
    turns: &[(usize, &StoredMessage)],
    outcome: TurnOutcome,
    expanded: &HashSet<String>,
) -> Vec<FoldRun> {
    let mut runs = Vec::new();
    // 每个 first_id 出现过几次 → 复合键里的 occurrence。按**全部过程段**计数（不是已折段），
    // 否则用户展开其中一段会让后一段的键跟着变，展开态就串到别的段上。
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut i = 0usize;
    while i < turns.len() {
        if !is_process_row(turns[i].1) {
            i += 1;
            continue;
        }
        let start = i;
        while i < turns.len() && is_process_row(turns[i].1) {
            i += 1;
        }
        let segment = &turns[start..i];
        let Some((_, first)) = segment.first() else {
            continue;
        };
        let occurrence = {
            let counter = seen.entry(first.id.as_str()).or_insert(0);
            let occurrence = *counter;
            *counter += 1;
            occurrence
        };
        if let Some(run) = make_run(segment, occurrence, outcome, expanded) {
            runs.push(run);
        }
    }
    runs
}

/// 把一段连续过程行做成 [`FoldRun`]；不够长 / 仍在加载时返回 `None`。
///
/// 独立成函数是为了让 [`plan_folds`] 的复杂度只承担「切段 + 计 occurrence」这两件事
/// （lizard CCN ≤ 10）。
fn make_run(
    segment: &[(usize, &StoredMessage)],
    occurrence: usize,
    outcome: TurnOutcome,
    expanded: &HashSet<String>,
) -> Option<FoldRun> {
    if segment.len() < MIN_RUN {
        return None;
    }
    if segment.iter().any(|(_, m)| row_loading(m)) {
        return None;
    }
    let members: Vec<&StoredMessage> = segment.iter().map(|(_, m)| *m).collect();
    // 段长已 >= MIN_RUN(2)，`first()` 恒为 `Some`；`?` 只为让两个 `None` 出口共用一条返回路径。
    let (first_index, first_msg) = *segment.first()?;
    let first_id = first_msg.id.clone();
    let key = fold_run_key(&first_id, occurrence);
    let tools = members.iter().filter(|m| m.is_tool).count();
    Some(FoldRun {
        folded: !expanded.contains(&key),
        key,
        member_ids: members.iter().map(|m| m.id.clone()).collect(),
        first_index,
        first_id,
        steps: members.len(),
        tools,
        tail: segment_tail(&members, outcome),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(id: &str, role: &str) -> StoredMessage {
        StoredMessage {
            id: id.to_string(),
            role: role.to_string(),
            text: String::new(),
            reasoning_text: String::new(),
            image_urls: Vec::new(),
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        }
    }

    /// 工具前思维链（v2 稳定行）。
    fn think(tool_call_id: &str) -> StoredMessage {
        let mut m = base(
            &format!("{V2_THINK_ROW_ID_PREFIX}{tool_call_id}"),
            "assistant",
        );
        m.reasoning_text = "想一想".to_string();
        m
    }

    /// 工具行。`id` 同时覆盖两种形状：流式用裸 `tool_call_id`，水合用 `turn-tool-{id}`。
    ///
    /// `role` 用 `"system"`：这是**生产形状**（`diff_render::tests::tool_msg` 与
    /// `turn_row_queue_tests` 都这么构造）。用它当默认值，`is_process_row` 里
    /// 「`is_tool` 必须先判」那条规则一旦被改回去，下面所有用例都会一起红。
    fn tool(id: &str) -> StoredMessage {
        tool_with_role(id, "system")
    }

    fn tool_with_role(id: &str, role: &str) -> StoredMessage {
        let mut m = base(id, role);
        m.is_tool = true;
        m.tool_call_id = Some(id.trim_start_matches("turn-tool-").to_string());
        m.tool_name = Some("read_file".to_string());
        m
    }

    fn loading_tool(id: &str) -> StoredMessage {
        let mut m = tool(id);
        m.state = Some(StoredMessageState::Loading);
        m
    }

    fn final_answer() -> StoredMessage {
        let mut m = base("turn-final-answer", "assistant");
        m.text = "答案".to_string();
        m
    }

    fn turns<'a>(msgs: &'a [&'a StoredMessage]) -> Vec<(usize, &'a StoredMessage)> {
        msgs.iter().enumerate().map(|(i, m)| (i, *m)).collect()
    }

    fn plan(msgs: &[&StoredMessage], outcome: TurnOutcome) -> Vec<FoldRun> {
        plan_folds(&turns(msgs), outcome, &HashSet::new())
    }

    #[test]
    fn two_tool_rows_fold_into_one_tool_only_run() {
        let (a, b) = (tool("t1"), tool("turn-tool-t2"));
        let runs = plan(&[&a, &b], TurnOutcome::Finished);
        assert_eq!(runs.len(), 1);
        let r = &runs[0];
        assert_eq!(r.first_id, "t1");
        assert_eq!(r.member_ids, vec!["t1", "turn-tool-t2"]);
        assert_eq!((r.steps, r.tools), (2, 2));
        assert!(r.tool_only());
        assert!(!r.think_only());
        assert_eq!(r.tail, RunTail::Done);
    }

    #[test]
    fn single_process_row_is_not_folded() {
        let a = tool("t1");
        assert!(plan(&[&a], TurnOutcome::Finished).is_empty());
    }

    #[test]
    fn think_plus_tool_counts_both_dimensions() {
        let (a, b, c) = (think("t1"), tool("t1"), tool("t2"));
        let runs = plan(&[&a, &b, &c], TurnOutcome::Finished);
        assert_eq!(runs.len(), 1);
        let r = &runs[0];
        assert_eq!((r.steps, r.tools), (3, 2));
        assert!(!r.tool_only());
        assert!(!r.think_only());
    }

    #[test]
    fn run_with_loading_row_is_left_alone() {
        let (a, b) = (tool("t1"), loading_tool("t2"));
        assert!(plan(&[&a, &b], TurnOutcome::Finished).is_empty());
    }

    #[test]
    fn failed_tool_marks_segment_failed() {
        let mut bad = tool("t2");
        bad.state = Some(StoredMessageState::Error);
        let a = tool("t1");
        let runs = plan(&[&a, &bad], TurnOutcome::Finished);
        assert_eq!(runs[0].tail, RunTail::Failed);
    }

    #[test]
    fn timeline_ok_false_also_marks_failed() {
        let mut bad = tool("t2");
        // 用生产同款构造函数：手拼 JSON 容易漏掉 `t: "tool"`，而缺它就判不出 ok。
        bad.state = Some(crate::timeline_scan::timeline_state_tool("t2", false));
        let a = tool("t1");
        let runs = plan(&[&a, &bad], TurnOutcome::Finished);
        assert_eq!(runs[0].tail, RunTail::Failed);
    }

    #[test]
    fn think_only_segment_takes_turn_outcome() {
        let (a, b) = (think("t1"), think("t2"));
        let done = plan(&[&a, &b], TurnOutcome::Finished);
        assert!(done[0].think_only());
        assert_eq!(done[0].tail, RunTail::Done);

        let aborted = plan(&[&a, &b], TurnOutcome::Aborted);
        assert_eq!(aborted[0].tail, RunTail::Stopped);
    }

    #[test]
    fn successful_tools_stay_done_even_if_turn_aborted() {
        let (a, b) = (tool("t1"), tool("t2"));
        let runs = plan(&[&a, &b], TurnOutcome::Aborted);
        assert_eq!(runs[0].tail, RunTail::Done);
    }

    #[test]
    fn final_answer_user_and_system_never_join_a_run() {
        let a = tool("t1");
        let b = tool("t2");
        let user = base("turn-user-u0", "user");
        let sys = base("turn-row-u0-1", "system");
        assert!(!is_process_row(&final_answer()));
        assert!(!is_process_row(&user));
        assert!(!is_process_row(&sys));
        // 终答把两段隔开：只有前两行成段。
        let runs = plan(&[&a, &b, &final_answer()], TurnOutcome::Finished);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].member_ids, vec!["t1", "t2"]);
        let runs = plan(
            &[&user, &a, &b, &final_answer(), &user],
            TurnOutcome::Finished,
        );
        assert_eq!(runs.len(), 1);
    }

    #[test]
    fn two_runs_split_by_final_answer() {
        let (a, b, c, d) = (tool("t1"), tool("t2"), tool("t3"), tool("t4"));
        let runs = plan(&[&a, &b, &final_answer(), &c, &d], TurnOutcome::Finished);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].first_id, "t1");
        assert_eq!(runs[1].first_id, "t3");
    }

    #[test]
    fn v1_commentary_state_is_recognised() {
        let mut m = base("legacy-row", "assistant");
        m.state = Some(StoredMessageState::CommentaryBeforeTools);
        assert!(is_process_row(&m));
    }

    #[test]
    fn expanded_key_keeps_run_but_marks_it_unfolded() {
        let (a, b) = (tool("t1"), tool("t2"));
        let mut expanded = HashSet::new();
        expanded.insert(fold_run_key("t1", 0));
        let runs = plan_folds(&turns(&[&a, &b]), TurnOutcome::Finished, &expanded);
        assert_eq!(runs.len(), 1, "展开过也要留在计划里（摘要行不能消失）");
        assert!(!runs[0].folded);
        expanded.remove(&fold_run_key("t1", 0));
        let runs = plan_folds(&turns(&[&a, &b]), TurnOutcome::Finished, &expanded);
        assert!(runs[0].folded, "折回后恢复「可被自动折」");
    }

    #[test]
    fn expanded_key_on_first_run_does_not_hide_second_run() {
        // 模型跨回合复用同一 `tool_call_id` 时两段 `first_id` 相同。用户只展开了第 1 段，
        // 第 2 段必须仍然**折叠** —— 裸 `first_id` 当键会把展开态串到第 2 段上（#691 ①）。
        let (a, b) = (tool("tcid"), tool("tcid"));
        let mut expanded = HashSet::new();
        expanded.insert(fold_run_key("tcid", 0));
        let runs = plan_folds(
            &turns(&[&a, &b, &final_answer(), &a, &b]),
            TurnOutcome::Finished,
            &expanded,
        );
        assert_eq!(runs.len(), 2);
        assert!(!runs[0].folded, "第 1 段用户展开过");
        assert!(runs[1].folded, "第 2 段不该被第 1 段的展开态带走");
        assert_eq!(runs[1].key, fold_run_key("tcid", 1));
    }

    #[test]
    fn occurrence_counts_every_segment_not_only_folded_ones() {
        // 第 1 段只有 1 行（MIN_RUN 不折）时，后面同 id 的段仍拿 occurrence 1。
        // 若改成「只对已折段计数」，前一段一旦变长就会把后一段的键抢走。
        let (a, b, c) = (tool("tcid"), tool("tcid"), tool("tcid"));
        let runs = plan_folds(
            &turns(&[&a, &final_answer(), &b, &c]),
            TurnOutcome::Finished,
            &HashSet::new(),
        );
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].key, fold_run_key("tcid", 1));
    }

    #[test]
    fn empty_input_yields_no_runs() {
        assert!(plan(&[], TurnOutcome::Finished).is_empty());
    }

    #[test]
    fn tool_rows_are_recognised_whatever_their_role_is() {
        // 生产里工具行 role 是 "system"（`diff_render::tests::tool_msg` 的形状），
        // 水合出来的工具卡是 "tool"。两种都必须进段 —— role 守卫只能挡**非**工具行，
        // 这就是 `is_process_row` 里 `is_tool` 必须先判的原因。
        for role in ["system", "tool", "assistant"] {
            let m = tool_with_role("t1", role);
            assert!(is_process_row(&m), "role={role} 的工具行必须算过程行");
        }
        let (a, b) = (tool_with_role("t1", "system"), tool_with_role("t2", "tool"));
        assert_eq!(plan(&[&a, &b], TurnOutcome::Finished).len(), 1);
    }

    #[test]
    fn non_zero_exit_marks_segment_failed() {
        // 无 timeline ok 时的兜底：`(exit=N)` 非 0（镜像 tool_compact_looks_failed）。
        let mut bad = tool("t2");
        bad.text = "运行 ls -l (exit=1)".to_string();
        let a = tool("t1");
        assert_eq!(
            plan(&[&a, &bad], TurnOutcome::Finished)[0].tail,
            RunTail::Failed
        );
    }

    #[test]
    fn localized_failure_prefix_marks_segment_failed() {
        let mut bad = tool("t2");
        bad.text = "命令执行失败：permission denied".to_string();
        let a = tool("t1");
        assert_eq!(
            plan(&[&a, &bad], TurnOutcome::Finished)[0].tail,
            RunTail::Failed
        );
    }

    #[test]
    fn stopped_tool_marks_segment_stopped_not_done() {
        // 流收口后 `state` 已清，只剩 reasoning 里的 status 行；若漏了这两支，
        // 摘要会对着一堆中断的工具说「完成」。
        for status in ["status: stopped (user)", "status: interrupted (stale)"] {
            let mut m = tool("t2");
            m.reasoning_text = format!("{status}\n部分输出");
            let a = tool("t1");
            let runs = plan(&[&a, &m], TurnOutcome::Finished);
            assert_eq!(runs[0].tail, RunTail::Stopped, "status={status}");
        }
    }

    #[test]
    fn failure_wins_over_stopped_in_the_same_segment() {
        let mut failed = tool("t1");
        failed.state = Some(StoredMessageState::Error);
        let mut stopped = tool("t2");
        stopped.reasoning_text = "status: stopped (user)".to_string();
        let runs = plan(&[&failed, &stopped], TurnOutcome::Finished);
        assert_eq!(runs[0].tail, RunTail::Failed);
    }

    #[test]
    fn tool_trace_mirrors_every_outcome_branch() {
        // 与 `tool_process::tool_row_outcome` 的每一支一一对应；那边改动时这条会先红。
        assert_eq!(tool_trace(&tool("t1")), ToolTrace::Ok);

        let mut errored = tool("t1");
        errored.state = Some(StoredMessageState::Error);
        assert_eq!(tool_trace(&errored), ToolTrace::Failed);

        let mut timeline_bad = tool("t1");
        timeline_bad.state = Some(crate::timeline_scan::timeline_state_tool("t1", false));
        assert_eq!(tool_trace(&timeline_bad), ToolTrace::Failed);

        let mut stopped = tool("t1");
        stopped.reasoning_text = "status: stopped (user)".to_string();
        assert_eq!(tool_trace(&stopped), ToolTrace::Stopped);

        let mut stale = tool("t1");
        stale.reasoning_text = "status: interrupted (stale)".to_string();
        assert_eq!(tool_trace(&stale), ToolTrace::Stopped);

        let mut exit_bad = tool("t1");
        exit_bad.text = "运行 ls (exit=2)".to_string();
        assert_eq!(tool_trace(&exit_bad), ToolTrace::Failed);
    }

    #[test]
    fn v1_commentary_rows_join_the_run() {
        let mut commentary = base("legacy-note", "assistant");
        commentary.state = Some(StoredMessageState::CommentaryBeforeTools);
        commentary.text = "准备读文件".to_string();
        let a = tool("t1");
        let runs = plan(&[&commentary, &a], TurnOutcome::Finished);
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].steps, runs[0].tools), (2, 1));
        assert_eq!(runs[0].first_id, "legacy-note");
    }

    #[test]
    fn same_first_id_in_two_runs_keeps_both_with_distinct_indices() {
        // 模型跨回合复用同一 `tool_call_id` 时两段 `first_id` 相同：不能因为 id 撞了就吞掉
        // 一段，`first_index` 必须各不相同（② 刀拿它做 DOM 节点键）。
        let (a, b) = (tool("tcid"), tool("tcid"));
        let runs = plan(&[&a, &b, &final_answer(), &a, &b], TurnOutcome::Finished);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].first_id, runs[1].first_id);
        assert_ne!(runs[0].first_index, runs[1].first_index);
        // 键必须也能区分这两段（裸 first_id 会撞，见 `expanded_key_on_first_run_*`）。
        assert_eq!(runs[0].key, fold_run_key("tcid", 0));
        assert_eq!(runs[1].key, fold_run_key("tcid", 1));
    }
}
