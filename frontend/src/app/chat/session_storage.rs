//! 会话列表：首启从 **`/user-data`** 载入、`GET /web-ui` 一次同步、变更写回服务端。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::fetch_web_ui_config;
use crate::api::fetch_workspace;
use crate::api::user_data::{put_current_web_sessions_json, sessions_put_body_json};
use crate::chat_session_state::ChatSessionSignals;

use super::hydrate::session::bump_session_hydrate_nonce;
use crate::api::client_llm_storage::hydrate_client_llm_from_server;
use crate::app::session::workspace_partition::{
    prepare_cold_start_session_list, record_memory_sessions_partition,
};
use crate::i18n::Locale;
use crate::stream_text_overlay::sessions_snapshot_with_stream_overlay_merged;
use crate::user_data_bootstrap::load_web_sessions_on;
use crate::user_prefs_sync::wire_load_user_prefs_from_server;
use crate::user_prefs_sync_state::user_prefs_load_attempt_finished;

const PERSIST_SESSIONS_DEBOUNCE_MS: u32 = 400;

/// 流结束后立即发起一次可跨页面刷新的持久化；常规变更仍由防抖 Effect 兜底。
pub(crate) fn persist_chat_sessions_at_stream_end(chat: ChatSessionSignals, loc: Locale) {
    use crate::app::session::workspace_partition::{session_persist_epoch, session_persist_put_ok};
    if !crate::app::session::workspace_partition::session_persist_allowed() {
        return;
    }
    let epoch = session_persist_epoch();
    let aid = chat.active_id.get_untracked();
    if aid.is_empty() {
        return;
    }
    // 在 `with_untracked` 里序列化：会话表只借用，不为跨 `await` 深拷贝整表（#752）。
    let json = chat.sessions.with_untracked(|list| {
        let overlay = chat.stream_text_overlay.get_untracked();
        let merged = sessions_snapshot_with_stream_overlay_merged(list, overlay.as_ref());
        sessions_put_body_json(&merged, Some(aid.as_str()))
    });
    let Ok(json) = json else {
        return;
    };
    spawn_local(async move {
        if !session_persist_put_ok(epoch) {
            return;
        }
        let _ = put_current_web_sessions_json(&json, true, loc).await;
    });
}

/// 首次渲染时从 `/user-data` 加载会话列表；活动会话固定为空聊天（不恢复上次会话 / 工作区绑定）。
pub fn wire_initial_sessions_from_storage(app: crate::app::app_signals::AppSignals) {
    let initialized = app.initialized;
    let sessions = app.chat.sessions;
    let active_id = app.chat.active_id;
    let draft = app.chat_composer.draft;
    let locale = app.shell_ui.locale;
    let chat = app.chat;
    // #569：每条 lane 首屏的会话桶要读**它自己那台** serve。
    let scope = app.scope.clone();

    wire_load_user_prefs_from_server(app.clone());
    let prefs_sync_phase = app.workspace.user_prefs_sync_phase;
    Effect::new(move |_| {
        if initialized.get() {
            return;
        }
        let loc = locale.get_untracked();
        let scope = scope.clone();
        spawn_local(async move {
            // LLM 覆盖 / 密钥状态 与 会话列表并行，缩短门闸；prefs（含只读 TTL）另路由行。
            let ((), ((list, _aid), ws_outcome)) = futures_util::future::join(
                hydrate_client_llm_from_server(loc),
                futures_util::future::join(
                    load_web_sessions_on(&scope, loc),
                    fetch_workspace(&crate::api::connection_scope::active_holder(), None, loc),
                ),
            )
            .await;
            if let Ok(wd) = ws_outcome {
                record_memory_sessions_partition(wd.path.as_str());
            } else {
                // 工作区探测失败也登记空路径桶，避免 initialized 后误走破坏性同仓 GET。
                record_memory_sessions_partition("");
            }
            let (list, pick, d) = prepare_cold_start_session_list(list, loc);
            sessions.set(list);
            active_id.set(pick);
            draft.set(d);
            // 等 prefs 落地后再 `initialized`，避免首条聊天用默认只读 TTL（false→附带 0）。
            for _ in 0..250 {
                if user_prefs_load_attempt_finished(prefs_sync_phase.get_untracked()) {
                    break;
                }
                TimeoutFuture::new(20).await;
            }
            initialized.set(true);
            bump_session_hydrate_nonce(chat);
        });
    });
}

/// 初始化完成后拉取一次 **`GET /web-ui`**，同步 Markdown / 助手过滤开关。
pub fn wire_web_ui_config_once_after_init(
    initialized: RwSignal<bool>,
    web_ui_config_loaded: RwSignal<bool>,
    markdown_render: RwSignal<bool>,
    apply_assistant_display_filters: RwSignal<bool>,
    locale: RwSignal<Locale>,
) {
    Effect::new({
        move |_| {
            if !initialized.get() || web_ui_config_loaded.get() {
                return;
            }
            web_ui_config_loaded.set(true);
            let locale_val = locale.get_untracked();
            spawn_local(async move {
                if let Ok(c) = fetch_web_ui_config(locale_val).await {
                    markdown_render.set(c.markdown_render);
                    apply_assistant_display_filters.set(c.apply_assistant_display_filters);
                }
            });
        }
    });
}

/// 会话或活动 id 变化时写回 **`PUT /user-data/workspaces/current/sessions`**（防抖）。
///
/// **不订阅 `stream_overlay_revision`**（#752 B 的拍板）：流式期间每个 delta 都 bump 它，
/// 而一次落盘要把整份会话表序列化成 JSON 再 PUT（O(总文本)），每停顿 >400ms 就来一次。
/// 流式正文因此改由两条兜底：
/// 1. `persist_chat_sessions_at_stream_end` —— `on_done` 的 keepalive PUT；
/// 2. **结构变更**（会话增删改名、工具行提交、终态收口写回 `sessions`）仍会触发本 Effect，
///    并把当时的 overlay 一并合并落盘（中止 / 出错两条终态都走这条路）。
///
/// 代价（已知、已拍板）：流式中途崩溃 / 被杀丢本轮正文（服务端 conversation 仍在，
/// 重载走水合）。**别**为了“更保险”把 revision 订阅加回来 —— 先看 #752 的取舍记录。
pub fn wire_persist_chat_sessions(
    initialized: RwSignal<bool>,
    chat: ChatSessionSignals,
    locale: RwSignal<Locale>,
) {
    let sessions = chat.sessions;
    let active_id = chat.active_id;
    let stream_text_overlay = chat.stream_text_overlay;
    let debounce_tick = StoredValue::new(Arc::new(AtomicU64::new(0)));
    Effect::new(move |_| {
        if !initialized.get() {
            return;
        }
        // 只建立依赖、不要值：`get()` 会克隆整份会话表（全部消息正文），`.with` 不克隆（#741 ③）。
        sessions.with(|_| ());
        let _ = active_id.get();
        let ctr = debounce_tick.get_value();
        let prev = ctr.fetch_add(1, Ordering::Relaxed);
        let tick = prev.wrapping_add(1);
        let ctr2 = Arc::clone(&ctr);
        spawn_local(async move {
            TimeoutFuture::new(PERSIST_SESSIONS_DEBOUNCE_MS).await;
            if ctr2.load(Ordering::Relaxed) != tick {
                return;
            }
            if !initialized.get_untracked() {
                return;
            }
            use crate::app::session::workspace_partition::{
                session_persist_epoch, session_persist_put_ok,
            };
            if !crate::app::session::workspace_partition::session_persist_allowed() {
                return;
            }
            let epoch = session_persist_epoch();
            let aid = active_id.get_untracked();
            if aid.is_empty() {
                return;
            }
            let loc = locale.get_untracked();
            if !session_persist_put_ok(epoch) {
                return;
            }
            // 在 `with_untracked` 里序列化：会话表只借用，不为跨 `await` 深拷贝整表（#752）。
            let json = sessions.with_untracked(|list| {
                let overlay = stream_text_overlay.get_untracked();
                let merged = sessions_snapshot_with_stream_overlay_merged(list, overlay.as_ref());
                sessions_put_body_json(&merged, Some(aid.as_str()))
            });
            let Ok(json) = json else {
                return;
            };
            let _ = put_current_web_sessions_json(&json, false, loc).await;
        });
    });
}
