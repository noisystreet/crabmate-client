//! 帧合帧调度（#762）：**唯一**一份「一帧至多一次 + 失焦自愈 + 可取消」的实现。
//!
//! 为什么要有它：把「一帧」和 `requestAnimationFrame` 绑死，等于把**活性**押在一个不保证
//! 活性的原语上 —— WebKitGTK 失焦 / 遮挡 / 隐藏时不派发 rAF，于是每个调用点各自补一个
//! 「哨兵 Timer」；哨兵在隐藏页被夹到 ~1 s，且与 rAF 互不知道对方还活着 ⇒ 两边都跑
//! （重复执行），还留下 N 个滞留的 rAF 回调（聚焦瞬间同一帧里全跑）。这套四件套原先被
//! 复制了两份（`app/chat/transcript/stream_dom_sync.rs` 与 `app/chat/scroll/follow.rs`），
//! 第三份还会再写错。
//!
//! 这里把「一帧」变成自有概念，通道只是实现细节 —— **按窗口状态选通道**，而不是靠计时器
//! 碰运气：
//!
//! | 状态 | 通道 | 理由 |
//! |------|------|------|
//! | focused + visible | `request_animation_frame_with_handle` | 保留「布局已更新」语义，最省 |
//! | 失焦但可见（桌面多窗口并排） | `MessageChannel` 宏任务 | 仍要 flush，只是换条路；**失焦 ≠ 不可见** |
//! | hidden / 最小化 | `MessageChannel` 宏任务 | 不受定时器 ~1 s 夹逼 |
//!
//! 定时器哨兵降级为最后一道保险（rAF 被遮挡却仍算「有焦点」之类拿不到状态的情况），
//! 与 rAF **互相取消**：谁先跑谁把另一条取消掉。
//!
//! # 不变量（host 单测钉住；改实现前先读）
//!
//! - **I1 单挂起**：一条 lane 同时至多一个待执行任务，重复请求并进已排的那次。
//! - **I2 不滞留**：执行 / 作废后，已排的 rAF 与定时器都被取消（`cancel()`），因此恢复时
//!   不会有一串 stale 回调在同帧里跑。
//! - **I3 活性**：任何 focus / visibility 组合下，请求后有限时间内都会执行一次。
//! - **I4 恢复不放大**：从失焦 / 隐藏恢复，至多补跑 1 次。
//! - **I5 幂等 + 请求等价**：任务必须**从最新状态全量重算**（不累积增量），且同一 lane 的
//!   各个请求必须**彼此等价**（不携带逐次变化的参数，例如快照 / 目标值）—— 合并时后到的
//!   闭包会被丢弃，带参数的请求要用「每条请求一个 lane」或改成读共享槽位；破了这条就丢更新。
//! - **I6 收尾可确定**：`flush_now()` 返回即「状态与 DOM 一致」，不把收尾帧留在队列里。
//!   收尾点用 [`FrameCoalescer::flush_now_or_arm`]：有挂起就跑，没有就**武装**下一次
//!   请求立刻跑 —— Leptos 的 `Effect` 是 `spawn_local` 的异步任务，收尾点写信号的
//!   那一刻它还没 `request`，只判「有挂起就 flush」会空转。
//!
//! 纯决策在 [`FrameLane`]（不碰平台 API ⇒ `cargo test --lib` 在 host 上就能测）；通道与
//! 句柄在 `web`（wasm）/ `native`（host 测试与 SSR）两个同名实现里。

/// 一次请求选了哪条通道（`layout_debug_counters::note_frame_channel` 的标签）。
///
/// 三条都是正常路径；`DeferredHidden` 是「隐藏期不画、挂起到 `visibilitychange`」。
/// 哨兵（`WATCHDOG_MS`）**不算**通道 —— 它总是与选中的通道同时排上，是最后一道保险。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameChannel {
    /// focused + visible：`request_animation_frame_with_handle`
    Raf,
    /// 失焦但可见（或读不到焦点）：`MessageChannel` 宏任务
    MacroTask,
    /// hidden / 最小化：本次不排任何通道，挂起等 `visibilitychange`
    DeferredHidden,
}

/// 一条 lane 的调度状态（纯数据）。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FrameLane {
    pending: bool,
    generation: u32,
}

impl FrameLane {
    /// 请求一次执行：**已挂起就返回 `None`**（I1：并进已排的那次）。
    ///
    /// 否则推进代次并返回本代号 —— 调用方拿它给各通道的回调编号：只有「自己这一代」的
    /// 回调才有资格消费（[`Self::take_if_current`]）。
    #[must_use]
    pub(crate) fn try_request(&mut self) -> Option<u32> {
        if self.pending {
            return None;
        }
        self.pending = true;
        self.generation = self.generation.wrapping_add(1);
        Some(self.generation)
    }

    /// 通道回调触发：只有「自己这一代」且仍挂起才消费（I2）。
    ///
    /// 消费即再推进代次 —— 于是同一代里排在另一条通道上的回调（哨兵 / 另一通道）自动作废。
    #[must_use]
    pub(crate) fn take_if_current(&mut self, generation: u32) -> bool {
        if !self.pending || self.generation != generation {
            return false;
        }
        self.consume();
        true
    }

    /// 是否还有挂起未跑的那一次（`__CM_FRAME_STATS__` 的 `pending` / 收尾 barrier 的判据）。
    #[must_use]
    pub(crate) fn is_pending(&self) -> bool {
        self.pending
    }

    /// `flush_now`（收尾 barrier）：不管哪条通道排的，立刻消费并让它们全部作废（I6）。
    #[must_use]
    pub(crate) fn take_now(&mut self) -> bool {
        if !self.pending {
            return false;
        }
        self.consume();
        true
    }

    fn consume(&mut self) {
        self.pending = false;
        self.generation = self.generation.wrapping_add(1);
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::FrameCoalescer;
#[cfg(target_arch = "wasm32")]
pub(crate) use web::FrameCoalescer;

#[cfg(test)]
mod tests {
    use super::FrameLane;

    #[test]
    fn i1_duplicate_requests_coalesce_into_one() {
        let mut lane = FrameLane::default();
        let first = lane.try_request();
        assert!(first.is_some(), "第一次请求要排上");
        assert_eq!(lane.try_request(), None, "挂起期间的请求应并进已排的那次");
        assert!(lane.take_if_current(first.unwrap()));
        assert!(lane.try_request().is_some(), "消费后可以再排");
    }

    #[test]
    fn i2_the_same_generation_consumes_only_once() {
        let mut lane = FrameLane::default();
        let generation = lane.try_request().expect("排上");
        // 哨兵先到、消费完并推进代次；随后同一代里排的 rAF 回调才到 → 不得再跑一次。
        assert!(lane.take_if_current(generation));
        assert!(!lane.take_if_current(generation), "同代只能消费一次");
    }

    #[test]
    fn i2_a_later_generation_cannot_be_consumed_by_an_older_callback() {
        let mut lane = FrameLane::default();
        let old = lane.try_request().expect("排上");
        assert!(lane.take_now(), "恢复事件把这一代先跑掉");
        let new = lane.try_request().expect("再排");
        assert_ne!(old, new);
        assert!(
            !lane.take_if_current(old),
            "上一代的回调不得消费新一代的挂起"
        );
        assert!(lane.take_if_current(new));
    }

    #[test]
    fn i6_flush_now_consumes_once_and_is_a_noop_when_idle() {
        let mut lane = FrameLane::default();
        assert!(!lane.take_now(), "没有挂起时 flush_now 必须是 no-op");
        assert!(lane.try_request().is_some());
        assert!(lane.take_now());
        assert!(!lane.take_now());
    }

    #[test]
    fn is_pending_tracks_the_single_slot() {
        let mut lane = FrameLane::default();
        assert!(!lane.is_pending(), "空 lane 不该报挂起");
        let generation = lane.try_request().expect("排上");
        assert!(lane.is_pending(), "排上后必须报挂起");
        assert!(lane.try_request().is_none(), "挂起期间的请求并进已排的那次");
        assert!(lane.take_if_current(generation));
        assert!(!lane.is_pending(), "消费后必须复位");
    }

    #[test]
    fn generation_wraps_without_confusing_neighbours() {
        let mut lane = FrameLane {
            pending: false,
            generation: u32::MAX,
        };
        let generation = lane.try_request().expect("排上");
        assert_eq!(generation, 0, "代次绕回 0 也不能与旧代混淆");
        assert!(
            !lane.take_if_current(u32::MAX),
            "绕回前的上一代不得消费这一代"
        );
        assert!(lane.take_if_current(generation));
    }
}
