//! 工作区根目录选择 / 提交（顶栏只读路径与「项目」菜单共用）。

use crabmate::cm_api_contract::workspace::WorkspaceGitStatusResponse;
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::fetch_workspace_git;
use crate::api::post_workspace_set;
use crate::api::post_workspace_set_rebind;
use crate::api::user_data::{put_current_web_sessions_json, sessions_put_body_json};
use crate::app::session::export::tauri_pick_workspace_folder;
use crate::app::session::workspace_partition::{
    begin_workspace_session_persist_block, clear_workspace_session_persist_block,
    ensure_sessions_for_workspace, memory_sessions_match_workspace,
    request_empty_session_after_next_partition, session_persist_allowed,
};
use crate::app::workspace::shell::reload_workspace_panel;
use crate::app_prefs::SidePanelView;
use crate::chat_session_state::ChatSessionSignals;
use crate::i18n::{self, Locale};
use crate::stream_text_overlay::sessions_snapshot_with_stream_overlay_merged;
use crate::tauri_shell::tauri_shell_available;
use crate::user_data_bootstrap::{remember_workspace_root, workspace_recent_menu_label};

use super::panel_state::WorkspacePanelSignals;
use crate::app::git_badge::{git_badge_line, git_badge_title};

/// 切换工作区后的会话交接策略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceSessionHandoff {
    /// 加载新桶并恢复该桶 `active_session_id`；空桶则默认空会话。
    RestoreBucketActive,
    /// Clone 等：在新桶上强制切到空会话。
    PreferEmptySession,
}

/// 顶栏 / 菜单共用的工作区根选择句柄。
#[derive(Clone, Copy)]
pub struct WorkspaceRootPickHandle {
    pub locale: RwSignal<Locale>,
    pub chat: ChatSessionSignals,
    /// 聊天 composer 草稿（Clone 强制空会话时需清空）。
    pub composer_draft: RwSignal<String>,
    pub ws: WorkspacePanelSignals,
    pub side_panel_view: RwSignal<SidePanelView>,
}

pub(crate) fn workspace_inputs_blocked(ws: WorkspacePanelSignals) -> bool {
    ws.workspace_set_busy.get() || ws.workspace_pick_busy.get() || ws.workspace_loading.get()
}

/// 将当前活动会话（含流式 overlay）写回**当前**工作区桶。
///
/// 切仓门闩期间返回错误（禁止「假成功」跳过落盘后继续切仓）。
/// 进后台等 best-effort 场景请先查 [`session_persist_allowed`]。
pub(crate) async fn flush_current_workspace_sessions(
    chat: ChatSessionSignals,
    loc: Locale,
) -> Result<(), String> {
    if !session_persist_allowed() {
        return Err(i18n::ws_browse_busy_title(loc).to_string());
    }
    let aid = chat.active_id.get_untracked();
    if aid.is_empty() {
        return Ok(());
    }
    // 在 `with_untracked` 里序列化：会话表只借用，不为跨 `await` 深拷贝整表（#752）。
    let json = chat.sessions.with_untracked(|list| {
        let overlay = chat.stream_text_overlay.get_untracked();
        let merged = sessions_snapshot_with_stream_overlay_merged(list, overlay.as_ref());
        sessions_put_body_json(&merged, Some(aid.as_str()))
    })?;
    put_current_web_sessions_json(&json, false, loc).await
}

/// 提交工作区根；成功返回 `true`（调用方可用于关闭弹窗）。
pub(crate) async fn commit_workspace_root(
    chat: ChatSessionSignals,
    ws: WorkspacePanelSignals,
    path: String,
    loc: Locale,
) -> bool {
    let path = path.clone();
    if !session_persist_allowed() {
        ws.workspace_set_err
            .set(Some(i18n::ws_browse_busy_title(loc).to_string()));
        ws.workspace_set_busy.set(false);
        return false;
    }
    if let Err(e) = flush_current_workspace_sessions(chat, loc).await {
        ws.workspace_set_err.set(Some(e));
        ws.workspace_set_busy.set(false);
        return false;
    }
    begin_workspace_session_persist_block();
    let ok = match post_workspace_set_rebind(path.clone(), loc).await {
        Ok(sw) => {
            // 用 serve 规范化后的路径（用户可能写 `~/proj` 或带尾斜杠）：会话分桶与
            // `GET /workspace` 的口径必须一致，否则换桶后对不上。空串（老 serve 不带 `path`）
            // 时退回用户输入的那个，总比往空桶名上分桶好。
            let effective = if sw.path.trim().is_empty() {
                path.clone()
            } else {
                sw.path
            };
            finish_workspace_root_ui(
                chat,
                ws,
                effective,
                loc,
                WorkspaceSessionHandoff::RestoreBucketActive,
                None,
            )
            .await;
            true
        }
        Err(e) => {
            ws.workspace_set_err.set(Some(e.cause.message));
            if e.reset {
                // 复位那一步已经生效：实例现在停在 serve 默认根，原绑定回不来了 —— 界面必须
                // 跟着换（与 TUI 的 `FailedAfterReset` 同一支），否则树与标题停在旧根上，
                // 看着像什么都没发生。
                adopt_serve_default_root(chat, ws, loc).await;
            } else {
                clear_workspace_session_persist_block();
            }
            false
        }
    };
    ws.workspace_set_busy.set(false);
    ok
}

/// 实例的根已回到 serve 默认根之后：把界面跟过去（重拉面板、记最近路径、会话分桶交接）。
///
/// 两条路径共用：用户显式「恢复默认根」（[`commit_workspace_root_reset`]）与
/// 「复位已生效、新路径没落地」（[`commit_workspace_root`] 的 `reset: true` 分支）。
/// 后者根**也已经变了**，所以不能只报一句失败把旧根留在屏上。
///
/// 复位回带的是空串（语义＝默认根）：真实根只能问 `GET /workspace`，所以先自己重拉一次，
/// 再走 handoff 那两步（`finish_workspace_root_ui` 内部会再拉一次 —— 根到手前没法走它那
/// 一整套，宁可多一次 GET 也不往空桶名上分桶）。
async fn adopt_serve_default_root(
    chat: ChatSessionSignals,
    ws: WorkspacePanelSignals,
    loc: Locale,
) {
    reload_workspace_panel(ws, loc).await;
    let path = ws.workspace_path_draft.get_untracked();
    if path.trim().is_empty() {
        // 复位成了，但拿不到有效根（`GET /workspace` 失败）：不把会话分到空桶上，
        // 也不假装切换后的一切都成立。
        clear_workspace_session_persist_block();
        return;
    }
    remember_workspace_root(&path, ws.recent_workspace_roots);
    await_workspace_session_handoff(chat, ws.workspace_path_draft, None, &path, loc, false).await;
}

/// 恢复 serve 默认工作区根（`POST /workspace` 空路径 = 解绑）。成功返回 `true`。
///
/// 已绑定实例**只能**这样解绑：`POST /workspace <其它路径>` 回 409，而用户显式切路径的
/// 自动两步（`post_workspace_set_rebind`）也以「先复位」为第一步 —— 没有这个入口，
/// 实例一旦绑上就没有任何 UI 出路。
pub(crate) async fn commit_workspace_root_reset(
    chat: ChatSessionSignals,
    ws: WorkspacePanelSignals,
    loc: Locale,
) -> bool {
    if !session_persist_allowed() {
        ws.workspace_set_err
            .set(Some(i18n::ws_browse_busy_title(loc).to_string()));
        return false;
    }
    if let Err(e) = flush_current_workspace_sessions(chat, loc).await {
        ws.workspace_set_err.set(Some(e));
        return false;
    }
    begin_workspace_session_persist_block();
    if let Err(e) = post_workspace_set(None, loc).await {
        clear_workspace_session_persist_block();
        ws.workspace_set_err.set(Some(e));
        return false;
    }
    adopt_serve_default_root(chat, ws, loc).await;
    true
}

/// 切换工作区成功后的 UI：记最近路径、刷新树，并等待会话分桶落地。
///
/// **不**在换桶前改写当前活动会话的 `workspace_root`（避免串桶写脏）。
pub(crate) async fn finish_workspace_root_ui(
    chat: ChatSessionSignals,
    ws: WorkspacePanelSignals,
    path: String,
    loc: Locale,
    handoff: WorkspaceSessionHandoff,
    composer_draft: Option<RwSignal<String>>,
) {
    let force_empty = matches!(handoff, WorkspaceSessionHandoff::PreferEmptySession);
    if force_empty {
        request_empty_session_after_next_partition();
    }
    remember_workspace_root(&path, ws.recent_workspace_roots);
    reload_workspace_panel(ws, loc).await;
    await_workspace_session_handoff(
        chat,
        ws.workspace_path_draft,
        composer_draft,
        &path,
        loc,
        force_empty,
    )
    .await;
}

/// 若内存已属目标桶：按需补空会话并结束交接；否则返回 `false`。
fn try_finish_handoff_if_matched(
    chat: ChatSessionSignals,
    composer_draft: Option<RwSignal<String>>,
    path: &str,
    loc: Locale,
    force_empty: bool,
) -> bool {
    use crate::app::session::workspace_partition::{
        active_session_is_blank_for_workspace, apply_empty_session_in_memory,
        take_pending_empty_session_after_partition,
    };
    if !(memory_sessions_match_workspace(path) && session_persist_allowed()) {
        return false;
    }
    if !force_empty || active_session_is_blank_for_workspace(chat, path) {
        let _ = take_pending_empty_session_after_partition();
        return true;
    }
    let draft = composer_draft.unwrap_or_else(|| RwSignal::new(String::new()));
    apply_empty_session_in_memory(chat, draft, path, loc);
    let _ = take_pending_empty_session_after_partition();
    true
}

/// 等待分桶 Effect 将内存会话切到目标工作区；超时则显式 `ensure_sessions_for_workspace`。
///
/// PreferEmpty：禁止在「内存仍属旧桶」时 in-memory 插空会话（会触发串桶 PUT）。
async fn await_workspace_session_handoff(
    chat: ChatSessionSignals,
    session_workspace_path: RwSignal<String>,
    composer_draft: Option<RwSignal<String>>,
    path: &str,
    loc: Locale,
    force_empty: bool,
) {
    const POLL_MS: u32 = 20;
    // Android / 远程：clone+reload+load sessions 常超过 1.5s。
    const MAX_POLLS: u32 = 500;

    for _ in 0..MAX_POLLS {
        if try_finish_handoff_if_matched(chat, composer_draft, path, loc, force_empty) {
            return;
        }
        TimeoutFuture::new(POLL_MS).await;
    }

    let draft = composer_draft.unwrap_or_else(|| RwSignal::new(String::new()));
    if ensure_sessions_for_workspace(chat, draft, session_workspace_path, path, loc, force_empty)
        .await
    {
        return;
    }
    for _ in 0..50 {
        if try_finish_handoff_if_matched(chat, None, path, loc, force_empty) {
            return;
        }
        TimeoutFuture::new(POLL_MS).await;
    }
    if !session_persist_allowed() && !memory_sessions_match_workspace(path) {
        clear_workspace_session_persist_block();
    }
}

fn spawn_server_side_workspace_pick(
    locale: RwSignal<Locale>,
    ws: WorkspacePanelSignals,
    side_panel_view: RwSignal<SidePanelView>,
) {
    ws.workspace_pick_busy.set(true);
    let loc = locale.get_untracked();
    spawn_local(async move {
        match crate::api::fetch_workspace_projects(loc).await {
            Ok(resp) if resp.enabled => {
                side_panel_view.set(SidePanelView::Workspace);
                ws.workspace_project_modal_open.set(true);
            }
            Ok(_) => {
                // 未配置项目池：最近列表 + 路径输入（勿用 window.prompt，移动端常不可用）
                ws.workspace_browser_pick_modal_open.set(true);
            }
            Err(e) => {
                ws.workspace_set_err.set(Some(e));
            }
        }
        ws.workspace_pick_busy.set(false);
    });
}

impl WorkspaceRootPickHandle {
    /// 本机 loopback serve 的桌面壳：系统文件夹对话框；否则（远程 serve / 浏览器 / Android）：
    /// 项目池弹窗，或最近列表 + 路径输入弹窗。
    pub fn spawn_pick_or_reveal(self) {
        let Self {
            locale,
            chat,
            ws,
            side_panel_view,
            ..
        } = self;
        ws.workspace_set_err.set(None);
        if workspace_inputs_blocked(ws) {
            return;
        }
        let use_native_folder_pick = tauri_shell_available()
            && crate::api::api_base_host_is_loopback(&crate::api::api_base_url());
        if !use_native_folder_pick {
            spawn_server_side_workspace_pick(locale, ws, side_panel_view);
            return;
        }
        ws.workspace_pick_busy.set(true);
        let loc = locale.get_untracked();
        spawn_local(async move {
            match tauri_pick_workspace_folder().await {
                Ok(None) => {}
                Ok(Some(raw)) => {
                    let p = raw.trim().to_string();
                    if !p.is_empty() {
                        ws.workspace_path_draft.set(p.clone());
                        ws.workspace_set_busy.set(true);
                        let _ = commit_workspace_root(chat, ws, p, loc).await;
                    }
                }
                Err(e) => {
                    ws.workspace_set_err.set(Some(e));
                }
            }
            ws.workspace_pick_busy.set(false);
        });
    }

    #[must_use]
    pub fn pick_busy_tracked(&self) -> bool {
        workspace_inputs_blocked(self.ws)
    }

    #[must_use]
    pub fn menu_label(&self) -> &'static str {
        let loc = self.locale.get();
        if self.ws.workspace_pick_busy.get() {
            i18n::ws_browse_busy_title(loc)
        } else {
            i18n::ide_menu_open_workspace(loc)
        }
    }

    /// 从最近列表打开已记录路径（不打开系统对话框）。
    pub fn spawn_open_recent(self, path: String) {
        let Self {
            locale, chat, ws, ..
        } = self;
        ws.workspace_set_err.set(None);
        let p = path.trim().to_string();
        if p.is_empty() || workspace_inputs_blocked(ws) {
            return;
        }
        ws.workspace_path_draft.set(p.clone());
        ws.workspace_set_busy.set(true);
        let loc = locale.get_untracked();
        spawn_local(async move {
            let _ = commit_workspace_root(chat, ws, p, loc).await;
        });
    }

    /// 恢复 serve 默认工作区根（空路径复位 = 解绑）。已绑定实例的唯一解绑出口。
    pub fn spawn_reset_to_default(self) {
        let Self {
            locale, chat, ws, ..
        } = self;
        ws.workspace_set_err.set(None);
        if workspace_inputs_blocked(ws) {
            return;
        }
        ws.workspace_set_busy.set(true);
        let loc = locale.get_untracked();
        spawn_local(async move {
            let _ = commit_workspace_root_reset(chat, ws, loc).await;
            ws.workspace_set_busy.set(false);
        });
    }
}

/// 顶栏正中：工作区根路径只读标题（切换目录见「项目」菜单）。
/// 项目池模式只展示末段目录名；完整路径放在 `title` 悬停提示。
#[component]
pub(crate) fn ShellTopbarWorkspaceRoot(pick: WorkspaceRootPickHandle) -> impl IntoView {
    let WorkspaceRootPickHandle { locale, ws, .. } = pick;
    let (git, load_git) = shell_topbar_git_state(locale, ws);
    view! {
        <div class="shell-topbar-workspace" data-testid="shell-topbar-workspace">
            <span
                class="shell-topbar-workspace-title"
                data-testid="workspace-root-title"
                aria-label=move || i18n::ws_root_label(locale.get())
                prop:title=move || {
                    let path = ws.workspace_path_draft.get();
                    if path.trim().is_empty() {
                        i18n::ws_path_title_hint(locale.get()).to_string()
                    } else {
                        path
                    }
                }
            >
                {move || {
                    let path = ws.workspace_path_draft.get();
                    if path.trim().is_empty() {
                        return i18n::ws_path_empty(locale.get()).to_string();
                    }
                    if ws.workspace_pool_enabled.get() {
                        workspace_recent_menu_label(&path)
                    } else {
                        path
                    }
                }}
            </span>
            <Show when=move || ws.workspace_set_err.get().is_some()>
                <span class="shell-topbar-workspace-error" role="alert" prop:title=move || {
                    ws.workspace_set_err.get().unwrap_or_default()
                }>
                    {move || ws.workspace_set_err.get().unwrap_or_default()}
                </span>
            </Show>
            {shell_topbar_git_badge_view(locale, git, load_git)}
        </div>
    }
}

/// 徽标视图（从 [`ShellTopbarWorkspaceRoot`] 拆出：组件本体只保留状态与刷新时机，
/// 否则渲染分支一多就撞 `CCN>10` 门禁）。`load_git(true)` 是手动刷新手势。
fn shell_topbar_git_badge_view(
    locale: RwSignal<Locale>,
    git: RwSignal<Option<WorkspaceGitStatusResponse>>,
    load_git: impl Fn(bool) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <Show when=move || git.get().is_some()>
            {move || match git.get() {
                Some(resp) => git_badge_button(&resp, locale.get(), load_git),
                None => ().into_any(),
            }}
        </Show>
    }
}

/// 单个徽标按钮：文本 / 提示 / 无障碍标签 / 脏着色。
///
/// `state == Ok` 却没有 `head` 时 `git_badge_line` 给 `None`：这一帧整体不画 ——
/// 把「探测成功」说成「非 git 仓库」是假陈述。
fn git_badge_button(
    resp: &WorkspaceGitStatusResponse,
    loc: Locale,
    load_git: impl Fn(bool) + Copy + Send + Sync + 'static,
) -> AnyView {
    let Some(line) = git_badge_line(resp, loc) else {
        return ().into_any();
    };
    let title = git_badge_title(resp, loc);
    let aria = i18n::ws_git_badge_aria(loc);
    // 脏标记不靠颜色单独表达：`●N` 字符本身已带信息，class 只用于主题着色。
    // 判定走共享的 `is_dirty`，与徽标文本里的 `●` 同一口径 —— 否则会出现
    // 「有警示色却没有标记」这种自相矛盾的画面。
    let dirty = crabmate_client_api::is_dirty(resp);
    let class = if dirty {
        "shell-topbar-git-badge shell-topbar-git-badge-dirty"
    } else {
        "shell-topbar-git-badge"
    };
    view! {
        <button
            type="button"
            class=class
            data-testid="workspace-git-badge"
            prop:title=title
            aria-label=aria
            on:click=move |_| load_git(true)
        >{line}</button>
    }
    .into_any()
}

/// 徽标状态与刷新时机（从 [`ShellTopbarWorkspaceRoot`] 拆出：组件本体只组装视图，
/// 否则分支一多就撞 `CCN>10` 门禁）。
///
/// 零参 `fetch_json` 走前台作用域：徽标只渲染在当前可见的那条 lane 上，用户看到的
/// 就是它自己的 serve。拉取失败（老 serve 的 404 / 离线 / Bearer 失效）时**清空徽标**
/// ——宁可没有，也不要渲染一个看起来干净的分支名。
fn shell_topbar_git_state(
    locale: RwSignal<Locale>,
    ws: WorkspacePanelSignals,
) -> (
    RwSignal<Option<WorkspaceGitStatusResponse>>,
    impl Fn(bool) + Copy + Send + Sync + 'static,
) {
    let git = RwSignal::new(None::<WorkspaceGitStatusResponse>);
    let load_git = move |force: bool| {
        let loc = locale.get_untracked();
        spawn_local(async move {
            match fetch_workspace_git(force, loc).await {
                Ok(resp) => git.set(Some(resp)),
                Err(_) => git.set(None),
            }
        });
    };
    // 刷新时机 = 工作区切换（路径变化）+ 树重载（SSE `on_workspace_changed` 触发，
    // 即回合内工具改过文件之后）。**不做轮询**：服务端已有 2s TTL，「侧栏可见性」
    // 优先于实时性。
    Effect::new(move |_| {
        let path = ws.workspace_path_draft.get();
        let _tree_stamp = ws.workspace_data.get();
        if path.trim().is_empty() {
            git.set(None);
            return;
        }
        load_git(false);
    });
    (git, load_git)
}
