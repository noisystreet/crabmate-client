//! 会话首启、Web UI 展示偏好、服务端水合、会话列表持久化（从 `app/mod.rs` 迁入，阶段 B）。
//!
//! 调用顺序与原先在 `App` 内一致：**首启会话 → Web UI 一次配置 → 水合 → 持久化**。与 [`crate::app::app_bootstrap_phase::AppBootstrapPhase`] 对应的门闸见 [`super::super::hydrate::session_hydrate::wire_session_hydration`] 等处的 `derive` 检查。

use leptos::prelude::*;

use super::super::hydrate::session_hydrate::wire_session_hydration;
use super::super::session_storage::{
    wire_initial_sessions_from_storage, wire_persist_chat_sessions,
    wire_web_ui_config_once_after_init,
};
use crate::app::shell::status::tasks_state::StatusTasksSignals;
use crate::chat_session_state::ChatSessionSignals;
use crate::i18n::Locale;
/// `wire_chat_session_lifecycle_effects` 的输入（聚合壳级 RwSignal，避免长参数列表）。
pub(crate) struct WireChatSessionLifecycleEffectsArgs {
    pub initialized: RwSignal<bool>,
    pub locale: RwSignal<Locale>,
    pub web_ui_config_loaded: RwSignal<bool>,
    pub markdown_render: RwSignal<bool>,
    pub apply_assistant_display_filters: RwSignal<bool>,
    pub chat_session: ChatSessionSignals,
    pub selected_agent_role: RwSignal<Option<String>>,
    pub agent_role_user_override: RwSignal<bool>,
    pub selected_session_mode: RwSignal<String>,
    pub session_mode_user_override: RwSignal<bool>,
    pub status_tasks: StatusTasksSignals,
    pub app: crate::app::app_signals::AppSignals,
}

impl WireChatSessionLifecycleEffectsArgs {
    /// 从 [`crate::app::app_signals::AppSignals`] 单点组装。
    #[must_use]
    pub fn from_app_signals(app: &crate::app::app_signals::AppSignals) -> Self {
        Self {
            initialized: app.initialized,
            locale: app.shell_ui.locale,
            web_ui_config_loaded: app.shell_ui.web_ui_config_loaded,
            markdown_render: app.shell_ui.markdown_render,
            apply_assistant_display_filters: app.shell_ui.apply_assistant_display_filters,
            chat_session: app.chat,
            selected_agent_role: app.llm_settings.selected_agent_role,
            agent_role_user_override: app.llm_settings.agent_role_user_override,
            selected_session_mode: app.llm_settings.selected_session_mode,
            session_mode_user_override: app.llm_settings.session_mode_user_override,
            status_tasks: app.to_status_tasks(),
            app: app.clone(),
        }
    }
}

/// 注册与「会话生命周期 + 展示偏好」相关的壳级 `wire_*`（不含纯主题/侧栏宽度等）。
pub(crate) fn wire_chat_session_lifecycle_effects(args: WireChatSessionLifecycleEffectsArgs) {
    let WireChatSessionLifecycleEffectsArgs {
        initialized,
        locale,
        web_ui_config_loaded,
        markdown_render,
        apply_assistant_display_filters,
        chat_session,
        selected_agent_role,
        agent_role_user_override,
        selected_session_mode,
        session_mode_user_override,
        status_tasks,
        app,
    } = args;
    let status_err = app.stream.status_err;
    // 先取出权限意图相关信号：`wire_initial_sessions_from_storage` 会消费 `app`。
    let permission_owner = app.llm_settings.permission_intent_owner;
    let permission_level = app.llm_settings.selected_permission_level;

    wire_initial_sessions_from_storage(app);

    // 切会话就清空权限意图与它的归属：等级是**会话级**属性，带过去会让用户在毫无察觉的
    // 情况下用错档跑工具（低档会报错，高档出事不可逆）。
    //
    // 刻意不挂在水合回调里：同一个会话的回前台、流收尾都会重新水合
    // （`bump_session_hydrate_nonce`），在那里清会把用户刚选的档误清掉。这里只看
    // 「当前会话 id 是否还是意图归属的那个」，与请求时序无关。
    {
        let owner = permission_owner;
        let level = permission_level;
        let active_id = chat_session.active_id;
        Effect::new(move |_| {
            let current = active_id.get();
            let Some(owner_id) = owner.get_untracked() else {
                // 从没选过：`None` 本身就是「沿用会话持久值」，无需清理。
                return;
            };
            if owner_id != current {
                level.set(None);
                owner.set(None);
            }
        });
    }
    wire_web_ui_config_once_after_init(
        initialized,
        web_ui_config_loaded,
        markdown_render,
        apply_assistant_display_filters,
        locale,
    );

    wire_session_hydration(
        crate::app::chat::hydrate::session_hydrate::WireSessionHydrationArgs {
            initialized,
            web_ui_config_loaded,
            chat: chat_session,
            locale,
            selected_agent_role,
            agent_role_user_override,
            selected_session_mode,
            session_mode_user_override,
            status_tasks,
            status_err,
        },
    );

    let last_active_id = StoredValue::new(None::<String>);
    Effect::new(move |_| {
        let id = chat_session.active_id.get();
        let prev = last_active_id.get_value();
        if prev.as_deref().is_some_and(|p| p != id.as_str()) {
            agent_role_user_override.set(false);
            session_mode_user_override.set(false);
        }
        last_active_id.set_value(Some(id));
    });

    wire_persist_chat_sessions(initialized, chat_session, locale);
}
