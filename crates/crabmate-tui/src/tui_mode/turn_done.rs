//! 一轮 `TurnDone` 的两半：**松开状态**与**记账**（#907）。
//!
//! 原先 `mod.rs::on_turn_done` 是一整块「收尾 + 记账」，于是 #898 引入代际丢弃之后只能
//! 整块不跑 —— 那一轮带回的会话 id / 标题 / 断点 / 用量 / 过程折叠跟着一起丢（§4.19 的
//! follow-up）。这里把它切成两半，**被代际丢弃的 `TurnDone` 只走记账那一半**：
//!
//! - **状态**（[`LaneApp::release_turn_state`]，只有正常收尾能动）：`running()` 落回空闲、
//!   `cancel_sent`、`cancel` 槽、`turn_started`、设置面板锁、`quit_pending` 的退出闸。
//! - **记账**（[`LaneApp::settle_turn`]，两条路都走）：断点、用量诊断、会话 id 与标题回填、
//!   出错系统行、会话列表刷新意图。
//! - **收口**（[`LaneApp::wrap_up_after_turn`]）：过程折叠 → 排队消息 → 澄清问卷浮层，
//!   顺序是既有口径；被顶掉那条路只在**当前没在跑**时才做（理由见
//!   [`LaneApp::settle_discarded_turn_done`]）。
//!
//! 单独成文件的第二个理由：`tui_mode/mod.rs` 贴着 920 行门禁（#898 之后只剩 5 行余量）。

use crate::serve::{ChatStreamOutcome, StreamResume};

use super::LaneApp;
use super::resume::TurnEcho;
use super::state::LineKind;
use super::usage_diag::TurnUsageDiag;

/// 一轮回合结束时**属于它自己那一轮**的事实。
///
/// 打包的原因是它有两个入口：正常收尾（[`LaneApp::on_turn_done`]）与**被代际丢弃**的
/// `TurnDone`（[`LaneApp::settle_discarded_turn_done`]）。后者到达时，这一轮的
/// `sent_turn` / `cancel_sent` / 用量诊断都已被新一轮覆盖，只能靠 `dispatch_turn` 留下的
/// 底稿（`turn_state::SupersededTurn`）补齐（#907）。
pub(super) struct TurnSettlement {
    pub outcome: ChatStreamOutcome,
    pub error: Option<String>,
    pub interrupted: Option<StreamResume>,
    /// 那一轮是不是用户取消的（折叠的收尾词、排队消息的去向都读它）。
    pub cancelled: bool,
    /// 那一轮发出的原文（断点要能把同一轮原样重发）。
    pub echo: Option<TurnEcho>,
    /// 那一轮的用量诊断状态（轮次序号 / 是否实测过）。
    pub diag: TurnUsageDiag,
    /// `true` = 这一轮已被新一轮顶掉（出错行要说清是哪一轮）。
    pub superseded: bool,
}

impl TurnSettlement {
    /// 这一轮算不算失败（出错 / 传输中断，与排队处置、折叠收尾词同一口径）。
    fn failed(&self) -> bool {
        self.error.is_some() || self.interrupted.is_some()
    }
}

impl LaneApp<'_> {
    /// worker 报 `TurnDone`：正常收尾 = 松开状态 + 记账 + 收口。
    pub(super) fn on_turn_done(
        &mut self,
        outcome: ChatStreamOutcome,
        error: Option<String>,
        interrupted: Option<StreamResume>,
    ) {
        // 排队处置取决于这一轮怎么结束：先记标志（`release_turn_state` 会清 `cancel_sent`）。
        let cancelled = self.st.cancel_sent;
        let settlement = TurnSettlement {
            outcome,
            error,
            interrupted,
            cancelled,
            echo: self.sent_turn.take(),
            diag: self.st.turn_usage_diag.clone(),
            superseded: false,
        };
        let failed = settlement.failed();
        self.release_turn_state();
        self.settle_turn(settlement);
        if self.quit_pending {
            self.exit = true;
            return;
        }
        self.wrap_up_after_turn(cancelled, failed);
    }

    /// 松开这一轮的状态：`running()` 落回空闲、取消标志与取消槽、起跑时刻、面板锁。
    ///
    /// **只有正常收尾能走这条**。被代际丢弃的那一轮若也松一次，屏幕上就是「突然空闲」——
    /// 那正是 #898 要挡掉的症状，也是 #907 让那边只记账的原因。
    fn release_turn_state(&mut self) {
        self.st.release_turn();
        self.st.cancel_sent = false;
        self.cancel = None;
        self.turn_started = None;
        // 只读的设置面板随回合结束自动解锁（保留面板，不需重开）。
        if let Some(panel) = self.panel.as_mut() {
            panel.unlock_after_turn();
        }
    }

    /// 记账：断点、用量诊断、会话 id 与标题回填、出错系统行、会话列表刷新意图。
    ///
    /// 不碰这一轮的生命周期，也不碰「回合结束后才该做的动作」（那三件在
    /// [`Self::wrap_up_after_turn`]）—— 于是被代际丢弃的那条路也能整段复用。
    fn settle_turn(&mut self, s: TurnSettlement) {
        // 断点：只有「serve 侧 job 可能仍在跑」才留（规则与 repl 同源，见 `resume`）。
        self.record_turn_outcome(&s.outcome, s.echo, s.interrupted);
        // 诊断（#472）：本轮有没有收到用量快照。必须在下面 `if let Some(cid)` **之前**取 ——
        // 那里会把 `outcome.conversation_id` move 走。每轮一条，供「状态行冻住」时对照。
        s.diag.record_turn_end(
            s.outcome.conversation_id.as_deref(),
            self.st.has_usage_snapshot(),
        );
        if let Some(cid) = s.outcome.conversation_id {
            // 收下 id；换了会话就顺带带新 id 重拉权限投影（理由见 `adopt_turn_conversation`）。
            self.adopt_turn_conversation(&cid);
            // `/conv new` 建的本地行还没有服务端 id：首轮结束就补上（左栏 `>` 与
            // `/conv use`、Web 端续聊都靠它）。
            self.bind_new_session(&cid);
            // 没有待认领的行时（典型：重启后没按 `/conv new` 直接发消息），
            // 按 cid 反查左栏行补标题；有认领行的路径已在 `start_turn` 起过名。
            self.retitle_by_conversation(&cid);
            // cid 一到，新会话的 `~` 基线就不再适用（`UiState::context_text` 只认「无 cid」）：
            // 这一轮若没带实测，补一次用量水合，否则状态行会从 `~12k` 掉回占位 `—`。
            self.hydrate_usage_if_unmeasured(&cid);
        }
        if let Some(msg) = s.error {
            // 被顶掉那一轮的出错行要写明归属：屏幕上这一轮还在流，只写「回合出错」会让人
            // 以为是它挂了（#907）。
            let text = if s.superseded {
                format!("回合出错（上一轮，已被顶掉）：{msg}")
            } else {
                format!("回合出错：{msg}")
            };
            self.st.push_line(LineKind::System, &text);
        }
        // 回合后会话列表可能变化（新会话绑定 id / 标题）。只置意图位，由外壳按窗口
        // 合并后统一发（issue #349）。
        self.session_refresh_pending = true;
    }

    /// 回合结束后的三件收口动作：过程折叠 → 排队消息 → 澄清问卷浮层。
    ///
    /// 顺序是既有口径：排队的那一句若立刻开新回合，过程行要接在摘要之后；问卷浮层排在
    /// 最后、且自己再看一次 `running()`（那一句会把 `running` 又拉起来，此时不该开浮层）。
    fn wrap_up_after_turn(&mut self, cancelled: bool, failed: bool) {
        self.st.fold_after_turn(cancelled, failed);
        self.flush_queued_after_turn(failed, cancelled);
        self.open_clarify_after_turn();
    }

    /// 被代际丢弃的 `TurnDone`：**只记账、不碰状态**（#907）。
    ///
    /// `generation` 是它自己那一轮的代际；认领依据是 `dispatch_turn` 留下的底稿
    /// （`UiState::take_superseded_turn`）。**底稿对不上就仍然丢弃** —— 那一轮已经没有可记
    /// 的事实（断点原文 / 取消标志 / 诊断状态都没了），硬写只会把别人的账记到当前这一轮上。
    ///
    /// 收口三件**只在当前没在跑时**做：这一轮还在跑的话，折叠会把**这一轮**的过程行按上一轮
    /// 的结局贴标签、排队消息会抢跑（`start_turn` 正是不许在跑态发的）。那些行都在同一个
    /// transcript 里，等这一轮自己的 `TurnDone` 收口时不丢。
    pub(super) fn settle_discarded_turn_done(
        &mut self,
        generation: u64,
        outcome: ChatStreamOutcome,
        error: Option<String>,
        interrupted: Option<StreamResume>,
    ) {
        let Some(superseded) = self.st.take_superseded_turn(generation) else {
            return;
        };
        let settlement = TurnSettlement {
            outcome,
            error,
            interrupted,
            // 取消标志 / 断点原文 / 诊断状态都读**那一轮自己**的底稿：新一轮的这三格已经被
            // `dispatch_turn` 复位或换掉了（#907）。
            cancelled: superseded.cancel_sent,
            echo: Some(superseded.echo),
            diag: superseded.diag,
            superseded: true,
        };
        let (cancelled, failed) = (settlement.cancelled, settlement.failed());
        self.settle_turn(settlement);
        if self.st.running() {
            return;
        }
        self.wrap_up_after_turn(cancelled, failed);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::LaneApp;
    use crate::serve::ChatStreamOutcome;
    use crate::tui_mode::lane_route::TurnSession;
    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};
    use crate::tui_mode::worker::{UiEvent, WorkerJob};

    /// 造一条 lane，并把 worker 的接收端交出去 —— `dispatch_turn` 发不出去时会走
    /// 「回合 worker 已退出」那条路（`running()` 立刻回落），所以接收端必须活到用例结束。
    fn lane() -> (LaneApp<'static>, mpsc::Receiver<WorkerJob>) {
        let client = Box::leak(Box::new(test_client()));
        let prefs = Box::leak(Box::new(test_prefs()));
        let (job_tx, job_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        (test_app(client, prefs, rx, tx, job_tx), job_rx)
    }

    /// 一轮的 `TurnDone`。`cancel_acknowledged: false` + `job_id` 有值 ⇒ 断点该留下（续传）。
    fn done(cid: &str, cancelled_by_user: bool) -> UiEvent {
        UiEvent::TurnDone {
            outcome: ChatStreamOutcome {
                conversation_id: Some(cid.to_string()),
                job_id: Some(7),
                cancelled_by_user,
                cancel_acknowledged: false,
                last_event_id: 41,
                saw_terminal: false,
            },
            error: None,
            interrupted: None,
        }
    }

    /// 起两轮：上一轮（被取消过）被这一轮顶掉 —— `dispatch_turn` 把它的底稿收下。
    ///
    /// 返回**被顶掉那一轮**的代际，以及 worker 接收端（见 [`lane`]）。
    fn superseded_lane() -> (LaneApp<'static>, mpsc::Receiver<WorkerJob>, u64) {
        let (mut app, jobs) = lane();
        app.st.conversation_id = Some("A".into());
        app.start_turn("上一轮");
        let stale = app.st.attach_generation;
        // 那一轮按过取消：底稿记的正是这一格（不在第二轮 dispatch 之后设，那时已经是
        // 新一轮的取消标志了）。
        app.st.cancel_sent = true;
        app.start_turn("这一轮");
        (app, jobs, stale)
    }

    /// 被顶掉那一轮的 `TurnDone`：记账照做（断点 / 会话刷新意图），但**不碰这一轮的状态** ——
    /// 屏幕上不会出现「突然空闲」（#907 的核心）。
    #[test]
    fn a_superseded_turn_done_settles_but_never_idles_the_live_turn() {
        let (mut app, _jobs, stale) = superseded_lane();
        let before = app.st.lines.len();

        app.on_turn_event(
            TurnSession::Of {
                session: Some("A".into()),
                attach_generation: stale,
            },
            done("A", true),
        );

        assert!(app.st.running(), "上一轮的收尾不能把这一轮拉低");
        assert!(
            app.session_refresh_pending,
            "会话 id / 标题仍要触发一次列表刷新"
        );
        let tail: Vec<String> = app.st.lines[before..]
            .iter()
            .map(|l| l.text().to_string())
            .collect();
        assert!(
            tail.iter().any(|t| t.contains("/resume")),
            "那一轮的断点要留下（cancel 未送达）：{tail:?}"
        );
    }

    /// 状态那半格一格都不许动：取消标志 / 取消槽 / 排队消息 / 退出闸。
    #[test]
    fn a_superseded_turn_done_leaves_every_live_bit_alone() {
        let (mut app, _jobs, stale) = superseded_lane();
        app.st.cancel_sent = true; // 这一轮也按过取消
        app.st.queued = Some("排队的一句".into());
        app.quit_pending = true; // 用户 `/quit` 了，要等这一轮自己的收尾

        app.on_turn_event(
            TurnSession::Of {
                session: Some("A".into()),
                attach_generation: stale,
            },
            done("A", true),
        );

        assert!(app.st.running(), "running 不动");
        assert!(app.st.cancel_sent, "这一轮的取消标志不能被上一轮清掉");
        assert!(app.cancel.is_some(), "取消槽还是这一轮的");
        assert_eq!(
            app.st.queued.as_deref(),
            Some("排队的一句"),
            "在跑时不许把排队消息发出去（会抢掉串行 worker）"
        );
        assert!(!app.exit, "退出闸要等这一轮自己的 `TurnDone`");
    }

    /// 底稿对不上（代际比底稿更旧 / 从未 dispatch 过）：**仍然丢弃**，一行都不写。
    #[test]
    fn a_stale_turn_done_without_a_draft_is_still_dropped() {
        let (mut app, _jobs) = lane();
        app.st.conversation_id = Some("A".into());
        app.start_turn("这一轮"); // 没有上一轮 ⇒ 没有底稿
        let before = app.st.lines.len();

        app.on_turn_event(
            TurnSession::Of {
                session: Some("A".into()),
                attach_generation: 42,
            },
            UiEvent::TurnDone {
                outcome: ChatStreamOutcome::default(),
                error: Some("boom".into()),
                interrupted: None,
            },
        );

        assert_eq!(
            app.st.lines.len(),
            before,
            "没有底稿就不写任何行（连「回合出错」都不写）"
        );
        assert!(app.st.running());
    }

    /// 这一轮已经自己收过尾（空闲）时，上一轮的 `TurnDone` 才迟到：收口三件照做 ——
    /// 排队消息按**那一轮**的结局处置（它被取消过 ⇒ 退回输入框，而不是当成正常完成发出去）。
    #[test]
    fn a_superseded_turn_done_wraps_up_once_nothing_is_running() {
        let (mut app, _jobs, stale) = superseded_lane();
        let current = app.st.attach_generation;
        app.on_turn_event(
            TurnSession::Of {
                session: Some("A".into()),
                attach_generation: current,
            },
            done("A", false),
        );
        assert!(!app.st.running(), "这一轮自己收过尾了");
        app.st.queued = Some("排队的一句".into());

        app.on_turn_event(
            TurnSession::Of {
                session: Some("A".into()),
                attach_generation: stale,
            },
            done("A", true),
        );

        assert_eq!(
            app.st.input_snapshot(),
            "排队的一句",
            "被取消那一轮的排队消息退回输入框"
        );
        assert!(app.st.queued.is_none(), "排队槽已清");
        assert!(!app.st.running(), "退回输入框不开新回合");
    }

    /// 代际**相同**、但当前没在跑（会话被让位后又回到它，那一轮此刻才收尾）：不是代际问题，
    /// 仍按既有行为丢弃（§4.19「仍按既有行为丢弃的一种」）。钉住它，免得把「这一轮自己」
    /// 当成「被顶掉的上一轮」记一次账 —— 那会把状态半格的坑换到另一边。
    #[test]
    fn a_same_generation_done_while_idle_is_still_dropped() {
        let (mut app, _jobs) = lane();
        app.st.conversation_id = Some("A".into());
        app.start_turn("这一轮");
        let generation = app.st.attach_generation;
        // 让位（`abandon_parked_turns` 做的事之一）：回合被松开，`TurnDone` 还没到。
        app.st.release_turn();
        let before = app.st.lines.len();

        app.on_turn_event(
            TurnSession::Of {
                session: Some("A".into()),
                attach_generation: generation,
            },
            done("A", false),
        );

        assert_eq!(
            app.st.lines.len(),
            before,
            "代际相同 ⇒ 不是「被顶掉的上一轮」，一行都不写"
        );
        assert!(!app.st.running(), "也没有把状态拉起来");
    }

    /// 停泊槽里的上一轮 `TurnDone`（槽的代际不符）同样只记账，而且写的是**它自己那条会话**的
    /// transcript —— 当前视图（另一条会话）一行都不该多出来。
    #[test]
    fn a_superseded_turn_done_settles_inside_its_own_parked_slot() {
        let (mut app, _jobs) = lane();
        app.st.conversation_id = Some("A".into());
        app.start_turn("A 的上一轮");
        let stale = app.st.attach_generation;
        app.start_turn("A 的这一轮"); // 代际 +1：上一轮成了被顶掉的那一轮
        app.park_current_session();
        app.st.conversation_id = Some("B".into());
        let view_before = app.st.lines.len();

        app.on_turn_event(
            TurnSession::Of {
                session: Some("A".into()),
                attach_generation: stale,
            },
            done("A", true),
        );

        assert_eq!(
            app.st.conversation_id.as_deref(),
            Some("B"),
            "当前视图还是 B"
        );
        assert_eq!(
            app.st.lines.len(),
            view_before,
            "B 的 transcript 不该多出 A 的记账行"
        );
        assert!(app.restore_parked_session(&Some("A".into())), "A 还在槽里");
        assert!(app.st.running(), "A 的那一轮还在跑");
        assert!(
            app.st.lines.iter().any(|l| l.text().contains("/resume")),
            "断点记在 A 自己的 transcript 上"
        );
    }
}
