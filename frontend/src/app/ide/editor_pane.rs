//! IDE 文本编辑区（CodeMirror 6）。

use leptos::prelude::*;

use crate::app::app_signals::IdeEditorSignals;
use crate::app::ide::codemirror::{
    IdeCmScriptState, IdeCmWireSignals, IdeEditorHost, wire_ide_codemirror,
};
use crate::i18n::{self, Locale};

#[component]
pub fn IdeEditorPane(
    locale: RwSignal<Locale>,
    editor: IdeEditorSignals,
    host: IdeEditorHost,
    editor_visible: RwSignal<bool>,
    ide_path: RwSignal<Option<String>>,
    ide_text: RwSignal<String>,
    ide_load_busy: RwSignal<bool>,
) -> impl IntoView {
    let cm_script_state = RwSignal::new(IdeCmScriptState::Pending);

    wire_ide_codemirror(
        host,
        IdeCmWireSignals {
            editor_visible,
            ide_path,
            ide_text,
            ide_load_busy,
            line_numbers: editor.line_numbers,
            word_wrap: editor.word_wrap,
            tab_size: editor.tab_size,
            font_slug: editor.font_slug,
            font_size_px: editor.font_size_px,
            cm_script_state,
        },
    );

    view! {
        <div id="ide-editor-panel" class="ide-editor-pane">
            <Show when=move || {
                cm_script_state.get().show_missing_banner(editor_visible.get())
            }>
                <p class="ide-editor-cm-missing" role="alert" data-testid="ide-cm-missing">
                    {move || i18n::ide_cm_missing(locale.get())}
                </p>
            </Show>
            <Show when=move || {
                cm_script_state.get().show_init_failed_banner(editor_visible.get())
            }>
                <p class="ide-editor-cm-missing" role="alert" data-testid="ide-cm-init-failed">
                    {move || i18n::ide_cm_init_failed(locale.get())}
                </p>
            </Show>
            <div
                class="ide-cm-host"
                class:ide-cm-host--disabled=move || ide_path.get().is_none() || ide_load_busy.get()
                prop:aria-label=move || {
                    if ide_path.get().is_none() {
                        i18n::ide_no_file(locale.get()).to_string()
                    } else {
                        String::new()
                    }
                }
                node_ref=host.container
                data-testid="ide-editor-cm"
            ></div>
            <IdeEditorEmptyHint locale ide_path />
        </div>
    }
}

/// 未打开文件时的可见占位提示（覆盖在编辑区上方，不拦截指针）。
#[component]
fn IdeEditorEmptyHint(
    locale: RwSignal<Locale>,
    ide_path: RwSignal<Option<String>>,
) -> impl IntoView {
    view! {
        <Show when=move || ide_path.get().is_none()>
            <p
                class="ide-editor-empty-hint"
                data-testid="ide-editor-empty-hint"
                aria-hidden="true"
            >
                {move || i18n::ide_no_file(locale.get())}
            </p>
        </Show>
    }
}
