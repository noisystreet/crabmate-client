//! 消息卡片的跨端「事实」：工具结局词表 + 过程段读数（Desktop / Web 与 TUI 共用）。
//!
//! 背景（见 `docs/design/client_shared_logic.md` 「消息卡片内容口径」一节）：两端此前各写
//! 一份卡片内容的判定 —— Desktop 的 `ToolRowOutcome`（5 态）与 TUI 的 `ToolState`（3 态）、
//! Desktop 的 `RunTail` 与 TUI 的 `run_tail`（5 档收尾词）。两边注释都写着「口径对齐 TUI」，
//! 靠人肉保持，已经出现可核对的漂移：Desktop 没有「已结束但服务端没给成败」这一档，TUI
//! 没有「用户停表 / 陈旧中断」这两档。
//!
//! 本模块只收**结构与判定**：措辞（`完成` / `done`）与符号（`✅` / `✓` / `⚠️` / `?`）
//! 留端 —— Web 有 `Locale` 体系，TUI 界面文案固定中文（同 `keymap` 的取舍：共享「意图 +
//! 结构」，措辞留端）。
//!
//! 本模块不触碰 IO、Tauri、`web-sys`、`reqwest`、`tokio`（`crabmate-client-api` 边界）。

/// 一次工具调用的结局（两端唯一口径）。
///
/// 收的是两端词表的**并集**：Desktop 的 `StoppedUser` / `InterruptedStale` 与 TUI 的
/// `Finished(None)` 都在这里有一档，各端再映射到自己的符号与可读文案。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolOutcome {
    /// 调用中（前缀带进度位，末行叠 spinner）。
    Running,
    /// 成功结束。
    Done,
    /// 失败：`state` 是错误、时间线 `ok=false`，或正文带失败信号（非 0 `(exit=N)`）。
    Failed,
    /// 用户停表（收口残留的 `status: stopped (user)`）。
    Stopped,
    /// 陈旧中断（`status: interrupted (stale)`）：流收口 / 进程重启后再也接不上。
    Interrupted,
    /// 已结束，但服务端没给成败（TUI 的 `?`）。
    Unknown,
}

impl ToolOutcome {
    /// `TOOL_CALL_END.ok` → 结局（TUI 只拿得到这三态）。
    ///
    /// `None` 不能并进「成功」：那正是旧实现里 `tool_ok: Option<bool>` 同时表示「进行中」
    /// 与「已结束但没给成败」的坑 —— 结束的调用看起来还在跑。
    #[must_use]
    pub fn from_ok(ok: Option<bool>) -> Self {
        match ok {
            Some(true) => Self::Done,
            Some(false) => Self::Failed,
            None => Self::Unknown,
        }
    }

    #[must_use]
    pub fn is_running(self) -> bool {
        matches!(self, Self::Running)
    }

    /// 是否落在「失败视觉」这一档（Desktop 的 ⚠️ 把这三态并成一档）。
    ///
    /// `Unknown` **不在内**：它说的是「结果不明」，与「失败」不是一回事（TUI 用 `?` 单独
    /// 一档）。谁把 `Unknown` 并进来，就等于替服务端猜了一个成败。
    #[must_use]
    pub fn is_failure_like(self) -> bool {
        matches!(self, Self::Failed | Self::Stopped | Self::Interrupted)
    }
}

/// 过程段摘要的**读数形状**（措辞各端翻）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessRunShape {
    /// 段内全是思考：`N 段思考`。
    ThinkOnly,
    /// 段内全是工具：`N 个工具`。
    ToolOnly,
    /// 混合：`N 步 · M 个工具`。
    Mixed,
}

impl ProcessRunShape {
    /// 由读数判形状。
    ///
    /// 三种成分分开说：全是思考时讲「步」没意义，全是工具时「步」就是工具数，只有混合段
    /// 才两个都讲。
    #[must_use]
    pub fn of(steps: usize, tools: usize) -> Self {
        if tools == 0 {
            Self::ThinkOnly
        } else if tools == steps {
            Self::ToolOnly
        } else {
            Self::Mixed
        }
    }
}

/// 段收尾的**结构档**（措辞各端翻：完成 / 有失败 / 已中断 / 已取消 / 出错）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessRunTail {
    Done,
    /// 段内有工具判了失败。
    Failed,
    /// 段内工具停在 `Running` 而被中断，或段内有工具被停表 / 陈旧中断。
    Stopped,
    /// 整轮被用户取消。
    Cancelled,
    /// 段内没有工具、且整轮失败：纯思考段自己看不出成败。
    Errored,
}

/// 一段过程行的读数（不含措辞）：`12 步 · 12 个工具 · 完成` 里去掉收尾词的那部分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessRunSummary {
    pub steps: usize,
    pub tools: usize,
    pub tail: ProcessRunTail,
}

impl ProcessRunSummary {
    #[must_use]
    pub fn new(steps: usize, tools: usize, tail: ProcessRunTail) -> Self {
        Self { steps, tools, tail }
    }

    /// 读数形状（见 [`ProcessRunShape::of`]）。
    #[must_use]
    pub fn shape(&self) -> ProcessRunShape {
        ProcessRunShape::of(self.steps, self.tools)
    }
}

/// 过程段折叠的**门槛**：少于这么多条过程行就不折（两端同一阈值，#737 ②）。
///
/// 一条过程行折成一条摘要只是换个说法，还多出一次「这里折了什么」的困惑。
/// 两端各自实现折段（Desktop `domain/transcript_fold.rs`、TUI `tui_mode/state/fold/`），
/// 阈值只此一处 —— 改这里 = 同时改两端。
pub const MIN_PROCESS_RUN: usize = 2;

/// 判收尾所需的段内 / 整轮事实。
///
/// 两个端拿得到的事实不同（TUI 从 SSE 事件拿到「整轮取消 / 失败」；Desktop 从会话行拿到
/// 工具的 `state` 与中断锚点），所以事实分开填，判定共用一份。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SegmentFacts {
    /// 段内工具行数。
    pub tools: usize,
    /// 段内还有工具停在 `Running`（Desktop 折之前已确保段内没有 Loading 行，恒 `false`）。
    pub any_running: bool,
    /// 段内有工具判了失败。
    pub any_failed: bool,
    /// 段内有工具被停表 / 陈旧中断。
    pub any_stopped: bool,
    /// 整轮被用户取消 / 中断。
    pub turn_aborted: bool,
    /// 整轮失败（仅「段内没有工具」时用得上）。
    pub turn_failed: bool,
}

/// 段收尾的判定（**段内事实优先**，两端同一份规则）。
///
/// 一轮里可能有几段（模型的中途答案会把过程行断开），而取消只打断最后那一段；把整轮的
/// 取消贴到每一段上，「工具全 ✓、答案也给了」的段也会写着「已取消」。判据只看段内能不能
/// 自证：
///
/// - 还有工具停在 `Running` → 这一段确实没跑完，用整轮的结局词（取消 / 中断）；
/// - 有工具判了失败 → 有失败（失败优先于中断，同 `ToolOutcome` 的判定顺序）；
/// - 有工具被停表 / 陈旧中断 → 已中断；
/// - 纯思考段自己看不出成败 → 只能听整轮的（取消 / 出错 / 完成）；
/// - 工具都结束了 → 完成，无论整轮后来是因为什么结束的。
#[must_use]
pub fn process_run_tail(f: &SegmentFacts) -> ProcessRunTail {
    if f.any_running {
        return if f.turn_aborted {
            ProcessRunTail::Cancelled
        } else {
            ProcessRunTail::Stopped
        };
    }
    if f.any_failed {
        return ProcessRunTail::Failed;
    }
    if f.any_stopped {
        return ProcessRunTail::Stopped;
    }
    if f.tools == 0 {
        return if f.turn_aborted {
            ProcessRunTail::Cancelled
        } else if f.turn_failed {
            ProcessRunTail::Errored
        } else {
            ProcessRunTail::Done
        };
    }
    ProcessRunTail::Done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ok_tri_state_maps_one_to_one() {
        assert_eq!(ToolOutcome::from_ok(Some(true)), ToolOutcome::Done);
        assert_eq!(ToolOutcome::from_ok(Some(false)), ToolOutcome::Failed);
        // `None` 是「结果不明」，不是「成功」，也不是「还在跑」。
        assert_eq!(ToolOutcome::from_ok(None), ToolOutcome::Unknown);
    }

    #[test]
    fn failure_visual_tier_excludes_unknown_and_running() {
        for o in [
            ToolOutcome::Failed,
            ToolOutcome::Stopped,
            ToolOutcome::Interrupted,
        ] {
            assert!(o.is_failure_like(), "{o:?} 该落失败视觉档");
        }
        for o in [
            ToolOutcome::Running,
            ToolOutcome::Done,
            ToolOutcome::Unknown,
        ] {
            assert!(!o.is_failure_like(), "{o:?} 不该落失败视觉档");
        }
        assert!(ToolOutcome::Running.is_running());
        assert!(!ToolOutcome::Done.is_running());
    }

    #[test]
    fn shape_follows_the_three_readings() {
        assert_eq!(ProcessRunShape::of(2, 0), ProcessRunShape::ThinkOnly);
        assert_eq!(ProcessRunShape::of(2, 2), ProcessRunShape::ToolOnly);
        assert_eq!(ProcessRunShape::of(3, 1), ProcessRunShape::Mixed);
        let s = ProcessRunSummary::new(3, 1, ProcessRunTail::Failed);
        assert_eq!(s.shape(), ProcessRunShape::Mixed);
        assert_eq!(s.tail, ProcessRunTail::Failed);
    }

    #[test]
    fn running_tool_defers_to_the_turn_outcome() {
        let facts = SegmentFacts {
            tools: 2,
            any_running: true,
            ..Default::default()
        };
        assert_eq!(process_run_tail(&facts), ProcessRunTail::Stopped);
        let aborted = SegmentFacts {
            turn_aborted: true,
            ..facts
        };
        assert_eq!(process_run_tail(&aborted), ProcessRunTail::Cancelled);
    }

    #[test]
    fn failed_tool_wins_over_turn_outcome() {
        let facts = SegmentFacts {
            tools: 2,
            any_failed: true,
            turn_aborted: true,
            turn_failed: true,
            ..Default::default()
        };
        assert_eq!(process_run_tail(&facts), ProcessRunTail::Failed);
    }

    #[test]
    fn stopped_tool_says_stopped() {
        let facts = SegmentFacts {
            tools: 1,
            any_stopped: true,
            ..Default::default()
        };
        assert_eq!(process_run_tail(&facts), ProcessRunTail::Stopped);
    }

    #[test]
    fn think_only_segment_listens_to_the_turn() {
        let done = process_run_tail(&SegmentFacts::default());
        assert_eq!(done, ProcessRunTail::Done);
        let aborted = process_run_tail(&SegmentFacts {
            turn_aborted: true,
            ..Default::default()
        });
        assert_eq!(aborted, ProcessRunTail::Cancelled, "取消优先于出错");
        let errored = process_run_tail(&SegmentFacts {
            turn_failed: true,
            ..Default::default()
        });
        assert_eq!(errored, ProcessRunTail::Errored);
    }

    #[test]
    fn finished_tools_self_certify_done() {
        // 工具都结束了就是「完成」，整轮后来怎样与这一段无关。
        let facts = SegmentFacts {
            tools: 2,
            turn_aborted: true,
            turn_failed: true,
            ..Default::default()
        };
        assert_eq!(process_run_tail(&facts), ProcessRunTail::Done);
    }
}
