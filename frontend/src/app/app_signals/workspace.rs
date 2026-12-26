//! 工作区树、路径草稿与设置/浏览忙状态。

use std::collections::{HashMap, HashSet};

use leptos::prelude::*;

use super::window_signals::PrefsSyncSignals;
use crate::api::WorkspaceData;
use crate::api::connection_scope::ScopeHolder;
use crate::api::lane_fetch::LaneFetch;
use crate::user_prefs_sync_state::{PrefsServerHead, UserPrefsSyncPhase};

#[derive(Clone, Copy)]
pub struct WorkspaceSignals {
    pub workspace_data: RwSignal<Option<WorkspaceData>>,
    pub workspace_subtree_expanded: RwSignal<HashSet<String>>,
    pub workspace_subtree_cache: RwSignal<HashMap<String, WorkspaceData>>,
    pub workspace_subtree_loading: RwSignal<HashSet<String>>,
    pub workspace_err: RwSignal<Option<String>>,
    pub workspace_loading: RwSignal<bool>,
    pub workspace_path_draft: RwSignal<String>,
    pub workspace_set_err: RwSignal<Option<String>>,
    pub workspace_set_busy: RwSignal<bool>,
    pub workspace_pick_busy: RwSignal<bool>,
    /// 项目池模式：选择/新建项目弹窗。
    pub workspace_project_modal_open: RwSignal<bool>,
    /// 项目池：Clone 远程仓库弹窗。
    pub workspace_clone_modal_open: RwSignal<bool>,
    /// `GET /workspace/projects` 的 enabled（Clone 菜单可见性）。
    pub workspace_pool_enabled: RwSignal<bool>,
    /// 浏览器无项目池时：最近列表 + 路径输入弹窗（替代 `window.prompt`）。
    pub workspace_browser_pick_modal_open: RwSignal<bool>,
    /// 最近打开的工作区根（新在前；来自 `prefs.recent_workspace_roots`）。
    pub recent_workspace_roots: RwSignal<Vec<String>>,
    /// `GET /user-data/prefs` 同步阶段（**窗口级**，来自 [`PrefsSyncSignals`]，见字段注释）。
    pub user_prefs_sync_phase: RwSignal<UserPrefsSyncPhase>,
    /// 最近一次 GET 失败原因（`LoadFailed` 时展示）。
    pub user_prefs_load_err: RwSignal<Option<String>>,
    /// 最近一次 PUT 失败原因（`SaveFailed` 时展示）。
    pub user_prefs_save_err: RwSignal<Option<String>>,
    /// 递增以触发 `GET /user-data/prefs`（首启为 1；失败重试 / 切 lane 时 +1）。
    pub user_prefs_reload_nonce: RwSignal<u64>,
    /// 与服务端对齐过的那一版 prefs（值 + `revision` + **属于哪条连接**，`#851` / `#856`）。
    ///
    /// 409 重读时要靠它回答「本地改了什么」——`overlay_local_changes` 的 `base`；
    /// 写回的 `If-Match` 也取自它，所以必须与**这一发请求打的 serve**同源
    /// （[`crate::user_prefs_sync_state::aligned_head`]：不同源就当没有）。
    pub user_prefs_server_head: RwSignal<Option<PrefsServerHead>>,
    pub workspace_context_menu:
        RwSignal<Option<crate::app::workspace::context_menu::WorkspaceContextAnchor>>,
    pub workspace_pending_create:
        RwSignal<Option<crate::app::workspace::context_menu::WorkspacePendingCreate>>,
    /// 这条 lane 的刷新句柄（连接作用域 + 世代）。**每 lane 一份**：请求打哪台
    /// serve、哪次刷新算最新，都跟着 lane 走 —— 不再读 `ACTIVE`，也不再用模块级
    /// `static`（那两样曾让「切 lane 后工作区变同一条 / 右栏一直加载中」）。
    pub(crate) lane_fetch: StoredValue<LaneFetch>,
}

impl WorkspaceSignals {
    /// `prefs` 是**窗口级**的 prefs 同步状态（[`PrefsSyncSignals`]，`#856`）：字段名保留在这里
    /// 只是转发，好让「这份偏好对齐到哪一版」不随 lane 各写一份。
    pub fn new(scope: &ScopeHolder, prefs: PrefsSyncSignals) -> Self {
        Self {
            workspace_data: RwSignal::new(None),
            workspace_subtree_expanded: RwSignal::new(HashSet::new()),
            workspace_subtree_cache: RwSignal::new(HashMap::new()),
            workspace_subtree_loading: RwSignal::new(HashSet::new()),
            workspace_err: RwSignal::new(None),
            workspace_loading: RwSignal::new(false),
            workspace_path_draft: RwSignal::new(String::new()),
            workspace_set_err: RwSignal::new(None),
            workspace_set_busy: RwSignal::new(false),
            workspace_pick_busy: RwSignal::new(false),
            workspace_project_modal_open: RwSignal::new(false),
            workspace_clone_modal_open: RwSignal::new(false),
            workspace_pool_enabled: RwSignal::new(false),
            workspace_browser_pick_modal_open: RwSignal::new(false),
            recent_workspace_roots: RwSignal::new(Vec::new()),
            // 窗口级那一份（`#856`）：句柄来自 `PrefsSyncSignals`，不在这里新建。
            user_prefs_sync_phase: prefs.phase,
            user_prefs_load_err: prefs.load_err,
            user_prefs_save_err: prefs.save_err,
            user_prefs_reload_nonce: prefs.reload_nonce,
            user_prefs_server_head: prefs.server_head,
            workspace_context_menu: RwSignal::new(None),
            workspace_pending_create: RwSignal::new(None),
            lane_fetch: StoredValue::new(LaneFetch::new(scope.clone())),
        }
    }
}
