//! IDE 菜单栏信号 bundle（避免组件形参过多）。

use leptos::prelude::*;

use crate::app::ide::codemirror::IdeEditorHost;

use crate::app::app_signals::{IdeChromeSignals, IdeEditorSignals};
use crate::app::ide::layout_switch::IdeLayoutToggleSignals;
use crate::app::ide::save::IdeSaveContext;
use crate::app::ide::tabs::IdeTabsHandle;
use crate::app::workspace::root_actions::WorkspaceRootPickHandle;
use crate::i18n::Locale;

use super::menu_id::IdeMenuId;

/// IDE 顶栏菜单状态（由 [`crate::app::ide::session`] 构造并注册，供统一顶栏读取）。
#[derive(Clone, Copy)]
pub struct IdeMenuBarBridge {
    pub signals: IdeMenuBarSignals,
    pub open_menu: RwSignal<Option<IdeMenuId>>,
    pub save_enabled: Memo<bool>,
    pub save_all_enabled: Memo<bool>,
}

#[derive(Clone, Copy)]
pub struct IdeMenuBarSignals {
    pub locale: RwSignal<Locale>,
    pub chrome: IdeChromeSignals,
    pub editor: IdeEditorSignals,
    pub layout_toggle: IdeLayoutToggleSignals,
    pub ide_settings_page: RwSignal<bool>,
    pub ide_menubar_dropdown_open: RwSignal<bool>,
    pub ide_path: RwSignal<Option<String>>,
    pub ide_text: RwSignal<String>,
    pub ide_baseline: RwSignal<String>,
    pub ide_load_busy: RwSignal<bool>,
    pub ide_save_busy: RwSignal<bool>,
    pub editor_host: IdeEditorHost,
    pub tabs: IdeTabsHandle,
    pub save_ctx: IdeSaveContext,
    pub workspace_pick: WorkspaceRootPickHandle,
}
