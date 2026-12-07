//! 工作区变更预览模态（视图 + fetch / innerHTML 副作用）。
//!
//! 拉取结果用 [`ChangelistModalBodyState`] 显式状态机表达：`Idle` / `Loading`（保留上一轮
//! HTML、revision 与文件列表以匹配旧行为）/ `Ready` / `Failed`。
//!
//! **#320 / Wave 2.1**：正文之上多了一块文件列表（[`files`] 子模块），按增 / 改 / 删分区，
//! 宽屏点路径直接在 IDE 打开。列表来自服务端正文的**过渡期**解析
//! （[`crate::domain::changelist`]）—— 契约给出结构化 changelog 后那一步整体删除。

mod files;

use gloo_timers::future::TimeoutFuture;
use leptos::html::Div;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use crate::api::fetch_workspace_changelog;
use crate::app::focusable_menu::FocusableModalPanel;
use crate::app::session::sync::SessionSyncState;
use crate::i18n::{self, load_locale_from_storage};
use crate::md_code_copy::try_copy_md_code_block;
use crate::message_render::fragment_to_chat_safe_html;

use crate::app::shell::ctx::ChangelistModalSignals;
use crate::domain::changelist::{ChangelistFile, parse_changelist_markdown};

use self::files::{ChangelistFilesSignals, changelist_files_section};

/// 变更集正文区：与 `GET /workspace/changelog` 请求生命周期一致的状态机。
#[derive(Clone, Debug, Default)]
pub enum ChangelistModalBodyState {
    #[default]
    Idle,
    /// 请求在途；`retain_*` 用于在加载动画期间继续展示上一轮成功内容（与旧 `loading==true`
    /// 且不清空 `html` 对齐）。文件列表一并保留，否则每次「刷新」都会让列表闪空一帧。
    Loading {
        retain_html: String,
        retain_rev: u64,
        retain_files: Vec<ChangelistFile>,
    },
    Ready {
        revision: u64,
        html: String,
        /// 过渡期解析出的文件条目（服务端结构化 changelog 落地后由接口字段取代）。
        files: Vec<ChangelistFile>,
    },
    Failed {
        message: String,
    },
}

impl ChangelistModalBodyState {
    fn begin_fetch_from(&self) -> Self {
        let (retain_html, retain_rev, retain_files) = match self {
            ChangelistModalBodyState::Ready {
                revision,
                html,
                files,
            } => (html.clone(), *revision, files.clone()),
            ChangelistModalBodyState::Loading {
                retain_html,
                retain_rev,
                retain_files,
            } => (retain_html.clone(), *retain_rev, retain_files.clone()),
            ChangelistModalBodyState::Failed { .. } | ChangelistModalBodyState::Idle => {
                (String::new(), 0, Vec::new())
            }
        };
        Self::Loading {
            retain_html,
            retain_rev,
            retain_files,
        }
    }

    #[must_use]
    fn prose_html_for_dom(&self) -> String {
        match self {
            ChangelistModalBodyState::Loading { retain_html, .. } => retain_html.clone(),
            ChangelistModalBodyState::Ready { html, .. } => html.clone(),
            ChangelistModalBodyState::Failed { .. } | ChangelistModalBodyState::Idle => {
                String::new()
            }
        }
    }

    /// 文件列表区（加载中沿用上一轮条目，避免刷新时列表闪空）。
    #[must_use]
    fn files_for_dom(&self) -> Vec<ChangelistFile> {
        match self {
            ChangelistModalBodyState::Loading { retain_files, .. } => retain_files.clone(),
            ChangelistModalBodyState::Ready { files, .. } => files.clone(),
            ChangelistModalBodyState::Failed { .. } | ChangelistModalBodyState::Idle => Vec::new(),
        }
    }

    #[must_use]
    fn head_revision(&self) -> u64 {
        match self {
            ChangelistModalBodyState::Ready { revision, .. } => *revision,
            ChangelistModalBodyState::Loading { retain_rev, .. } => *retain_rev,
            ChangelistModalBodyState::Failed { .. } | ChangelistModalBodyState::Idle => 0,
        }
    }

    #[must_use]
    fn is_loading(&self) -> bool {
        matches!(self, Self::Loading { .. })
    }

    #[must_use]
    fn failed_message(&self) -> Option<&str> {
        match self {
            ChangelistModalBodyState::Failed { message } => Some(message.as_str()),
            _ => None,
        }
    }
}

/// `changelist_fetch_nonce` 递增后拉取 `GET /workspace/changelog`；`nonce==0` 时不请求。
pub(super) fn wire_changelist_fetch_effects(
    session_sync: RwSignal<SessionSyncState>,
    changelist_fetch_nonce: RwSignal<u64>,
    changelist_modal_body: RwSignal<ChangelistModalBodyState>,
    markdown_render: RwSignal<bool>,
) {
    Effect::new({
        let session_sync = session_sync;
        let changelist_fetch_nonce = changelist_fetch_nonce;
        let changelist_modal_body = changelist_modal_body;
        let markdown_render = markdown_render;
        move |_| {
            let n = changelist_fetch_nonce.get();
            if n == 0 {
                return;
            }
            changelist_modal_body.update(|st| *st = st.begin_fetch_from());
            let cid = session_sync.with(|s| s.changelog_conversation_id().map(str::to_string));
            let md_on = markdown_render.get_untracked();
            spawn_local(async move {
                let loc = load_locale_from_storage();
                match fetch_workspace_changelog(
                    &crate::api::connection_scope::active_holder(),
                    cid.as_deref(),
                    loc,
                )
                .await
                {
                    Ok(r) => {
                        if let Some(e) = r.error {
                            changelist_modal_body
                                .set(ChangelistModalBodyState::Failed { message: e });
                        } else {
                            changelist_modal_body.set(ChangelistModalBodyState::Ready {
                                revision: r.revision,
                                html: fragment_to_chat_safe_html(&r.markdown, md_on),
                                // #320：过渡期解析（服务端正文而非契约字段）。解析不出条目
                                // 就是空表，正文照旧整段渲染。
                                files: parse_changelist_markdown(&r.markdown),
                            });
                        }
                    }
                    Err(e) => {
                        changelist_modal_body.set(ChangelistModalBodyState::Failed { message: e });
                    }
                }
            });
        }
    });
}

/// 将渲染后的 HTML 写入模态正文容器（DOM 就绪后一帧再写）。
pub(super) fn wire_changelist_body_inner_html(
    changelist_modal_body: RwSignal<ChangelistModalBodyState>,
    changelist_body_ref: NodeRef<Div>,
) {
    Effect::new({
        let changelist_modal_body = changelist_modal_body;
        let changelist_body_ref = changelist_body_ref.clone();
        move |_| {
            let html = changelist_modal_body.get().prose_html_for_dom();
            let r = changelist_body_ref.clone();
            spawn_local(async move {
                TimeoutFuture::new(0).await;
                if let Some(n) = r.get_untracked()
                    && let Ok(he) = n.dyn_into::<web_sys::HtmlElement>()
                {
                    he.set_inner_html(&html);
                }
            });
        }
    });
}

fn changelist_modal_head(
    locale: RwSignal<i18n::Locale>,
    changelist_modal_body: RwSignal<ChangelistModalBodyState>,
    changelist_fetch_nonce: RwSignal<u64>,
    changelist_modal_open: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <div class="changelist-modal-head">
            <h2 id="changelist-modal-title" class="changelist-modal-title">
                {move || i18n::changelist_title(locale.get())}
            </h2>
            <span class="changelist-modal-rev">{move || {
                let n = changelist_modal_body.get().head_revision();
                if n > 0 {
                    i18n::changelist_rev(locale.get(), n)
                } else {
                    String::new()
                }
            }}</span>
            <div class="changelist-modal-actions">
                <button
                    type="button"
                    class="btn btn-secondary btn-sm"
                    prop:disabled=move || changelist_modal_body.get().is_loading()
                    on:click=move |_| {
                        changelist_fetch_nonce.update(|x| *x = x.wrapping_add(1));
                    }
                >
                    {move || i18n::changelist_refresh(locale.get())}
                </button>
                <button
                    type="button"
                    class="btn btn-muted btn-sm"
                    on:click=move |_| changelist_modal_open.set(false)
                >
                    {move || i18n::settings_close(locale.get())}
                </button>
            </div>
        </div>
    }
}

fn changelist_modal_body_section(
    locale: RwSignal<i18n::Locale>,
    body: RwSignal<ChangelistModalBodyState>,
    changelist_body_ref: NodeRef<Div>,
    files_signals: ChangelistFilesSignals,
) -> impl IntoView {
    view! {
        <div class="changelist-modal-body">
            <Show when=move || body.get().is_loading()>
                <p class="changelist-modal-status">{move || i18n::changelist_loading(locale.get())}</p>
            </Show>
            <Show when=move || body.get().failed_message().is_some()>
                <p class="msg-error">{move || {
                    body.get().failed_message().unwrap_or("").to_string()
                }}</p>
            </Show>
            // #320：结构化文件列表在正文之上，正文（含 diff）原样保留在下面。
            {changelist_files_section(body, files_signals)}
            <div
                class="changelist-modal-prose msg-md-prose"
                node_ref=changelist_body_ref
                on:click=move |ev| {
                    let _ = try_copy_md_code_block(&ev, locale.get_untracked());
                }
            ></div>
        </div>
    }
}

pub fn changelist_modal_view(signals: ChangelistModalSignals) -> impl IntoView {
    let ChangelistModalSignals {
        changelist_modal_open,
        locale,
        changelist_modal_body,
        changelist_fetch_nonce,
        changelist_body_ref,
        open_in_editor,
    } = signals;

    // 文件列表区的三个句柄收成一处（`Copy`），免得 body 区再摊开一遍形参。
    let files_signals = ChangelistFilesSignals {
        locale,
        modal_open: changelist_modal_open,
        open_in_editor,
    };

    view! {
            <Show when=move || changelist_modal_open.get()>
                <div class="changelist-modal-layer">
                    <div
                        class="changelist-modal-backdrop"
                        aria-hidden="true"
                        on:click=move |_| changelist_modal_open.set(false)
                    ></div>
                    <FocusableModalPanel
                        class="changelist-modal"
                        dialog_role="dialog"
                        labelledby="changelist-modal-title"
                        on_escape=Callback::new(move |_| changelist_modal_open.set(false))
                    >
                        {changelist_modal_head(
                            locale,
                            changelist_modal_body,
                            changelist_fetch_nonce,
                            changelist_modal_open,
                        )}
                        {changelist_modal_body_section(
                            locale,
                            changelist_modal_body,
                            changelist_body_ref,
                            files_signals,
                        )}
                    </FocusableModalPanel>
                </div>
            </Show>
    }
}
