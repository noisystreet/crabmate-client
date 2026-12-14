//! 工作区侧栏数据刷新与主/侧列拖拽宽度。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use leptos::prelude::*;
use leptos_dom::helpers::WindowListenerHandle;
use leptos_dom::helpers::window_event_listener;

use crate::api::fetch_workspace;
use crate::app::workspace::context_menu::WorkspaceTreeRefreshHint;
use crate::app::workspace::panel_state::WorkspacePanelSignals;
use crate::app::workspace::tree::workspace_data_error_entry;
use crate::app_prefs::{SidePanelView, clamp_side_width_for_viewport};
use crate::i18n::Locale;
use crate::icon::Icon;

// 世代号不再是模块级 static：`WORKSPACE_PANEL_FETCH_GEN` 是窗口唯一的计数，两条 lane
// 的刷新会互相判过期，先发的那条早退后 `workspace_loading` 留在 true（右栏永久骨架屏）。
// 现在它在 `WorkspaceSignals.lane_fetch`（每 lane 一份，见 `api::lane_fetch`）。

/// 工作区列表中「文件」行的图标类别（目录单独用文件夹图标）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceFileKind {
    Generic,
    Code,
    Data,
    Markdown,
    Image,
    Shell,
    Web,
    Lock,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkspaceListRowKind {
    Dir,
    File(WorkspaceFileKind),
}

/// 由文件名（含后缀）推断图标类别；目录在调用方单独处理。
pub fn workspace_file_kind(name: &str) -> WorkspaceFileKind {
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "makefile" | "gnumakefile" | "justfile" | "rakefile" | "procfile"
    ) {
        return WorkspaceFileKind::Shell;
    }
    if lower.starts_with("dockerfile") || lower.starts_with("containerfile") {
        return WorkspaceFileKind::Shell;
    }

    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = ext.as_str();

    match ext {
        "" => WorkspaceFileKind::Generic,
        "rs" | "go" | "py" | "pyi" | "pyw" | "c" | "h" | "hpp" | "hh" | "cpp" | "cc" | "cxx"
        | "java" | "kt" | "kts" | "swift" | "rb" | "php" | "cs" | "fs" | "fsi" | "fsx"
        | "scala" | "sc" | "r" | "dart" | "zig" | "nim" | "m" | "mm" | "pl" | "pm" | "lua"
        | "jl" | "ex" | "exs" | "erl" | "hrl" | "clj" | "cljs" | "hs" | "lhs" | "ml" | "mli"
        | "pas" | "pp" | "vim" | "el" | "cl" | "asm" | "s" | "ino" | "v" | "sv" | "svh"
        | "vhdl" | "vhd" => WorkspaceFileKind::Code,
        "html" | "htm" | "xhtml" | "css" | "scss" | "sass" | "less" | "vue" | "svelte" => {
            WorkspaceFileKind::Web
        }
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "mts" | "cts" => WorkspaceFileKind::Web,
        "json" | "jsonc" | "toml" | "yaml" | "yml" | "xml" | "plist" => WorkspaceFileKind::Data,
        "md" | "mdx" | "rst" => WorkspaceFileKind::Markdown,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tiff" | "tif" | "heic"
        | "avif" | "jxl" | "svg" => WorkspaceFileKind::Image,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "bat" | "cmd" | "awk" | "sed" => {
            WorkspaceFileKind::Shell
        }
        "lock" => WorkspaceFileKind::Lock,
        "txt" | "log" | "text" | "csv" | "tsv" => WorkspaceFileKind::Text,
        _ => WorkspaceFileKind::Generic,
    }
}

fn workspace_list_row_kind(is_dir: bool, name: &str) -> WorkspaceListRowKind {
    if is_dir {
        WorkspaceListRowKind::Dir
    } else {
        WorkspaceListRowKind::File(workspace_file_kind(name))
    }
}

fn workspace_file_kind_css(k: WorkspaceFileKind) -> &'static str {
    match k {
        WorkspaceFileKind::Generic => "workspace-file-kind--generic",
        WorkspaceFileKind::Code => "workspace-file-kind--code",
        WorkspaceFileKind::Data => "workspace-file-kind--data",
        WorkspaceFileKind::Markdown => "workspace-file-kind--markdown",
        WorkspaceFileKind::Image => "workspace-file-kind--image",
        WorkspaceFileKind::Shell => "workspace-file-kind--shell",
        WorkspaceFileKind::Web => "workspace-file-kind--web",
        WorkspaceFileKind::Lock => "workspace-file-kind--lock",
        WorkspaceFileKind::Text => "workspace-file-kind--text",
    }
}

/// `li` 的 `class` 字符串（含 `dir` 或 `file workspace-file-kind--*`）。
pub fn workspace_list_row_class(is_dir: bool, name: &str) -> String {
    match workspace_list_row_kind(is_dir, name) {
        WorkspaceListRowKind::Dir => "dir".to_string(),
        WorkspaceListRowKind::File(fk) => format!("file {}", workspace_file_kind_css(fk)),
    }
}

fn workspace_dir_row_svg() -> AnyView {
    view! {
        <Icon class="workspace-entry-icon workspace-entry-svg">
            <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" />
        </Icon>
    }
    .into_any()
}

/// 与 `workspace_list_row_class` 配对的图标视图（目录为文件夹，文件按后缀）。
pub fn workspace_list_row_icon(is_dir: bool, name: &str) -> AnyView {
    let kind = workspace_list_row_kind(is_dir, name);
    match kind {
        WorkspaceListRowKind::Dir => workspace_dir_row_svg(),
        WorkspaceListRowKind::File(fk) => match fk {
            WorkspaceFileKind::Generic => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
                    <polyline points="14 2 14 8 20 8" />
                </Icon>
            }
            .into_any(),
            WorkspaceFileKind::Code => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                    <path d="M14 2v4h4" />
                    <path d="m10 12-2 2 2 2" />
                    <path d="m14 16 2-2-2-2" />
                </Icon>
            }
            .into_any(),
            WorkspaceFileKind::Data => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                    <path d="M14 2v4h4" />
                    <path d="M10 12h2" />
                    <path d="M10 15h6" />
                    <path d="M10 18h4" />
                </Icon>
            }
            .into_any(),
            WorkspaceFileKind::Markdown => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                    <path d="M14 2v4h4" />
                    <path d="M9 17V9l3 3 3-3v8" />
                </Icon>
            }
            .into_any(),
            WorkspaceFileKind::Image => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <rect x="3" y="3" width="18" height="18" rx="2" ry="2" />
                    <circle cx="8.5" cy="8.5" r="1.5" />
                    <path d="m21 15-3.5-3.5a2 2 0 0 0-2.83 0L6 21" />
                </Icon>
            }
            .into_any(),
            WorkspaceFileKind::Shell => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                    <path d="M14 2v4h4" />
                    <path d="M8 14h8" />
                    <path d="m10 17 2 2 4-4" />
                </Icon>
            }
            .into_any(),
            WorkspaceFileKind::Web => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                    <path d="M14 2v4h4" />
                    <path d="M8 13h8M10 10h4M10 16h4" />
                </Icon>
            }
            .into_any(),
            WorkspaceFileKind::Lock => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                    <path d="M14 2v4h4" />
                    <rect x="8" y="11" width="8" height="7" rx="1" />
                    <path d="M10 11V9a2 2 0 0 1 4 0v2" />
                </Icon>
            }
            .into_any(),
            WorkspaceFileKind::Text => view! {
                <Icon class="workspace-entry-icon workspace-entry-svg">
                    <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
                    <path d="M14 2v4h4" />
                    <path d="M9 12h7M9 15h6M9 18h8" />
                </Icon>
            }
            .into_any(),
        },
    }
}

/// 整页重载工作区侧栏（切工作区 / 手动刷新 / 侧栏可见时的自动刷新）。
///
/// 世代与作用域都在 `ws.lane_fetch` 里（**每 lane 一份**）：`begin()` 取票，票过期就
/// 早退、且不复位 `workspace_loading` —— 收尾交给同一条 lane 里更新那次刷新。
/// 「只有最新那张票负责收尾」是这条不变量的另一半：少了它，早退的人就把 loading 留在
/// 了 `true`（右栏永久骨架屏）。
pub(crate) async fn reload_workspace_panel(ws: WorkspacePanelSignals, locale: Locale) {
    let fetch = ws.lane_fetch.get_value();
    let ballot = fetch.begin();

    ws.workspace_subtree_expanded.set(HashSet::new());
    ws.workspace_subtree_cache.set(HashMap::new());
    ws.workspace_subtree_loading.set(HashSet::new());
    ws.workspace_loading.set(true);
    let outcome = fetch_workspace(fetch.scope(), None, locale).await;
    if !fetch.is_latest(ballot) {
        return;
    }
    match outcome {
        Ok(d) => {
            ws.workspace_err.set(None);
            ws.workspace_path_draft.set(d.path.clone());
            ws.workspace_data.set(Some(d));
        }
        Err(e) => {
            ws.workspace_err.set(Some(e));
            ws.workspace_data.set(None);
        }
    }
    ws.workspace_loading.set(false);
}

/// 新建/删除后刷新：保留展开状态，更新根目录与已展开子目录列表（不整页骨架屏）。
pub(crate) async fn refresh_workspace_panel_after_mutation(
    ws: WorkspacePanelSignals,
    locale: Locale,
    hint: &WorkspaceTreeRefreshHint,
) {
    let fetch = ws.lane_fetch.get_value();
    let ballot = fetch.begin();

    if let Some(deleted_rel) = hint.deleted_rel.as_deref() {
        let mut expanded = ws.workspace_subtree_expanded.get_untracked();
        let mut cache = ws.workspace_subtree_cache.get_untracked();
        crate::app::workspace::tree::workspace_prune_subtree_state(
            &mut expanded,
            &mut cache,
            deleted_rel,
        );
        ws.workspace_subtree_expanded.set(expanded);
        ws.workspace_subtree_cache.set(cache);
    }

    ws.workspace_subtree_expanded.update(|expanded| {
        crate::app::workspace::tree::workspace_expand_ancestor_dirs(
            expanded,
            hint.parent_rel.as_str(),
        );
    });

    let root_ok = match fetch_workspace(fetch.scope(), None, locale).await {
        Ok(d) => {
            if !fetch.is_latest(ballot) {
                return;
            }
            ws.workspace_err.set(None);
            ws.workspace_path_draft.set(d.path.clone());
            ws.workspace_data.set(Some(d));
            true
        }
        Err(e) => {
            if !fetch.is_latest(ballot) {
                return;
            }
            ws.workspace_err.set(Some(e));
            false
        }
    };
    // 收尾：把 `workspace_loading` 落回 `false`。本函数自己从不把它置 `true`，但
    // `reload_workspace_panel` 可能刚被这次刷新顶掉、在「票过期」处早退（它不再收尾）——
    // 这里不清理就是永久骨架屏。
    ws.workspace_loading.set(false);
    if !root_ok {
        return;
    }

    let expanded: Vec<String> = ws
        .workspace_subtree_expanded
        .get_untracked()
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();

    for rel in expanded {
        if !fetch.is_latest(ballot) {
            return;
        }
        subtree_loading_path(rel.clone(), ws.workspace_subtree_loading);
        let res = fetch_workspace(fetch.scope(), Some(rel.as_str()), locale).await;
        subtree_loading_path_done(rel.as_str(), ws.workspace_subtree_loading);
        if !fetch.is_latest(ballot) {
            return;
        }
        match res {
            Ok(d) => {
                ws.workspace_subtree_cache.update(|m| {
                    m.insert(rel, d);
                });
            }
            Err(e) => {
                ws.workspace_subtree_cache.update(|m| {
                    m.insert(rel, workspace_data_error_entry(e));
                });
            }
        }
    }
}

fn subtree_loading_path(rel: String, workspace_subtree_loading: RwSignal<HashSet<String>>) {
    workspace_subtree_loading.update(|s| {
        s.insert(rel);
    });
}

fn subtree_loading_path_done(rel: &str, workspace_subtree_loading: RwSignal<HashSet<String>>) {
    workspace_subtree_loading.update(|s| {
        s.remove(rel);
    });
}

pub fn begin_side_column_resize(
    ev: web_sys::MouseEvent,
    side_panel_view: RwSignal<SidePanelView>,
    side_width: RwSignal<f64>,
    side_resize_dragging: RwSignal<bool>,
    side_resize_session: Rc<RefCell<Option<(f64, f64)>>>,
    side_resize_handles: Rc<RefCell<Option<(WindowListenerHandle, WindowListenerHandle)>>>,
) {
    if ev.button() != 0 {
        return;
    }
    if matches!(side_panel_view.get_untracked(), SidePanelView::None) {
        return;
    }
    ev.prevent_default();
    if let Some((m, u)) = side_resize_handles.borrow_mut().take() {
        m.remove();
        u.remove();
        *side_resize_session.borrow_mut() = None;
        side_resize_dragging.set(false);
    }

    *side_resize_session.borrow_mut() = Some((ev.client_x() as f64, side_width.get_untracked()));
    side_resize_dragging.set(true);

    let session_m = Rc::clone(&side_resize_session);
    let session_u = Rc::clone(&side_resize_session);
    let handles_slot = Rc::clone(&side_resize_handles);
    let side_w = side_width;
    let drag_sig = side_resize_dragging;

    let hm = window_event_listener(leptos::ev::mousemove, move |e: web_sys::MouseEvent| {
        // 必须先释放 `Ref` 再 `side_w.set`：否则同步渲染可能再次触碰 `side_resize_session`，
        // 触发 RefCell 冲突；WASM 下偶现为 `Out of bounds memory access` / closure invoke 栈。
        let Some((sx, sw)) = session_m.borrow().as_ref().copied() else {
            return;
        };
        let cx = e.client_x() as f64;
        side_w.set(clamp_side_width_for_viewport(sw - (cx - sx)));
    });

    let hu = window_event_listener(leptos::ev::mouseup, move |_e: web_sys::MouseEvent| {
        *session_u.borrow_mut() = None;
        drag_sig.set(false);
        if let Some((m, u)) = handles_slot.borrow_mut().take() {
            m.remove();
            u.remove();
        }
    });

    *side_resize_handles.borrow_mut() = Some((hm, hu));
}

#[cfg(test)]
mod workspace_file_kind_tests {
    use super::WorkspaceFileKind;
    use super::workspace_file_kind;

    #[test]
    fn ext_and_special_names() {
        assert_eq!(workspace_file_kind("lib.rs"), WorkspaceFileKind::Code);
        assert_eq!(workspace_file_kind("app.tsx"), WorkspaceFileKind::Web);
        assert_eq!(workspace_file_kind("package.json"), WorkspaceFileKind::Data);
        assert_eq!(
            workspace_file_kind("README.md"),
            WorkspaceFileKind::Markdown
        );
        assert_eq!(workspace_file_kind("icon.png"), WorkspaceFileKind::Image);
        assert_eq!(workspace_file_kind("run.sh"), WorkspaceFileKind::Shell);
        assert_eq!(workspace_file_kind("Cargo.lock"), WorkspaceFileKind::Lock);
        assert_eq!(workspace_file_kind("notes.txt"), WorkspaceFileKind::Text);
        assert_eq!(workspace_file_kind("Makefile"), WorkspaceFileKind::Shell);
        assert_eq!(workspace_file_kind("Dockerfile"), WorkspaceFileKind::Shell);
        assert_eq!(workspace_file_kind("weird.bin"), WorkspaceFileKind::Generic);
    }

    /// `refresh_workspace_panel_after_mutation` 必须能把 `workspace_loading` 落回 `false`。
    ///
    /// 只锁源码里那一句：async + 信号的组合在 host 单测里跑不动，而这条不变量正是
    /// 「`reload_workspace_panel` 被它顶掉 → 在票过期处早退、没人再收尾 → 永久骨架屏」
    /// 的挡板（抄 `status/bar.rs` 的源码断言先例）。
    #[test]
    fn the_after_mutation_refresh_clears_the_loading_flag() {
        let src = include_str!("shell.rs");
        let start = src
            .find("pub(crate) async fn refresh_workspace_panel_after_mutation(")
            .expect("函数还在");
        let body = &src[start..];
        let end = body.find("\n}\n").expect("函数体结束");
        assert!(
            body[..end].contains("workspace_loading.set(false)"),
            "after_mutation 刷新不收尾 loading → reload 被顶掉后永久骨架屏"
        );
    }
}
