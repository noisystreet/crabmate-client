//! IDE 编辑器多标签页标签栏。

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::a11y::{context_menu_keydown_anchor, tablist_index_after_key};
use crate::app::ide::confirm::IdeConfirmSignals;
use crate::app::ide::tabs::{
    IdeTab, IdeTabsEditorSignals, IdeTabsHandle, close_all_tabs, close_other_tabs_at, close_tab_at,
    ide_tab_basename, toggle_tab_pinned, try_switch_tab,
};
use crate::i18n::{self, Locale};
use crate::icon::icon_x;
use wasm_bindgen::JsCast;

fn tab_keydown_target_is_tab(ev: &web_sys::KeyboardEvent) -> bool {
    let Some(target) = ev.target() else {
        return false;
    };
    let Ok(el) = target.dyn_into::<web_sys::Element>() else {
        return false;
    };
    el.get_attribute("role").as_deref() == Some("tab")
}

fn on_ide_tablist_keydown(
    ev: web_sys::KeyboardEvent,
    tabs: IdeTabsHandle,
    editor: IdeTabsEditorSignals,
) {
    if !tab_keydown_target_is_tab(&ev) {
        return;
    }
    let len = tabs.tabs.get_untracked().len();
    let Some(next) = tablist_index_after_key(len, tabs.active.get_untracked(), &ev.key()) else {
        return;
    };
    ev.prevent_default();
    if !try_switch_tab(tabs, next, editor) {
        return;
    }
    let id = format!("ide-tab-{next}");
    if let Some(el) = leptos_dom::helpers::document().get_element_by_id(&id)
        && let Ok(html) = el.dyn_into::<web_sys::HtmlElement>()
    {
        let _ = html.focus();
    }
}

/// 标签栏右键菜单锚点（`position: fixed` 使用视口坐标）。
#[derive(Clone, Debug, PartialEq)]
pub struct IdeTabContextAnchor {
    pub x: f64,
    pub y: f64,
    pub tab_index: usize,
}

#[derive(Clone, Copy)]
pub struct IdeTabsBarInput {
    pub locale: RwSignal<Locale>,
    pub tabs: IdeTabsHandle,
    pub confirm: IdeConfirmSignals,
    pub editor: IdeTabsEditorSignals,
}

#[component]
fn IdeTabContextMenuLayer(
    locale: RwSignal<Locale>,
    tabs: IdeTabsHandle,
    confirm: IdeConfirmSignals,
    editor: IdeTabsEditorSignals,
    ctx_menu: RwSignal<Option<IdeTabContextAnchor>>,
) -> impl IntoView {
    let menu_style = Memo::new(move |_| {
        ctx_menu
            .get()
            .map(|a| format!("left:{}px;top:{}px;", a.x, a.y))
            .unwrap_or_default()
    });
    view! {
        <Show when=move || ctx_menu.get().is_some()>
            <div class="session-ctx-layer">
                <div
                    class="session-ctx-backdrop"
                    aria-hidden="true"
                    on:click=move |_| ctx_menu.set(None)
                ></div>
                <crate::app::focusable_menu::FocusableRoleMenu
                    class="session-ctx-menu"
                    menu_style=menu_style
                    on_escape=Callback::new(move |_| ctx_menu.set(None))
                >
                    <button
                        type="button"
                        class="session-ctx-item"
                        role="menuitem"
                        on:click=move |_| {
                            let Some(a) = ctx_menu.get() else {
                                return;
                            };
                            let index = a.tab_index;
                            ctx_menu.set(None);
                            spawn_local(async move {
                                close_tab_at(tabs, index, locale, editor, confirm).await;
                            });
                        }
                    >
                        {move || i18n::ide_tab_ctx_close(locale.get())}
                    </button>
                    <button
                        type="button"
                        class="session-ctx-item"
                        role="menuitem"
                        on:click=move |_| {
                            let Some(a) = ctx_menu.get() else {
                                return;
                            };
                            let index = a.tab_index;
                            ctx_menu.set(None);
                            spawn_local(async move {
                                close_other_tabs_at(tabs, index, locale, editor, confirm).await;
                            });
                        }
                    >
                        {move || i18n::ide_tab_ctx_close_others(locale.get())}
                    </button>
                    <button
                        type="button"
                        class="session-ctx-item"
                        role="menuitem"
                        on:click=move |_| {
                            ctx_menu.set(None);
                            spawn_local(async move {
                                close_all_tabs(tabs, locale, editor, confirm).await;
                            });
                        }
                    >
                        {move || i18n::ide_tab_ctx_close_all(locale.get())}
                    </button>
                    <button
                        type="button"
                        class="session-ctx-item"
                        role="menuitem"
                        on:click=move |_| {
                            let Some(a) = ctx_menu.get() else {
                                return;
                            };
                            let index = a.tab_index;
                            let IdeTabsEditorSignals {
                                ide_path,
                                ide_text,
                                ide_baseline,
                            } = editor;
                            ctx_menu.set(None);
                            toggle_tab_pinned(tabs, index, ide_path, ide_text, ide_baseline);
                        }
                    >
                        {move || {
                            let _ = tabs.tabs.get();
                            let loc = locale.get();
                            let Some(a) = ctx_menu.get() else {
                                return i18n::ide_tab_ctx_pin(loc).to_string();
                            };
                            let pinned = tabs
                                .tabs
                                .get_untracked()
                                .get(a.tab_index)
                                .is_some_and(|t| t.pinned);
                            if pinned {
                                i18n::ide_tab_ctx_unpin(loc).to_string()
                            } else {
                                i18n::ide_tab_ctx_pin(loc).to_string()
                            }
                        }}
                    </button>
                </crate::app::focusable_menu::FocusableRoleMenu>
            </div>
        </Show>
    }
}

#[derive(Clone, Copy)]
struct IdeTabStripItemBundle {
    locale: RwSignal<Locale>,
    tabs: IdeTabsHandle,
    confirm: IdeConfirmSignals,
    editor: IdeTabsEditorSignals,
    ctx_menu: RwSignal<Option<IdeTabContextAnchor>>,
}

fn open_ide_tab_context_menu(
    ctx_menu: RwSignal<Option<IdeTabContextAnchor>>,
    tab_index: usize,
    x: f64,
    y: f64,
) {
    ctx_menu.set(Some(IdeTabContextAnchor { x, y, tab_index }));
}

fn tab_is_pinned(tabs: IdeTabsHandle, path: &str) -> bool {
    tabs.tabs.get().iter().any(|t| t.path == path && t.pinned)
}

#[component]
fn IdeTabStripItem(
    bundle: IdeTabStripItemBundle,
    index: ReadSignal<usize>,
    tab: IdeTab,
) -> impl IntoView {
    let IdeTabStripItemBundle {
        locale,
        tabs,
        confirm,
        editor,
        ctx_menu,
    } = bundle;
    let IdeTabsEditorSignals {
        ide_text,
        ide_baseline,
        ..
    } = editor;
    let path = tab.path.clone();
    let label = ide_tab_basename(&path);
    let label_aria = label.clone();
    // `index` 由 `<ForEnumerate>` 提供实时索引：关闭/钉住只移动 DOM 节点、不重跑 children，
    // 因此必须用实时索引而非创建时的快照，否则 `prop:id`/激活判定会漂移。
    // `pinned` 同理：key（path）未变时 children 不重跑，按值捕获的 `tab.pinned` 会陈旧，
    // 改为按 path 从 `tabs` 实时解析。
    let pinned_path = path.clone();
    let is_pinned = Memo::new(move |_| tab_is_pinned(tabs, &pinned_path));
    let tab_id = Memo::new(move |_| format!("ide-tab-{}", index.get()));
    let is_active = move || tabs.active.get() == Some(index.get());
    let is_dirty = move || tabs.tab_display_dirty(index.get(), ide_text, ide_baseline);
    view! {
        <div
            class="ide-tab"
            class:ide-tab-active=is_active
            class:ide-tab-pinned=move || is_pinned.get()
            role="presentation"
            on:contextmenu=move |ev: web_sys::MouseEvent| {
                ev.prevent_default();
                open_ide_tab_context_menu(
                    ctx_menu,
                    index.get_untracked(),
                    ev.client_x() as f64,
                    ev.client_y() as f64,
                );
            }
            on:keydown=move |ev: web_sys::KeyboardEvent| {
                let Some((x, y)) = context_menu_keydown_anchor(&ev) else {
                    return;
                };
                open_ide_tab_context_menu(
                    ctx_menu,
                    index.get_untracked(),
                    f64::from(x),
                    f64::from(y),
                );
            }
        >
            <button
                type="button"
                class="ide-tab-select"
                role="tab"
                prop:id=tab_id
                prop:aria-selected=move || is_active().to_string()
                prop:aria-controls="ide-editor-panel"
                prop:title=path.clone()
                prop:aria-label=move || {
                    i18n::ide_tab_select_aria(
                        &label_aria,
                        is_dirty(),
                        is_pinned.get(),
                        locale.get(),
                    )
                }
                data-testid=tab_id
                on:click=move |_| {
                    let _ = try_switch_tab(tabs, index.get_untracked(), editor);
                }
            >
                <Show when=move || is_pinned.get()>
                    <span
                        class="ide-tab-pin"
                        aria-hidden="true"
                        prop:title=move || i18n::ide_tab_pinned_aria(locale.get()).to_string()
                    ></span>
                </Show>
                <Show when=is_dirty>
                    <span class="ide-tab-dirty" aria-hidden="true">"●"</span>
                </Show>
                <span class="ide-tab-label">{label.clone()}</span>
            </button>
            <button
                type="button"
                class="ide-tab-close"
                prop:aria-label={
                    let label = label.clone();
                    move || i18n::ide_tab_close_aria(locale.get(), &label)
                }
                on:click=move |ev| {
                    ev.stop_propagation();
                    let idx = index.get_untracked();
                    spawn_local(async move {
                        close_tab_at(tabs, idx, locale, editor, confirm).await;
                    });
                }
            >
                {icon_x("")}
            </button>
        </div>
    }
}

#[component]
pub fn IdeTabsBar(input: IdeTabsBarInput) -> impl IntoView {
    let IdeTabsBarInput {
        locale,
        tabs,
        confirm,
        editor,
    } = input;
    let ctx_menu = RwSignal::new(None::<IdeTabContextAnchor>);
    let strip = IdeTabStripItemBundle {
        locale,
        tabs,
        confirm,
        editor,
        ctx_menu,
    };

    view! {
        <Show when=move || !tabs.tabs.get().is_empty()>
            <IdeTabContextMenuLayer
                locale
                tabs
                confirm
                editor
                ctx_menu
            />
            <div
                class="ide-tabs-bar"
                role="tablist"
                prop:aria-label=move || i18n::ide_tabs_aria(locale.get())
                on:keydown=move |ev: web_sys::KeyboardEvent| {
                    on_ide_tablist_keydown(ev, tabs, editor);
                }
            >
                <ForEnumerate
                    each=move || tabs.tabs.get()
                    key=|tab| tab.path.clone()
                    children={move |index: ReadSignal<usize>, tab: IdeTab| {
                        view! { <IdeTabStripItem bundle=strip index tab /> }
                    }}
                />
            </div>
        </Show>
    }
}
