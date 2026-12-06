use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_dom::helpers::event_target_value;

use super::toggle_switch::SettingsToggleSwitch;
use crate::api::MainLlmDraftSignals;
use crate::app::session::typography_prefs::{SESSION_CHAT_FONT_SLUGS, SESSION_UI_FONT_SLUGS};
use crate::app_prefs::THEME_SLUGS;
use crate::i18n::{self, Locale};
use crate::icon::{icon_minus, icon_plus};
use crate::settings_llm_fields::{LlmSavedPresetApplyTarget, LlmSavedPresetPicker};

/// 设置页「当前主模型」选择器（字段仅通过模型列表「+」弹窗配置）。
#[derive(Clone, Copy)]
pub(crate) struct SettingsLlmBlockBundle {
    pub locale: RwSignal<Locale>,
    pub saved_model_presets: RwSignal<Vec<crate::api::SavedModelPreset>>,
    pub llm_api_base_draft: RwSignal<String>,
    pub llm_api_base_preset_select: RwSignal<String>,
    pub llm_model_draft: RwSignal<String>,
    pub llm_temperature_draft: RwSignal<String>,
    pub llm_context_tokens_draft: RwSignal<String>,
    pub llm_thinking_mode_draft: RwSignal<String>,
    pub llm_api_key_draft: RwSignal<String>,
    pub llm_has_saved_key: RwSignal<bool>,
    pub clear_client_key_intent: RwSignal<bool>,
    /// 已保存模型下拉：设置页与弹窗须不同 id。
    pub llm_saved_preset_select_id: &'static str,
}

#[component]
fn SettingsLanguageBlock(
    locale: RwSignal<Locale>,
    appearance_locale: RwSignal<Locale>,
) -> impl IntoView {
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_language(locale.get())}</h3>
            <div class="settings-row">
                <button
                    type="button"
                    class="btn btn-secondary btn-sm"
                    class:active=move || appearance_locale.get() == Locale::ZhHans
                    on:click=move |_| appearance_locale.set(Locale::ZhHans)
                >
                    {move || i18n::settings_lang_zh(locale.get())}
                </button>
                <button
                    type="button"
                    class="btn btn-secondary btn-sm"
                    class:active=move || appearance_locale.get() == Locale::En
                    on:click=move |_| appearance_locale.set(Locale::En)
                >
                    {move || i18n::settings_lang_en(locale.get())}
                </button>
            </div>
        </div>
    }
}

#[component]
fn SettingsThemeSelectBlock(
    locale: RwSignal<Locale>,
    appearance_theme: RwSignal<String>,
    theme_select_id: &'static str,
) -> impl IntoView {
    view! {
        <div class="settings-block">
            <div class="settings-field">
                <label class="settings-field-label" for=theme_select_id>
                    {move || i18n::settings_block_theme(locale.get())}
                </label>
                <select
                    id=theme_select_id
                    class="settings-select"
                    prop:value=move || appearance_theme.get()
                    on:change=move |ev| appearance_theme.set(event_target_value(&ev))
                >
                    {THEME_SLUGS.iter().copied().map(|slug| {
                        view! {
                            <option value=slug>
                                {move || i18n::settings_theme_preset_label(locale.get(), slug)}
                            </option>
                        }
                    }).collect_view()}
                </select>
            </div>
        </div>
    }
}

#[component]
fn SettingsBgDecorBlock(
    locale: RwSignal<Locale>,
    appearance_bg_decor: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_bg(locale.get())}</h3>
            <SettingsToggleSwitch
                checked=Signal::derive(move || appearance_bg_decor.get())
                label=Signal::derive(move || i18n::settings_bg_glow(locale.get()).to_string())
                on_toggle=move || appearance_bg_decor.update(|v| *v = !*v)
                test_id="settings-bg-glow"
            />
        </div>
    }
}

#[component]
fn SettingsChatTranscriptBlock(
    locale: RwSignal<Locale>,
    show_turn_context_inject: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_chat_transcript(locale.get())}</h3>
            <SettingsInstantApplyHint locale=locale />
            <SettingsToggleSwitch
                checked=Signal::derive(move || show_turn_context_inject.get())
                label=Signal::derive(move || i18n::settings_show_turn_context_inject(locale.get()).to_string())
                on_toggle=move || show_turn_context_inject.update(|v| *v = !*v)
                test_id="settings-show-turn-context-inject"
            />
        </div>
    }
}

/// 外观：语言 / 主题 / 背景装饰（`theme_select_id`：设置页与弹窗须不同 id）。
#[component]
pub(crate) fn SettingsAppearanceBlock(
    locale: RwSignal<Locale>,
    appearance_locale: RwSignal<Locale>,
    appearance_theme: RwSignal<String>,
    appearance_bg_decor: RwSignal<bool>,
    show_turn_context_inject: RwSignal<bool>,
    theme_select_id: &'static str,
) -> impl IntoView {
    view! {
        <SettingsLanguageBlock locale=locale appearance_locale=appearance_locale />
        <SettingsThemeSelectBlock
            locale=locale
            appearance_theme=appearance_theme
            theme_select_id=theme_select_id
        />
        <SettingsBgDecorBlock locale=locale appearance_bg_decor=appearance_bg_decor />
        <SettingsChatTranscriptBlock
            locale=locale
            show_turn_context_inject=show_turn_context_inject
        />
    }
}

/// 「即时生效」标注：用于不参与「保存全部」、改完立即落盘的区块。
#[component]
pub(crate) fn SettingsInstantApplyHint(locale: RwSignal<Locale>) -> impl IntoView {
    view! {
        <p class="settings-hint">
            {move || i18n::settings_applies_immediately(locale.get())}
        </p>
    }
}

fn bearer_status_label(locale: Locale, present: bool) -> &'static str {
    if present {
        i18n::settings_web_api_bearer_status_set(locale)
    } else {
        i18n::settings_web_api_bearer_status_unset(locale)
    }
}

fn bearer_placeholder(present: bool) -> &'static str {
    if present {
        i18n::SECRET_MASK_PLACEHOLDER
    } else {
        ""
    }
}

/// 空输入点保存 = 清除本机 Bearer；只有「本来就有 token」时才是破坏性操作，
/// 本来就没配过时不该弹一次无后果的确认。
fn bearer_clear_needs_confirm(token: &str, present: bool) -> bool {
    token.trim().is_empty() && present
}

fn save_web_api_bearer(
    locale: Locale,
    draft: RwSignal<String>,
    present: RwSignal<bool>,
    feedback: RwSignal<Option<String>>,
    save_nonce: RwSignal<u64>,
    pending: RwSignal<bool>,
) {
    if pending.get_untracked() {
        return;
    }
    let token = draft.get_untracked();
    // 判定读 api 层真源而非本实例的 `present` 信号：设置页与弹窗可能各挂一个实例，
    // 各自的 `present` 只是挂载时的快照（A 清除后 B 仍为 true）。误判成 true 只多弹一次确认，
    // 误判成 false 会漏掉确认直接清除 —— 是真源才能保证不落到危险的那一侧。
    if bearer_clear_needs_confirm(&token, crate::api::web_api_bearer_token_is_set()) {
        pending.set(true);
        spawn_local(async move {
            let ok = crate::confirm_dialog::confirm_in_page(
                i18n::settings_web_api_bearer_clear_confirm(locale),
                i18n::settings_web_api_bearer_clear_ok(locale),
                i18n::ide_confirm_cancel(locale),
            )
            .await;
            pending.set(false);
            if ok {
                apply_web_api_bearer(locale, String::new(), draft, present, feedback, save_nonce)
                    .await;
            }
        });
        return;
    }
    spawn_local(async move {
        apply_web_api_bearer(locale, token, draft, present, feedback, save_nonce).await;
    });
}

/// 真正写 token 的路径（确认与否都走这里，保证两条分支只有「是否先确认」之别）。
async fn apply_web_api_bearer(
    locale: Locale,
    token: String,
    draft: RwSignal<String>,
    present: RwSignal<bool>,
    feedback: RwSignal<Option<String>>,
    save_nonce: RwSignal<u64>,
) {
    match crate::api::set_web_api_bearer_token_async(&token).await {
        Ok(kind) => {
            draft.set(String::new());
            present.set(crate::api::web_api_bearer_token_is_set());
            let cleared = token.trim().is_empty();
            let msg = if cleared {
                i18n::settings_web_api_bearer_cleared(locale).to_string()
            } else if kind == crate::api::PersistKind::BrowserInsecure {
                i18n::settings_web_api_bearer_saved_browser_insecure(locale).to_string()
            } else {
                i18n::settings_web_api_bearer_saved(locale).to_string()
            };
            feedback.set(Some(msg));
            // 仅非空保存后触发壳层恢复（重试 /status、水合）；清空时不乐观清错、不拉水合。
            if !cleared {
                save_nonce.update(|n| *n = n.saturating_add(1));
            }
        }
        Err(e) => {
            feedback.set(Some(e));
        }
    }
}

/// Bearer 的「保存」按钮。
///
/// 单独拆成组件：留在 `SettingsWebApiBearerBlock` 里会让该函数的 CCN 触到门禁上限。
#[component]
fn SettingsWebApiBearerSaveButton(
    locale: RwSignal<Locale>,
    draft: RwSignal<String>,
    present: RwSignal<bool>,
    feedback: RwSignal<Option<String>>,
    save_nonce: RwSignal<u64>,
    pending: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class="btn btn-primary btn-sm"
            data-testid="settings-web-api-bearer-save"
            prop:disabled=move || pending.get()
            on:click=move |_| {
                save_web_api_bearer(
                    locale.get_untracked(),
                    draft,
                    present,
                    feedback,
                    save_nonce,
                    pending,
                );
            }
        >
            {move || i18n::settings_web_api_bearer_save(locale.get())}
        </button>
    }
}

/// 局域网 / 非回环 `serve`：把与 `CM_WEB_API_BEARER_TOKEN` 相同的共享密钥写入本页请求头。
#[component]
pub(crate) fn SettingsWebApiBearerBlock(
    locale: RwSignal<Locale>,
    /// `<input id=…>`：设置页与弹窗可能同时挂载，须用不同 id。
    input_id: &'static str,
    /// 保存后递增，触发壳层重新拉取 `/status` 等。
    save_nonce: RwSignal<u64>,
) -> impl IntoView {
    let draft = RwSignal::new(String::new());
    let feedback = RwSignal::new(None::<String>);
    let present = RwSignal::new(crate::api::web_api_bearer_token_is_set());
    // 确认框 / 保存请求在途时禁用按钮，避免连点推多个请求。
    let save_pending = RwSignal::new(false);

    view! {
        <div
            class="settings-block settings-block--emphasis"
            data-testid="settings-web-api-bearer-block"
        >
            <h3 class="settings-block-title">
                {move || i18n::settings_block_web_api_bearer(locale.get())}
            </h3>
            <SettingsInstantApplyHint locale=locale />
            <p class="settings-status-line" data-testid="settings-web-api-bearer-status">
                {move || bearer_status_label(locale.get(), present.get())}
            </p>
            <div class="settings-field">
                <label class="settings-field-label" for=input_id>
                    {move || i18n::settings_web_api_bearer_label(locale.get())}
                </label>
                <input
                    id=input_id
                    class="settings-text-input"
                    type="password"
                    autocomplete="off"
                    data-testid="settings-web-api-bearer-input"
                    prop:value=move || draft.get()
                    prop:placeholder=move || bearer_placeholder(present.get())
                    on:input=move |ev| draft.set(event_target_value(&ev))
                />
            </div>
            <SettingsWebApiBearerSaveButton
                locale=locale
                draft=draft
                present=present
                feedback=feedback
                save_nonce=save_nonce
                pending=save_pending
            />
            <Show when=move || feedback.get().is_some()>
                <p class="settings-save-feedback" role="status" data-testid="settings-web-api-bearer-feedback">
                    {move || feedback.get().unwrap_or_default()}
                </p>
            </Show>
        </div>
    }
}

/// 校验（http/https 前缀）并保存 API 基址；反馈与 dirty nonce 一并更新。
///
/// `scope` 是**显式**带进来的那一份 holder（#558）：调用方传前台默认的那份，将来每条
/// lane 各传自己的，这一层不用改。
fn save_api_base_click(
    scope: crate::api::connection_scope::ScopeHolder,
    locale: RwSignal<Locale>,
    draft: RwSignal<String>,
    feedback: RwSignal<Option<String>>,
    save_nonce: RwSignal<u64>,
) {
    let loc = locale.get_untracked();
    let raw = draft.get_untracked();
    let trimmed = raw.trim();
    if !trimmed.is_empty() && !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        feedback.set(Some(i18n::settings_api_base_invalid(loc).to_string()));
        return;
    }
    crate::api::set_api_base_url_with(&scope, trimmed);
    let normalized = scope.api_base();
    // 同步响应式镜像：状态栈的「连接」chip 据此换字。真源是 `api::connection_scope`
    // 的 `ScopeHolder`（#558 起值住在它里面，不再直接躺在 thread_local）—— 这里只把
    // 「刚改过」这件事广播出去，避免两处各读一份。
    if let Some(shell) = crate::app::shell::runtime_context::try_chat_shell_ctx() {
        shell.api_base.set(normalized.clone());
    }
    draft.set(normalized.clone());
    let cleared = normalized.is_empty();
    feedback.set(Some(if cleared {
        i18n::settings_api_base_cleared(loc).to_string()
    } else {
        i18n::settings_api_base_saved(loc).to_string()
    }));
    save_nonce.update(|n| *n = n.saturating_add(1));
}

/// 跨 Origin：指向远程 `serve` 的 API 基址（空 = 同 Origin）。
#[component]
pub(crate) fn SettingsApiBaseBlock(
    locale: RwSignal<Locale>,
    input_id: &'static str,
    save_nonce: RwSignal<u64>,
) -> impl IntoView {
    let draft = RwSignal::new(crate::api::api_base_url());
    let feedback = RwSignal::new(None::<String>);
    // #558：设置页是「前台天然唯一」的调用点，所以取前台默认的那一份 holder。
    // 写成显式参数之后，将来每条 lane 各带自己的 holder 只改这一行。
    let scope = crate::api::connection_scope::active_holder();

    view! {
        <div
            class="settings-block settings-block--emphasis"
            data-testid="settings-api-base-block"
        >
            <SettingsInstantApplyHint locale=locale />
            <div class="settings-field">
                <label class="settings-field-label" for=input_id>
                    {move || i18n::settings_block_api_base(locale.get())}
                </label>
                <input
                    id=input_id
                    class="settings-text-input"
                    type="url"
                    autocomplete="off"
                    placeholder="http://127.0.0.1:8080"
                    data-testid="settings-api-base-input"
                    prop:value=move || draft.get()
                    on:input=move |ev| draft.set(event_target_value(&ev))
                />
            </div>
            <button
                type="button"
                class="btn btn-primary btn-sm"
                data-testid="settings-api-base-save"
                on:click=move |_| {
                    save_api_base_click(scope.clone(), locale, draft, feedback, save_nonce);
                }
            >
                {move || i18n::settings_api_base_save(locale.get())}
            </button>
            <Show when=move || feedback.get().is_some()>
                <p class="settings-save-feedback" role="status" data-testid="settings-api-base-feedback">
                    {move || feedback.get().unwrap_or_default()}
                </p>
            </Show>
        </div>
    }
}

/// Connection 段的「新建连接窗口」（桌面多窗口）。
///
/// 只有一个按钮，且**不读**旁边 `SettingsApiBaseBlock` 的 draft：那个 block 的语义是
/// 「改**当前窗口**连谁」，本按钮是「再开一个窗口走连接页」，吃同一个 draft 会让两个
/// 动作看起来是一回事。
///
/// 非桌面壳（Android / Web 共用同一份 WASM）不渲染：`open_connect_window` 只存在于桌面壳，
/// 浏览器里没有 `__TAURI__`，点了就是静默无事 —— 藏起来比留一个没反应的按钮好。
#[component]
pub(crate) fn SettingsConnectionNewWindowBlock(locale: RwSignal<Locale>) -> impl IntoView {
    // #561 决策：多 lane 只给宽屏 —— 窄屏（含 Android）不留这条入口，否则「保持单连接
    // 语义」只剩一句口号（左栏已 gate 掉，这里还能建第二条）。
    let narrow = crate::app::shell::runtime_context::narrow_viewport_or_wide();
    view! {
        <Show when=move || crate::tauri_shell::tauri_shell_available()>
            <Show when=move || !narrow.get()>
                <div class="settings-block" data-testid="settings-connection-new-window-block">
                    <h3 class="settings-block-title">
                        {move || i18n::settings_connection_new_window_title(locale.get())}
                    </h3>
                    <p class="settings-hint">
                        {move || i18n::settings_connection_new_window_hint(locale.get())}
                    </p>
                    <button
                        type="button"
                        class="btn btn-primary btn-sm"
                        data-testid="settings-connection-new-window"
                        // #561 S2：连接 = 在当前窗口新建一条 lane（不再开新 WebView，§6.7）。
                        on:click=move |_| crate::app::lane_actions::new_lane(None, None)
                    >
                        {move || i18n::settings_connection_new_window(locale.get())}
                    </button>
                </div>
            </Show>
        </Show>
    }
}

#[component]
pub(crate) fn SettingsLlmBlock(bundle: SettingsLlmBlockBundle) -> impl IntoView {
    let SettingsLlmBlockBundle {
        locale,
        saved_model_presets,
        llm_api_base_draft,
        llm_api_base_preset_select,
        llm_model_draft,
        llm_temperature_draft,
        llm_context_tokens_draft,
        llm_thinking_mode_draft,
        llm_api_key_draft,
        llm_has_saved_key,
        clear_client_key_intent,
        llm_saved_preset_select_id,
    } = bundle;
    let main_drafts = MainLlmDraftSignals {
        llm_api_base_draft,
        llm_api_base_preset_select,
        llm_model_draft,
        llm_temperature_draft,
        llm_context_tokens_draft,
        llm_thinking_mode_draft,
    };
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_llm(locale.get())}</h3>
            <LlmSavedPresetPicker
                locale
                saved_model_presets=saved_model_presets
                pick_target=LlmSavedPresetApplyTarget::Main(
                    main_drafts,
                    llm_api_key_draft,
                    llm_has_saved_key,
                    clear_client_key_intent,
                )
                select_id=llm_saved_preset_select_id
            />
        </div>
    }
}

/// 设置页「执行器 LLM」区块信号。
#[derive(Clone, Copy)]
pub(crate) struct SettingsExecutorLlmBlockBundle {
    pub locale: RwSignal<Locale>,
    pub saved_model_presets: RwSignal<Vec<crate::api::SavedModelPreset>>,
    pub executor_llm_api_base_draft: RwSignal<String>,
    pub executor_llm_api_base_preset_select: RwSignal<String>,
    pub executor_llm_model_draft: RwSignal<String>,
    pub executor_llm_api_key_draft: RwSignal<String>,
    pub executor_llm_has_saved_key: RwSignal<bool>,
    pub clear_executor_key_intent: RwSignal<bool>,
    pub executor_saved_preset_select_id: &'static str,
}

#[component]
pub(crate) fn SettingsExecutorLlmBlock(bundle: SettingsExecutorLlmBlockBundle) -> impl IntoView {
    let SettingsExecutorLlmBlockBundle {
        locale,
        saved_model_presets,
        executor_llm_api_base_draft,
        executor_llm_api_base_preset_select,
        executor_llm_model_draft,
        executor_llm_api_key_draft,
        executor_llm_has_saved_key,
        clear_executor_key_intent,
        executor_saved_preset_select_id,
    } = bundle;
    let exec_drafts = crate::api::ExecutorLlmDraftSignals {
        executor_llm_api_base_draft,
        executor_llm_api_base_preset_select,
        executor_llm_model_draft,
    };
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_executor_llm(locale.get())}</h3>
            <LlmSavedPresetPicker
                locale
                saved_model_presets=saved_model_presets
                pick_target=LlmSavedPresetApplyTarget::Executor(
                    exec_drafts,
                    executor_llm_api_key_draft,
                    executor_llm_has_saved_key,
                    clear_executor_key_intent,
                )
                select_id=executor_saved_preset_select_id
            />
        </div>
    }
}

#[component]
pub(crate) fn SettingsToolsBlock(
    locale: RwSignal<Locale>,
    readonly_tool_ttl_cache_follow_server: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_tools_readonly_ttl_block_title(locale.get())}</h3>
            <SettingsToggleSwitch
                checked=Signal::derive(move || readonly_tool_ttl_cache_follow_server.get())
                label=Signal::derive(move || {
                    i18n::settings_tools_readonly_ttl_cache_label(locale.get()).to_string()
                })
                on_toggle=move || {
                    readonly_tool_ttl_cache_follow_server.update(|v| *v = !*v);
                }
                test_id="settings-tools-ttl-follow-server"
            />
        </div>
    }
}

/// 设置页「会话」区块中的字体下拉绑定（`id` 须与弹窗等非冲突）。
#[derive(Clone, Copy)]
pub(crate) struct SettingsSessionTypographyBundle {
    pub session_ui_font: RwSignal<String>,
    pub session_chat_font: RwSignal<String>,
    pub session_chat_font_size: RwSignal<f64>,
    pub ui_select_id: &'static str,
    pub chat_select_id: &'static str,
    /// 字号数值展示节点 id（供 label `for` 关联）。
    pub chat_size_value_id: &'static str,
}

fn spawn_session_sqlite_toggle(
    checked: bool,
    locale: Locale,
    refresh_status: Arc<dyn Fn() + Send + Sync>,
    session_switch_busy: RwSignal<bool>,
    session_switch_feedback: RwSignal<Option<String>>,
) {
    spawn_local(async move {
        session_switch_busy.set(true);
        session_switch_feedback.set(None);
        match crate::api::post_session_conversation_store(checked, locale).await {
            Ok(r) => {
                session_switch_feedback.set(Some(r.message));
                refresh_status();
            }
            Err(e) => session_switch_feedback.set(Some(e)),
        }
        session_switch_busy.set(false);
    });
}

/// 会话存储开关的 checked 信号（从状态数据派生）。
fn session_storage_active_signal(status: RwSignal<Option<crate::api::StatusData>>) -> Signal<bool> {
    Signal::derive(move || {
        status
            .get()
            .map(|s| s.conversation_store_sqlite_active)
            .unwrap_or(false)
    })
}

/// 会话存储开关的 disabled 信号（请求中或未配置 sqlite 路径时禁用）。
fn session_storage_disabled_signal(
    status: RwSignal<Option<crate::api::StatusData>>,
    busy: RwSignal<bool>,
) -> Signal<bool> {
    Signal::derive(move || {
        busy.get()
            || !status
                .get()
                .map(|s| s.conversation_store_sqlite_path_configured)
                .unwrap_or(false)
    })
}

/// 会话存储开关切换：计算目标状态并发起切换请求。
fn toggle_session_storage(
    status: RwSignal<Option<crate::api::StatusData>>,
    locale: RwSignal<Locale>,
    refresh_status: Arc<dyn Fn() + Send + Sync>,
    session_switch_busy: RwSignal<bool>,
    session_switch_feedback: RwSignal<Option<String>>,
) {
    let next = !status
        .get()
        .map(|s| s.conversation_store_sqlite_active)
        .unwrap_or(false);
    spawn_session_sqlite_toggle(
        next,
        locale.get_untracked(),
        refresh_status,
        session_switch_busy,
        session_switch_feedback,
    );
}

#[component]
fn SettingsSessionStorageBlock(
    locale: RwSignal<Locale>,
    status_data: RwSignal<Option<crate::api::StatusData>>,
    refresh_status: Arc<dyn Fn() + Send + Sync>,
    session_switch_feedback: RwSignal<Option<String>>,
    session_switch_busy: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_session_storage(locale.get())}</h3>
            <SettingsInstantApplyHint locale=locale />
            <SettingsToggleSwitch
                checked=session_storage_active_signal(status_data)
                label=Signal::derive(move || {
                    i18n::settings_session_sqlite_toggle_label(locale.get()).to_string()
                })
                disabled=session_storage_disabled_signal(status_data, session_switch_busy)
                on_toggle=move || {
                    toggle_session_storage(
                        status_data,
                        locale,
                        Arc::clone(&refresh_status),
                        session_switch_busy,
                        session_switch_feedback,
                    );
                }
                test_id="settings-session-storage"
            />
            <Show when=move || {
                !status_data
                    .get()
                    .map(|s| s.conversation_store_sqlite_path_configured)
                    .unwrap_or(false)
            }>
                <p class="settings-intro">{move || {
                    i18n::settings_session_sqlite_unconfigured_hint(locale.get())
                }}</p>
            </Show>
            <Show when=move || session_switch_busy.get()>
                <p class="settings-intro">{move || i18n::settings_session_switch_busy(locale.get())}</p>
            </Show>
            <Show when=move || session_switch_feedback.get().is_some()>
                <p class="settings-save-feedback">{move || {
                    session_switch_feedback.get().unwrap_or_default()
                }}</p>
            </Show>
        </div>
    }
}

#[derive(Clone, Copy)]
enum SessionFontFieldKind {
    Ui,
    Chat,
}

impl SessionFontFieldKind {
    const fn slugs(self) -> &'static [&'static str] {
        match self {
            Self::Ui => SESSION_UI_FONT_SLUGS,
            Self::Chat => SESSION_CHAT_FONT_SLUGS,
        }
    }

    fn label(self, l: Locale) -> &'static str {
        match self {
            Self::Ui => i18n::settings_session_ui_font_label(l),
            Self::Chat => i18n::settings_session_chat_font_label(l),
        }
    }
}

#[component]
fn SettingsSessionFontSelectRow(
    locale: RwSignal<Locale>,
    kind: SessionFontFieldKind,
    value: RwSignal<String>,
    select_id: &'static str,
) -> impl IntoView {
    let slugs = kind.slugs();
    view! {
        <div class="settings-field">
            <label class="settings-field-label" for=select_id>
                {move || kind.label(locale.get())}
            </label>
            <select
                id=select_id
                class="settings-select"
                prop:value=move || value.get()
                on:change=move |ev| {
                    value.set(event_target_value(&ev));
                }
            >
                {slugs.iter().copied().map(|slug| {
                    view! {
                        <option value=slug>
                            {move || i18n::settings_session_font_slug_label(locale.get(), slug)}
                        </option>
                    }
                }).collect_view()}
            </select>
        </div>
    }
}

#[component]
fn SettingsSessionTypographyBlock(
    locale: RwSignal<Locale>,
    typography: SettingsSessionTypographyBundle,
) -> impl IntoView {
    let SettingsSessionTypographyBundle {
        session_ui_font,
        session_chat_font,
        session_chat_font_size,
        ui_select_id,
        chat_select_id,
        chat_size_value_id,
    } = typography;
    let size_label_id = format!("{chat_size_value_id}-label");
    let size_label_id_for_group = size_label_id.clone();
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_session_typography(locale.get())}</h3>
            <SettingsInstantApplyHint locale=locale />
            <SettingsSessionFontSelectRow
                locale=locale
                kind=SessionFontFieldKind::Ui
                value=session_ui_font
                select_id=ui_select_id
            />
            <SettingsSessionFontSelectRow
                locale=locale
                kind=SessionFontFieldKind::Chat
                value=session_chat_font
                select_id=chat_select_id
            />
            <div class="settings-field">
                <span class="settings-field-label" id=size_label_id>
                    {move || i18n::settings_session_chat_font_size_label(locale.get())}
                </span>
                <div
                    class="settings-font-size-stepper"
                    role="group"
                    prop:aria-labelledby=size_label_id_for_group
                >
                    <button
                        type="button"
                        class="btn btn-secondary btn-icon settings-font-size-stepper-btn"
                        prop:disabled=move || {
                            session_chat_font_size.get()
                                <= crate::app::session::typography_prefs::SESSION_CHAT_FONT_SIZE_MIN
                        }
                        prop:aria-label=move || {
                            i18n::settings_session_chat_font_size_decrease(locale.get())
                        }
                        on:click=move |_| {
                            let next = session_chat_font_size.get_untracked() - 1.0;
                            session_chat_font_size.set(
                                crate::app::session::typography_prefs::clamp_session_chat_font_size(next),
                            );
                        }
                    >
                        {icon_minus("")}
                    </button>
                    <output
                        id=chat_size_value_id
                        class="settings-font-size-stepper-value"
                        prop:aria-live="polite"
                    >
                        {move || {
                            format!("{} px", session_chat_font_size.get().round() as i32)
                        }}
                    </output>
                    <button
                        type="button"
                        class="btn btn-secondary btn-icon settings-font-size-stepper-btn"
                        prop:disabled=move || {
                            session_chat_font_size.get()
                                >= crate::app::session::typography_prefs::SESSION_CHAT_FONT_SIZE_MAX
                        }
                        prop:aria-label=move || {
                            i18n::settings_session_chat_font_size_increase(locale.get())
                        }
                        on:click=move |_| {
                            let next = session_chat_font_size.get_untracked() + 1.0;
                            session_chat_font_size.set(
                                crate::app::session::typography_prefs::clamp_session_chat_font_size(next),
                            );
                        }
                    >
                        {icon_plus("")}
                    </button>
                </div>
            </div>
        </div>
    }
}

#[component]
pub(crate) fn SettingsSessionBlock(
    locale: RwSignal<Locale>,
    status_data: RwSignal<Option<crate::api::StatusData>>,
    refresh_status: Arc<dyn Fn() + Send + Sync>,
    session_switch_feedback: RwSignal<Option<String>>,
    session_switch_busy: RwSignal<bool>,
    typography: SettingsSessionTypographyBundle,
) -> impl IntoView {
    view! {
        <SettingsSessionStorageBlock
            locale=locale
            status_data=status_data
            refresh_status=refresh_status
            session_switch_feedback=session_switch_feedback
            session_switch_busy=session_switch_busy
        />
        <SettingsSessionTypographyBlock locale=locale typography=typography />
    }
}

#[component]
pub(crate) fn SettingsShortcutsBlock(
    locale: RwSignal<Locale>,
    body_class: &'static str,
) -> impl IntoView {
    view! {
        <div class="settings-block">
            <h3 class="settings-block-title">{move || i18n::settings_block_shortcuts(locale.get())}</h3>
            <p class=body_class>{move || i18n::settings_shortcuts_body(locale.get())}</p>
        </div>
    }
}

#[cfg(test)]
#[path = "sections_tests.rs"]
mod tests;
