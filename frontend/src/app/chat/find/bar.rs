//! 当前会话内查找工具条（句柄来自 [`crate::app::shell::runtime_context::ChatShellLeptosContext`]）。

use leptos::prelude::*;
use leptos_dom::helpers::event_target_value;

use crate::a11y::{capture_focus, restore_focus_to};
use crate::app::session::search::scroll_message_into_view;
use crate::app::shell::runtime_context::expect_chat_shell_ctx;
use crate::i18n::{self, Locale};
use crate::icon::{icon_arrow_down, icon_arrow_up, icon_x};

use super::super::composer::slash_menu::keydown_is_ime_composing;

enum ChatFindNavDir {
    Prev,
    Next,
}

fn chat_find_meta_line(locale: Locale, query: &str, match_ids: &[String], cursor: usize) -> String {
    if query.trim().is_empty() {
        return String::new();
    }
    let n = match_ids.len();
    if n == 0 {
        i18n::chat_find_no_match(locale).to_string()
    } else {
        format!("{} / {}", cursor + 1, n)
    }
}

fn chat_find_nav_disabled(query: &str, match_ids: &[String]) -> bool {
    query.trim().is_empty() || match_ids.is_empty()
}

fn scroll_adjacent_find_match(
    ids: &[String],
    dir: ChatFindNavDir,
    chat_find_cursor: RwSignal<usize>,
    auto_scroll_chat: RwSignal<bool>,
) {
    if ids.is_empty() {
        return;
    }
    auto_scroll_chat.set(false);
    chat_find_cursor.update(|i| match dir {
        ChatFindNavDir::Prev => {
            if *i == 0 {
                *i = ids.len() - 1;
            } else {
                *i -= 1;
            }
        }
        ChatFindNavDir::Next => {
            *i = (*i + 1) % ids.len();
        }
    });
    let idx = chat_find_cursor.get();
    scroll_message_into_view(&ids[idx]);
}

/// 输入区（label + 搜索框 + 命中计数），独立以降低工具条 CCN。
#[component]
fn ChatFindBarInputs(
    locale: RwSignal<Locale>,
    query: RwSignal<String>,
    match_ids: RwSignal<Vec<String>>,
    cursor: RwSignal<usize>,
    auto_scroll_chat: RwSignal<bool>,
) -> impl IntoView {
    let input_ref = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(el) = input_ref.get() {
            let _ = el.focus();
        }
    });
    view! {
        <>
            <label class="chat-find-label" for="chat-find-input">
                {move || i18n::chat_find_label(locale.get())}
            </label>
            <input
                id="chat-find-input"
                node_ref=input_ref
                type="search"
                class="chat-find-input"
                prop:placeholder=move || i18n::chat_find_ph(locale.get())
                prop:value=move || query.get()
                on:input=move |ev| {
                    query.set(event_target_value(&ev));
                }
                on:keydown=move |ev: web_sys::KeyboardEvent| {
                    // IME 组字中不拦截 Enter，避免中文选词误触发跳转。
                    if keydown_is_ime_composing(&ev) || ev.key() != "Enter" {
                        return;
                    }
                    ev.prevent_default();
                    let dir = if ev.shift_key() {
                        ChatFindNavDir::Prev
                    } else {
                        ChatFindNavDir::Next
                    };
                    let ids = match_ids.get();
                    scroll_adjacent_find_match(&ids, dir, cursor, auto_scroll_chat);
                }
            />
            <span class="chat-find-meta" aria-live="polite">
                {move || {
                    chat_find_meta_line(
                        locale.get(),
                        &query.get(),
                        &match_ids.get(),
                        cursor.get(),
                    )
                }}
            </span>
        </>
    }
}

#[component]
pub fn ChatFindBar() -> impl IntoView {
    let shell = expect_chat_shell_ctx();
    let locale = shell.locale;
    let c = shell.composer;
    let chat_find_panel_open = c.chat_find_panel_open;
    let chat_find_query = c.chat_find_query;
    let chat_find_match_ids = c.chat_find_match_ids;
    let chat_find_cursor = c.chat_find_cursor;
    let auto_scroll_chat = c.auto_scroll_chat;
    let restore_target = StoredValue::new(capture_focus());
    on_cleanup(move || {
        restore_focus_to(restore_target.get_value().as_ref());
    });
    view! {
        <div class="chat-find-wrap">
            <div class="chat-find-bar" role="search" prop:aria-label=move || i18n::chat_find_region(locale.get())>
                <ChatFindBarInputs
                    locale=locale
                    query=chat_find_query
                    match_ids=chat_find_match_ids
                    cursor=chat_find_cursor
                    auto_scroll_chat=auto_scroll_chat
                />
                <button
                    type="button"
                    class="btn btn-muted btn-sm chat-find-nav"
                    prop:title=move || i18n::chat_find_prev_title(locale.get())
                    prop:disabled=move || {
                        chat_find_nav_disabled(&chat_find_query.get(), &chat_find_match_ids.get())
                    }
                    on:click=move |_| {
                        let ids = chat_find_match_ids.get();
                        scroll_adjacent_find_match(
                            &ids,
                            ChatFindNavDir::Prev,
                            chat_find_cursor,
                            auto_scroll_chat,
                        );
                    }
                >
                    {icon_arrow_up("")}
                </button>
                <button
                    type="button"
                    class="btn btn-muted btn-sm chat-find-nav"
                    prop:title=move || i18n::chat_find_next_title(locale.get())
                    prop:disabled=move || {
                        chat_find_nav_disabled(&chat_find_query.get(), &chat_find_match_ids.get())
                    }
                    on:click=move |_| {
                        let ids = chat_find_match_ids.get();
                        scroll_adjacent_find_match(
                            &ids,
                            ChatFindNavDir::Next,
                            chat_find_cursor,
                            auto_scroll_chat,
                        );
                    }
                >
                    {icon_arrow_down("")}
                </button>
                <button
                    type="button"
                    class="btn btn-muted btn-sm chat-find-close"
                    prop:title=move || i18n::chat_find_close_title(locale.get())
                    prop:aria-label=move || i18n::chat_find_close_aria(locale.get())
                    on:click=move |_| chat_find_panel_open.set(false)
                >
                    {icon_x("")}
                </button>
            </div>
        </div>
    }
}
