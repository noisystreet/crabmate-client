//! 已保存模型列表：本机持久化（从 `mod` 拆出以降低单文件物理行数棘轮）。

use std::sync::Arc;

use leptos::prelude::*;

use crate::api::{SavedModelPreset, persist_saved_model_presets_with_feedback};
use crate::i18n::Locale;

/// 将完整列表写入本机并刷新 dirty baseline；失败时写 `llm_settings_feedback`、**不**修改
/// `saved_model_presets`（未水合时当场 `Err`：那时本地列表可能只是空的，写回去等于把盘上那份抹掉——Server #1689）。
pub(crate) fn try_persist_saved_presets_with_feedback(
    next: Vec<SavedModelPreset>,
    loc: Locale,
    saved_model_presets: RwSignal<Vec<SavedModelPreset>>,
    sync_saved_presets_baseline: &Arc<dyn Fn() + Send + Sync>,
    llm_settings_feedback: RwSignal<Option<String>>,
) -> bool {
    match persist_saved_model_presets_with_feedback(&next, loc, llm_settings_feedback) {
        Ok(()) => {
            saved_model_presets.set(next);
            sync_saved_presets_baseline();
            llm_settings_feedback.set(None);
            true
        }
        Err(e) => {
            llm_settings_feedback.set(Some(e));
            false
        }
    }
}
