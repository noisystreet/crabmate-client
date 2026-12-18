//! 管理会话模态框。

use leptos::prelude::*;

use crate::app::focusable_menu::{FocusableModalBackdrop, FocusableModalPanel};
use crate::app::session::modal_row::{SessionModalRow, SessionModalRowBundle};
use crate::app::session::sort::sorted_session_rows;
use crate::i18n;

use crate::app::shell::ctx::SessionListModalSignals;
use crate::app::shell::runtime_context::expect_chat_shell_ctx;

#[component]
fn SessionListModalPanel(session_modal: RwSignal<bool>) -> impl IntoView {
    let shell = expect_chat_shell_ctx();
    let chat = shell.chat;
    let draft = shell.composer.draft;
    let locale = shell.locale;
    let apply_assistant_display_filters = shell.apply_assistant_display_filters;
    let show_turn_context_inject = shell.show_turn_context_inject;

    view! {
        <FocusableModalPanel
            class="modal"
            dialog_role="dialog"
            labelledby="session-list-modal-title"
            testid="session-list-modal"
            on_escape=Callback::new(move |_| session_modal.set(false))
        >
            <div class="modal-head">
                <h2 class="modal-title" id="session-list-modal-title">{move || i18n::session_modal_title(locale.get())}</h2>
                <span class="modal-badge">{move || i18n::session_modal_badge(locale.get())}</span>
                <span class="modal-head-spacer"></span>
                <button type="button" class="btn btn-ghost btn-sm" on:click=move |_| session_modal.set(false)>
                    {move || i18n::settings_close(locale.get())}
                </button>
            </div>
            <div class="modal-body">
                <Show when=move || chat.sessions.with(|list| list.is_empty())>
                    <p class="session-modal-empty" role="status">
                        {move || i18n::session_modal_empty(locale.get())}
                    </p>
                </Show>
                {move || {
                    chat.sessions
                        .with(|list| sorted_session_rows(list))
                        .into_iter()
                        .map(|s| {
                            let id = s.id.clone();
                            let active = chat.active_id.get() == id;
                            let row_title = s.title.clone();
                            let pinned = s.pinned;
                            let starred = s.starred;
                            view! {
                                <SessionModalRow row=SessionModalRowBundle {
                                    id: id.clone(),
                                    title: row_title,
                                    message_count: s.message_count,
                                    pinned,
                                    starred,
                                    active,
                                    locale,
                                    chat,
                                    draft,
                                    session_modal,
                                    apply_assistant_display_filters,
                                    show_turn_context_inject,
                                } />
                            }
                        })
                        .collect_view()
                }}
            </div>
        </FocusableModalPanel>
    }
}

/// 避免 `view!` 中 backdrop 子树闭包捕获移动导致 `FnOnce`。
#[component]
fn SessionListModalBackdrop(session_modal: RwSignal<bool>) -> impl IntoView {
    view! {
        <FocusableModalBackdrop on_dismiss=Callback::new(move |_| session_modal.set(false))>
            <SessionListModalPanel session_modal=session_modal />
        </FocusableModalBackdrop>
    }
}

pub fn session_list_modal_view(signals: SessionListModalSignals) -> impl IntoView {
    let SessionListModalSignals { session_modal } = signals;
    view! {
        <Show when=move || session_modal.get()>
            <SessionListModalBackdrop session_modal=session_modal />
        </Show>
    }
}
