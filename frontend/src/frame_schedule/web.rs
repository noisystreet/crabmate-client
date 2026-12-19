//! wasm 侧：把 [`FrameLane`](super::FrameLane) 的决策接到真实通道上
//! （rAF / `MessageChannel` / 哨兵），并持有**可取消**的句柄。
//!
//! 通道怎么选、为什么这么选见模块文档；这里只做接线。

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use gloo_timers::callback::Timeout;
use leptos_dom::helpers::{AnimationFrameRequestHandle, request_animation_frame_with_handle};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::{FrameChannel, FrameLane};
use crate::layout_debug_counters;

/// 哨兵（最后一道保险）：rAF 停摆、又没有换成别的通道时兜底。
///
/// 隐藏页上它会被夹到 ~1 s —— 所以正常路径**不靠它**：失焦 / 隐藏已经改走 `MessageChannel`
/// （见模块文档）。它只管「rAF 被遮挡却没失焦」这类读不到状态的情况。
const WATCHDOG_MS: u32 = 200;

type Task = Box<dyn FnOnce()>;

/// 每条 lane 的读数（仅 `debug_assertions` 用；e2e 经 `__CM_FRAME_STATS__` 读）。
#[derive(Default)]
struct Stats {
    runs: AtomicU64,
    coalesced: AtomicU64,
    stale_skipped: AtomicU64,
    /// 收尾 barrier 真的消费掉的挂起帧数（`flush_now` 跑了一次）。
    flush_now: AtomicU64,
    /// 请求选了哪条通道（哨兵不算：它总是与选中的通道同时排上）。
    channel_raf: AtomicU64,
    channel_macro: AtomicU64,
    channel_deferred: AtomicU64,
}

/// 两条通道的句柄：**都可取消**（`AnimationFrameRequestHandle::cancel` / `Timeout` 的 Drop）。
#[derive(Default)]
struct Handles {
    raf: Option<AnimationFrameRequestHandle>,
    watchdog: Option<Timeout>,
}

impl Handles {
    /// 取消本代已排的两条通道（I2：不留滞留回调）。`Timeout` 的 Drop 即 `clearTimeout`。
    fn cancel(&mut self) {
        if let Some(raf) = self.raf.take() {
            raf.cancel();
        }
        self.watchdog = None;
    }
}

struct Inner {
    lane: RefCell<FrameLane>,
    handles: RefCell<Handles>,
    /// 已排任务的闭包。合并期间只保留**先到**的那一份（任务幂等 ⇒ 等价，见 [`FrameCoalescer::request`]）。
    task: RefCell<Option<Task>>,
    /// 隐藏（最小化 / 切走）期间**不排任何通道**：等 `visibilitychange` 回来再画一次。
    defer_hidden: bool,
    /// 收尾 barrier 已武装（下一次 `request` 立刻跑）：见 [`FrameCoalescer::flush_now_or_arm`]。
    flush_on_next: Cell<bool>,
    stats: Stats,
}

/// 一条 lane 的合帧器：`request` 合并、`flush_now` 收尾、句柄可取消。
#[derive(Clone)]
pub(crate) struct FrameCoalescer {
    inner: Rc<Inner>,
}

impl FrameCoalescer {
    /// `lane` 只用于读数（`__CM_FRAME_STATS__` 的键）。
    pub(crate) fn new(lane: &'static str) -> Self {
        Self::with_options(lane, false)
    }

    /// 隐藏期延后：窗口不可见时**不画**（只挂起），回到可见的那一次 `flush_now()` 全量补上。
    ///
    /// 适合「重画成本高、且隐藏时用户看不见」的工作流（transcript DOM 同步）。仍然保证
    /// I3：`visibilitychange` 必然到来，来时把挂起补跑掉。
    pub(crate) fn new_deferring_hidden(lane: &'static str) -> Self {
        Self::with_options(lane, true)
    }

    fn with_options(lane: &'static str, defer_hidden: bool) -> Self {
        let inner = Rc::new(Inner {
            lane: RefCell::new(FrameLane::default()),
            handles: RefCell::default(),
            task: RefCell::new(None),
            defer_hidden,
            flush_on_next: Cell::new(false),
            stats: Stats::default(),
        });
        register_lane(lane, &inner);
        let me = Self { inner };
        me.subscribe_restore_flush();
        install_debug_stats();
        me
    }

    /// 请求一次执行；**已挂起就并进那次**（I1）。
    ///
    /// 两条前提（I5，破了就丢更新）：
    /// - **幂等**：`task` 从最新状态全量重算，不累积增量；
    /// - **请求彼此等价**：合并时后到的闭包被丢弃，已排的那次执行时看到的是同样的最新状态。
    ///   所以同一 lane 的请求**不得携带逐次变化的参数**（快照 / 目标值 / 消息 id）—— 要带就
    ///   每条请求一个 lane，或把参数放进共享槽位由 `task` 自己重读。
    pub(crate) fn request(&self, task: impl FnOnce() + 'static) {
        let Some(generation) = self.inner.lane.borrow_mut().try_request() else {
            self.inner.stats.coalesced.fetch_add(1, Ordering::Relaxed);
            layout_debug_counters::note_frame_coalesced();
            return;
        };
        *self.inner.task.borrow_mut() = Some(Box::new(task));
        if self.inner.defer_hidden && document_hidden() {
            // 隐藏期不画：挂起留到 `visibilitychange`（订阅里 `flush_now()`）。不再排 rAF ——
            // 那只会留下一个永远不会（或很晚才）跑的回调。
            self.note_channel(FrameChannel::DeferredHidden);
            return;
        }
        if self.inner.flush_on_next.take() {
            // 收尾 barrier 已武装：这一次**不经通道**，立刻跑（I6）。
            self.flush_now();
            return;
        }
        if focused_and_visible() {
            self.note_channel(FrameChannel::Raf);
            self.arm_raf(generation);
        } else {
            self.note_channel(FrameChannel::MacroTask);
            self.arm_macro_task(generation);
        }
        self.arm_watchdog(generation);
    }

    /// 收尾 barrier：有挂起就立刻执行，并作废已排的通道（I6）。
    pub(crate) fn flush_now(&self) {
        if self.inner.lane.borrow_mut().take_now() {
            self.inner.stats.flush_now.fetch_add(1, Ordering::Relaxed);
            layout_debug_counters::note_frame_flush_now();
            self.run();
        }
    }

    /// 收尾 barrier 的**武装**入口（收尾点调它，不是 `flush_now`）：有挂起立刻跑；没有挂起
    /// 就武装「下一次 `request` 立刻跑」。
    ///
    /// 为什么还要武装：Leptos 的 `Effect` 是 `spawn_local` 的异步任务 —— 收尾点写信号的
    /// 那一刻，transcript 的同步 Effect **还没** `request`（它在下一个微任务里跑），
    /// 只判「有挂起就 flush」在这一刻多半空转，收尾帧照样留在通道里。
    pub(crate) fn flush_now_or_arm(&self) {
        if self.inner.defer_hidden && document_hidden() {
            // 隐藏期**不画**（与 `request` 同一条约定）：挂起留着，`visibilitychange` 回来
            // 那一次 `flush_now` 补上。收尾 barrier 不能破这条 —— 否则隐藏期每回合白画一次。
            return;
        }
        if self.is_pending() {
            self.flush_now();
            return;
        }
        self.inner.flush_on_next.set(true);
    }

    /// 是否还有挂起未跑的那一次（e2e 用 `__CM_FRAME_STATS__` 的 `pending` 断言收尾不留帧）。
    pub(crate) fn is_pending(&self) -> bool {
        self.inner.lane.borrow().is_pending()
    }

    /// 记一次「这条请求选了哪条通道」。
    fn note_channel(&self, channel: FrameChannel) {
        let slot = match channel {
            FrameChannel::Raf => &self.inner.stats.channel_raf,
            FrameChannel::MacroTask => &self.inner.stats.channel_macro,
            FrameChannel::DeferredHidden => &self.inner.stats.channel_deferred,
        };
        slot.fetch_add(1, Ordering::Relaxed);
        layout_debug_counters::note_frame_channel(channel);
    }

    /// 恢复（聚焦 / 回到可见）→ 把挂起的那次补跑掉（I3 / I4：至多一次）。
    ///
    /// 监听器与页面同寿（同 `app_shell_effects::connection_report` 的 focus/blur），但**只持
    /// 弱引用**：lane 随调用点释放后它们自然退化成 no-op。持强 `Rc` 会把旧 lane（连同它捕获
    /// 的 task 闭包）钉死，并且旧 lane 还会继续响应 `focus` 去跑已 dispose 的 owner 的闭包
    /// —— 每次新建 lane 都多漏两个监听器。
    fn subscribe_restore_flush(&self) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let on_focus = restore_closure(Rc::downgrade(&self.inner));
        let _ = window.add_event_listener_with_callback("focus", on_focus.as_ref().unchecked_ref());
        on_focus.forget();
        let on_visible = restore_closure(Rc::downgrade(&self.inner));
        if let Some(document) = window.document() {
            let _ = document.add_event_listener_with_callback(
                "visibilitychange",
                on_visible.as_ref().unchecked_ref(),
            );
        }
        on_visible.forget();
    }

    /// 「一帧」通道：保留「布局已更新」语义（rAF 之后读 `scrollHeight` 才是新的）。
    fn arm_raf(&self, generation: u32) {
        let weak = Rc::downgrade(&self.inner);
        if let Ok(handle) = request_animation_frame_with_handle(move || fire(&weak, generation)) {
            self.inner.handles.borrow_mut().raf = Some(handle);
        }
        // 拿不到 rAF（宿主差异）→ 哨兵已排，不在这里丢活。
    }

    /// 失焦 / 隐藏通道：`MessageChannel` 宏任务 —— 不进定时器队列，**没有下限与后台夹逼**
    /// （同 `api/chat_stream/body_reader.rs` 让出主线程的手法）。
    fn arm_macro_task(&self, generation: u32) {
        let Ok(channel) = web_sys::MessageChannel::new() else {
            return; // 拿不到 MessageChannel ⇒ 只剩哨兵（已排）
        };
        let port1 = channel.port1();
        let port2 = channel.port2();
        let weak = Rc::downgrade(&self.inner);
        let cb = Closure::once_into_js(move || {
            // 消息送达后再释放 channel，避免端口被提前回收丢消息。
            drop(channel);
            fire(&weak, generation);
        });
        port1.set_onmessage(Some(cb.unchecked_ref()));
        let _ = port2.post_message(&JsValue::UNDEFINED);
    }

    /// 哨兵：最后一道保险。赋值即取消上一个（`Timeout` 的 Drop 调 `clearTimeout`）。
    fn arm_watchdog(&self, generation: u32) {
        let weak = Rc::downgrade(&self.inner);
        let timeout = Timeout::new(WATCHDOG_MS, move || fire(&weak, generation));
        self.inner.handles.borrow_mut().watchdog = Some(timeout);
    }

    /// 真正跑一次：先取消两条通道（I2），再取下闭包执行。
    fn run(&self) {
        self.inner.handles.borrow_mut().cancel();
        let task = self.inner.task.borrow_mut().take();
        if let Some(task) = task {
            self.inner.stats.runs.fetch_add(1, Ordering::Relaxed);
            layout_debug_counters::note_frame_run();
            task();
        }
    }
}

/// 恢复事件的监听闭包（`focus` / `visibilitychange`）：有挂起就把补跑掉（I4 至多一次）。
fn restore_closure(weak: Weak<Inner>) -> Closure<dyn FnMut()> {
    Closure::new(move || {
        // lane 已随调用点释放 ⇒ no-op（不持强引用，见 `subscribe_restore_flush`）。
        if let Some(inner) = weak.upgrade() {
            FrameCoalescer { inner }.flush_now();
        }
    })
}

/// 通道回调：只有「自己这一代」才消费（I2）；否则记账后走人。
fn fire(weak: &Weak<Inner>, generation: u32) {
    let Some(inner) = weak.upgrade() else {
        return;
    };
    // 先独立一句把 `lane` 的借用放掉：`run()` 里还要借 `handles` / `task`。
    let claimed = inner.lane.borrow_mut().take_if_current(generation);
    let coalescer = FrameCoalescer { inner };
    if claimed {
        coalescer.run();
    } else {
        coalescer
            .inner
            .stats
            .stale_skipped
            .fetch_add(1, Ordering::Relaxed);
        layout_debug_counters::note_frame_stale_skip();
    }
}

/// 能不能走 rAF 通道：要**聚焦且可见**。
///
/// 拿不到 document（非浏览器环境）按「不能」处理 —— 宁可多走一次宏任务，也别把合帧压在
/// 一个可能不派发的原语上；读不到焦点值时按前台处理（rAF 有哨兵兜底）。
fn focused_and_visible() -> bool {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return false;
    };
    if document.hidden() {
        return false;
    }
    document.has_focus().unwrap_or(true)
}

/// 窗口是否不可见（最小化 / 切走标签）。拿不到 document 按「可见」处理。
fn document_hidden() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .is_some_and(|document| document.hidden())
}

#[cfg(debug_assertions)]
thread_local! {
    /// 已创建的 lane（弱引用）：只给 `__CM_FRAME_STATS__` 读数用。
    static LANES: RefCell<Vec<(&'static str, Weak<Inner>)>> = const { RefCell::new(Vec::new()) };
}

fn register_lane(name: &'static str, inner: &Rc<Inner>) {
    #[cfg(debug_assertions)]
    LANES.with(|lanes| lanes.borrow_mut().push((name, Rc::downgrade(inner))));
    #[cfg(not(debug_assertions))]
    let _ = (name, inner);
}

#[cfg(debug_assertions)]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function cmInstallFrameStats(provider) {
  globalThis.__CM_FRAME_STATS__ = provider;
}
"#)]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_name = cmInstallFrameStats)]
    fn cm_install_frame_stats(provider: &JsValue);
}

/// 装一次读数入口：`__CM_FRAME_STATS__()` → `{ <lane>: {runs, coalesced, stale_skipped,
/// pending, flush_now, channel_raf, channel_macro, channel_deferred} }`。
///
/// e2e（`raf-stall-repro`）用它断言「停摆期间确实跑过」与「恢复后不再补跑」——
/// 没有它，I2 / I4 只能靠肉眼看。
#[cfg(debug_assertions)]
fn install_debug_stats() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let provider =
            Closure::wrap(Box::new(stats_object) as Box<dyn FnMut() -> JsValue>).into_js_value();
        cm_install_frame_stats(&provider);
    });
}

#[cfg(not(debug_assertions))]
fn install_debug_stats() {}

#[cfg(debug_assertions)]
fn stats_object() -> JsValue {
    let root = js_sys::Object::new();
    LANES.with(|lanes| {
        for (name, weak) in lanes.borrow().iter() {
            let Some(inner) = weak.upgrade() else {
                continue;
            };
            let entry = js_sys::Object::new();
            set_number(&entry, "runs", inner.stats.runs.load(Ordering::Relaxed));
            set_number(
                &entry,
                "coalesced",
                inner.stats.coalesced.load(Ordering::Relaxed),
            );
            set_number(
                &entry,
                "stale_skipped",
                inner.stats.stale_skipped.load(Ordering::Relaxed),
            );
            set_number(
                &entry,
                "pending",
                u64::from(inner.lane.borrow().is_pending()),
            );
            set_number(
                &entry,
                "flush_now",
                inner.stats.flush_now.load(Ordering::Relaxed),
            );
            set_number(
                &entry,
                "channel_raf",
                inner.stats.channel_raf.load(Ordering::Relaxed),
            );
            set_number(
                &entry,
                "channel_macro",
                inner.stats.channel_macro.load(Ordering::Relaxed),
            );
            set_number(
                &entry,
                "channel_deferred",
                inner.stats.channel_deferred.load(Ordering::Relaxed),
            );
            let _ = js_sys::Reflect::set(&root, &JsValue::from_str(name), &entry);
        }
    });
    root.into()
}

#[cfg(debug_assertions)]
fn set_number(obj: &js_sys::Object, key: &str, value: u64) {
    let _ = js_sys::Reflect::set(
        obj,
        &JsValue::from_str(key),
        &JsValue::from_f64(value as f64),
    );
}
