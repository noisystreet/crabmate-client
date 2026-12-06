//! 右列：拖拽分隔条、视图工具栏、工作区与任务侧栏。

pub(crate) mod toolbar;
pub(crate) mod workspace_scroll;

use crate::api::{TaskItem, TasksData};
use crate::app_prefs::SidePanelView;
use crate::i18n::{self, Locale};
use crate::sse_dispatch::ThinkingTraceInfo;
use leptos::prelude::*;
use std::sync::Arc;

use self::toolbar::{SideColumnResizeAndShellToolbar, SideColumnResizeToolbarSignals};
use self::workspace_scroll::WorkspaceSideCardScrollInner;
use crate::app::shell::ctx::SideColumnViewSignals;
use crate::app::shell::status::bar::side_status_stack_view;
use crate::app::workspace::context_menu::{
    WorkspaceContextMenuActions, WorkspaceOpenInEditorSignals,
};
use crate::app::workspace::panel::make_refresh_workspace_after_mutation;
use crate::app::workspace::panel_state::WorkspacePanelSignals;

#[component]
fn SideColumnTasksLoadedPane(
    locale: RwSignal<Locale>,
    tasks_err: RwSignal<Option<String>>,
    tasks_data: RwSignal<TasksData>,
    toggle_task: Arc<dyn Fn(String) + Send + Sync>,
) -> impl IntoView {
    view! {
        <div class="side-card-loaded">
            <Show when=move || tasks_err.get().is_some()>
                <div class="msg-error">{move || tasks_err.get().unwrap_or_default()}</div>
            </Show>
            <Show when=move || tasks_data.get().items.is_empty() && tasks_err.get().is_none()>
                <p class="tasks-list-empty" role="status">{move || i18n::tasks_empty(locale.get())}</p>
            </Show>
            <ul class=move || {
                if tasks_data.get().items.is_empty() {
                    "tasks-list"
                } else {
                    "tasks-list list-stagger"
                }
            }>
                {move || {
                    tasks_data
                        .get()
                        .items
                        .into_iter()
                        .enumerate()
                        .map(|(i, t): (usize, TaskItem)| {
                            let toggle_task = Arc::clone(&toggle_task);
                            let id = t.id.clone();
                            let done = t.done;
                            let stagger = i.to_string();
                            view! {
                                <li style=format!("--list-stagger: {stagger}")>
                                    <input
                                        type="checkbox"
                                        prop:checked=done
                                        on:change=move |_| toggle_task(id.clone())
                                    />
                                    <span>{t.title}</span>
                                </li>
                            }
                        })
                        .collect_view()
                }}
            </ul>
        </div>
    }
}
#[component]
fn SideColumnTasksCard(
    locale: RwSignal<Locale>,
    tasks_loading: RwSignal<bool>,
    tasks_err: RwSignal<Option<String>>,
    tasks_data: RwSignal<TasksData>,
    refresh_tasks: Arc<dyn Fn() + Send + Sync>,
    toggle_task: Arc<dyn Fn(String) + Send + Sync>,
) -> impl IntoView {
    view! {
        <div class="side-pane" style:flex="1" style:min-width="0">
            <div class="side-card">
                <div class="side-card-head">
                    <div class="side-head-main">
                        <div class="side-pane-title">{move || i18n::tasks_title(locale.get())}</div>
                        <span class="side-head-stat">{move || {
                            if tasks_loading.get() {
                                i18n::tasks_loading(locale.get()).to_string()
                            } else if tasks_err.get().is_some() {
                                i18n::tasks_error(locale.get()).to_string()
                            } else {
                                let items = tasks_data.get().items;
                                let total = items.len();
                                let done = items.iter().filter(|t| t.done).count();
                                i18n::tasks_done_ratio(locale.get(), done, total)
                            }
                        }}</span>
                    </div>
                    <button
                        type="button"
                        class="btn btn-secondary btn-sm side-head-action"
                        on:click={
                            let refresh_tasks = Arc::clone(&refresh_tasks);
                            move |_| refresh_tasks()
                        }
                    >
                        {move || i18n::tasks_refresh(locale.get())}
                    </button>
                </div>
                <div class="side-card-body">
                    <Show when=move || tasks_loading.get()>
                        <div class="skeleton-stack" aria-busy="true" prop:aria-label=move || i18n::tasks_loading_aria(locale.get())>
                            <ul class="tasks-list tasks-list-skeleton">
                                <li><span class="skeleton skeleton-task-check"></span><span class="skeleton skeleton-line skeleton-task-line"></span></li>
                                <li><span class="skeleton skeleton-task-check"></span><span class="skeleton skeleton-line skeleton-task-line"></span></li>
                                <li><span class="skeleton skeleton-task-check"></span><span class="skeleton skeleton-line skeleton-task-line"></span></li>
                                <li><span class="skeleton skeleton-task-check"></span><span class="skeleton skeleton-line skeleton-task-line"></span></li>
                            </ul>
                        </div>
                    </Show>
                    <Show when=move || !tasks_loading.get()>
                        <SideColumnTasksLoadedPane
                            locale=locale
                            tasks_err=tasks_err
                            tasks_data=tasks_data
                            toggle_task=toggle_task.clone()
                        />
                    </Show>
                </div>
            </div>
        </div>
    }
}

#[component]
fn SideColumnDebugConsoleCard(
    locale: RwSignal<Locale>,
    thinking_trace_log: RwSignal<Vec<ThinkingTraceInfo>>,
) -> impl IntoView {
    view! {
        <div class="side-pane" style:flex="1" style:min-width="0">
            <div
                class="side-card"
                role="region"
                prop:aria-label=move || i18n::debug_console_region_aria(locale.get())
            >
                <div class="side-card-head">
                    <div class="side-head-main">
                        <div class="side-pane-title">{move || i18n::side_debug_console_btn(locale.get())}</div>
                    </div>
                </div>
                <div class="side-card-body debug-console-body">
                    {move || {
                        let rows = thinking_trace_log.get();
                        if rows.is_empty() {
                            let hint = i18n::debug_console_empty_hint(locale.get());
                            view! { <p class="debug-console-empty">{hint}</p> }.into_any()
                        } else {
                            rows.into_iter()
                                .enumerate()
                                .map(|(i, e)| {
                                    let summary = {
                                        let mut s = format!(
                                            "{} {}",
                                            e.op,
                                            e.title.as_deref().unwrap_or("")
                                        );
                                        if let Some(ref nid) = e.node_id {
                                            s.push_str(" · ");
                                            s.push_str(nid);
                                        }
                                        if let Some(ref pid) = e.parent_id {
                                            s.push_str(" ← ");
                                            s.push_str(pid);
                                        }
                                        s
                                    };
                                    let chunk = e.chunk.clone().unwrap_or_default();
                                    let snap = e.context_snapshot.clone().unwrap_or_default();
                                    view! {
                                        <details class="debug-trace-item">
                                            <summary class="debug-trace-summary">{i + 1} " · " {summary}</summary>
                                            <div class="debug-trace-block">
                                                <div class="debug-trace-label">"chunk"</div>
                                                <pre class="debug-trace-pre">{chunk}</pre>
                                            </div>
                                            <div class="debug-trace-block">
                                                <div class="debug-trace-label">"context"</div>
                                                <pre class="debug-trace-pre">{snap}</pre>
                                            </div>
                                        </details>
                                    }
                                    .into_any()
                                })
                                .collect_view()
                                .into_any()
                        }
                    }}
                </div>
            </div>
        </div>
    }
}

/// 工作区文件行双击的落点：**在编辑器打开**，对齐 TUI 的「双击文件行 = 打开它」
/// （`crates/crabmate-tui/src/tui_mode/mouse.rs` 的 `apply_workspace_click`）。
///
/// 与 TUI 的差别只在门槛：TUI 要求文件视图已开着（它的视图占用聊天列），Desktop 的桥接自带
/// 「先切进编辑器布局」，所以聊天视图下双击也能直接打开。没有编辑器的布局（窄屏 / Android
/// 远端薄客户端）退回插入 `@` 引用 —— 那条路径本来就是为它们准备的，别让一次双击落空。
///
/// 抽成模块级函数而不是写在组件体里：`SideColumnWorkspaceCard` 的圈复杂度贴着门禁，体内多
/// 一个 `if` 就超。
fn workspace_double_click_handler(
    open_in_editor: WorkspaceOpenInEditorSignals,
    insert_workspace_file_ref: StoredValue<Arc<dyn Fn(String) + Send + Sync>>,
) -> StoredValue<Arc<dyn Fn(String) + Send + Sync>> {
    StoredValue::new(Arc::new(move |rel: String| {
        if !crate::app::workspace::context_menu::open_file_in_editor(open_in_editor, rel.clone()) {
            (insert_workspace_file_ref.get_value())(rel);
        }
    }) as Arc<dyn Fn(String) + Send + Sync>)
}

#[component]
fn SideColumnWorkspaceCard(
    locale: RwSignal<Locale>,
    ws: WorkspacePanelSignals,
    refresh_workspace: Arc<dyn Fn() + Send + Sync>,
    changelist_modal_open: RwSignal<bool>,
    changelist_fetch_nonce: RwSignal<u64>,
    insert_workspace_file_ref: StoredValue<Arc<dyn Fn(String) + Send + Sync>>,
    is_narrow_viewport: RwSignal<bool>,
    open_in_editor: WorkspaceOpenInEditorSignals,
    chat: crate::chat_session_state::ChatSessionSignals,
) -> impl IntoView {
    let insert_sv = insert_workspace_file_ref;
    let on_file_single_click = StoredValue::new(Arc::new(move |rel: String| {
        // 窄屏无可靠双击：单击插入 @ 引用；宽屏仍靠双击，避免误触。
        if is_narrow_viewport.get_untracked() {
            (insert_sv.get_value())(rel);
        }
    }) as Arc<dyn Fn(String) + Send + Sync>);
    // 双击文件行 = **在编辑器打开**（见 `workspace_double_click_handler`）。
    let on_file_double_click =
        workspace_double_click_handler(open_in_editor, insert_workspace_file_ref);
    let refresh_after_mutation = make_refresh_workspace_after_mutation(ws, locale.get_untracked());
    let ctx_actions = StoredValue::new(WorkspaceContextMenuActions {
        refresh_after_mutation,
        ide_tabs: None,
        ide_confirm: None,
        conversation_id: crate::app::workspace::context_menu::conversation_id_from_chat(chat),
        // desktop 对话布局：右键「在编辑器查看」经桥接切到 IDE 布局并打开文件（窄屏 / 移动远端隐藏）。
        open_in_editor: Some(open_in_editor),
    });
    view! {
        <div class="side-pane" style:flex="1" style:min-width="0">
            <div class="side-card">
                <Show when=move || {
                    ws.workspace_loading.get()
                        || ws.workspace_err.get().is_some()
                        || ws.workspace_data
                            .get()
                            .and_then(|d| d.error.clone())
                            .is_some()
                }>
                    <div class="side-card-head">
                        <div class="side-head-main">
                            <span class="side-head-stat">{move || {
                                if ws.workspace_loading.get() {
                                    i18n::changelist_loading(locale.get()).to_string()
                                } else {
                                    i18n::tasks_error(locale.get()).to_string()
                                }
                            }}</span>
                        </div>
                    </div>
                </Show>
                <div class="side-card-body workspace-side-card-body" data-testid="workspace-panel">
                    <div class="workspace-side-card-scroll">
                        <WorkspaceSideCardScrollInner
                            locale=locale
                            ws=ws
                            insert_workspace_file_ref=insert_workspace_file_ref
                            on_file_double_click=on_file_double_click
                            on_file_single_click=on_file_single_click
                            ctx_actions=ctx_actions
                        />
                    </div>
                    <div class="workspace-list-refresh workspace-list-refresh-row">
                        <button
                            type="button"
                            class="btn btn-secondary btn-sm workspace-list-refresh-btn"
                            on:click={
                                let refresh_workspace = Arc::clone(&refresh_workspace);
                                move |_| refresh_workspace()
                            }
                        >
                            {move || i18n::ws_refresh_list(locale.get())}
                        </button>
                        <button
                            type="button"
                            class="btn btn-muted btn-sm workspace-changelog-btn"
                            prop:title=move || i18n::ws_changelog_title(locale.get())
                            on:click=move |_| {
                                changelist_modal_open.set(true);
                                changelist_fetch_nonce
                                    .update(|x| *x = x.wrapping_add(1));
                            }
                        >
                            {move || i18n::ws_changelog_btn(locale.get())}
                        </button>
                    </div>
                </div>
            </div>
        </div>
    }
}

pub fn side_column_view(signals: SideColumnViewSignals) -> impl IntoView {
    let SideColumnViewSignals {
        locale,
        side_resize_dragging,
        side_panel_view,
        side_width,
        side_resize_session,
        side_resize_handles,
        view_menu_open,
        settings_page,
        workspace_panel: ws,
        status_tasks,
        status_bar,
        refresh_workspace,
        refresh_tasks,
        toggle_task,
        changelist_modal_open,
        changelist_fetch_nonce,
        insert_workspace_file_ref,
        thinking_trace_log,
        is_narrow_viewport,
        ide_open_file_nonce,
        ide_open_file_path,
        chat,
    } = signals;
    let tasks_data = status_tasks.tasks_data;
    let tasks_err = status_tasks.tasks_err;
    let tasks_loading = status_tasks.tasks_loading;
    // 「在编辑器查看」桥接：nonce / path 为空壳层信号，`narrow` 复用视口判定（移动远端在 `available` 内排除）。
    let open_in_editor = WorkspaceOpenInEditorSignals {
        nonce: ide_open_file_nonce,
        path: ide_open_file_path,
        narrow: is_narrow_viewport,
    };
    // 状态栈折叠态：在 `Show` 外一次创建；`Show` 的 children 会重复求值，不能就地 new。
    let status_stack_collapsed = RwSignal::new(false);
    let resize_toolbar = SideColumnResizeToolbarSignals {
        locale,
        side_resize_dragging,
        side_panel_view,
        side_width,
        side_resize_session,
        side_resize_handles,
        view_menu_open,
        settings_page,
        status_tasks,
        status_err: status_bar.status_err,
        stream_busy_memos: status_bar.stream_busy_memos,
        is_narrow_viewport,
    };
    view! {
        <>
        <Show when=move || matches!(side_panel_view.get(), SidePanelView::None)>
            <div
                class="side-column-edge-hit"
                aria-hidden="true"
                data-testid="side-column-edge-hit"
            ></div>
        </Show>
        <Show when=move || !matches!(side_panel_view.get(), SidePanelView::None)>
            <div
                class="side-column-backdrop"
                aria-hidden="true"
                data-testid="side-column-backdrop"
                on:click=move |_| side_panel_view.set(SidePanelView::None)
            ></div>
        </Show>
        <SideColumnResizeAndShellToolbar toolbar=resize_toolbar>
            <div class="side-body" data-testid="side-panel">
                <Show when=move || matches!(side_panel_view.get(), SidePanelView::Workspace)>
                    <SideColumnWorkspaceCard
                        locale=locale
                        ws=ws
                        refresh_workspace=refresh_workspace.clone()
                        changelist_modal_open=changelist_modal_open
                        changelist_fetch_nonce=changelist_fetch_nonce
                        insert_workspace_file_ref=insert_workspace_file_ref
                        is_narrow_viewport=is_narrow_viewport
                        open_in_editor=open_in_editor
                        chat=chat
                    />
                </Show>
                <Show when=move || matches!(side_panel_view.get(), SidePanelView::Tasks)>
                    <SideColumnTasksCard
                        locale=locale
                        tasks_loading=tasks_loading
                        tasks_err=tasks_err
                        tasks_data=tasks_data
                        refresh_tasks=refresh_tasks.clone()
                        toggle_task=toggle_task.clone()
                    />
                </Show>
                <Show when=move || matches!(side_panel_view.get(), SidePanelView::DebugConsole)>
                    <SideColumnDebugConsoleCard locale=locale thinking_trace_log=thinking_trace_log />
                </Show>
            </div>
            // 状态栈固定在右列底部（`.side-body` flex:1 占满余量，栈自然贴底）。
            // 常驻挂载（不因右列收起而卸载，保住 `[data-testid="status-bar"]` 的 DOM
            // 与状态栈内的 watermark Effect）；右列收起时由
            // `.side-column-rail-only .side-status-stack` 视觉隐藏，
            // 兜底入口改为浮动 rail / 移动端顶栏的迷你运行点。
            {side_status_stack_view(status_bar.clone(), locale, status_stack_collapsed)}
        </SideColumnResizeAndShellToolbar>
        </>
    }
}
