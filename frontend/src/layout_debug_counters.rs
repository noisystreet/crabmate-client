//! 流式布局过渡债观测计数（**仅 `debug_assertions`**；release 为空操作）。
//!
//! 对应 `docs/Turn布局设计.md` §15 过渡债观测 / 所有权收口：
//! - `empty_shell_skip`：本应挂载但因空助手壳被跳过的次数（读路径过滤生效）
//! - `commentary_handoff`：**兼容路径**清空非空 `loading.text`（与定稿同文）的次数；
//!   主路径旁白不写 loading，overlay 收口**不**计入此项。
//! - `hydration_layout_projection`：本页水合按会话级 `layout` 映射成 v2 行键（成功 / 回落 legacy）
//!   的计数——没有它，「为什么这个会话还在整段重建」只能靠肉眼看（#545）。

#[cfg(debug_assertions)]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(debug_assertions)]
static EMPTY_SHELL_SKIP: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static COMMENTARY_HANDOFF: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static HYDRATION_LAYOUT_MAPPED: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static HYDRATION_LAYOUT_FALLBACK: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FULL_REBUILD: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static PLAN_TUI_SYNC_CALLS: AtomicU64 = AtomicU64::new(0);

#[cfg(all(debug_assertions, target_arch = "wasm32"))]
fn log_debug(msg: String) {
    web_sys::console::log_1(&msg.into());
}

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
fn log_debug(_msg: String) {}

/// 空助手壳被读路径跳过时调用（TUI 过滤）。
#[inline]
pub(crate) fn note_empty_shell_skip() {
    #[cfg(debug_assertions)]
    {
        let n = EMPTY_SHELL_SKIP.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || n.is_multiple_of(25) {
            log_debug(format!("[layout_debug] empty_shell_skip={n}"));
        }
    }
}

/// I14 **兼容**：清空非空 `loading.text`（与定稿同文）时调用；overlay-only 收口不计。
#[inline]
pub(crate) fn note_commentary_handoff() {
    #[cfg(debug_assertions)]
    {
        let n = COMMENTARY_HANDOFF.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || n.is_multiple_of(10) {
            log_debug(format!("[layout_debug] commentary_handoff={n}"));
        }
    }
}

/// 水合按会话级 `layout` 映射历史行：`mapped = true` 记为成功，`false` 记回落 legacy（#545）。
#[inline]
pub(crate) fn note_hydration_layout_projection(mapped: bool) {
    #[cfg(debug_assertions)]
    {
        let (counter, label) = if mapped {
            (&HYDRATION_LAYOUT_MAPPED, "hydration_layout_mapped")
        } else {
            (&HYDRATION_LAYOUT_FALLBACK, "hydration_layout_fallback")
        };
        let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || n.is_multiple_of(25) {
            log_debug(format!("[layout_debug] {label}={n}"));
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = mapped;
}

/// 整段重建 transcript 时调用（#741 观测）。`reason` = 触发的分支名：
/// `no_prev`（第一帧 / 换会话）或 `shape`（形状被拒：换会话 / 前插一页 / 过滤变化 / 顺序错乱）。
/// 注意 `reason` 不是全集：`apply_tui_sync_plan` 失败后的强制重建（`apply_or_rebuild_tui_mount`）
/// 也会落到这两条分支上，读数里看不出「apply 失败」这一种。
///
/// 以前没有这个读数，「为什么这个会话还在整段重建」只能靠肉眼看（#545 记过同一类缺口）。
#[inline]
pub(crate) fn note_full_rebuild(reason: &'static str) {
    #[cfg(debug_assertions)]
    {
        let n = FULL_REBUILD.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || n.is_multiple_of(25) {
            log_debug(format!("[layout_debug] full_rebuild[{reason}]={n}"));
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = reason;
}

/// 一次 `plan_tui_sync` 的耗时（毫秒）。读数每 25 帧打一次。
///
/// 整个函数只在 `debug_assertions` 下存在（调用点在同样 cfg 的计时块里）—— 不这样写的话
/// release 构建会报一条 `never used`。
#[cfg(debug_assertions)]
#[inline]
pub(crate) fn note_plan_tui_sync_ms(elapsed_ms: f64) {
    let n = PLAN_TUI_SYNC_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n.is_multiple_of(25) {
        log_debug(format!(
            "[layout_debug] plan_tui_sync_ms={elapsed_ms:.2} (n={n})"
        ));
    }
}

#[cfg(all(test, debug_assertions))]
#[must_use]
fn snapshot() -> (u64, u64, u64, u64, u64, u64) {
    (
        EMPTY_SHELL_SKIP.load(Ordering::Relaxed),
        COMMENTARY_HANDOFF.load(Ordering::Relaxed),
        HYDRATION_LAYOUT_MAPPED.load(Ordering::Relaxed),
        HYDRATION_LAYOUT_FALLBACK.load(Ordering::Relaxed),
        FULL_REBUILD.load(Ordering::Relaxed),
        PLAN_TUI_SYNC_CALLS.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_increment_under_debug() {
        #[cfg(debug_assertions)]
        {
            let (a0, b0, c0, d0, e0, f0) = snapshot();
            note_empty_shell_skip();
            note_commentary_handoff();
            note_hydration_layout_projection(true);
            note_hydration_layout_projection(false);
            note_full_rebuild("shape");
            note_plan_tui_sync_ms(0.5);
            let (a1, b1, c1, d1, e1, f1) = snapshot();
            assert!(a1 > a0);
            assert!(b1 > b0);
            assert!(c1 > c0);
            assert!(d1 > d0);
            assert!(e1 > e0);
            assert!(f1 > f0);
        }
        #[cfg(not(debug_assertions))]
        {
            note_empty_shell_skip();
            note_commentary_handoff();
            note_hydration_layout_projection(true);
            note_full_rebuild("no_prev");
        }
    }
}
