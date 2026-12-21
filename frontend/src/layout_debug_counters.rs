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
static ANSWER_CLAIM_IGNORED: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static ANSWER_CLAIM_MISSING_HANDOFF: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static HYDRATION_LAYOUT_MAPPED: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static HYDRATION_LAYOUT_FALLBACK: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FULL_REBUILD: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static PLAN_TUI_SYNC_CALLS: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FRAME_RUNS: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FRAME_COALESCED: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FRAME_STALE_SKIP: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FRAME_FLUSH_NOW: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FRAME_CHANNEL_RAF: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FRAME_CHANNEL_MACRO: AtomicU64 = AtomicU64::new(0);
#[cfg(debug_assertions)]
static FRAME_CHANNEL_DEFERRED: AtomicU64 = AtomicU64::new(0);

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

/// #801：渲染侧拿到 `AnswerClaim` 却**用不上**（`answer_hide` 判成 `Show` → fail-open 不藏）的次数。
///
/// 有它才分得清「同一段正文又画了两遍」到底是哪一种：`ignored` 在涨 = claim 记了但失效
/// （换会话 / 换了 live 行 / 接管方行没了或空了）；`ignored` 一直是 0 = 根本没记 claim。
/// 每帧**可能计两次**（全量渲染路径 + live patch 路径各调一次判定）。
#[inline]
pub(crate) fn note_answer_claim_ignored() {
    #[cfg(debug_assertions)]
    bump_claim(&ANSWER_CLAIM_IGNORED, "answer_claim_ignored");
}

/// #801：清 overlay 时 overlay 真有正文、却**指不出接管方**的次数。
///
/// 「正文被清掉、又没人接着画」正是 #796 那类丢正文的前置条件 —— 渲染侧只能 fail-open，
/// 所以这里必须留读数，否则下次还是只能靠肉眼看「为什么又画了两遍」。
#[inline]
pub(crate) fn note_answer_claim_missing_handoff() {
    #[cfg(debug_assertions)]
    bump_claim(
        &ANSWER_CLAIM_MISSING_HANDOFF,
        "answer_claim_missing_handoff",
    );
}

#[cfg(debug_assertions)]
#[inline]
fn bump_claim(counter: &AtomicU64, label: &str) {
    let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n.is_multiple_of(10) {
        log_debug(format!("[layout_debug] {label}={n}"));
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

/// 合帧调度（`frame_schedule`，#762）的三条读数：任务真跑了一次 / 一次请求并进了已排的
/// 那次 / 一条过期通道回调被丢弃。
///
/// 三条一起看才能区分「合帧生效」与「回调滞留 → 恢复后补跑风暴」：
/// 滞留的老实现里 `stale_skipped` 为 0、而恢复瞬间 `runs` 会一次性跳 N。
#[inline]
pub(crate) fn note_frame_run() {
    #[cfg(debug_assertions)]
    bump_frame(&FRAME_RUNS, "frame_runs");
}

/// 一次请求并进了已排的那次（合帧生效）。
#[inline]
pub(crate) fn note_frame_coalesced() {
    #[cfg(debug_assertions)]
    bump_frame(&FRAME_COALESCED, "frame_coalesced");
}

/// 一条过期通道回调被丢弃（代次不匹配 / 已消费）。
#[inline]
pub(crate) fn note_frame_stale_skip() {
    #[cfg(debug_assertions)]
    bump_frame(&FRAME_STALE_SKIP, "frame_stale_skip");
}

/// 收尾 barrier 真的把挂起的那一帧跑掉了（`flush_now` 消费了一次）。
#[inline]
pub(crate) fn note_frame_flush_now() {
    #[cfg(debug_assertions)]
    bump_frame(&FRAME_FLUSH_NOW, "frame_flush_now");
}

/// 一次请求选了哪条通道（rAF / `MessageChannel` 宏任务 / 隐藏期挂起）。
///
/// 没有它，「失焦 / 隐藏时确实换了通道」只能靠读代码 —— e2e 也断不了这条。
#[inline]
pub(crate) fn note_frame_channel(channel: crate::frame_schedule::FrameChannel) {
    #[cfg(debug_assertions)]
    {
        use crate::frame_schedule::FrameChannel;
        let (counter, label) = match channel {
            FrameChannel::Raf => (&FRAME_CHANNEL_RAF, "frame_channel_raf"),
            FrameChannel::MacroTask => (&FRAME_CHANNEL_MACRO, "frame_channel_macro"),
            FrameChannel::DeferredHidden => (&FRAME_CHANNEL_DEFERRED, "frame_channel_deferred"),
        };
        bump_frame(counter, label);
    }
    #[cfg(not(debug_assertions))]
    let _ = channel;
}

#[cfg(debug_assertions)]
#[inline]
fn bump_frame(counter: &AtomicU64, label: &str) {
    let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n.is_multiple_of(50) {
        log_debug(format!("[frame_debug] {label}={n}"));
    }
}

#[cfg(all(test, debug_assertions))]
#[must_use]
fn frame_snapshot() -> (u64, u64, u64, u64, u64, u64, u64) {
    (
        FRAME_RUNS.load(Ordering::Relaxed),
        FRAME_COALESCED.load(Ordering::Relaxed),
        FRAME_STALE_SKIP.load(Ordering::Relaxed),
        FRAME_FLUSH_NOW.load(Ordering::Relaxed),
        FRAME_CHANNEL_RAF.load(Ordering::Relaxed),
        FRAME_CHANNEL_MACRO.load(Ordering::Relaxed),
        FRAME_CHANNEL_DEFERRED.load(Ordering::Relaxed),
    )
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

#[cfg(all(test, debug_assertions))]
#[must_use]
fn answer_claim_snapshot() -> (u64, u64) {
    (
        ANSWER_CLAIM_IGNORED.load(Ordering::Relaxed),
        ANSWER_CLAIM_MISSING_HANDOFF.load(Ordering::Relaxed),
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

    #[test]
    fn frame_counters_increment_under_debug() {
        #[cfg(debug_assertions)]
        {
            use crate::frame_schedule::FrameChannel;
            let (r0, c0, s0, f0, raf0, macro0, def0) = frame_snapshot();
            note_frame_run();
            note_frame_coalesced();
            note_frame_stale_skip();
            note_frame_flush_now();
            note_frame_channel(FrameChannel::Raf);
            note_frame_channel(FrameChannel::MacroTask);
            note_frame_channel(FrameChannel::DeferredHidden);
            let (r1, c1, s1, f1, raf1, macro1, def1) = frame_snapshot();
            assert!(r1 > r0, "note_frame_run 必须涨");
            assert!(c1 > c0, "note_frame_coalesced 必须涨");
            assert!(s1 > s0, "note_frame_stale_skip 必须涨");
            assert!(f1 > f0, "note_frame_flush_now 必须涨");
            assert!(raf1 > raf0, "rAF 通道读数必须涨");
            assert!(macro1 > macro0, "宏任务通道读数必须涨");
            assert!(def1 > def0, "隐藏期挂起读数必须涨");
        }
        #[cfg(not(debug_assertions))]
        {
            use crate::frame_schedule::FrameChannel;
            note_frame_run();
            note_frame_coalesced();
            note_frame_stale_skip();
            note_frame_flush_now();
            note_frame_channel(FrameChannel::Raf);
        }
    }

    #[test]
    fn answer_claim_counters_increment_under_debug() {
        #[cfg(debug_assertions)]
        {
            let (i0, m0) = answer_claim_snapshot();
            note_answer_claim_ignored();
            note_answer_claim_missing_handoff();
            let (i1, m1) = answer_claim_snapshot();
            assert!(i1 > i0, "note_answer_claim_ignored 必须涨");
            assert!(m1 > m0, "note_answer_claim_missing_handoff 必须涨");
        }
        #[cfg(not(debug_assertions))]
        {
            note_answer_claim_ignored();
            note_answer_claim_missing_handoff();
        }
    }
}
