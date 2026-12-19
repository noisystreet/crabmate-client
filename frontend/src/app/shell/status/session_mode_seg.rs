//! 底栏 Ask / Plan / Act 模式选择（自定义上拉子菜单，替代三段按钮）。
//!
//! 与 [`StatusAgentRoleMenu`] 同理：Tauri / WebKit 在窗口底栏渲染原生下拉易被裁剪，
//! 菜单经 [`Portal`] 挂到 `document.body`，并用 **`position: fixed`** 锚定触发按钮，
//! 避免 `.shell-main { overflow: hidden }` 与 `.status-chips { overflow-y: hidden }` 裁切。

use crabmate_client_api::session_mode::is_known_mode;
use leptos::html;
use leptos::portal::Portal;
use leptos::prelude::*;
use leptos_dom::helpers::request_animation_frame;
use wasm_bindgen::JsCast;

use crate::app::session::ops::{make_message_id, message_created_ms, patch_active_session};
use crate::chat_session_state::ChatSessionSignals;
use crate::i18n::{self, Locale};
use crate::icon::icon_chevron_down;
use crate::storage::StoredMessage;

const MODES: [(&str, &str); 3] = [("ask", "Ask"), ("plan", "Plan"), ("act", "Act")];

#[derive(Clone, Copy)]
pub struct SessionModeSegProps {
    pub locale: RwSignal<Locale>,
    pub chat: ChatSessionSignals,
    pub selected_session_mode: RwSignal<String>,
    pub session_mode_user_override: RwSignal<bool>,
    pub menu_open: RwSignal<bool>,
}

#[derive(Clone, Copy)]
struct SessionModeMenuPortalProps {
    locale: RwSignal<Locale>,
    chat: ChatSessionSignals,
    selected_session_mode: RwSignal<String>,
    session_mode_user_override: RwSignal<bool>,
    menu_open: RwSignal<bool>,
    menu_fixed_style: RwSignal<Option<String>>,
}

/// 状态栏 mode 段与 `/mode` 共用的写入口。
///
/// 返回 `false` = 不是一个合法档位（调用方据此给用法提示，而不是静默吞掉 ——
/// 静默正是「敲了没反应」的来源）。写成功后它自己往会话里写一条 system 提示，
/// 所以 `/mode` 不必再补一句。
pub(crate) fn apply_session_mode_selection(
    chat: ChatSessionSignals,
    selected_session_mode: RwSignal<String>,
    session_mode_user_override: RwSignal<bool>,
    locale: Locale,
    mode: &str,
) -> bool {
    let mode = mode.trim().to_ascii_lowercase();
    if !is_known_mode(&mode) {
        return false;
    }
    if selected_session_mode.get_untracked() == mode {
        session_mode_user_override.set(true);
        return true;
    }
    selected_session_mode.set(mode.clone());
    session_mode_user_override.set(true);
    chat.clear_stream_resume_handles();
    let notice = i18n::status_session_mode_switched(locale, mode.as_str());
    let mid = make_message_id();
    let now = message_created_ms();
    patch_active_session(chat.sessions, &chat.active_id.get_untracked(), |s| {
        s.messages.push(StoredMessage {
            id: mid,
            role: "system".into(),
            text: notice,
            reasoning_text: String::new(),
            image_urls: vec![],
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: now,
        });
    });
    true
}

fn menu_fixed_style_for_trigger(trigger: &web_sys::HtmlElement) -> String {
    let el = trigger.unchecked_ref::<web_sys::Element>();
    let rect = el.get_bounding_client_rect();
    let top = (rect.bottom() + 4.0).max(0.0);
    format!(
        "position:fixed;left:{}px;top:{}px;min-width:{}px;bottom:auto;z-index:201;",
        rect.left(),
        top,
        rect.width()
    )
}

fn sync_menu_anchor(
    trigger_ref: NodeRef<html::Button>,
    menu_fixed_style: RwSignal<Option<String>>,
) {
    let Some(trigger) = trigger_ref.get() else {
        return;
    };
    let el: web_sys::HtmlElement = trigger.unchecked_into();
    menu_fixed_style.set(Some(menu_fixed_style_for_trigger(&el)));
}

fn sync_menu_anchor_from_event(
    ev: &web_sys::MouseEvent,
    menu_fixed_style: RwSignal<Option<String>>,
) {
    let Some(target) = ev.current_target() else {
        return;
    };
    let Ok(el) = target.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };
    menu_fixed_style.set(Some(menu_fixed_style_for_trigger(&el)));
}

fn close_mode_menu(menu_open: RwSignal<bool>, menu_fixed_style: RwSignal<Option<String>>) {
    menu_open.set(false);
    menu_fixed_style.set(None);
}

fn mode_trigger_label(locale: Locale, mode: &str) -> String {
    MODES
        .iter()
        .find(|(id, _)| *id == mode)
        .map(|(_, short)| (*short).to_string())
        .unwrap_or_else(|| i18n::status_session_mode_title(locale, mode))
}

fn toggle_mode_menu_on_click(
    ev: web_sys::MouseEvent,
    menu_open: RwSignal<bool>,
    menu_fixed_style: RwSignal<Option<String>>,
    trigger_ref: NodeRef<html::Button>,
) {
    ev.stop_propagation();
    let next = !menu_open.get_untracked();
    if next {
        sync_menu_anchor_from_event(&ev, menu_fixed_style);
        sync_menu_anchor(trigger_ref, menu_fixed_style);
    } else {
        menu_fixed_style.set(None);
    }
    menu_open.set(next);
}

#[component]
fn StatusSessionModeMenuPortal(props: SessionModeMenuPortalProps) -> impl IntoView {
    let SessionModeMenuPortalProps {
        locale,
        chat,
        selected_session_mode,
        session_mode_user_override,
        menu_open,
        menu_fixed_style,
    } = props;
    let menu_style = Memo::new(move |_| menu_fixed_style.get().unwrap_or_default());
    let aria_label = Memo::new(move |_| i18n::status_mode_label(locale.get()).to_string());

    view! {
        <Portal>
            <button
                type="button"
                class="status-chip-menu-backdrop status-chip-menu-backdrop--portal"
                tabindex="-1"
                aria-hidden="true"
                on:click=move |ev: web_sys::MouseEvent| {
                    ev.stop_propagation();
                    close_mode_menu(menu_open, menu_fixed_style);
                }
            />
            <crate::app::focusable_menu::FocusableRoleMenu
                class="status-chip-menu status-chip-menu--fixed status-chip-menu--portal"
                menu_style=menu_style
                aria_label=aria_label
                on_escape=Callback::new(move |_| close_mode_menu(menu_open, menu_fixed_style))
            >
                {MODES
                    .into_iter()
                    .map(|(id, short)| {
                        let id_owned = id.to_string();
                        let id_for_active = id_owned.clone();
                        let id_for_click = id_owned.clone();
                        let id_checked = id_owned.clone();
                        view! {
                            <button
                                type="button"
                                class="status-chip-menu-item"
                                role="menuitemradio"
                                prop:aria-checked=move || {
                                    (selected_session_mode.get() == id_checked).to_string()
                                }
                                class:active=move || {
                                    selected_session_mode.get() == id_for_active
                                }
                                prop:title=move || {
                                    i18n::status_session_mode_title(locale.get(), id)
                                }
                                on:click=move |_| {
                                    apply_session_mode_selection(
                                        chat,
                                        selected_session_mode,
                                        session_mode_user_override,
                                        locale.get_untracked(),
                                        id_for_click.as_str(),
                                    );
                                    close_mode_menu(menu_open, menu_fixed_style);
                                }
                            >
                                {short}
                            </button>
                        }
                    })
                    .collect_view()}
            </crate::app::focusable_menu::FocusableRoleMenu>
        </Portal>
    }
}

#[component]
pub fn StatusSessionModeSeg(props: SessionModeSegProps) -> impl IntoView {
    let SessionModeSegProps {
        locale,
        chat,
        selected_session_mode,
        session_mode_user_override,
        menu_open,
    } = props;

    let trigger_ref = NodeRef::<html::Button>::new();
    let menu_fixed_style = RwSignal::<Option<String>>::new(None);

    Effect::new(move |_| {
        if !menu_open.get() {
            return;
        }
        sync_menu_anchor(trigger_ref, menu_fixed_style);
        request_animation_frame(move || {
            sync_menu_anchor(trigger_ref, menu_fixed_style);
        });
    });

    view! {
        <div class="status-chip-menu-wrap">
            <button
                type="button"
                class="status-chip-trigger"
                class:status-chip-trigger-open=move || menu_open.get()
                data-testid="status-mode-trigger"
                node_ref=trigger_ref
                prop:title=move || i18n::status_mode_label(locale.get())
                prop:aria-expanded=move || menu_open.get()
                aria-haspopup="menu"
                on:click=move |ev: web_sys::MouseEvent| {
                    toggle_mode_menu_on_click(ev, menu_open, menu_fixed_style, trigger_ref);
                }
            >
                <span class="status-chip-trigger-label">{move || {
                    mode_trigger_label(locale.get(), selected_session_mode.get().as_str())
                }}</span>
                {icon_chevron_down("status-chip-trigger-chevron")}
            </button>
            <Show when=move || menu_open.get()>
                <StatusSessionModeMenuPortal props=SessionModeMenuPortalProps {
                    locale,
                    chat,
                    selected_session_mode,
                    session_mode_user_override,
                    menu_open,
                    menu_fixed_style,
                } />
            </Show>
        </div>
    }
}
