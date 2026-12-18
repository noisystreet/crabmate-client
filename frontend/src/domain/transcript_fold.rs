//! 一轮结束后把「过程行」折成一条摘要的**纯规则**（issue #691）。
//!
//! 口径来自共享层 `crabmate_client_api::message_card`（#727；TUI 的 `run_tail` 吃同一份）：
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
//! # 整轮结局从哪来（#705）
//!
//! TUI 的 `fold_after_turn` 当场收到 `cancelled`，收尾词随即烤进摘要。Web / Desktop 没有
//! 「轮」，所以「本轮被用户中断」由接线侧以 [`AbortedTurnAnchor`] 供给 —— 一个写一次、
//! 永不清理的**锚点**（该轮收口时最后一条挂载行的消息 id）。只有落在
//! [`aborted_turn_region`] 里的段才听 `TurnOutcome::Aborted`：历史轮、以及带工具行（收尾词
//! 自证）的段都不受影响。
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

use crabmate_client_api::message_card::{SegmentFacts, process_run_tail};
// 形状判定只在测试里断言（生产路径的措辞走 `i18n::chat_process_head` 的 `ProcessRunShape`）。
#[cfg(test)]
use crabmate_client_api::message_card::ProcessRunShape;

use crate::storage::{
    StoredMessage, StoredMessageState, V2_COMMENTARY_ROW_ID_PREFIX, V2_THINK_ROW_ID_PREFIX,
};
// 纯函数（只解析 `state` 里的时间线 JSON），不是 IO：复用它是为了不出现第二份
// 「工具结果 ok 与否」的判定（`tool_process::tool_row_outcome` 同源）。
use crate::timeline_scan::timeline_tool_ok;

/// 少于这么多条过程行就不折（阈值单源在共享层 `message_card::MIN_PROCESS_RUN`，`#737` ②）。
pub const MIN_RUN: usize = crabmate_client_api::message_card::MIN_PROCESS_RUN;

/// 段收尾词 —— 结构档在共享层（`crabmate_client_api::message_card`，issue #727），
/// 措辞由 `i18n::chat_process_summary` 翻成 `完成` / `有失败` / `已中断` / `已取消` / `出错`。
///
/// 与它一起下沉的还有判定本身（[`process_run_tail`]）：TUI 的 `run_tail` 吃同一份。
/// Desktop 的「纯思考段 + 整轮被中断」现在是 `Cancelled`（「已取消」）—— TUI 一直这么叫，
/// 旧实现说的是「已中断」。
pub use crabmate_client_api::message_card::ProcessRunTail;

/// 整轮结局。
///
/// 只作「段内自证不足时的兜底」：段内有工具行时收尾词由工具结果自证，与整轮结局无关
/// （[`segment_tail`] 的判定顺序）。
///
/// 取值由 [`aborted_turn_region`] 从 [`AbortedTurnAnchor`] 现算，不是调用方拍一个值传进来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnOutcome {
    Finished,
    Aborted,
}

/// 用户**主动中断**那一轮的定位戳：会话 id + 该轮收口时最后一条挂载行的消息 id（#705）。
///
/// # 为什么不是一个 `bool`
///
/// 「整轮被中断」在 Web / Desktop 没有一个能读到收口之后的载体：`abort_cell` 收口即清
/// （`clear_abort_slot`），`user_cancelled_stream` 虽粘但没有「哪一轮」。而只补一个
/// 布尔信号会踩三处：
///
/// - **同会话历史轮**也读得到它 → 上一轮已收口（`完成`）的纯思考段被一起改写成「已中断」；
/// - **切会话**后那个布尔还在 → 把别的会话的段也标了；
/// - 下一轮收口把布尔清掉后，上一轮的「已中断」又**翻回**「完成」。
///
/// 锚点是**可累积**的事实（接线侧存一个有界列表，见 `ChatSessionSignals::aborted_turn_anchors`）：
/// 新轮的行落在锚点之后，[`aborted_turn_region`] 自动不命中；而**再一次中断**也不会抹掉
/// 上一次中断的那一轮（否则上一轮的「已中断」会被翻回「完成」——正是 `bool` 的第 3 条毛病）。
/// 会话被清 / 水合换了一批消息 id 时锚点找不到，退回 `Finished`（与「展开态刷新即失效」同一类
/// 已知边界，#691 的非目标）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbortedTurnAnchor {
    pub session_id: String,
    /// 该轮收口时**最后一条挂载行**的消息 id（中止路径取那条 `Loading` 助手尾泡）。
    pub anchor_id: String,
}

/// 被用户中断的那一轮在挂载后 `turns` 里的位置区间 `[from, to)`（半开，按 `turns` 的
/// **数组位置** —— 不是 [`FoldRun::first_index`]，那个是 `messages` 的原始下标，过滤后有空档）。
///
/// - `to`：锚点行的位置。锚点是该轮收口时最后一条挂载行，排在它后面的都是**后来**的消息
///   （下一轮、补历史）—— 所以它们不该被这条事实命中；
/// - `from`：锚点之前**最后一个非过程行**的下一个位置。少了这条边界，同会话上一轮已收口的
///   纯思考段会被一起改写成「已中断」。
///
/// 边界取「非过程行」而不是「最后一条用户消息」：过程段本来就被非过程行断开（[`is_process_row`]），
/// 所以这样既等价，又兜住「这一轮没有用户气泡」（命令式的一轮）那种形状。
/// 锚点找不到（会话被清 / 水合换了一批 id）时返回 `None` → 退回 `Finished`。
#[must_use]
pub fn aborted_turn_region(
    turns: &[(usize, &StoredMessage)],
    anchor_id: &str,
) -> Option<(usize, usize)> {
    let to = turns.iter().position(|(_, m)| m.id == anchor_id)?;
    let from = turns[..to]
        .iter()
        .rposition(|(_, m)| !is_process_row(m))
        .map_or(0, |i| i + 1);
    (from < to).then_some((from, to))
}

/// 某段（按它在 `turns` 里的**起始位置**）的整轮结局：落在**任一** [`aborted_turn_region`]
/// 里的段才听 `Aborted`，其余一律 `Finished`（可以不止一轮被中断过）。
///
/// 独立成函数是为了让 [`plan_folds`] 的复杂度只承担「切段 + 计 occurrence」（lizard CCN ≤ 10）。
fn outcome_at(regions: &[(usize, usize)], start: usize) -> TurnOutcome {
    if regions
        .iter()
        .any(|(from, to)| (*from..*to).contains(&start))
    {
        TurnOutcome::Aborted
    } else {
        TurnOutcome::Finished
    }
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
    pub tail: ProcessRunTail,
    /// 本帧是否应当折叠。用户手动展开过的段仍然**留在计划里**（摘要行要一直在，点它才能
    /// 折回），只是 `folded = false`；这正是 TUI `sticky` 的语义。
    pub folded: bool,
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
/// 判定本身在共享层（`crabmate_client_api::message_card::process_run_tail`，issue #727）：
/// TUI 的 `run_tail` 吃同一份规则。这里只把 Desktop 拿得到的事实（工具的 `state` 与中断
/// 锚点）填进 `SegmentFacts`。
fn segment_tail(members: &[&StoredMessage], outcome: TurnOutcome) -> ProcessRunTail {
    let mut facts = SegmentFacts {
        turn_aborted: outcome == TurnOutcome::Aborted,
        // Desktop 没有「整轮失败」这个事实：段内有工具时收尾词由工具结果自证，纯思考段
        // 只说完成 / 已取消（`Errored` 是 TUI 那条路径的档）。
        ..SegmentFacts::default()
    };
    for m in members.iter().filter(|m| m.is_tool) {
        facts.tools += 1;
        match tool_trace(m) {
            ToolTrace::Failed => facts.any_failed = true,
            ToolTrace::Stopped => facts.any_stopped = true,
            ToolTrace::Ok => {}
        }
    }
    process_run_tail(&facts)
}

/// 算出当前应该折成摘要的段。
///
/// `turns` 必须是**挂载后**的行（`mountable_turns` 的产物，`(原下标, 消息)`）——折的
/// 只能是屏幕上存在的行，用原始 `messages` 会把被过滤掉的行也算进段长。
///
/// `aborted_anchors` 是用户主动中断过的那些轮的**锚点行 id**（[`AbortedTurnAnchor::anchor_id`]，
/// 已由调用方按 `session_id` 过滤）：只有落在任一 [`aborted_turn_region`] 里的段听到
/// `TurnOutcome::Aborted`，其余段一律 `Finished`；空切片 = 没有中断事实。可以不止一个
/// —— 同会话里中断过两轮时，两轮各自保持「已中断」。
///
/// `expanded` 是用户手动展开过的 [`FoldRun::key`] 集合：命中时该段**仍留在计划里**，
/// 只是 `folded = false` —— 摘要行必须一直在，用户才能点它折回（同 TUI 的 `sticky`）。
#[must_use]
pub fn plan_folds(
    turns: &[(usize, &StoredMessage)],
    aborted_anchors: &[&str],
    expanded: &HashSet<String>,
) -> Vec<FoldRun> {
    let regions: Vec<(usize, usize)> = aborted_anchors
        .iter()
        .filter_map(|id| aborted_turn_region(turns, id))
        .collect();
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
        let outcome = outcome_at(&regions, start);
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

    /// `aborted_anchors`：用户中断过的那些轮的锚点行 id（空 = 没有中断事实）。
    fn plan(msgs: &[&StoredMessage], aborted_anchors: &[&str]) -> Vec<FoldRun> {
        plan_folds(&turns(msgs), aborted_anchors, &HashSet::new())
    }

    #[test]
    fn two_tool_rows_fold_into_one_tool_only_run() {
        let (a, b) = (tool("t1"), tool("turn-tool-t2"));
        let runs = plan(&[&a, &b], &[]);
        assert_eq!(runs.len(), 1);
        let r = &runs[0];
        assert_eq!(r.first_id, "t1");
        assert_eq!(r.member_ids, vec!["t1", "turn-tool-t2"]);
        assert_eq!((r.steps, r.tools), (2, 2));
        assert_eq!(
            ProcessRunShape::of(r.steps, r.tools),
            ProcessRunShape::ToolOnly
        );
        assert_eq!(r.tail, ProcessRunTail::Done);
    }

    #[test]
    fn single_process_row_is_not_folded() {
        let a = tool("t1");
        assert!(plan(&[&a], &[]).is_empty());
    }

    #[test]
    fn think_plus_tool_counts_both_dimensions() {
        let (a, b, c) = (think("t1"), tool("t1"), tool("t2"));
        let runs = plan(&[&a, &b, &c], &[]);
        assert_eq!(runs.len(), 1);
        let r = &runs[0];
        assert_eq!((r.steps, r.tools), (3, 2));
        assert_eq!(
            ProcessRunShape::of(r.steps, r.tools),
            ProcessRunShape::Mixed
        );
    }

    #[test]
    fn run_with_loading_row_is_left_alone() {
        let (a, b) = (tool("t1"), loading_tool("t2"));
        assert!(plan(&[&a, &b], &[]).is_empty());
    }

    #[test]
    fn failed_tool_marks_segment_failed() {
        let mut bad = tool("t2");
        bad.state = Some(StoredMessageState::Error);
        let a = tool("t1");
        let runs = plan(&[&a, &bad], &[]);
        assert_eq!(runs[0].tail, ProcessRunTail::Failed);
    }

    #[test]
    fn timeline_ok_false_also_marks_failed() {
        let mut bad = tool("t2");
        // 用生产同款构造函数：手拼 JSON 容易漏掉 `t: "tool"`，而缺它就判不出 ok。
        bad.state = Some(crate::timeline_scan::timeline_state_tool("t2", false));
        let a = tool("t1");
        let runs = plan(&[&a, &bad], &[]);
        assert_eq!(runs[0].tail, ProcessRunTail::Failed);
    }

    #[test]
    fn think_only_segment_takes_the_aborted_turn_outcome() {
        let (a, b, tail) = (think("t1"), think("t2"), final_answer());
        let done = plan(&[&a, &b, &tail], &[]);
        assert_eq!(
            ProcessRunShape::of(done[0].steps, done[0].tools),
            ProcessRunShape::ThinkOnly
        );
        assert_eq!(done[0].tail, ProcessRunTail::Done);

        // 锚点 = 该轮收口时最后一条挂载行（用户按停止后就是那条助手尾泡）。
        let aborted = plan(&[&a, &b, &tail], &["turn-final-answer"]);
        assert_eq!(
            aborted[0].tail,
            ProcessRunTail::Cancelled,
            "纯思考段 + 整轮被用户取消 = 已取消（TUI 口径；旧实现说「已中断」）"
        );
    }

    #[test]
    fn successful_tools_stay_done_even_if_turn_aborted() {
        let (a, b, tail) = (tool("t1"), tool("t2"), final_answer());
        let runs = plan(&[&a, &b, &tail], &["turn-final-answer"]);
        assert_eq!(runs[0].tail, ProcessRunTail::Done);
    }

    #[test]
    fn aborted_turn_region_stops_at_the_previous_non_process_row() {
        // 两轮：上一轮已收口（完成），这一轮用户按了停止。只有被中断那一轮的段改口。
        let (u0, prev) = (base("turn-user-u0", "user"), base("a-prev", "assistant"));
        let (a, b) = (think("t1"), think("t2"));
        let (u1, tail) = (base("turn-user-u1", "user"), base("a-last", "assistant"));
        let (c, d) = (think("t3"), think("t4"));
        let msgs = [&u0, &a, &b, &prev, &u1, &c, &d, &tail];

        let runs = plan(&msgs, &["a-last"]);
        assert_eq!(runs.len(), 2);
        assert_eq!(
            runs[0].tail,
            ProcessRunTail::Done,
            "上一轮已收口，不该被这条事实命中"
        );
        assert_eq!(
            runs[1].tail,
            ProcessRunTail::Cancelled,
            "被中断那一轮的纯思考段该说已取消"
        );

        // 没有中断事实时两段都是完成。
        assert_eq!(plan(&msgs, &[])[1].tail, ProcessRunTail::Done);
    }

    #[test]
    fn a_later_turn_does_not_clear_the_old_abort() {
        // 中断后用户又发了一轮并正常收口：旧锚点仍钉住旧那一轮（不靠「下次收口置 false」）。
        let (u0, tail0) = (base("turn-user-u0", "user"), base("a-last", "assistant"));
        let (a, b) = (think("t1"), think("t2"));
        let (u1, tail1) = (base("turn-user-u1", "user"), base("a-next", "assistant"));
        let (c, d) = (think("t3"), think("t4"));
        let msgs = [&u0, &a, &b, &tail0, &u1, &c, &d, &tail1];

        let runs = plan(&msgs, &["a-last"]);
        assert_eq!(
            runs[0].tail,
            ProcessRunTail::Cancelled,
            "锚点不该被下一轮冲掉"
        );
        assert_eq!(runs[1].tail, ProcessRunTail::Done, "下一轮自己正常收口");
    }

    #[test]
    fn every_aborted_turn_keeps_its_label() {
        // 同会话里中断过两轮：两个锚点都在，两轮的纯思考段各自「已中断」——
        // 只记一个锚点会把前一轮翻回「完成」（review 找回的那条）。
        let (u0, tail0) = (base("turn-user-u0", "user"), base("a-first", "assistant"));
        let (a, b) = (think("t1"), think("t2"));
        let (u1, tail1) = (base("turn-user-u1", "user"), base("a-second", "assistant"));
        let (c, d) = (think("t3"), think("t4"));
        let msgs = [&u0, &a, &b, &tail0, &u1, &c, &d, &tail1];

        let runs = plan(&msgs, &["a-first", "a-second"]);
        assert_eq!(
            runs[0].tail,
            ProcessRunTail::Cancelled,
            "第 1 轮仍是已取消的"
        );
        assert_eq!(
            runs[1].tail,
            ProcessRunTail::Cancelled,
            "第 2 轮也是已取消的"
        );

        // 只带后一个锚点时，前一轮确实是「完成」——这正是单锚点会退化的形状。
        let only_second = plan(&msgs, &["a-second"]);
        assert_eq!(only_second[0].tail, ProcessRunTail::Done);
        assert_eq!(only_second[1].tail, ProcessRunTail::Cancelled);
    }

    #[test]
    fn aborted_turn_without_process_rows_leaves_the_previous_run_alone() {
        // 被中断那一轮没留下过程行（只按了停止）：区间紧贴锚点、为空 → 上一轮段不动。
        let (u0, tail0) = (base("turn-user-u0", "user"), base("a-prev", "assistant"));
        let (a, b) = (tool("t1"), tool("t2"));
        let (u1, tail1) = (base("turn-user-u1", "user"), base("a-last", "assistant"));
        let msgs = [&u0, &a, &b, &tail0, &u1, &tail1];
        assert_eq!(plan(&msgs, &["a-last"])[0].tail, ProcessRunTail::Done);
    }

    #[test]
    fn unknown_anchor_falls_back_to_finished() {
        // 会话被清 / 水合换了一批 id：锚点找不到 → 退回完成（「展开态刷新即失效」同类边界）。
        let (a, b) = (think("t1"), think("t2"));
        assert!(aborted_turn_region(&turns(&[&a, &b]), "gone").is_none());
        assert_eq!(plan(&[&a, &b], &["gone"])[0].tail, ProcessRunTail::Done);
        // 锚点落在第一行（它之前没有任何行）→ 区间为空，同样退回完成。
        assert!(aborted_turn_region(&turns(&[&a, &b]), "turn-think-t1").is_none());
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
        let runs = plan(&[&a, &b, &final_answer()], &[]);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].member_ids, vec!["t1", "t2"]);
        let runs = plan(&[&user, &a, &b, &final_answer(), &user], &[]);
        assert_eq!(runs.len(), 1);
    }

    #[test]
    fn two_runs_split_by_final_answer() {
        let (a, b, c, d) = (tool("t1"), tool("t2"), tool("t3"), tool("t4"));
        let runs = plan(&[&a, &b, &final_answer(), &c, &d], &[]);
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
        let runs = plan_folds(&turns(&[&a, &b]), &[], &expanded);
        assert_eq!(runs.len(), 1, "展开过也要留在计划里（摘要行不能消失）");
        assert!(!runs[0].folded);
        expanded.remove(&fold_run_key("t1", 0));
        let runs = plan_folds(&turns(&[&a, &b]), &[], &expanded);
        assert!(runs[0].folded, "折回后恢复「可被自动折」");
    }

    #[test]
    fn expanded_key_on_first_run_does_not_hide_second_run() {
        // 模型跨回合复用同一 `tool_call_id` 时两段 `first_id` 相同。用户只展开了第 1 段，
        // 第 2 段必须仍然**折叠** —— 裸 `first_id` 当键会把展开态串到第 2 段上（#691 ①）。
        let (a, b) = (tool("tcid"), tool("tcid"));
        let mut expanded = HashSet::new();
        expanded.insert(fold_run_key("tcid", 0));
        let runs = plan_folds(&turns(&[&a, &b, &final_answer(), &a, &b]), &[], &expanded);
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
        let runs = plan_folds(&turns(&[&a, &final_answer(), &b, &c]), &[], &HashSet::new());
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].key, fold_run_key("tcid", 1));
    }

    #[test]
    fn empty_input_yields_no_runs() {
        assert!(plan(&[], &[]).is_empty());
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
        assert_eq!(plan(&[&a, &b], &[]).len(), 1);
    }

    #[test]
    fn non_zero_exit_marks_segment_failed() {
        // 无 timeline ok 时的兜底：`(exit=N)` 非 0（镜像 tool_compact_looks_failed）。
        let mut bad = tool("t2");
        bad.text = "运行 ls -l (exit=1)".to_string();
        let a = tool("t1");
        assert_eq!(plan(&[&a, &bad], &[])[0].tail, ProcessRunTail::Failed);
    }

    #[test]
    fn localized_failure_prefix_marks_segment_failed() {
        let mut bad = tool("t2");
        bad.text = "命令执行失败：permission denied".to_string();
        let a = tool("t1");
        assert_eq!(plan(&[&a, &bad], &[])[0].tail, ProcessRunTail::Failed);
    }

    #[test]
    fn stopped_tool_marks_segment_stopped_not_done() {
        // 流收口后 `state` 已清，只剩 reasoning 里的 status 行；若漏了这两支，
        // 摘要会对着一堆中断的工具说「完成」。
        for status in ["status: stopped (user)", "status: interrupted (stale)"] {
            let mut m = tool("t2");
            m.reasoning_text = format!("{status}\n部分输出");
            let a = tool("t1");
            let runs = plan(&[&a, &m], &[]);
            assert_eq!(runs[0].tail, ProcessRunTail::Stopped, "status={status}");
        }
    }

    #[test]
    fn failure_wins_over_stopped_in_the_same_segment() {
        let mut failed = tool("t1");
        failed.state = Some(StoredMessageState::Error);
        let mut stopped = tool("t2");
        stopped.reasoning_text = "status: stopped (user)".to_string();
        let runs = plan(&[&failed, &stopped], &[]);
        assert_eq!(runs[0].tail, ProcessRunTail::Failed);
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
        let runs = plan(&[&commentary, &a], &[]);
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].steps, runs[0].tools), (2, 1));
        assert_eq!(runs[0].first_id, "legacy-note");
    }

    #[test]
    fn same_first_id_in_two_runs_keeps_both_with_distinct_indices() {
        // 模型跨回合复用同一 `tool_call_id` 时两段 `first_id` 相同：不能因为 id 撞了就吞掉
        // 一段，`first_index` 必须各不相同（② 刀拿它做 DOM 节点键）。
        let (a, b) = (tool("tcid"), tool("tcid"));
        let runs = plan(&[&a, &b, &final_answer(), &a, &b], &[]);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].first_id, runs[1].first_id);
        assert_ne!(runs[0].first_index, runs[1].first_index);
        // 键必须也能区分这两段（裸 first_id 会撞，见 `expanded_key_on_first_run_*`）。
        assert_eq!(runs[0].key, fold_run_key("tcid", 0));
        assert_eq!(runs[1].key, fold_run_key("tcid", 1));
    }
}
