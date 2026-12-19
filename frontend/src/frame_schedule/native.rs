//! 非 wasm（host 测试 / SSR）：没有帧可等 —— 请求即执行。
//!
//! host 上真正被测的是纯决策 [`FrameLane`](super::FrameLane)；这里只保证同一份 API 能编译、
//! 且行为取「最小延迟」（立刻跑），好让调用点在 host 测试里也能跑到自己的逻辑。

use std::cell::RefCell;

use super::FrameLane;

/// 合帧器的 host 版：同名 API，没有通道（`request` 立刻跑）。
#[derive(Default)]
pub(crate) struct FrameCoalescer {
    lane: RefCell<FrameLane>,
    task: RefCell<Option<Box<dyn FnOnce()>>>,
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
        if self.lane.borrow_mut().try_request().is_none() {
            return;
        }
        *self.task.borrow_mut() = Some(Box::new(task));
        self.flush_now();
    }

    pub(crate) fn flush_now(&self) {
        if !self.lane.borrow_mut().take_now() {
            return;
        }
        let task = self.task.borrow_mut().take();
        if let Some(task) = task {
            task();
        }
    }
}
