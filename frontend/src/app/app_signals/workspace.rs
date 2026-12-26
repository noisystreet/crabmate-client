//! 工作区树、路径草稿与设置/浏览忙状态。

use std::collections::{HashMap, HashSet};

use leptos::prelude::*;

use crate::api::WorkspaceData;
use crate::api::connection_scope::ScopeHolder;
use crate::api::lane_fetch::LaneFetch;
use crate::user_prefs_sync_state::UserPrefsSyncPhase;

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
    /// `GET /user-data/prefs` 同步阶段（见 [`crate::user_prefs_sync_state::UserPrefsSyncPhase`]）。
    pub user_prefs_sync_phase: RwSignal<UserPrefsSyncPhase>,
    /// 最近一次 GET 失败原因（`LoadFailed` 时展示）。
    pub user_prefs_load_err: RwSignal<Option<String>>,
    /// 最近一次 PUT 失败原因（`SaveFailed` 时展示）。
    pub user_prefs_save_err: RwSignal<Option<String>>,
    /// 递增以触发 `GET /user-data/prefs`（首启为 1；失败重试时 +1）。
    pub user_prefs_reload_nonce: RwSignal<u64>,
    /// 与服务端对齐过的那一版 prefs（JSON 值 + 它的 `revision`，`#851`）。
    ///
    /// 409 重读时要靠它回答「本地改了什么」——`overlay_local_changes` 的 `base`。
    /// 没有它，重试只能整份本地覆盖，等于把一次 409 换成一次静默覆盖别人的改动。
    /// `None` = 还没成功 GET 过，或老 serve 没有 `revision`（此时不带 `If-Match`）。
    pub user_prefs_server_head: RwSignal<Option<(serde_json::Value, u64)>>,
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
    /// `scope` 是**这条 lane 的**连接作用域（`AppSignals::new_lane` 传下来那份）。
    pub fn new(scope: &ScopeHolder) -> Self {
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
            user_prefs_sync_phase: RwSignal::new(UserPrefsSyncPhase::Pending),
            user_prefs_load_err: RwSignal::new(None),
            user_prefs_save_err: RwSignal::new(None),
            user_prefs_reload_nonce: RwSignal::new(1),
            user_prefs_server_head: RwSignal::new(None),
            workspace_context_menu: RwSignal::new(None),
            workspace_pending_create: RwSignal::new(None),
            lane_fetch: StoredValue::new(LaneFetch::new(scope.clone())),
        }
    }
}
