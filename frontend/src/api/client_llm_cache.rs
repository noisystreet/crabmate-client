//! 进程内 LLM 覆盖缓存（非机密：`/user-data/llm-overrides`；密钥：本机钥匙串/Keystore）。

use std::cell::RefCell;

use serde_json::Value;

thread_local! {
    static LLM_MEM: RefCell<LlmMem> = RefCell::new(LlmMem::default());
}

#[derive(Clone, Default)]
pub(crate) struct LlmMem {
    pub(crate) api_base: String,
    pub(crate) model: String,
    pub(crate) temperature: String,
    pub(crate) llm_context_tokens: String,
    pub(crate) llm_thinking_mode: String,
    pub(crate) api_key: String,
    pub(crate) executor_api_base: String,
    pub(crate) executor_model: String,
    pub(crate) executor_api_key: String,
    pub(crate) execution_mode: String,
    pub(crate) readonly_ttl_follow_server: bool,
    pub(crate) saved_models: Vec<Value>,
    /// 是否**成功**与服务端 `llm-overrides` 对齐过一次（`false` = 缓存还没被服务端的值填过）。
    ///
    /// 「已保存模型」是整表替换：没对齐过就写，等于拿一张空列表把盘上那份抹掉
    /// （Server #1689）。所以它挡住 `saved_models` 的写，直到水合真的成功。
    pub(crate) hydrated: bool,
}

pub fn with_mem<R>(f: impl FnOnce(&LlmMem) -> R) -> R {
    LLM_MEM.with(|c| f(&c.borrow()))
}

pub fn with_mem_mut<R>(f: impl FnOnce(&mut LlmMem) -> R) -> R {
    LLM_MEM.with(|c| f(&mut c.borrow_mut()))
}

/// 规范化思考模式：仅接受 `on`，其余（空 / 旧版 `server` / 未知值）一律视为 `off`。
pub fn normalize_llm_thinking_mode(raw: &str) -> &'static str {
    if raw.trim() == "on" { "on" } else { "off" }
}

#[cfg(target_arch = "wasm32")]
fn read_thinking_mode_local_storage() -> Option<String> {
    // 分域：思考模式跟着「这次连接」走（两台 serve 的模型配置本就不同），
    // 键的拼接与旧键迁移都收在 `api::browser` 一处。
    // #558 项 3b：域也由 holder 给（单 lane 时等于壳注入值），不再自己取全局值。
    super::browser::read_scoped_local_storage_raw_on(
        &super::connection_scope::active_holder(),
        super::storage_scope::LLM_THINKING_MODE_KEY,
    )
    .map(|v| v.trim().to_string())
}

#[cfg(target_arch = "wasm32")]
fn write_thinking_mode_local_storage(normalized: &str) {
    super::browser::write_scoped_local_storage_raw_on(
        &super::connection_scope::active_holder(),
        super::storage_scope::LLM_THINKING_MODE_KEY,
        normalized,
    );
}

/// 同步把本机 `localStorage` 的思考模式恢复进进程内缓存（缺失 / 非法值视为 `off`）。
pub fn hydrate_llm_thinking_mode_from_local() {
    #[cfg(target_arch = "wasm32")]
    {
        let normalized = read_thinking_mode_local_storage()
            .as_deref()
            .map(normalize_llm_thinking_mode)
            .unwrap_or("off");
        with_mem_mut(|m| m.llm_thinking_mode = normalized.to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        with_mem_mut(|m| {
            if m.llm_thinking_mode.trim() != "on" {
                m.llm_thinking_mode = "off".to_string();
            }
        });
    }
}

/// 思考模式持久化（写侧已规范化为 `on` / `off`；仅 wasm 落 `localStorage`）。
pub(crate) fn persist_llm_thinking_mode_local(raw: &str) {
    let normalized = normalize_llm_thinking_mode(raw);
    #[cfg(target_arch = "wasm32")]
    write_thinking_mode_local_storage(normalized);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = normalized;
}

/// signals 构造期同步恢复：`localStorage` → mem，并返回初始两态值（`on` / `off`）。
pub fn load_llm_thinking_mode_initial() -> String {
    hydrate_llm_thinking_mode_from_local();
    with_mem(|m| normalize_llm_thinking_mode(&m.llm_thinking_mode).to_string())
}

pub async fn hydrate_from_server(loc: crate::i18n::Locale) {
    use super::github_secrets_local::hydrate_github_secrets_from_secure_store;
    use super::llm_secrets_local::{
        client_llm_api_key, executor_llm_api_key, hydrate_llm_secrets_from_secure_store,
    };
    use super::saved_models::migrate_saved_models_secrets_to_local;
    use super::user_data::fetch_llm_overrides;

    hydrate_llm_secrets_from_secure_store().await;
    hydrate_github_secrets_from_secure_store().await;

    // 密钥槽读的是**本机钥匙串**，跟这次 GET 成不成功无关：先同步进缓存（`chat` 请求体读它），
    // 免得下面那条早退顺手把密钥状态也一并冻住。
    let client_key = client_llm_api_key();
    let executor_key = executor_llm_api_key();
    with_mem_mut(|m| {
        m.api_key = client_key;
        m.executor_api_key = executor_key;
    });

    // 取不到就**保持缓存其余字段原样**并就此返回：`unwrap_or_default()` 会把 `saved_models`
    // （和 `execution_mode`）一起清空，之后任意一次 `PUT /user-data/llm-overrides`
    // （服务端是整文件替换）就把盘上那份写没了（Server #1689）。
    let Ok(file) = fetch_llm_overrides(loc).await else {
        return;
    };
    let saved = migrate_saved_models_secrets_to_local(file.saved_models).await;

    with_mem_mut(|m| {
        m.api_base = file.client_llm.api_base.unwrap_or_default();
        m.model = file.client_llm.model.unwrap_or_default();
        m.temperature = file.client_llm.temperature.unwrap_or_default();
        m.llm_context_tokens = file.client_llm.llm_context_tokens.unwrap_or_default();
        // `llm_thinking_mode` 已改为本机两态（`localStorage`），服务端不再存储，水合不覆盖。
        m.executor_api_base = file.executor_llm.api_base.unwrap_or_default();
        m.executor_model = file.executor_llm.model.unwrap_or_default();
        m.execution_mode = file.execution_mode.unwrap_or_default();
        m.saved_models = saved;
        m.hydrated = true;
    });
}

/// 缓存是否已**成功**与服务端 `llm-overrides` 对齐过（供「已保存模型」的写闸使用）。
#[must_use]
pub fn llm_overrides_hydrated() -> bool {
    with_mem(|m| m.hydrated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_accepts_on_only_and_falls_back_to_off() {
        assert_eq!(normalize_llm_thinking_mode("on"), "on");
        assert_eq!(normalize_llm_thinking_mode(" on "), "on");
        assert_eq!(normalize_llm_thinking_mode("off"), "off");
        assert_eq!(normalize_llm_thinking_mode(""), "off");
        assert_eq!(normalize_llm_thinking_mode("server"), "off");
        assert_eq!(normalize_llm_thinking_mode("ON"), "off");
    }

    #[test]
    fn hydrate_local_normalizes_legacy_values_but_keeps_on() {
        with_mem_mut(|m| m.llm_thinking_mode = "server".to_string());
        hydrate_llm_thinking_mode_from_local();
        with_mem(|m| assert_eq!(m.llm_thinking_mode, "off"));

        with_mem_mut(|m| m.llm_thinking_mode = "on".to_string());
        hydrate_llm_thinking_mode_from_local();
        with_mem(|m| assert_eq!(m.llm_thinking_mode, "on"));
    }

    #[test]
    fn load_initial_returns_two_state_value() {
        with_mem_mut(|m| m.llm_thinking_mode = "server".to_string());
        assert_eq!(load_llm_thinking_mode_initial(), "off");
    }
}
