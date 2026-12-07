//! 变更集的文件列表区（#320 / Wave 2.1）：按增 / 改 / 删分区，宽屏点路径在 IDE 打开。
//!
//! 数据来自 [`parse_changelist_markdown`](crate::domain::changelist::parse_changelist_markdown)
//! 对 `GET /workspace/changelog` 正文的**过渡期**解析（见那个模块的文档：服务端给出结构化
//! changelog 后整体删除）。本文件只负责把条目画出来，不做任何格式判断。
//!
//! # 两条产品口径
//!
//! - **可点 = 宽屏且不是「已删除」**：窄屏 / Android 远端薄客户端没有 IDE 布局（判据复用
//!   [`WorkspaceOpenInEditorSignals::available`]，与工作区右键、工具卡「打开此文件」同源），
//!   此时路径渲染成纯文本；「已删除」的文件点开必然失败（文件已不在磁盘上），所以也不给链接。
//! - **点开前先关弹窗**：弹层是 `position: fixed; inset: 0; z-index: 60`，不关掉的话 IDE 即使
//!   切过去也被压在遮罩下面，看起来像「点了没反应」。

use leptos::prelude::*;

use crate::app::workspace::context_menu::{WorkspaceOpenInEditorSignals, open_file_in_editor};
use crate::domain::changelist::{ChangelistFile, ChangelistFileKind};
use crate::i18n::{self, Locale};

/// 分区顺序固定为「新增 → 修改 → 删除 → 未标注」，与条目在正文里的先后无关。
const GROUP_ORDER: [ChangelistFileKind; 4] = [
    ChangelistFileKind::Added,
    ChangelistFileKind::Modified,
    ChangelistFileKind::Deleted,
    ChangelistFileKind::Unmarked,
];

/// 列表区所需句柄（收成一个 `Copy` 结构，免得每层视图都摊开三个信号）。
#[derive(Clone, Copy)]
pub(super) struct ChangelistFilesSignals {
    pub locale: RwSignal<Locale>,
    /// 弹层开合信号：打开文件前先关掉它。
    pub modal_open: RwSignal<bool>,
    /// 复用工作区右键 / 工具卡同款桥接（含窄屏判定）。
    pub open_in_editor: WorkspaceOpenInEditorSignals,
}

/// 文件列表区。没有可展示条目时**整块不渲染**（不留空容器，正文里本来就写清了有没有改动）。
pub(super) fn changelist_files_section(
    body: RwSignal<super::ChangelistModalBodyState>,
    signals: ChangelistFilesSignals,
) -> impl IntoView {
    move || {
        let files = body.get().files_for_dom();
        if files.is_empty() {
            return ().into_any();
        }
        view! {
            <div class="changelist-files" data-testid="changelist-files">
                {render_groups(files, signals)}
            </div>
        }
        .into_any()
    }
}

/// 按 [`GROUP_ORDER`] 分组渲染；空组不出现。
fn render_groups(files: Vec<ChangelistFile>, signals: ChangelistFilesSignals) -> AnyView {
    GROUP_ORDER
        .into_iter()
        .filter_map(|kind| {
            let rows: Vec<ChangelistFile> =
                files.iter().filter(|f| f.kind == kind).cloned().collect();
            (!rows.is_empty()).then_some((kind, rows))
        })
        .map(|(kind, rows)| group_view(kind, rows, signals))
        .collect_view()
        .into_any()
}

fn group_view(
    kind: ChangelistFileKind,
    rows: Vec<ChangelistFile>,
    signals: ChangelistFilesSignals,
) -> impl IntoView {
    let total = rows.len();
    view! {
        <div class="changelist-files-group" data-testid=group_testid(kind)>
            <h3 class="changelist-files-group-title">
                {move || group_title(signals.locale.get(), kind)}
                <span class="changelist-files-group-count">{total}</span>
            </h3>
            <ul class="changelist-files-list">
                {rows
                    .into_iter()
                    .map(|row| row_view(row, signals))
                    .collect_view()}
            </ul>
        </div>
    }
}

fn row_view(row: ChangelistFile, signals: ChangelistFilesSignals) -> impl IntoView {
    let kind = row.kind;
    // 路径放 `StoredValue`：它是 `Copy`，「纯文本 / 无障碍标签 / 点击」三个闭包可以各自
    // 按值捕获；`get_value()` 每次克隆，不会把 `String` 移出去（直接捕获会让外层闭包
    // 退化成 `FnOnce`，而 `Show` 的 children 要求 `Fn`）。
    let path = StoredValue::new(row.path);
    view! {
        <li class="changelist-files-row">
            <Show
                when=move || linkable(kind, signals.open_in_editor.available())
                fallback=move || {
                    view! { <span class="changelist-files-path">{move || path.get_value()}</span> }
                }
            >
                <button
                    type="button"
                    class="changelist-files-path-btn"
                    prop:title=move || i18n::changelist_open_in_editor(signals.locale.get())
                    prop:aria-label=move || {
                        i18n::changelist_open_in_editor_path(
                            signals.locale.get(),
                            path.get_value().as_str(),
                        )
                    }
                    on:click=move |_| {
                        // 先确认真的打开了再收弹窗：窄屏下 `open_file_in_editor` 返回 false，
                        // 此时关掉弹窗等于「点一下东西没了」。
                        if open_file_in_editor(signals.open_in_editor, path.get_value()) {
                            signals.modal_open.set(false);
                        }
                    }
                >
                    {move || path.get_value()}
                </button>
            </Show>
        </li>
    }
}

/// 该行能否点开：文件还在（不是已删除）且桥接可用（宽屏、非 Android 远端）。
///
/// 第二个参数刻意收成 `bool`：视口 / 远端判据由 [`WorkspaceOpenInEditorSignals`] 提供，
/// 这里只负责「类型 × 可用性」这条纯规则，好让 host 单测覆盖。
fn linkable(kind: ChangelistFileKind, bridge_available: bool) -> bool {
    kind != ChangelistFileKind::Deleted && bridge_available
}

fn group_title(locale: Locale, kind: ChangelistFileKind) -> &'static str {
    match kind {
        ChangelistFileKind::Added => i18n::changelist_group_added(locale),
        ChangelistFileKind::Modified => i18n::changelist_group_modified(locale),
        ChangelistFileKind::Deleted => i18n::changelist_group_deleted(locale),
        ChangelistFileKind::Unmarked => i18n::changelist_group_unmarked(locale),
    }
}

fn group_testid(kind: ChangelistFileKind) -> &'static str {
    match kind {
        ChangelistFileKind::Added => "changelist-files-added",
        ChangelistFileKind::Modified => "changelist-files-modified",
        ChangelistFileKind::Deleted => "changelist-files-deleted",
        ChangelistFileKind::Unmarked => "changelist-files-unmarked",
    }
}

#[cfg(test)]
mod tests {
    use super::linkable;
    use crate::domain::changelist::ChangelistFileKind;

    /// 已删除的文件点开必然失败（磁盘上没了）—— 宽屏也不给链接。
    #[test]
    fn deleted_files_are_never_linkable() {
        assert!(!linkable(ChangelistFileKind::Deleted, true));
        assert!(!linkable(ChangelistFileKind::Deleted, false));
    }

    /// 窄屏 / Android 远端薄客户端没有 IDE 布局。
    #[test]
    fn unavailable_bridge_makes_every_row_plain_text() {
        for kind in [
            ChangelistFileKind::Added,
            ChangelistFileKind::Modified,
            ChangelistFileKind::Unmarked,
        ] {
            assert!(!linkable(kind, false), "{kind:?} 在窄屏下不该可点");
        }
    }

    #[test]
    fn available_bridge_links_every_live_file() {
        for kind in [
            ChangelistFileKind::Added,
            ChangelistFileKind::Modified,
            ChangelistFileKind::Unmarked,
        ] {
            assert!(linkable(kind, true), "{kind:?} 在宽屏下应可点");
        }
    }
}
