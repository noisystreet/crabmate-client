//! 侧栏「已保存模型」：非机密字段在 **`llm_overrides.saved_models`**；密钥在本机钥匙串/Keystore。

use crabmate_client_api::client_llm_presets::select_id_for_url;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::client_llm_cache::{normalize_llm_thinking_mode, with_mem, with_mem_mut};
use super::client_llm_storage;
use super::llm_secrets_local::{
    PersistKind, get_saved_preset_api_key, saved_preset_api_key_is_set, set_client_llm_api_key,
    set_executor_llm_api_key, set_saved_preset_api_key, set_saved_preset_api_key_async,
};

/// 应用预设时的密钥：优先用会话草稿（避免异步落盘竞态），否则读本机已存密钥。
fn api_key_for_preset_apply(preset: &SavedModelPreset) -> String {
    let draft = preset.api_key.trim();
    if !draft.is_empty() {
        set_saved_preset_api_key(&preset.label, &preset.api_base, &preset.model, draft);
        return draft.to_string();
    }
    get_saved_preset_api_key(&preset.label, &preset.api_base, &preset.model)
}

fn default_preset_enabled() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedModelPreset {
    pub label: String,
    pub api_base: String,
    /// `api_base` 在下拉里的投影（`select_id_for_url(api_base)`），**不是独立身份**。
    ///
    /// 匹配只看 `api_base` + `model`（见 [`matching_saved_preset_index`]）：把派生值存一份再
    /// 逐字比，两份必然分叉（`+` 弹窗写空串、草稿按 `api_base` 算出 `custom`）。字段留下来
    /// 只为兼容仍按它比较的老读者，写盘前一律按 `api_base` 重算。
    pub api_base_preset_select: String,
    pub model: String,
    pub temperature: String,
    pub llm_context_tokens: String,
    pub llm_thinking_mode: String,
    /// 仅本机会话草稿用；写入 `/user-data/llm-overrides` 前会清空。
    #[serde(default)]
    pub api_key: String,
    /// 本机是否已为该条目存过密钥（不回显明文）。
    #[serde(default)]
    pub has_api_key: bool,
    #[serde(default = "default_preset_enabled")]
    pub enabled: bool,
}

/// 旧版 llm-overrides 若含明文 `api_key`：迁入本机并清空 JSON 字段；`has_api_key` 只信本机。
pub async fn migrate_saved_models_secrets_to_local(mut saved: Vec<Value>) -> Vec<Value> {
    for v in &mut saved {
        let Ok(mut preset) = serde_json::from_value::<SavedModelPreset>(v.clone()) else {
            continue;
        };
        if !preset.api_key.trim().is_empty() {
            let _ = set_saved_preset_api_key_async(
                &preset.label,
                &preset.api_base,
                &preset.model,
                &preset.api_key,
            )
            .await;
            preset.api_key.clear();
        }
        preset.has_api_key =
            saved_preset_api_key_is_set(&preset.label, &preset.api_base, &preset.model);
        // 思考模式本机两态：清洗旧版遗留的 `server` 值。
        preset.llm_thinking_mode =
            normalize_llm_thinking_mode(&preset.llm_thinking_mode).to_string();
        // 下拉投影按 `api_base` 重算：旧条目里是 `+` 弹窗写死的空串（或别处的旧值）。
        preset.api_base_preset_select = select_id_for_url(&preset.api_base).to_string();
        if let Ok(cleaned) = serde_json::to_value(&preset) {
            *v = cleaned;
        }
    }
    saved
}

fn preset_for_server_put(p: &SavedModelPreset) -> SavedModelPreset {
    let has = saved_preset_api_key_is_set(&p.label, &p.api_base, &p.model)
        || !p.api_key.trim().is_empty();
    SavedModelPreset {
        label: p.label.clone(),
        api_base: p.api_base.clone(),
        // 派生字段：一律按 `api_base` 重算（也顺带把老条目里的空串修好）。
        api_base_preset_select: select_id_for_url(&p.api_base).to_string(),
        model: p.model.clone(),
        temperature: p.temperature.clone(),
        llm_context_tokens: p.llm_context_tokens.clone(),
        llm_thinking_mode: p.llm_thinking_mode.clone(),
        api_key: String::new(),
        has_api_key: has,
        enabled: p.enabled,
    }
}

#[must_use]
pub fn load_saved_model_presets_from_storage() -> Vec<SavedModelPreset> {
    with_mem(|m| {
        m.saved_models
            .iter()
            .filter_map(|v| serde_json::from_value::<SavedModelPreset>(v.clone()).ok())
            .map(|mut p| {
                p.has_api_key = saved_preset_api_key_is_set(&p.label, &p.api_base, &p.model);
                p.llm_thinking_mode = normalize_llm_thinking_mode(&p.llm_thinking_mode).to_string();
                p.api_key.clear();
                p
            })
            .collect()
    })
}

/// 「已保存模型」是**整表替换**：本地列表还没与服务端对齐过就写，等于拿一张空列表把
/// 盘上那份抹掉（Server #1689）。水合成功之前一律拒绝写。
fn require_overrides_hydrated(loc: crate::i18n::Locale) -> Result<(), String> {
    if super::client_llm_cache::llm_overrides_hydrated() {
        Ok(())
    } else {
        Err(crate::i18n::settings_models_presets_not_synced(loc).to_string())
    }
}

fn saved_models_values(presets: &[SavedModelPreset]) -> Vec<Value> {
    presets
        .iter()
        .map(preset_for_server_put)
        .filter_map(|p| serde_json::to_value(p).ok())
        .collect()
}

/// 让进程内缓存跟上本地列表：`load_saved_model_presets_from_storage()`（设置页与 tick 刷新读
/// 的是它）才不会在 `await` 期间还返回上一版。
fn stage_saved_models_in_cache(presets: &[SavedModelPreset]) {
    with_mem_mut(|m| m.saved_models = saved_models_values(presets));
}

/// 模型配置页的即时保存：未水合时**同步**返回 `Err`（调用方当场显示），写入在后台跑，
/// 网络 / 落盘失败经 `feedback` 回显（此前是 `let _ =` 吞掉）。
pub fn persist_saved_model_presets_with_feedback(
    presets: &[SavedModelPreset],
    loc: crate::i18n::Locale,
    feedback: RwSignal<Option<String>>,
) -> Result<(), String> {
    require_overrides_hydrated(loc)?;
    stage_saved_models_in_cache(presets);
    let owned = presets.to_vec();
    leptos::task::spawn_local(async move {
        if let Err(e) = persist_saved_model_presets_to_storage_async(&owned, loc).await {
            feedback.set(Some(e));
        }
    });
    Ok(())
}

async fn persist_saved_model_preset_secrets_async(
    presets: &[SavedModelPreset],
) -> Result<Option<PersistKind>, String> {
    let mut kind_acc: Option<PersistKind> = None;
    for p in presets {
        let key_upd = if !p.api_key.trim().is_empty() {
            Some(p.api_key.as_str())
        } else if !p.has_api_key {
            Some("")
        } else {
            None
        };
        if let Some(k) = key_upd {
            let kind = set_saved_preset_api_key_async(&p.label, &p.api_base, &p.model, k).await?;
            kind_acc = Some(match (kind_acc, kind) {
                (None, k) => k,
                (Some(PersistKind::BrowserInsecure), _) | (_, PersistKind::BrowserInsecure) => {
                    PersistKind::BrowserInsecure
                }
                (Some(PersistKind::Durable), PersistKind::Durable) => PersistKind::Durable,
            });
        }
    }
    Ok(kind_acc)
}

/// 设置保存：写非机密列表（`GET` → 只覆盖 `saved_models` → `PUT`）并等待本机密钥落盘结果。
pub async fn persist_saved_model_presets_to_storage_async(
    presets: &[SavedModelPreset],
    loc: crate::i18n::Locale,
) -> Result<Option<PersistKind>, String> {
    require_overrides_hydrated(loc)?;
    stage_saved_models_in_cache(presets);
    let kind = persist_saved_model_preset_secrets_async(presets).await?;
    client_llm_storage::put_llm_overrides_scoped(
        client_llm_storage::LlmOverridesScope::SavedModels,
        loc,
    )
    .await?;
    Ok(kind)
}

/// 将一条已保存预设应用到「主 LLM」草稿；若本机有密钥则写入主模型密钥槽。
pub fn apply_saved_model_preset_to_main_fields(
    preset: &SavedModelPreset,
    drafts: MainLlmDraftSignals,
) {
    let MainLlmDraftSignals {
        llm_api_base_draft,
        llm_api_base_preset_select,
        llm_model_draft,
        llm_temperature_draft,
        llm_context_tokens_draft,
        llm_thinking_mode_draft,
    } = drafts;
    llm_api_base_draft.set(preset.api_base.clone());
    llm_api_base_preset_select.set(select_id_for_url(&preset.api_base).to_string());
    llm_model_draft.set(preset.model.clone());
    llm_temperature_draft.set(preset.temperature.clone());
    llm_context_tokens_draft.set(preset.llm_context_tokens.clone());
    llm_thinking_mode_draft.set(preset.llm_thinking_mode.clone());

    let key = api_key_for_preset_apply(preset);
    if !key.trim().is_empty() {
        with_mem_mut(|m| m.api_key = key.clone());
        set_client_llm_api_key(&key);
    }
}

#[derive(Clone, Copy)]
pub struct MainLlmDraftSignals {
    pub llm_api_base_draft: RwSignal<String>,
    pub llm_api_base_preset_select: RwSignal<String>,
    pub llm_model_draft: RwSignal<String>,
    pub llm_temperature_draft: RwSignal<String>,
    pub llm_context_tokens_draft: RwSignal<String>,
    pub llm_thinking_mode_draft: RwSignal<String>,
}

/// 将一条已保存预设应用到「执行器 LLM」草稿；若本机有密钥则写入执行器密钥槽。
pub fn apply_saved_model_preset_to_executor_fields(
    preset: &SavedModelPreset,
    drafts: ExecutorLlmDraftSignals,
) {
    let ExecutorLlmDraftSignals {
        executor_llm_api_base_draft,
        executor_llm_api_base_preset_select,
        executor_llm_model_draft,
    } = drafts;
    executor_llm_api_base_draft.set(preset.api_base.clone());
    executor_llm_api_base_preset_select.set(select_id_for_url(&preset.api_base).to_string());
    executor_llm_model_draft.set(preset.model.clone());

    let key = api_key_for_preset_apply(preset);
    if !key.trim().is_empty() {
        with_mem_mut(|m| m.executor_api_key = key.clone());
        set_executor_llm_api_key(&key);
    }
}

#[derive(Clone, Copy)]
pub struct ExecutorLlmDraftSignals {
    pub executor_llm_api_base_draft: RwSignal<String>,
    pub executor_llm_api_base_preset_select: RwSignal<String>,
    pub executor_llm_model_draft: RwSignal<String>,
}

/// 查找与给定 `api_base` / `model` 一致（且启用）的首条已保存预设下标。
///
/// 只比这两项：`api_base_preset_select` 是 `api_base` 的投影（`select_id_for_url`），拿它当
/// 身份就等着两份分叉 —— `+` 弹窗写的是空串，而草稿按 `api_base` 算出来的是 `custom`。
#[must_use]
pub fn matching_saved_preset_index(
    presets: &[SavedModelPreset],
    api_base: &str,
    model: &str,
) -> Option<usize> {
    presets.iter().position(|p| {
        p.enabled && p.api_base.trim() == api_base.trim() && p.model.trim() == model.trim()
    })
}

#[cfg(test)]
mod matching_tests {
    use super::*;

    fn preset(
        label: &str,
        api_base: &str,
        model: &str,
        select: &str,
        enabled: bool,
    ) -> SavedModelPreset {
        SavedModelPreset {
            label: label.to_string(),
            api_base: api_base.to_string(),
            api_base_preset_select: select.to_string(),
            model: model.to_string(),
            temperature: String::new(),
            llm_context_tokens: String::new(),
            llm_thinking_mode: "off".to_string(),
            api_key: String::new(),
            has_api_key: false,
            enabled,
        }
    }

    /// `+` 弹窗建的条目 `api_base_preset_select` 是空串，而草稿给 `https://api.deepseek.com`
    /// 算出来的是 `custom`（预设表里 deepseek 是 `.../v1`）—— 仍然要能选中（#914）。
    #[test]
    fn matches_regardless_of_the_stored_select_projection() {
        let presets = vec![preset(
            "deepseek-flash",
            "https://api.deepseek.com",
            "deepseek-flash",
            "",
            true,
        )];
        assert_eq!(
            matching_saved_preset_index(&presets, "https://api.deepseek.com", "deepseek-flash"),
            Some(0)
        );
    }

    #[test]
    fn skips_disabled_and_needs_both_api_base_and_model() {
        let presets = vec![
            preset("off", "https://a.example/v1", "m1", "custom", false),
            preset("on", "https://a.example/v1", "m2", "custom", true),
        ];
        assert_eq!(
            matching_saved_preset_index(&presets, "https://a.example/v1", "m1"),
            None,
            "停用的条目不算命中"
        );
        assert_eq!(
            matching_saved_preset_index(&presets, "https://a.example/v1", "m2"),
            Some(1)
        );
        assert_eq!(
            matching_saved_preset_index(&presets, "https://b.example/v1", "m2"),
            None,
            "api_base 不同不算命中"
        );
    }
}
