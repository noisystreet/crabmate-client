//! lane 出站事件的**路由**：来源 lane（[`LaneId`]）+ 归属会话（[`TurnSession`]）→ 谁处理。
//!
//! 为什么需要归属：回合跑着的时候用户可能切到别的会话，而 SSE 增量仍在到达。没有归属，
//! `LaneApp::on_msg` 只能写「当前会话的 transcript」——那正是把 A 的回答画进 B 的屏上。
//! Desktop 用的是同一套办法：`ChatStreamTransportLane::Bound { session_id }` 把流绑到会话、
//! `StreamTextOverlay { session_id, .. }` 把正文缓冲绑到会话，展示层按「承载该消息的会话 id」
//! 取而不是按当前 `active_id`。
//!
//! 三个部件：
//!
//! - [`TurnSession`]：一条出站事件归谁（非回合 / 某回合的某会话）。**不能**用
//!   `Option<String>` 表达 —— `None` 在「不是回合事件」与「回合但首轮未绑定会话」两边都合法，
//!   压成一个 `Option` 会让后者被当成全局事件写进别人的 transcript。
//! - [`LaneTx::with_session`]：回合的发送端派生一份贴了归属的，回合代码（`UiSink` /
//!   审批 gate / 收尾）一行都不用改就全部带上归属 —— 漏一处就是静默串台。
//! - [`split_turn`] + `TuiApp::on_lane_event`：在**一处**解包并路由，于是后台提示 /
//!   同 serve fan-out / 未读点这些既有判定看到的都是内层事件，不必知道包装层存在。
//!
//! 单独成模块的直接原因是行数门禁（`fn-nloc` 单文件 ≤ 920）：`worker.rs` 与 `tui_mode/mod.rs`
//! 在 `main` 上都已经正好 920 行，任何净增都会立刻转红。

use std::sync::mpsc::Sender;

use crate::serve::TermError;

use super::inbound::Inbound;
use super::state::LineKind;
use super::worker::{LaneId, UiEvent};
use super::{LaneApp, TuiApp};

/// 一条出站事件**归谁**：非回合事件，还是某一轮回合（带它归属的会话与回合代际）。
///
/// 与 Desktop 的 `Idle` / `Bound { session_id }` 两态同构 —— 那边也是靠两个变体而不是
/// 「`Option<session_id>`」来避免同一个歧义。
///
/// `attach_generation` 回答的是同一个问题的另一半：「**哪一轮**」。会话归属只能区分
/// 「写哪个 transcript」，区分不了「同一会话的前一轮与后一轮」—— 旧的 `TurnDone` 会把新
/// 一轮的 `running` / `cancel_sent` 清掉（#898）。代际由 `UiState::begin_turn` 抬、经
/// `TurnRequest` 交给 worker、再随事件回来，与 UI 侧不等的直接丢弃（不靠时间戳）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TurnSession {
    /// 非回合事件（会话刷新 / 工作区 / 历史分页 / ctl…）：写当前会话，不需要归属。
    Global,
    /// 某一轮回合；`session: None` = 发出时还没绑定会话（`/conv new` 之后的首轮）。
    Of {
        session: Option<String>,
        /// 发出这条事件的回合代际（`TurnRequest.attach_generation`）。
        attach_generation: u64,
    },
}

impl TurnSession {
    /// 由 `UiEvent::Turn` 的三个字段直接构造（`mod.rs` 那条漏拆路径只留一行调用）。
    pub(super) fn of(session: Option<String>, attach_generation: u64) -> Self {
        Self::Of {
            session,
            attach_generation,
        }
    }
}

/// 带来源 lane 的事件发送端：**lane 自己的出站事件一律经它发**。
///
/// 通道收 [`Inbound`]，`LaneTx` 是 [`Inbound::FromLane`] 的**唯一构造入口**：「忘记
/// 包一层来源」这个错误曾经只靠注释约定，漏一次就把 lane-2 的回合结束写进 lane-1 的
/// transcript —— 静默串台，不崩溃、不报错（issue #347）。外壳动作走 [`Inbound::Shell`]，
/// 那条路径不经过这里。
///
/// **这不是封装边界**：持有 `Sender<Inbound>` 的地方（`LaneApp::tx` / `LaneTemplate::tx`
/// / `spawn_worker` 的参数）仍能手写 `FromLane` 或把 lane 事件塞进 `Input`。类型消除的是
/// 旧形态（`Sender<UiEvent>` + 全凭约定打标签），不是所有绕过路径。
#[derive(Clone)]
pub(super) struct LaneTx {
    lane: LaneId,
    tx: Sender<Inbound>,
    /// [`TurnSession::Global`] = 非回合事件（刷新 / 工作区 / 历史分页…），按 lane 直接发；
    /// [`TurnSession::Of`] = 这条发送端属于某一轮回合，事件要包成 [`UiEvent::Turn`]。
    session: TurnSession,
}

impl LaneTx {
    pub(super) fn new(lane: LaneId, tx: Sender<Inbound>) -> Self {
        Self {
            lane,
            tx,
            session: TurnSession::Global,
        }
    }

    /// 派生一个「贴了回合归属」的发送端：之后经它发出的事件都带 `session` 与本轮代际。
    ///
    /// 回合代码（`run_turn_job` / `UiSink` / 审批 gate）因此不必逐条记得写归属 ——
    /// 与 `LaneTx` 存在的理由相同：漏一处就是静默串台，而静默串台比崩溃难查得多。
    pub(super) fn with_turn(&self, session: Option<String>, attach_generation: u64) -> Self {
        Self {
            lane: self.lane,
            tx: self.tx.clone(),
            session: TurnSession::Of {
                session,
                attach_generation,
            },
        }
    }

    /// 打上来源 lane 后发出；通道关闭即视为 UI 已退出。
    pub(super) fn send(&self, ev: UiEvent) -> Result<(), TermError> {
        let ev = match &self.session {
            // 已经包过的不再套第二层（`Turn` 只由这里产生，重复包装只会让解包漏一层）。
            TurnSession::Of {
                session,
                attach_generation,
            } if !matches!(&ev, UiEvent::Turn { .. }) => UiEvent::Turn {
                session: session.clone(),
                attach_generation: *attach_generation,
                ev: Box::new(ev),
            },
            _ => ev,
        };
        self.tx
            .send(Inbound::FromLane(self.lane, ev))
            .map_err(|_| TermError::Message("ui channel closed".into()))
    }
}

/// 拆掉 [`UiEvent::Turn`] 的包装：`(归属, 内层事件)`；非回合事件得到 [`TurnSession::Global`]。
pub(super) fn split_turn(ev: UiEvent) -> (TurnSession, UiEvent) {
    match ev {
        UiEvent::Turn {
            session,
            attach_generation,
            ev,
        } => (
            TurnSession::Of {
                session,
                attach_generation,
            },
            *ev,
        ),
        other => (TurnSession::Global, other),
    }
}

impl LaneApp<'_> {
    /// 回合类事件入口：`session` 是它**归属的会话**（外加回合代际）。
    ///
    /// - 归属等于当前会话、且代际相同（或非回合事件）→ 走既有分派；
    /// - 归属是**已停泊**的会话（用户切走的那条）→ 借位应用到它自己那份状态上，
    ///   于是后台回合的正文完整累积，切回来即见；
    /// - 其余（那条会话已不在内存里 / 代际是上一轮）→ 丢弃。写进当前会话就是串台，
    ///   而串台比丢一条增量难查得多（`mod.rs` 的 `FromLane` 分支写的是同一句）。
    pub(super) fn on_turn_event(&mut self, session: TurnSession, ev: UiEvent) {
        match session {
            TurnSession::Global => self.on_msg(ev),
            // 「归属相同」还要**这一条视图正在跑**、且**回合代际也相同**才算数。只比
            // `conversation_id` 会把「A 的首轮」（未绑定，`None`）和「`/conv new` 出来的
            // 空会话」（同样 `None`）当成同一条。同一条 lane 串行只跑一轮，所以「当前视图
            // 没在跑」时到达的回合事件一定是停泊会话的。
            //
            // 代际不等 = 上一轮的迟到事件（该会话被让位后又开了新一轮）：**丢弃**，
            // 不写进新一轮的 transcript，也不让它收掉新一轮的「在跑」。
            TurnSession::Of {
                session: id,
                attach_generation,
            } if id == self.st.conversation_id
                && self.st.running()
                && attach_generation == self.st.attach_generation =>
            {
                self.on_msg(ev);
            }
            // 其余都归停泊槽那条路：归属是别的会话 → 写它自己的槽（代际不等则丢）；
            // 归属是当前会话、但上一轮的（代际不符，或当前视图没在跑）→ 当前会话不在
            // `parked` 里，`apply_to_parked` 查不到槽就丢弃。
            TurnSession::Of {
                session: id,
                attach_generation,
            } => match ev {
                // 上一轮的 `TurnDone` 迟到（`id` 是当前会话、**代际不符**）：只记账（#907）。
                // 状态那一半一格都不能碰 —— 这一轮还在跑，松手就是「突然空闲」。
                //
                // 代际**相符**的不走这里：那是这一轮自己（当前没在跑 ⇒ 会话被让位后又回到它，
                // 属 §4.19 记的「仍按既有行为丢弃」）。`None` 键（未绑定会话）自带歧义，靠
                // 「同一时刻只有一条未绑定会话」的单槽不变量排除，与直派那条路同一个前提。
                UiEvent::TurnDone {
                    outcome,
                    error,
                    interrupted,
                } if id == self.st.conversation_id
                    && attach_generation != self.st.attach_generation =>
                {
                    self.settle_discarded_turn_done(attach_generation, outcome, error, interrupted);
                }
                ev => {
                    self.apply_to_parked(&id, attach_generation, ev);
                }
            },
        }
    }
}

impl TuiApp<'_> {
    /// 一条 lane 的出站事件：拆归属 → 三件全局动作 → 交给那条 lane。
    ///
    /// 三件全局动作的顺序是既有口径（issue #337 / #349 / 未读点），一起放在这里是因为
    /// 它们都要先看到**内层**事件；`mod.rs` 只留一行调用，省下的行数正好给归属逻辑用。
    ///
    /// 目标 lane 已关闭时丢弃：绝不把增量写进别的 transcript —— 串台比丢一条增量难查得多。
    pub(super) fn on_lane_event(&mut self, id: LaneId, ev: UiEvent) {
        let (session, ev) = split_turn(ev);
        // 后台 lane 弹审批先在本 lane 留一句提示：浮层只画当前 lane，不说一声就是最长
        // 600s 的静默停摆。提示归提示，事件仍要分派给**它自己**那条 lane。
        self.announce_background_approval(id, &ev);
        // 同一台 serve 的其它 lane 也要拿到这份事实：刷新已按 serve 去重，回包得复制过去，
        // 否则被跳过的那条会话列表就再也不更新。
        self.fanout_shared_refresh(id, &ev);
        // 后台 lane 说了话、用户还没看：点亮左栏那一行（切过去即熄）。
        self.mark_background_unread(id, &ev);
        // 停泊**会话**弹审批同理：浮层画在它自己的 `st` 上，屏幕上完全不可见。
        if matches!(&ev, UiEvent::Approval { .. })
            && let TurnSession::Of {
                session: parked, ..
            } = &session
        {
            self.announce_parked_approval(id, parked);
        }
        if let Some(lane) = self.lanes.iter_mut().find(|l| l.id == id) {
            lane.on_turn_event(session, ev);
        }
    }

    /// 停泊会话弹审批时，在当前会话留一条提示。
    ///
    /// 与 [`Self::announce_background_approval`]（跨 lane）同一条理由（issue #337）：浮层只画
    /// 当前 `st`，不说一声就是最长 `APPROVAL_WAIT`（600 s）的静默停摆，最后按拒绝收尾 ——
    /// 用户看到的只是「我刚切走的那条会话卡住了」。
    fn announce_parked_approval(&mut self, from: LaneId, parked: &Option<String>) {
        let Some(idx) = self.lanes.iter().position(|l| l.id == from) else {
            return;
        };
        // 归属就是当前会话时不需要提示：浮层本来就在眼前（`on_turn_event` 直派那条路）。
        if self.lanes[idx].st.conversation_id == *parked {
            return;
        }
        let label = self.lanes[idx].label.clone();
        self.lane_mut().st.push_line(
            LineKind::System,
            &format!("`{label}` 里另一条会话正在等待审批：切回那条会话处理（Ctrl+C 只停当前会话）"),
        );
    }
}
