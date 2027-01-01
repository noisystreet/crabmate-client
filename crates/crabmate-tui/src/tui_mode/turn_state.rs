//! 回合生命周期在 TUI 的落点（#898）：`UiState.turn` + 「在跑吗」。
//!
//! 共享归约是 `crabmate_client_api::turn_lifecycle`（Web 侧
//! `frontend/src/app/chat/turn_lifecycle` 早已接上）。TUI 原先只有一个自置的布尔
//! `st.running`（`turn_send.rs` 置位 / `mod.rs` 的 `on_turn_done` 清位）：答得出「在跑吗」，
//! 答不出**是哪一轮** —— 上一轮的尾巴与新一轮的增量长得一模一样。
//!
//! 这里把它换成「状态 + 代际」：
//!
//! - **状态**：`UiState::turn`，[`UiState::running`] 直接问共享谓词
//!   `turn_lifecycle_coarse_busy`（与 Web 的 `stream_turn_busy` 同一个状态机）；
//! - **代际**：`attach_generation` 由 `dispatch_turn` 抬（[`UiState::begin_turn`]），随
//!   `TurnRequest` 发给 worker，出站事件再带着它回来；与当前代际不等的**上一轮**事件直接
//!   丢弃（`lane_route::on_turn_event` / `parked::apply_to_parked`），不靠时间戳。
//!
//! **「在跑吗」逐点等价**：`running()` 与旧的 `running: bool` 同真同假 —— 从
//! `dispatch_turn` 到 `on_turn_done` 之间恒为 `true`。流内事件只喂正文 / 工具起止
//! （`SseControl` 的子集），终局仍只有 `TurnDone` 一处，所以粗 busy 不会被提前拉低；
//! `cancel_sent` 仍是独立的一格（「已请求取消但还没收尾」是 TUI 自己的语义，共享层没有
//! 对应格）。
//!
//! **唯一的语义变化是代际丢弃**（本 issue 的目的）：上一轮的迟到事件不再落进新一轮的
//! transcript，也不再收掉新一轮的「在跑」—— 旧实现里那条 `TurnDone` 会把
//! `running` / `cancel_sent` 一起清掉。
//!
//! 被顶掉那一轮的**记账**不随之丢弃（#907，见 `turn_done`）：`dispatch_turn` 覆盖
//! `sent_turn` / `cancel_sent` / 用量诊断之前，把那一轮的那几格存成一份底稿
//! （[`SupersededTurn`]）；迟到的 `TurnDone` 按代际认领它，**只记账、不碰状态**。

use crabmate_client_api::turn_lifecycle::{
    StreamControlEvent, TurnLifecycleEvent, apply_turn_lifecycle, turn_lifecycle_coarse_busy,
};

use super::resume::TurnEcho;
use super::state::UiState;
use super::usage_diag::TurnUsageDiag;

/// 被新一轮顶掉、`TurnDone` 还没到的那一轮的**记账底稿**（#907）。
///
/// 新一轮的 `dispatch_turn` 会覆盖三格属于**上一轮**的东西 —— `sent_turn`（断点原文）、
/// `cancel_sent`、用量诊断状态。迟到的 `TurnDone` 只剩事件载荷，靠这份底稿才记得上那一轮
/// 自己的账；[`UiState::take_superseded_turn`] 按代际认领它，认不上就仍然丢弃。
#[derive(Debug)]
pub struct SupersededTurn {
    /// 那一轮自己的代际（`begin_turn` 抬过的那个）。
    generation: u64,
    /// 那一轮发出的原文：断点要能把同一轮原样重发。
    pub(super) echo: TurnEcho,
    /// 那一轮有没有按过取消（折叠的收尾词、排队消息的去向都读它）。
    pub(super) cancel_sent: bool,
    /// 那一轮的用量诊断状态（轮次序号 / 是否实测过）。
    pub(super) diag: TurnUsageDiag,
}

impl UiState {
    /// 起新一轮前，把**还没收到 `TurnDone`** 的那一轮留一份底稿（`dispatch_turn` 唯一调用）。
    ///
    /// 代际取的是**覆盖前**的 `attach_generation`，也就是那一轮的代际 —— `begin_turn`
    /// 随后会把它 +1。
    pub fn stash_superseded_turn(&mut self, echo: TurnEcho, cancel_sent: bool) {
        self.superseded_turn = Some(SupersededTurn {
            generation: self.attach_generation,
            echo,
            cancel_sent,
            diag: self.turn_usage_diag.clone(),
        });
    }

    /// 按代际认领底稿；`None` = 对不上（那一轮没有可记的事实了，仍然丢弃）。
    pub(super) fn take_superseded_turn(&mut self, generation: u64) -> Option<SupersededTurn> {
        if self.superseded_turn.as_ref()?.generation != generation {
            return None;
        }
        self.superseded_turn.take()
    }
}

impl UiState {
    /// 「这一轮还在跑吗」：共享的**粗 busy**（Attaching / Streaming / Draining）。
    ///
    /// 与 `cancel_sent` 正交：已经请求取消、worker 还没报 `TurnDone` 时仍为真 ——
    /// Ctrl+C 的「再按一次强退」、输入框门闩、`plan_level_write` 的换档守卫都读它
    /// （§4.19 的不变量：停止可点与换档被拒永远同真同假）。
    #[must_use]
    pub fn running(&self) -> bool {
        turn_lifecycle_coarse_busy(self.turn)
    }

    /// 开一轮新回合：代际 +1 并进入 `Attaching`。
    ///
    /// **唯一的抬代际处**（`turn_send::dispatch_turn` 调用）：从这一刻起，旧代际的迟到事件
    /// 一律被丢弃。
    pub fn begin_turn(&mut self) {
        self.attach_generation = self.attach_generation.wrapping_add(1);
        self.apply_turn(TurnLifecycleEvent::AttachPrepared {
            attach_generation: self.attach_generation,
        });
    }

    /// 本轮收尾（worker 报 `TurnDone` / 停泊槽被让位 / worker 已退出）：回到 `Idle`。
    ///
    /// 幂等：`Idle` 上再收一次是无操作（`generation_matches` 挡掉），所以「放弃停泊槽」之后
    /// 那一轮真正的 `TurnDone` 仍然能安全地走回来。
    pub fn release_turn(&mut self) {
        let attach_generation = self.attach_generation;
        self.apply_turn(TurnLifecycleEvent::ShellReleased { attach_generation });
    }

    /// 正文 / 思维链增量 → 共享 `SseControl::ModelTextDelta`（`Attaching → Streaming`，
    /// 子阶段 `ModelOutput`；粗 busy 不变）。
    ///
    /// **只喂这三种语义**（正文、工具声明、工具结果）：Web 还喂 `StreamDone` /
    /// `StreamError` / `StreamUserAbort` / `UserAbortRequested`，而 TUI 的终局只有
    /// `TurnDone` 一处（[`Self::release_turn`]）—— 多喂一个会把 `running()` 提前拉低，
    /// 那就是产品行为变化（issue #898 的非目标）。
    pub fn turn_stream_model_output(&mut self) {
        self.apply_turn(TurnLifecycleEvent::SseControl(
            StreamControlEvent::ModelTextDelta,
        ));
    }

    /// 工具声明（`ToolStart`）：`tool_depth += 1` → 工具子阶段（`tool_ui_busy`）。
    pub fn turn_stream_tool_declared(&mut self) {
        self.apply_turn(TurnLifecycleEvent::SseControl(
            StreamControlEvent::ToolCallDeclared,
        ));
    }

    /// 工具收尾（`ToolEnd`）：`tool_depth -= 1`，深度归零即回模型子阶段。
    pub fn turn_stream_tool_result(&mut self) {
        self.apply_turn(TurnLifecycleEvent::SseControl(
            StreamControlEvent::ToolResult,
        ));
    }

    fn apply_turn(&mut self, ev: TurnLifecycleEvent) {
        apply_turn_lifecycle(&mut self.turn, ev);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use crabmate_client_api::turn_lifecycle::{
        turn_lifecycle_model_ui_busy, turn_lifecycle_tool_ui_busy,
    };

    use super::UiState;
    use crate::tui_mode::lane_route::TurnSession;
    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};
    use crate::tui_mode::worker::UiEvent;

    /// 只搬不改：从 `begin_turn` 到 `release_turn` 之间 `running()` 恒真 —— 流内事件
    /// （正文 / 工具）只在 Attaching 与 Streaming 之间走，不会把粗 busy 拉低。
    #[test]
    fn running_spans_begin_to_release() {
        let mut st = UiState::default();
        assert!(!st.running(), "初始 Idle");
        st.begin_turn();
        assert!(st.running(), "刚发出就在跑");
        st.turn_stream_model_output();
        assert!(st.running(), "正文增量之后仍在跑");
        assert!(turn_lifecycle_model_ui_busy(st.turn));
        st.turn_stream_tool_declared();
        assert!(st.running(), "工具在跑也是在跑");
        assert!(
            turn_lifecycle_tool_ui_busy(st.turn),
            "工具子阶段由共享谓词答（状态栏将来要用同一份）"
        );
        st.turn_stream_tool_result();
        assert!(st.running());
        assert!(
            !turn_lifecycle_tool_ui_busy(st.turn),
            "工具收尾后回到模型子阶段"
        );
        st.release_turn();
        assert!(!st.running(), "`TurnDone` 之后才空闲");
    }

    /// 代际：每开一轮 +1，释放**不**收 —— 收尾事件要比对的基准仍是它那一轮的代际。
    #[test]
    fn begin_bumps_the_generation_and_release_keeps_it() {
        let mut st = UiState::default();
        assert_eq!(st.attach_generation, 0);
        st.begin_turn();
        assert_eq!(st.attach_generation, 1);
        st.release_turn();
        assert_eq!(st.attach_generation, 1);
        st.begin_turn();
        assert_eq!(st.attach_generation, 2);
    }

    fn lane() -> crate::tui_mode::LaneApp<'static> {
        let client = Box::leak(Box::new(test_client()));
        let prefs = Box::leak(Box::new(test_prefs()));
        let (job_tx, _job_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        test_app(client, prefs, rx, tx, job_tx)
    }

    /// 迟到的**上一轮**事件按代际丢弃：新一轮起来之后，旧代际的增量不能落进它的 transcript，
    /// 也不能把新一轮的「在跑」拉低（旧 `TurnDone` 会把新一轮的 `running` / `cancel_sent` 清掉）。
    #[test]
    fn a_stale_generation_is_dropped_and_cannot_end_the_new_turn() {
        let mut app = lane();
        app.st.begin_turn();
        app.st.release_turn();
        app.st.begin_turn();
        let stale = TurnSession::Of {
            session: None,
            attach_generation: 1,
        };
        let current = TurnSession::Of {
            session: None,
            attach_generation: 2,
        };

        let before = app.st.lines.len();
        app.on_turn_event(stale.clone(), UiEvent::Text("上一轮的尾巴".into()));
        assert_eq!(app.st.lines.len(), before, "旧代际的增量不能落进新一轮");
        app.on_turn_event(
            stale,
            UiEvent::TurnDone {
                outcome: Default::default(),
                error: None,
                interrupted: None,
            },
        );
        assert!(app.st.running(), "旧代际的收尾不能把新一轮拉低");

        app.on_turn_event(current, UiEvent::Text("这一轮".into()));
        assert!(app.st.lines.len() > before, "当前代际的增量照常落");
    }
}
