//! 会话列表 / 设置 / 变更集等模态开关与变更集正文状态。

use leptos::prelude::*;

use crate::app::changelist::ChangelistModalBodyState;
use crate::app::ide::confirm::{IdeConfirmPrompt, IdeConfirmResult, IdeConfirmSignals};

#[derive(Clone, Copy)]
pub struct ModalSignals {
    pub session_modal: RwSignal<bool>,
    pub settings_page: RwSignal<bool>,
    pub ide_settings_page: RwSignal<bool>,
    /// 上下文用量可视化页（全屏页，非模态）。
    pub context_usage_page: RwSignal<bool>,
    pub changelist_modal_open: RwSignal<bool>,
    pub changelist_modal_body: RwSignal<ChangelistModalBodyState>,
    pub changelist_body_ref: NodeRef<leptos::html::Div>,
    pub changelist_fetch_nonce: RwSignal<u64>,
    /// 壳层确认框（会话删除等；WebView 上替代 `window.confirm`）。
    pub confirm_pending: RwSignal<Vec<IdeConfirmPrompt>>,
    pub confirm_result: RwSignal<Option<IdeConfirmResult>>,
    /// `/help` 帮助面板（#876）：只读模态，替代「往 transcript 插 system 消息」。
    pub help_panel_open: RwSignal<bool>,
}

impl ModalSignals {
    pub fn new() -> Self {
        Self {
            session_modal: RwSignal::new(false),
            settings_page: RwSignal::new(false),
            ide_settings_page: RwSignal::new(false),
            context_usage_page: RwSignal::new(false),
            changelist_modal_open: RwSignal::new(false),
            changelist_modal_body: RwSignal::new(ChangelistModalBodyState::default()),
            changelist_body_ref: NodeRef::new(),
            changelist_fetch_nonce: RwSignal::new(0),
            confirm_pending: RwSignal::new(Vec::new()),
            confirm_result: RwSignal::new(None),
            help_panel_open: RwSignal::new(false),
        }
    }

    #[must_use]
    pub fn confirm_signals(self) -> IdeConfirmSignals {
        IdeConfirmSignals {
            pending: self.confirm_pending,
            result: self.confirm_result,
        }
    }
}

impl Default for ModalSignals {
    fn default() -> Self {
        Self::new()
    }
}
