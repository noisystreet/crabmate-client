//! 非 wasm（host 测试 / SSR）：没有帧可等 —— 请求即执行。
//!
//! host 上真正被测的是纯决策 [`FrameLane`](super::FrameLane)；这里只保证同一份 API 能编译、
//! 且行为取「最小延迟」（立刻跑），好让调用点在 host 测试里也能跑到自己的逻辑。

use std::cell::RefCell;
use std::rc::Rc;

use super::FrameLane;

#[derive(Default)]
struct Inner {
    lane: RefCell<FrameLane>,
    task: RefCell<Option<Box<dyn FnOnce()>>>,
}

/// 合帧器的 host 版：同名 API，没有通道（`request` 立刻跑）。
///
/// `Clone`（经 `Rc`）与 wasm 侧一致：调用点要能把句柄放进 `StoredValue` 共享给收尾点。
#[derive(Clone, Default)]
pub(crate) struct FrameCoalescer {
    inner: Rc<Inner>,
}

impl FrameCoalescer {
    /// `lane` 只在 wasm 侧用于读数；host 忽略。
    pub(crate) fn new(_lane: &'static str) -> Self {
        Self::default()
    }

    /// wasm 侧的「隐藏期延后」在 host 上没有意义（没有可见性），同名 API 即可。
    pub(crate) fn new_deferring_hidden(_lane: &'static str) -> Self {
        Self::default()
    }

    pub(crate) fn request(&self, task: impl FnOnce() + 'static) {
        if self.inner.lane.borrow_mut().try_request().is_none() {
            return;
        }
        *self.inner.task.borrow_mut() = Some(Box::new(task));
        self.flush_now();
    }

    pub(crate) fn flush_now(&self) {
        if !self.inner.lane.borrow_mut().take_now() {
            return;
        }
        let task = self.inner.task.borrow_mut().take();
        if let Some(task) = task {
            task();
        }
    }

    /// host 上 `request` 就是立刻跑 ⇒ 没有「挂起」可补，也没有要武装的下一次请求。
    pub(crate) fn flush_now_or_arm(&self) {
        debug_assert!(!self.is_pending(), "host 侧 request 立即执行，不该有挂起");
    }

    /// host 侧恒 `false`（`request` 立即执行）。
    pub(crate) fn is_pending(&self) -> bool {
        false
    }
}
