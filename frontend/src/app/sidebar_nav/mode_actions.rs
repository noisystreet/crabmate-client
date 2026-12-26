//! 侧栏品牌行右侧：新建对话、收起会话栏。
//!
//! 筛选/搜索开关**不在这里**：它挪到了「会话」列表头（issue #847）——与它开出来的面板同处
//! `.nav-rail-scroll-head`，跟着列表一起吸顶。`NavRailSearchToggle` 仍定义在本文件（与
//! 品牌行那几个按钮同一批图标与焦点逻辑），由 `sidebar_nav::mod` 挂到列表头那一行。

use std::rc::Rc;

use leptos::prelude::*;
use leptos_dom::helpers::request_animation_frame;
use wasm_bindgen::JsCast;

use crate::i18n::{self, Locale};
use crate::icon::{icon_chevron_left, icon_plus, icon_search};

fn focus_nav_session_filter() {
    // Show 挂载后再聚焦；双 rAF 覆盖一批微任务未刷完 DOM 的情况
    request_animation_frame(|| {
        request_animation_frame(|| {
            let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                return;
            };
            let Some(el) = doc.get_element_by_id("nav-session-filter") else {
                return;
            };
            let Ok(html) = el.dyn_into::<web_sys::HtmlElement>() else {
                return;
            };
            let _ = html.focus();
        });
    });
}

/// 筛选/搜索开关按钮（active / aria / 焦点逻辑独立，降低所在那块的 CCN）。
///
/// 挂在「会话」列表头（`sidebar_nav::mod` 的 `.nav-rail-scroll-head-row`，issue #847）：
/// 它开出来的面板里就是「筛选会话」+「搜索消息」，作用对象是下面那份列表。
#[component]
pub(super) fn NavRailSearchToggle(
    locale: RwSignal<Locale>,
    sidebar_search_panel_open: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class="btn btn-icon btn-nav-toggle-search"
            class:active=move || sidebar_search_panel_open.get()
            data-testid="nav-toggle-search"
            prop:title=move || {
                i18n::nav_toggle_search_panel_aria(
                    locale.get(),
                    sidebar_search_panel_open.get(),
                )
            }
            prop:aria-label=move || {
                i18n::nav_toggle_search_panel_aria(
                    locale.get(),
                    sidebar_search_panel_open.get(),
                )
            }
            aria-expanded=move || {
                if sidebar_search_panel_open.get() {
                    "true"
                } else {
                    "false"
                }
            }
            prop:aria-controls="nav-rail-search-panel"
            on:click=move |_| {
                let opening = !sidebar_search_panel_open.get_untracked();
                sidebar_search_panel_open.set(opening);
                if opening {
                    focus_nav_session_filter();
                }
            }
        >
            <span aria-hidden="true">{icon_search("")}</span>
        </button>
    }
}

#[component]
pub(super) fn NavRailBrandActions(
    locale: RwSignal<Locale>,
    new_session: Rc<dyn Fn()>,
    mobile_nav_open: RwSignal<bool>,
    sidebar_rail_collapsed: RwSignal<bool>,
) -> impl IntoView {
    let on_new_chat = {
        let new_session = Rc::clone(&new_session);
        move |_| {
            new_session();
            mobile_nav_open.set(false);
        }
    };
    view! {
        <div class="nav-rail-brand-actions">
            <button
                type="button"
                class="btn btn-primary btn-icon btn-nav-new-chat"
                data-testid="nav-new-chat"
                prop:title=move || i18n::nav_new_chat(locale.get())
                prop:aria-label=move || i18n::nav_new_chat_aria(locale.get())
                on:click=on_new_chat
            >
                <span aria-hidden="true">{icon_plus("")}</span>
            </button>
            <button
                type="button"
                class="btn btn-icon btn-nav-rail-collapse"
                prop:aria-label=move || crate::i18n::nav_sidebar_collapse_aria(locale.get())
                aria-expanded=move || if !sidebar_rail_collapsed.get() { "true" } else { "false" }
                on:click=move |_| sidebar_rail_collapsed.set(true)
            >
                {icon_chevron_left("")}
            </button>
        </div>
    }
}
