//! 工作区与变更集：changelog 拉取、模态 `innerHTML`、侧栏可见时刷新目录树（从 `app/mod.rs` 迁入，阶段 B）。

use std::sync::Arc;

use leptos::html::Div;
use leptos::prelude::*;

use crate::app::session::sync::SessionSyncState;
use crate::app::shell::status::fetch_state::StatusFetchPhase;
use crate::app_prefs::SidePanelView;

use super::changelist::ChangelistModalBodyState;
use super::changelist::{wire_changelist_body_inner_html, wire_changelist_fetch_effects};
use super::workspace::panel::wire_workspace_refresh_when_visible;

/// 注册变更集 fetch / DOM 绑定与工作区可见刷新（缩短 [`wire_workspace_domain_effects`] 形参列表）。
#[derive(Clone)]
pub(crate) struct WireWorkspaceDomainEffectsArgs {
    pub session_sync: RwSignal<SessionSyncState>,
    pub changelist_fetch_nonce: RwSignal<u64>,
    pub changelist_modal_body: RwSignal<ChangelistModalBodyState>,
    pub markdown_render: RwSignal<bool>,
    pub changelist_body_ref: NodeRef<Div>,
    pub side_panel_view: RwSignal<SidePanelView>,
    pub initialized: RwSignal<bool>,
    /// 这条 lane 的生命周期阶段：自动刷新只让**前台**那条跑（见 `wire_workspace_refresh_when_visible`）。
    pub phase: RwSignal<crabmate_client_api::lane_phase::LanePhase>,
    /// 这条 lane 的 `/status` 相位：自动刷新的触发源（`Ready` 的边沿 = 连上了）。
    pub status_fetch_phase: RwSignal<StatusFetchPhase>,
    pub refresh_workspace: Arc<dyn Fn() + Send + Sync>,
}

/// 注册变更集 fetch / DOM 绑定与工作区可见刷新。
pub(crate) fn wire_workspace_domain_effects(args: WireWorkspaceDomainEffectsArgs) {
    let WireWorkspaceDomainEffectsArgs {
        session_sync,
        changelist_fetch_nonce,
        changelist_modal_body,
        markdown_render,
        changelist_body_ref,
        side_panel_view,
        initialized,
        phase,
        status_fetch_phase,
        refresh_workspace,
    } = args;
    wire_changelist_fetch_effects(
        session_sync,
        changelist_fetch_nonce,
        changelist_modal_body,
        markdown_render,
    );
    wire_changelist_body_inner_html(changelist_modal_body, changelist_body_ref);

    wire_workspace_refresh_when_visible(
        side_panel_view,
        initialized,
        phase,
        status_fetch_phase,
        Arc::clone(&refresh_workspace),
    );
}
