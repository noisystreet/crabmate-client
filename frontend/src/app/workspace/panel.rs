//! Workspace 侧栏：拉取目录树与在连接就绪 / 切到 Workspace 视图 / 切到前台时自动刷新；以及树双击 / 拖放插入 **`@相对路径`** 到输入框。

use std::sync::Arc;

use gloo_timers::future::TimeoutFuture;
use leptos::html::Textarea;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::shell::status::fetch_state::StatusFetchPhase;
use crate::app::workspace::context_menu::WorkspaceTreeRefreshHint;
use crate::app::workspace::shell::{
    refresh_workspace_panel_after_mutation, reload_workspace_panel,
};
use crate::app_prefs::SidePanelView;
use crate::i18n::Locale;

use super::panel_state::WorkspacePanelSignals;

/// 返回与历史行为一致的 `reload_workspace_panel` 封装（供 SSE `on_workspace_changed`、侧栏等复用）。
pub(in crate::app) fn make_refresh_workspace(
    ws: WorkspacePanelSignals,
    locale: Locale,
) -> Arc<dyn Fn() + Send + Sync> {
    Arc::new(move || {
        spawn_local(async move {
            reload_workspace_panel(ws, locale).await;
        });
    })
}

/// 文件树新建/删除后刷新（保留展开状态、不重载骨架屏）。
pub(in crate::app) fn make_refresh_workspace_after_mutation(
    ws: WorkspacePanelSignals,
    locale: Locale,
) -> Arc<dyn Fn(WorkspaceTreeRefreshHint) + Send + Sync> {
    Arc::new(move |hint: WorkspaceTreeRefreshHint| {
        spawn_local(async move {
            refresh_workspace_panel_after_mutation(ws, locale, &hint).await;
        });
    })
}

/// 工作区树双击文件时，将 **`@{rel}`** 插入 composer 草稿并聚焦输入框。
pub(in crate::app) fn make_insert_workspace_path_into_composer(
    draft: RwSignal<String>,
    status_err: RwSignal<Option<String>>,
    locale: RwSignal<Locale>,
    composer_input_ref: NodeRef<Textarea>,
) -> Arc<dyn Fn(String) + Send + Sync> {
    Arc::new(move |rel: String| {
        if rel.chars().any(|c| c.is_whitespace()) {
            status_err.set(Some(
                crate::i18n::composer_ws_path_whitespace_err(locale.get_untracked()).to_string(),
            ));
            return;
        }
        let rel = rel.trim().trim_start_matches('/').replace('\\', "/");
        if rel.is_empty() {
            return;
        }
        // 与镜像高亮 / 服务端展开约定：插入 `@rel`（气泡链接文字只显示 rel，不含协议）。
        let token = format!("@{rel}");
        let mut guard = draft.get_untracked();
        let needs_space = guard
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace());
        if needs_space {
            guard.push(' ');
        }
        guard.push_str(&token);
        guard.push(' ');
        draft.set(guard);
        status_err.set(None);
        let cref = composer_input_ref.clone();
        spawn_local(async move {
            TimeoutFuture::new(0).await;
            if let Some(el) = cref.get() {
                let _ = el.focus();
            }
        });
    })
}

/// `/status` 相位折算出的「这台 serve 连上了没有」。
///
/// `Fetching` 沿用上一帧的判定 —— 否则每次刷新（`Ready → Fetching → Ready`）都会被
/// 当成一次新连接，自动刷新退化成轮询。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ConnState {
    /// `/status` 还没落定过。
    #[default]
    Unknown,
    Ready,
    /// 最近一次 `/status` 失败。
    Down,
}

/// 这一帧的 `/status` 相位折算成连接状态（`Fetching` 沿用上一帧）。
#[must_use]
fn conn_settled(phase: StatusFetchPhase, prev: ConnState) -> ConnState {
    match phase {
        StatusFetchPhase::Fetching => prev,
        StatusFetchPhase::Ready => ConnState::Ready,
        StatusFetchPhase::Idle => ConnState::Unknown,
        StatusFetchPhase::Failed => ConnState::Down,
    }
}

/// 一次「要不要真的发一次 `GET /workspace`」的门控快照。
///
/// 前四个字段是**读出来的**观察值，`fired` 是 [`workspace_refresh_step`] 记的账
/// （「这一轮可刷里已经刷过」）—— 它让「刚变得可刷发的那次」与「连接就绪补的那次」
/// 不重复。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct WorkspaceRefreshGate {
    initialized: bool,
    panel_visible: bool,
    foreground: bool,
    conn: ConnState,
    fired: bool,
}

impl WorkspaceRefreshGate {
    /// 这一帧观察到的四件事（`fired` 由 [`workspace_refresh_step`] 填）。
    #[must_use]
    fn observe(initialized: bool, panel_visible: bool, foreground: bool, conn: ConnState) -> Self {
        Self {
            initialized,
            panel_visible,
            foreground,
            conn,
            fired: false,
        }
    }

    /// 这一刻真发请求的三个前提：本地桶已物化 + 侧栏正看着工作区 + 这条 lane 在前台。
    #[must_use]
    fn armed(self) -> bool {
        self.initialized && self.panel_visible && self.foreground
    }
}

/// 走一帧：返回「这一帧要不要发一次 `GET /workspace`」与这一帧结束后要存下的门控状态。
///
/// 触发边沿三条，共用 `fired` 这一格去重：
///
/// * **刚变得可刷**（冷启动完成 / 切到工作区视图 / 切到前台）→ 试一次，**不看 `/status`**：
///   连接状态未知、甚至已知断了也要发 —— 否则 `/status` 失败时点开工作区是「没树也没报错」，
///   比旧行为（照发一次、失败就写在面板里）还差。
/// * **连接就绪**（`Down → Ready`）→ 补一次，断线恢复那条路。后面还停在这一轮 armed 里，
///   所以「已刷过」要能挡住它；而 `Down` 会把这一格清零，恢复时照样能补。
/// * 一直 `Ready` 不算新连接（`Fetching` 沿用上一帧）—— 没有轮询。
#[must_use]
fn workspace_refresh_step(
    prev: WorkspaceRefreshGate,
    next: WorkspaceRefreshGate,
) -> (bool, WorkspaceRefreshGate) {
    let fire = should_fire(prev, next);
    let fired = next_fired(prev, next, fire);
    (fire, WorkspaceRefreshGate { fired, ..next })
}

/// 这一帧该不该发（纯判定）。
#[must_use]
fn should_fire(prev: WorkspaceRefreshGate, next: WorkspaceRefreshGate) -> bool {
    if !next.armed() {
        return false;
    }
    if !prev.armed() {
        return true;
    }
    if next.conn != ConnState::Ready || prev.conn == ConnState::Ready {
        return false;
    }
    !prev.fired
}

/// 「这一轮可刷里已经刷过」的记账：掉出可刷或连接落 `Down` 都清零 —— 下一轮 / 恢复后要能再刷。
#[must_use]
fn next_fired(prev: WorkspaceRefreshGate, next: WorkspaceRefreshGate, fire: bool) -> bool {
    if !next.armed() || next.conn == ConnState::Down {
        return false;
    }
    fire || (prev.armed() && prev.fired)
}

/// 变得可刷、连接就绪时拉取一次（冷启动、切视图 / 切 lane、断线恢复都经它）。
///
/// **只让前台那条 lane 跑**：`side_panel_view` 是窗口级信号，每条 lane 的这条 Effect
/// 都订阅着它 —— 不过这道门，一次「切到工作区视图」会扇出 N 次刷新（N 条 lane 各刷
/// 一次）。`phase` 一起进依赖：切到这条 lane（变前台）时也会刷新一次。
/// 重复触发由 `lane_fetch` 的票兜住（旧票自动过期，收尾归最新那张）。
pub(in crate::app) fn wire_workspace_refresh_when_visible(
    side_panel_view: RwSignal<SidePanelView>,
    initialized: RwSignal<bool>,
    phase: RwSignal<crabmate_client_api::lane_phase::LanePhase>,
    status_fetch_phase: RwSignal<StatusFetchPhase>,
    refresh_workspace: Arc<dyn Fn() + Send + Sync>,
) {
    let gate = StoredValue::new(WorkspaceRefreshGate::default());
    Effect::new({
        let refresh_workspace = Arc::clone(&refresh_workspace);
        move |_| {
            let prev = gate.get_value();
            let observed = WorkspaceRefreshGate::observe(
                initialized.get(),
                matches!(side_panel_view.get(), SidePanelView::Workspace),
                phase.get().is_foreground(),
                conn_settled(status_fetch_phase.get(), prev.conn),
            );
            let (fire, stored) = workspace_refresh_step(prev, observed);
            gate.set_value(stored);
            if fire {
                refresh_workspace();
            }
        }
    });
}

#[cfg(test)]
mod workspace_refresh_gate_tests {
    use super::{ConnState, WorkspaceRefreshGate, conn_settled, workspace_refresh_step};

    use crate::app::shell::status::fetch_state::StatusFetchPhase;

    /// 一帧观察值：本地桶已物化 / 侧栏看着工作区 / 前台 / 连接状态（顺序见 [`observe`]）。
    fn gate(
        initialized: bool,
        panel_visible: bool,
        foreground: bool,
        conn: ConnState,
    ) -> WorkspaceRefreshGate {
        WorkspaceRefreshGate::observe(initialized, panel_visible, foreground, conn)
    }

    /// 冷启动（侧栏本来就是工作区）：可刷那一刻发一次，随后 `/status` 的 `Ready` 边沿被去重。
    ///
    /// 回归锁：这里曾是「冷启动已是 Workspace 就跳过首次拉取」，于是 desktop 一连上
    /// 工作区面板总是空的，得手点刷新或切一次视图。
    #[test]
    fn a_cold_start_already_on_the_workspace_panel_fetches_once() {
        let (fire, armed) = workspace_refresh_step(
            WorkspaceRefreshGate::default(),
            gate(true, true, true, ConnState::Unknown),
        );
        assert!(fire, "冷启动完成那一刻就发");
        let (fire, ready) = workspace_refresh_step(armed, gate(true, true, true, ConnState::Ready));
        assert!(!fire, "同一次启动的 Ready 边沿不再发第二遍");
        let (fire, _) = workspace_refresh_step(ready, gate(true, true, true, ConnState::Ready));
        assert!(!fire);
        assert!(ready.fired);
    }

    /// `/status` 失败时点开工作区视图**仍要**试一次 —— 否则面板没树也没报错。
    ///
    /// 回归锁：门控一度要求「连接已 Ready」才发，等于把这条旧路径吃掉了。
    #[test]
    fn opening_the_workspace_view_still_tries_once_when_status_is_down() {
        let (fire, hidden) = workspace_refresh_step(
            WorkspaceRefreshGate::default(),
            gate(false, true, true, ConnState::Down),
        );
        assert!(!fire, "还没物化就不发");
        let (fire, down) = workspace_refresh_step(hidden, gate(true, true, true, ConnState::Down));
        assert!(fire, "/status 挂了也要试一次");
        assert!(!down.fired, "已知断了不算刷过：恢复后还要能再刷");
    }

    /// 断线恢复（`Down → Ready`）要补一次 —— 这正是 `online` / 回前台那条路。
    #[test]
    fn a_recovered_connection_fires_again() {
        let (_, armed) = workspace_refresh_step(
            WorkspaceRefreshGate::default(),
            gate(true, true, true, ConnState::Unknown),
        );
        let (fire, down) = workspace_refresh_step(armed, gate(true, true, true, ConnState::Down));
        assert!(!fire, "已 armed 时断掉不发");
        let (fire, _) = workspace_refresh_step(down, gate(true, true, true, ConnState::Ready));
        assert!(fire);
    }

    /// 连上之后 `/status` 再刷（`Ready → Fetching → Ready`）不再当成新连接。
    #[test]
    fn a_polling_status_refresh_does_not_refire() {
        let (_, armed) = workspace_refresh_step(
            WorkspaceRefreshGate::default(),
            gate(true, true, true, ConnState::Unknown),
        );
        let (_, ready) = workspace_refresh_step(armed, gate(true, true, true, ConnState::Ready));
        assert_eq!(
            conn_settled(StatusFetchPhase::Fetching, ConnState::Ready),
            ConnState::Ready
        );
        let (fire, _) = workspace_refresh_step(ready, gate(true, true, true, ConnState::Ready));
        assert!(!fire);
    }

    /// 相位映射：`Failed` 是「已知断了」，`Idle` 只是「还没落定」。
    #[test]
    fn failed_and_idle_are_not_the_same_connection_state() {
        assert_eq!(
            conn_settled(StatusFetchPhase::Failed, ConnState::Ready),
            ConnState::Down
        );
        assert_eq!(
            conn_settled(StatusFetchPhase::Idle, ConnState::Ready),
            ConnState::Unknown
        );
    }

    /// 离开再回到工作区视图：再刷一次。
    #[test]
    fn reopening_the_workspace_view_fires_again() {
        let (_, armed) = workspace_refresh_step(
            WorkspaceRefreshGate::default(),
            gate(true, true, true, ConnState::Ready),
        );
        let (fire, away) = workspace_refresh_step(armed, gate(true, false, true, ConnState::Ready));
        assert!(!fire);
        assert!(!away.fired);
        let (fire, _) = workspace_refresh_step(away, gate(true, true, true, ConnState::Ready));
        assert!(fire);
    }

    /// 后台 lane 连上时一次都不刷；它第一次切到前台才刷。
    #[test]
    fn a_background_lane_fires_only_on_its_first_foreground_turn() {
        let (fire, bg) = workspace_refresh_step(
            WorkspaceRefreshGate::default(),
            gate(true, true, false, ConnState::Ready),
        );
        assert!(!fire);
        let (fire, _) = workspace_refresh_step(bg, gate(true, true, false, ConnState::Ready));
        assert!(!fire);
        let (fire, _) = workspace_refresh_step(bg, gate(true, true, true, ConnState::Ready));
        assert!(fire);
    }

    /// 本地桶还没物化、或侧栏没看着工作区：连接再就绪也不发请求。
    #[test]
    fn nothing_fires_before_init_or_while_the_panel_is_hidden() {
        let (fire, _) = workspace_refresh_step(
            WorkspaceRefreshGate::default(),
            gate(false, true, true, ConnState::Ready),
        );
        assert!(!fire);
        let (fire, _) = workspace_refresh_step(
            WorkspaceRefreshGate::default(),
            gate(true, false, true, ConnState::Ready),
        );
        assert!(!fire);
    }
}
