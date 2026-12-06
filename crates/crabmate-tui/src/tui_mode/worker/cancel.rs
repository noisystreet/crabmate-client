//! 非回合 job 的取消封装（从 `worker.rs` 拆出：那是本仓最长的文件之一，新增内容
//! 会直接顶破 `fn-nloc-ratchet` 的 920 行上限）。
//!
//! 这里只有 `select!` 与「被打断后补什么事件」两件事，`JobCancel` / `InterruptKey` /
//! `UiEvent` / `LaneTx` 仍归 `worker.rs`，本模块只借用。
//!
//! **被打断也必须有终局事件**：UI 侧的在途标记（`ws_root_pending` / `ws_loading` /
//! `history_pending` / 设置面板的「保存中」…）只由「这条 job 的结果事件」平账。曾经只有
//! 保存类 job 补了这一条（`SaveInterrupted`），其余十几条被取消时只发一行 `System`，于是
//! 「取消正好落在根目录刷新途中」把 `ws_root_pending` 永久置真：`r` 键与进入工作区视图的
//! 去重判断一起被挡住，侧栏永远停在「（未获取）/（加载中…）」，只能重启或再切一次工作区。
//! 现在 `key` 是**必填参数**，新增 job 不给 key 就编译不过（issue #348 那一类缺陷的收口
//! 方式从「记得写」变成「不写编译不过」）。

use std::future::Future;

use super::{InterruptKey, JobCancel, LaneTx, UiEvent};

/// 在 job 外面套一层取消：`select!` 上 [`JobCancel`]，被打断时发一行提示 + 一条终局事件。
///
/// 这是**唯一**给非回合 job 用的 `block_on` 出口 —— 所有 job 都不必自己写 `select!`，
/// 也就不会漏掉某个（漏一个就是 #348 那条「白等一个超时窗口」）。
///
/// 中断时那两条是 best-effort：lane 已 detach 时它们会被 `on_msg` 丢弃（按 `LaneId`
/// 找不到就丢），这正是想要的 —— 不再往已摘掉的 lane 里写东西。
pub(super) fn run_cancellable<F>(
    rt: &tokio::runtime::Runtime,
    cancel: &JobCancel,
    label: &str,
    key: InterruptKey,
    job: F,
    out: &LaneTx,
) where
    F: Future<Output = ()>,
{
    let rx = cancel.arm();
    let interrupted = rt.block_on(async {
        tokio::select! {
            () = job => false,
            _ = rx => true,
        }
    });
    cancel.disarm();
    if interrupted {
        let _ = out.send(UiEvent::System(format!("已中断：{label}")));
        let _ = out.send(UiEvent::Interrupted { key });
    }
}
