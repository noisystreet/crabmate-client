//! 主界面：单根 `App`（导航、对话、侧栏、状态栏、模态框与偏好接线）。
//!
//! 首启会话加载、`/user-data` / DOM 偏好同步、全局 `Escape` 等壳级副作用见 `app_shell_effects`。聊天主路径（滚动、查找、输入/流式）见 `chat` 子模块；Workspace / 变更集、`/status` 与任务等接线已部分迁至 **`wire_workspace_domain`**、**`status_tasks_wiring`**、**`chat::wire::chat_session_lifecycle`**（阶段 B）。

mod app_body;
mod app_bootstrap_phase;
pub(crate) mod app_shell_effects;
pub(crate) mod app_signals;
mod approval_modal;
mod changelist;
pub(crate) mod chat;
pub(crate) use chat::turn_lifecycle;
mod connection_feed;
mod connectivity_recovery;
mod context_usage_page;
pub(crate) mod focusable_menu;
mod git_badge;
mod github_embed_page;
mod github_wiring;
pub(crate) mod ide;
pub(crate) mod lane_actions;
mod lane_view;
pub(crate) mod session;
mod session_list_modal;
pub(crate) mod session_mode_defaults;
mod settings;
pub(crate) mod shell;
mod sidebar_nav;
mod tauri_window_controls;
mod web_api_bearer_recovery;
mod wire_workspace_domain;
pub(crate) mod workspace;

use std::rc::Rc;

use crate::i18n::{self, Locale};
use crate::icon::icon_chevron_right;
use app_body::app_body;
use ide::layout_switch::IdeLayoutToggleSignals;
use lane_view::LaneSlots;
use shell::ctx::AppShellCtx;
use shell::hotkeys::wire_global_hotkeys;
use shell::init::init_app_shell;

use leptos::prelude::*;
use wasm_bindgen::JsCast;

/// 根容器类名：随侧栏折叠 / 贴边变化（集中计算，减少 App 内 reactive 闭包数）。
///
/// 编辑器不再挂在根容器上：它只替换聊天列主区（与 TUI `/editor` 同一位置口径），
/// 侧栏与右列照旧，所以没有 `app-root--ide-layout` 这一档，也没有「切换视图时抑制
/// 侧栏宽度过渡」的 `sidebar-rail-snap` 了。
fn app_root_class_name(collapsed: bool) -> String {
    let mut c = String::from("app-root app-shell-ds");
    if collapsed {
        c.push_str(" sidebar-rail-collapsed");
    }
    c
}

/// 主区是否被全屏页遮挡：设置 / IDE 设置 / 上下文用量三页任一打开即隐藏（集中计算，减少 App 内 reactive 闭包数）。
fn shell_main_hidden(
    settings_page: RwSignal<bool>,
    ide_settings_page: RwSignal<bool>,
    context_usage_page: RwSignal<bool>,
) -> bool {
    settings_page.get() || ide_settings_page.get() || context_usage_page.get()
}

#[component]
fn SidebarRailRevealBtn(
    sidebar_rail_collapsed: RwSignal<bool>,
    locale: RwSignal<Locale>,
) -> impl IntoView {
    view! {
        <Show when=move || sidebar_rail_collapsed.get()>
            <button
                type="button"
                class="btn btn-secondary sidebar-rail-reveal-btn"
                prop:aria-label=move || i18n::nav_sidebar_expand_aria(locale.get())
                on:click=move |_| sidebar_rail_collapsed.set(false)
            >
                {icon_chevron_right("")}
            </button>
        </Show>
    }
}

#[component]
pub fn App() -> impl IntoView {
    let app_ctx = init_app_shell();
    // #561 S1b-3：`App` 只做「取当前前台那条 lane 的运行时 → 交给视图主体」。视图与
    // `provide_context` 都在 `app_body` 里，所以 `mount_to` 挂第二条 lane 时 owner 就是新子树
    // 的，ctx 不会串到第一条（§5.2「已知风险」）。
    //
    // #561 S2/S3：`App` **长期持有** `app_ctx`（事件回调靠它建新 lane），并持有 lane 的挂载
    // 容器。容器里一条 lane 一个 `.lane-slot`；切换只换 class，不重建子树（`lane_view.rs`）。
    let lanes_host = NodeRef::<leptos::html::Div>::new();
    let lane0_slot = NodeRef::<leptos::html::Div>::new();
    let slots = LaneSlots::new();
    {
        let slots = slots.clone();
        let active = app_ctx.lanes.active_signal();
        // 前台下标一变就重挂 class。`lane0_slot.get()` 是响应式读：lane 0 的 slot 挂上之后
        // 这条 Effect 会再跑一次，把它登记进 `slots`。
        //
        // 用 `set_slot_if_absent` 而不是 `set_slot`：lane 0 可能已被「断开连接」摘掉 ——
        // 那时它的 slot 已从 `slots` 移除、后面几条前移，而这个 NodeRef 仍是 `Some`；
        // 无条件写回 0 会把**活着的那条**顶出 vec → `apply_active` 管不到它 → 两条 lane
        // 同时可见（e2e `mock-lane-switch` 的「断开第 0 条后再新建一条并切换」在守这条）。
        Effect::new(move |_| {
            if let Some(el) = lane0_slot.get() {
                slots.set_slot_if_absent(0, el.unchecked_into());
            }
            slots.apply_active(active.get());
        });
    }
    let rt = app_ctx.current_runtime();
    // #561 S3b：左栏「本窗口 lane」列表的数据源 —— 每条 lane 的地址（空 = 同 Origin）与当前
    // 前台下标。两个都是 `RwSignal`（`Copy` + `Send + Sync`），能进左栏的响应式闭包；
    // 点击切换走 `lane_actions::switch_to`（thread_local，零捕获）。
    {
        let lanes = app_ctx.lanes.clone();
        lane_actions::register_rail(
            app_ctx.lanes.rail_rows(),
            app_ctx.lanes.active_signal(),
            app_ctx.lanes.busy_now(),
            Rc::new(move |index: usize| {
                lanes.set_active(index);
            }),
        );
    }
    // 断开一条 lane（左栏 lane 行右键 → 「断开连接」）。收口在 `LaneSet::detach_lane`
    // （中止在途 → 摘容器 → 指针修位 → 卸载句柄 → 状态栏那句提示）；这里只补这一层
    // 独有的两件 DOM 事：把那条 lane 的 slot 摘掉、把 `lane-slot--active` 重新挂对。
    {
        let lanes = app_ctx.lanes.clone();
        let slots_for_detach = slots.clone();
        lane_actions::register_detach_lane(Rc::new(move |index: usize| {
            let outcome = lanes.detach_lane(index);
            if matches!(
                outcome,
                crate::app::app_signals::LaneDetachOutcome::Detached { .. }
            ) {
                slots_for_detach.remove_slot(index);
                // `slots` 已经移位，而 `lane-slot--active` 还按旧下标挂着 —— 重挂一次。
                // （`active` 的 Effect 也会跑，但它在 `remove_slot` 之前可能已经跑过了。）
                slots_for_detach.apply_active(lanes.active_signal().get_untracked());
            }
        }));
    }
    // 左栏行尾「在途耗时」的窗口级心跳（#577）：**只在这里起一次**。放进 lane 接线里会变成
    // 每条 lane 一个定时器（8 条 = 每秒醒 8 次），而它们读的是同一个刻度。
    app_shell_effects::wire_lane_busy_clock(app_ctx.lanes.rail_rows(), app_ctx.lanes.busy_now());
    // 原生右键菜单兜底也是**窗口级**的：只装一个 `contextmenu` 监听（放进 `app_body` 会变成
    // 每条 lane 一份）。没挂自建菜单的区域压掉 WebKitGTK 的「后退 / 前进 / 停止 / 重新加载」，
    // 文本输入类元素放行（copy / paste）。
    app_shell_effects::wire_suppress_native_context_menu();
    register_new_lane_action(&app_ctx, lanes_host, slots.clone());
    // 热键是**窗口级**的：只在这里注册一次（`shell::hotkeys` 内部只装一个 `keydown` 监听）。
    // 放进 `app_body` 会让每条 lane 各注册一份全局监听 —— 第二条 lane 建出来后，一次按键
    // 就 toggle 两次。
    wire_global_hotkeys(
        app_ctx.lanes.clone(),
        IdeLayoutToggleSignals::from_app_signals(&rt.signals),
    );

    view! {
        <div class="lane-layer" node_ref=lanes_host>
            <div class="lane-slot lane-slot--active" data-lane="0" node_ref=lane0_slot>
                {app_body(rt)}
            </div>
        </div>
    }
    .into_any()
}

/// 把「新建一条 lane」注册进窗口级动作表（#561 S2）。
///
/// 闭包由**事件回调**触发，那时没有「这条 lane 的 owner」；所以真正的构造（含
/// `run_shell_wiring_in_order` 里那约 29 个 `Effect::new`）放进 `mount_to` 的闭包里跑 ——
/// 这是唯一会给新子树建 owner 的地方，也是 `provide_context` 能按 lane 生效的原因。
///
/// # 新 lane 的 owner 必须挂在 **`App` 的 owner** 下（实测踩过）
///
/// `mount_to` 内部用 `Owner::new()`，而它的文档写明「新 owner **注册为当前 owner 的子节点**」。
/// 事件回调执行时的当前 owner 是**触发这次点击的那条 DOM 分支**（`For` / `Show` 的一支），
/// 它在本帧稍后完全可能被 cleanup —— 一旦被 cleanup，新 lane 的整棵子树（信号 + 全部接线
/// `Effect`）会作为它的子孙被连带 dispose。症状是：建出第二条 lane 的那一刻起成串
/// `Tried to access a reactive value that has already been disposed`，wasm32 上 panic 是 trap
/// （不是 unwind，`Drop` 全跳过），`js-sys` 任务的 `RefCell` 借用不还 → `spawn_local` 那条链
/// 一起死 → 之后**点什么都**没反应（切 lane、点「项目」菜单、点会话都不动）。
///
/// 所以这里先把 `App` 的 owner 抓下来，挂载时在它之下跑：既与页面同寿，又能照原样继承
/// `App` 那一层提供的 context（换成 `Owner::new_root` 会断掉这条链）。
///
/// 新 lane 先挂进一个**自己**的 `.lane-slot`（默认隐藏）。它建出来时不是前台，所以不抢
/// `lane-slot--active`；切过去由 `Effect` 把 class 挪过去。
fn register_new_lane_action(
    app_ctx: &AppShellCtx,
    layer: NodeRef<leptos::html::Div>,
    slots: LaneSlots,
) {
    let ctx = app_ctx.clone();
    // 此刻的当前 owner 就是 `App` 组件自己的 owner（由 `App` 的 body 调用过来）。
    let root_owner = Owner::current();
    lane_actions::register_new_lane(Rc::new(
        move |name: Option<String>, base: Option<String>| {
            // #561 决策「一台 serve 只占一条 lane」：目标基址已经有一条 lane 就**切过去**，
            // 不再建第二条。少了这道判重，设置页那颗「新建 lane」按钮连点两次会得到两条同
            // Origin 的 lane —— 两条打同一台 serve、会话桶与凭据槽位都一样，用户看到的是
            // 「切了没反应」，排查时很容易误判成作用域又串了（#569 那个症状）。
            //
            // 基址缺省（`None`）= 沿用当前基址，与 `add_lane` 侧的兜底口径一致。
            let target_base = base
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(crate::api::api_base_url, str::to_string);
            if let Some(index) = ctx.lanes.index_of_base(&target_base) {
                // index 来自同一份 `rail_rows` 快照，越界不可能。真越界说明容器与行不一致，
                // 那时新建一条只会让状态更歪 —— 所以两种情况都直接返回，但要在 debug 下叫出来。
                let switched = ctx.lanes.set_active(index);
                debug_assert!(switched, "命中 lane 下标应当可切换");
                return;
            }
            // 上限与 TUI 同源（`MAX_LANES = 8`，`Alt+1..8` 也只到 8）：满了就不再建 —— 每条 lane
            // 都带一整套接线与后台轮询，「点几次就堆几条」的代价没人想要。
            if ctx.lanes.is_full() {
                return;
            }
            let Some(layer_el) = layer.get() else {
                // 视图还没挂上。动作只可能由页面里的按钮触发，理论上到不了这里。
                return;
            };
            // 下标先取：`create_slot` 与 `add_lane` 必须落在同一个 index 上。
            let index = ctx.lanes.len();
            let Some(slot) = slots.create_slot(&layer_el.unchecked_into(), index) else {
                return;
            };
            let ctx = ctx.clone();
            // 挂载之后要把卸载句柄按 lane 下标存进容器（右键「断开连接」要靠它）——
            // 上面那句 `ctx.clone()` 会被 `mount` 闭包吃掉，所以先另留一份容器句柄。
            let lanes_for_disposer = ctx.lanes.clone();
            let mount = move || {
                leptos::mount::mount_to(slot, move || {
                    // 行数据由 `add_lane` 一并推进容器（名字 + 基址），左栏立刻能看到这一条。
                    let rt = ctx.add_lane(name.as_deref(), base.as_deref());
                    app_body(rt)
                })
            };
            // 在 `App` 的 owner 下挂载 —— 不是在「当前 owner（点击所在的 DOM 分支）」下。
            let handle = match root_owner.clone() {
                Some(owner) => owner.with(mount),
                None => mount(),
            };
            // 把 `mount_to` 的句柄存进 `LaneSet`：断开这条 lane 时 drop 它，那条 lane 的
            // 反应式系统（`Effect` / 信号）连 DOM 一起被清掉。
            // 句柄类型是 `UnmountHandle<N::State>`（`N` = `app_body` 的返回类型，不可命名），
            // 所以在这里擦成 `Box<dyn FnOnce()>`。
            lanes_for_disposer.set_disposer(index, Box::new(move || drop(handle)));
        },
    ));
}
