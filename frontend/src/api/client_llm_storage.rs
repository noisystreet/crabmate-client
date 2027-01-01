//! 侧栏「本机模型」：进程内缓存 + 非机密覆盖文件；API 密钥存本机钥匙串/Keystore。

use crabmate_client_api::{
    insert_trimmed_str, llm_context_tokens_for_chat_body, llm_thinking_mode_for_chat_body,
    readonly_tool_ttl_cache_secs_for_chat_body as readonly_tool_ttl_cache_secs_rule,
    temperature_for_chat_body,
};
use serde_json::Value;

use crate::i18n::Locale;

use super::client_llm_cache::{self, with_mem, with_mem_mut};
use super::llm_secrets_local::{
    PersistKind, client_llm_api_key_is_set, executor_llm_api_key_is_set,
    set_client_llm_api_key_async, set_executor_llm_api_key_async,
};
use super::user_data::{LlmOverridesDto, fetch_llm_overrides, put_llm_overrides};

pub async fn hydrate_client_llm_from_server(loc: Locale) {
    client_llm_cache::hydrate_from_server(loc).await;
}

fn opt_trim(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// 本次写者**拥有** `llm-overrides` 的哪一块。
///
/// `PUT /user-data/llm-overrides` 在服务端是**整文件替换**（没有 `revision`、没有合并，
/// Server #1689），所以写前必须 `GET` 现状当基线、只覆盖自己那块。否则「缓存里
/// `saved_models` 还空着」的一次保存，就能把盘上那份已保存模型整份抹掉。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LlmOverridesScope {
    /// 主模型扁平字段（设置页「保存全部」/ `/model` / `/api-base` / 底栏思考开关）。
    ClientLlm,
    /// 执行器端点。
    ExecutorLlm,
    /// 「已保存模型」注册表（整表由模型配置页拥有）。
    SavedModels,
}

/// 把缓存里本作用域拥有的字段盖到服务端基线上；其余字段与基线逐字一致。
fn merge_scope_into_server_dto(dto: &mut LlmOverridesDto, scope: LlmOverridesScope) {
    with_mem(|m| match scope {
        LlmOverridesScope::ClientLlm => {
            dto.client_llm.api_base = opt_trim(&m.api_base);
            dto.client_llm.model = opt_trim(&m.model);
            dto.client_llm.temperature = opt_trim(&m.temperature);
            dto.client_llm.llm_context_tokens = opt_trim(&m.llm_context_tokens);
        }
        LlmOverridesScope::ExecutorLlm => {
            dto.executor_llm.api_base = opt_trim(&m.executor_api_base);
            dto.executor_llm.model = opt_trim(&m.executor_model);
        }
        LlmOverridesScope::SavedModels => dto.saved_models = m.saved_models.clone(),
    });
}

/// `GET` 现状 → 只覆盖本作用域 → `PUT`；任一步失败都**往上抛**（调用方决定怎么显示）。
///
/// `execution_mode` 不在任何作用域里：前端没有它的编辑入口，于是它只跟着基线来回。
pub(crate) async fn put_llm_overrides_scoped(
    scope: LlmOverridesScope,
    loc: Locale,
) -> Result<(), String> {
    let mut file = fetch_llm_overrides(loc).await?;
    merge_scope_into_server_dto(&mut file, scope);
    put_llm_overrides(&file, loc).await
}

/// 同步入口（底栏等不知道 `async` 的调用方）：spawn 出去。
///
/// 失败在这里**看不到** —— 需要把失败显示给用户的路径请直接 `await`
/// [`put_llm_overrides_scoped`]。
pub(crate) fn flush_llm_overrides_to_server(scope: LlmOverridesScope, loc: Locale) {
    leptos::task::spawn_local(async move {
        let _ = put_llm_overrides_scoped(scope, loc).await;
    });
}

/// 是否已配置主模型 API Key（本机安全存储水合后的内存）。
pub fn client_llm_storage_has_api_key() -> bool {
    with_mem(|m| !m.api_key.trim().is_empty()) || client_llm_api_key_is_set()
}

pub fn load_client_llm_text_fields_from_storage() -> (String, String, String, String, String) {
    with_mem(|m| {
        (
            m.api_base.clone(),
            m.model.clone(),
            m.temperature.clone(),
            m.llm_context_tokens.clone(),
            m.llm_thinking_mode.clone(),
        )
    })
}

fn merge_persist_kind(acc: &mut Option<PersistKind>, kind: PersistKind) {
    match (*acc, kind) {
        (None, k) => *acc = Some(k),
        (Some(PersistKind::Durable), PersistKind::BrowserInsecure)
        | (Some(PersistKind::BrowserInsecure), PersistKind::Durable) => {
            *acc = Some(PersistKind::BrowserInsecure);
        }
        _ => {}
    }
}

/// 持久化非机密字段 + 可选密钥；写回服务端（`GET` → 只覆盖 `client_llm` → `PUT`）
/// 或密钥写入失败时返回 Err（不假装已保存）。
pub async fn persist_client_llm_to_storage_async(
    api_base: &str,
    model: &str,
    temperature: &str,
    llm_context_tokens: &str,
    llm_thinking_mode: &str,
    api_key_update: Option<&str>,
    loc: Locale,
) -> Result<Option<PersistKind>, String> {
    with_mem_mut(|m| {
        m.api_base = api_base.trim().to_string();
        m.model = model.trim().to_string();
        m.temperature = temperature.trim().to_string();
        m.llm_context_tokens = llm_context_tokens.trim().to_string();
        m.llm_thinking_mode = llm_thinking_mode.trim().to_string();
    });
    // 思考模式本机两态：同步写 webview `localStorage`（非机密偏好，不经服务端）。
    client_llm_cache::persist_llm_thinking_mode_local(llm_thinking_mode);
    put_llm_overrides_scoped(LlmOverridesScope::ClientLlm, loc).await?;
    if let Some(k) = api_key_update {
        let kind = set_client_llm_api_key_async(k).await?;
        with_mem_mut(|m| m.api_key = k.trim().to_string());
        return Ok(Some(kind));
    }
    Ok(None)
}

/// 同步入口（底栏思考开关等）：缓存立即写入，服务端写回在后台 spawn —— 失败在这里看不到。
pub fn persist_client_llm_to_storage(
    api_base: &str,
    model: &str,
    temperature: &str,
    llm_context_tokens: &str,
    llm_thinking_mode: &str,
    api_key_update: Option<&str>,
    loc: Locale,
) -> Result<(), String> {
    with_mem_mut(|m| {
        m.api_base = api_base.trim().to_string();
        m.model = model.trim().to_string();
        m.temperature = temperature.trim().to_string();
        m.llm_context_tokens = llm_context_tokens.trim().to_string();
        m.llm_thinking_mode = llm_thinking_mode.trim().to_string();
        if let Some(k) = api_key_update {
            m.api_key = k.trim().to_string();
        }
    });
    // 思考模式本机两态：同步写 webview `localStorage`（非机密偏好，不经服务端）。
    client_llm_cache::persist_llm_thinking_mode_local(llm_thinking_mode);
    flush_llm_overrides_to_server(LlmOverridesScope::ClientLlm, loc);
    if let Some(k) = api_key_update {
        let key = k.to_string();
        leptos::task::spawn_local(async move {
            let _ = set_client_llm_api_key_async(&key).await;
        });
    }
    Ok(())
}

pub async fn clear_client_llm_api_key_storage_async(_loc: Locale) -> Result<PersistKind, String> {
    let kind = set_client_llm_api_key_async("").await?;
    with_mem_mut(|m| m.api_key.clear());
    Ok(kind)
}

#[allow(dead_code)] // 同步 slash / 旧调用保留；设置页走 async
pub fn clear_client_llm_api_key_storage(loc: Locale) -> Result<(), String> {
    // 同步路径：乐观清内存，后台确认钥匙串（失败时下次水合可能恢复——slash 应改用 async）。
    with_mem_mut(|m| m.api_key.clear());
    leptos::task::spawn_local(async move {
        let _ = clear_client_llm_api_key_storage_async(loc).await;
    });
    Ok(())
}

pub fn client_llm_json_for_chat_body() -> Option<Value> {
    with_mem(|m| {
        let mut map = serde_json::Map::new();
        insert_trimmed_str(&mut map, "api_base", Some(&m.api_base));
        insert_trimmed_str(&mut map, "model", Some(&m.model));
        if let Some(n) = llm_context_tokens_for_chat_body(Some(&m.llm_context_tokens)) {
            map.insert("llm_context_tokens".into(), Value::Number(n.into()));
        }
        // 取值规则单源在共享层（`llm_thinking_mode_for_chat_body`，`#737` ⑤）：只发字面
        // `on` / `off`，其余省略键 = 跟随服务端。Desktop 的 UI 是两态（不提供「跟随服务端」），
        // `normalize_llm_thinking_mode` 已把 mem 归一到 on/off，因此这里恒有值 —— 与 TUI 同一份规则。
        let tm = client_llm_cache::normalize_llm_thinking_mode(&m.llm_thinking_mode);
        if let Some(v) = llm_thinking_mode_for_chat_body(Some(tm)) {
            map.insert("llm_thinking_mode".into(), Value::String(v.to_string()));
        }
        let key = if m.api_key.trim().is_empty() {
            super::llm_secrets_local::client_llm_api_key()
        } else {
            m.api_key.clone()
        };
        insert_trimmed_str(&mut map, "api_key", Some(&key));
        if map.is_empty() {
            None
        } else {
            Some(Value::Object(map))
        }
    })
}

pub fn chat_temperature_override_from_storage() -> Option<f64> {
    let raw = with_mem(|m| m.temperature.clone());
    temperature_for_chat_body(raw.trim().parse::<f64>().ok())
}

pub fn executor_llm_json_for_chat_body() -> Option<Value> {
    with_mem(|m| {
        let mut map = serde_json::Map::new();
        // 官方 Client 的执行轮与主轮强制共用同一模型身份，避免工具后切换到陈旧的
        // executor 密钥或端点；服务端仍保留兼容字段供其它调用方使用。
        insert_trimmed_str(&mut map, "api_base", Some(&m.api_base));
        insert_trimmed_str(&mut map, "model", Some(&m.model));
        let key = if m.api_key.trim().is_empty() {
            super::llm_secrets_local::client_llm_api_key()
        } else {
            m.api_key.clone()
        };
        insert_trimmed_str(&mut map, "api_key", Some(&key));
        if map.is_empty() {
            None
        } else {
            Some(Value::Object(map))
        }
    })
}

pub fn executor_llm_storage_has_api_key() -> bool {
    with_mem(|m| !m.executor_api_key.trim().is_empty()) || executor_llm_api_key_is_set()
}

pub fn load_executor_llm_text_fields_from_storage() -> (String, String) {
    with_mem(|m| (m.executor_api_base.clone(), m.executor_model.clone()))
}

pub async fn persist_executor_llm_to_storage_async(
    api_base: &str,
    model: &str,
    api_key_update: Option<&str>,
    loc: Locale,
) -> Result<Option<PersistKind>, String> {
    with_mem_mut(|m| {
        m.executor_api_base = api_base.trim().to_string();
        m.executor_model = model.trim().to_string();
    });
    put_llm_overrides_scoped(LlmOverridesScope::ExecutorLlm, loc).await?;
    if let Some(k) = api_key_update {
        let kind = set_executor_llm_api_key_async(k).await?;
        with_mem_mut(|m| m.executor_api_key = k.trim().to_string());
        return Ok(Some(kind));
    }
    Ok(None)
}

#[allow(dead_code)] // 同步路径保留；设置页走 async
pub fn persist_executor_llm_to_storage(
    api_base: &str,
    model: &str,
    api_key_update: Option<&str>,
    loc: Locale,
) -> Result<(), String> {
    with_mem_mut(|m| {
        m.executor_api_base = api_base.trim().to_string();
        m.executor_model = model.trim().to_string();
        if let Some(k) = api_key_update {
            m.executor_api_key = k.trim().to_string();
        }
    });
    flush_llm_overrides_to_server(LlmOverridesScope::ExecutorLlm, loc);
    if let Some(k) = api_key_update {
        let key = k.to_string();
        leptos::task::spawn_local(async move {
            let _ = set_executor_llm_api_key_async(&key).await;
        });
    }
    Ok(())
}

#[allow(dead_code)]
pub async fn clear_executor_llm_api_key_storage_async(_loc: Locale) -> Result<PersistKind, String> {
    let kind = set_executor_llm_api_key_async("").await?;
    with_mem_mut(|m| m.executor_api_key.clear());
    Ok(kind)
}

#[allow(dead_code)]
pub fn clear_executor_llm_api_key_storage(loc: Locale) -> Result<(), String> {
    with_mem_mut(|m| m.executor_api_key.clear());
    leptos::task::spawn_local(async move {
        let _ = clear_executor_llm_api_key_storage_async(loc).await;
    });
    Ok(())
}

pub fn load_readonly_tool_ttl_cache_follow_server_from_memory() -> bool {
    with_mem(|m| m.readonly_ttl_follow_server)
}

pub fn set_readonly_tool_ttl_cache_follow_server_in_memory(follow: bool) {
    with_mem_mut(|m| m.readonly_ttl_follow_server = follow);
}

pub fn persist_readonly_tool_ttl_cache_follow_server(follow: bool, loc: Locale) {
    set_readonly_tool_ttl_cache_follow_server_in_memory(follow);
    leptos::task::spawn_local(async move {
        use crabmate_client_api::user_data_write::UserDataWriteOutcome;
        // 最多两次：这是「一个开关」，值就一个 —— 409 之后再读一次写一次就够了，
        // 不值得上 `user_prefs_sync` 那条「基线合并 + 退避重试」的链。
        for _ in 0..2 {
            let Ok(mut prefs) = super::user_data::fetch_user_data_prefs(loc).await else {
                return;
            };
            // GET 到的 `revision` 就是这次写的依据（`#851`）；`None`（老 serve）= 无条件写。
            let if_match = prefs.revision;
            prefs.disable_readonly_tool_ttl_cache = Some(!follow);
            match super::user_data::put_user_data_prefs(&prefs, if_match, loc).await {
                // 别的窗口刚写过：重读一次再写（下一次循环的 GET 会带上新 revision）。
                Ok(UserDataWriteOutcome::Conflict) => continue,
                _ => return,
            }
        }
    });
}

/// 兼容旧名。
pub fn load_readonly_tool_ttl_cache_follow_server_from_storage() -> bool {
    load_readonly_tool_ttl_cache_follow_server_from_memory()
}

/// 合并进 `/chat/stream` 的 `readonly_tool_ttl_cache_secs`（关闭时返回 `Some(0)`）。
pub fn readonly_tool_ttl_cache_secs_for_chat_body() -> Option<u64> {
    readonly_tool_ttl_cache_secs_rule(load_readonly_tool_ttl_cache_follow_server_from_memory())
}

/// 供设置「保存全部」汇总密钥落盘结果。
pub fn merge_llm_persist_kinds(
    client: Option<PersistKind>,
    executor: Option<PersistKind>,
    presets: Option<PersistKind>,
) -> Option<PersistKind> {
    let mut acc = None;
    if let Some(k) = client {
        merge_persist_kind(&mut acc, k);
    }
    if let Some(k) = executor {
        merge_persist_kind(&mut acc, k);
    }
    if let Some(k) = presets {
        merge_persist_kind(&mut acc, k);
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 思考模式出站取值走共享规则（`llm_thinking_mode_for_chat_body`）：只发 `on` / `off`。
    ///
    /// Desktop 的 UI 是两态（不提供「跟随服务端」），旧版 `server` 在 hydration 时已归一成
    /// `off`，于是这里恒有值 —— 与 TUI 的 `server → 省略键` 的差别来自 **UI 能力**，不是口径
    /// （契约三态：`on` / `off` 显式、`server` 与省略 = 跟随服务端，见 #737 ⑤）。
    #[test]
    fn thinking_mode_goes_out_through_the_shared_rule() {
        with_mem_mut(|m| m.llm_thinking_mode = "on".to_string());
        let body = client_llm_json_for_chat_body().expect("body");
        assert_eq!(body["llm_thinking_mode"], "on");

        with_mem_mut(|m| m.llm_thinking_mode = "server".to_string());
        let body = client_llm_json_for_chat_body().expect("body");
        assert_eq!(
            body["llm_thinking_mode"], "off",
            "两态 UI：旧值归一后是显式 `off`，不是省略"
        );
        with_mem_mut(|m| *m = Default::default());
    }

    #[test]
    fn executor_chat_body_uses_primary_model_identity() {
        with_mem_mut(|m| {
            m.api_base = "https://primary.example/v1".to_string();
            m.model = "primary-model".to_string();
            m.api_key = "sk-primary".to_string();
            m.executor_api_base = "https://stale.example/v1".to_string();
            m.executor_model = "stale-model".to_string();
            m.executor_api_key = "Bearer sk-stale".to_string();
        });

        let body = executor_llm_json_for_chat_body().expect("primary identity should be present");
        assert_eq!(body["api_base"], "https://primary.example/v1");
        assert_eq!(body["model"], "primary-model");
        assert_eq!(body["api_key"], "sk-primary");
        assert!(!body.to_string().contains("stale"));
        with_mem_mut(|m| *m = Default::default());
    }

    /// 服务端现状（`GET` 回来的基线）：三块都非空。
    fn server_baseline() -> LlmOverridesDto {
        serde_json::from_str(
            r#"{"client_llm":{"api_base":"https://srv.example/v1","model":"srv-model"},
                "executor_llm":{"api_base":"https://exec.example/v1","model":"exec-model"},
                "execution_mode":"parallel",
                "saved_models":[{"label":"srv-preset"}]}"#,
        )
        .expect("baseline dto")
    }

    /// 写 `client_llm` 的作用域**只**覆盖那一块：缓存里 `saved_models` 是空的（冷启动没水合），
    /// 也不能把服务端那份抹掉（Server #1689）。
    #[test]
    fn client_scope_keeps_saved_models_and_executor_from_the_baseline() {
        with_mem_mut(|m| {
            *m = Default::default();
            m.api_base = "https://new.example/v1".to_string();
            m.model = "new-model".to_string();
        });

        let mut dto = server_baseline();
        merge_scope_into_server_dto(&mut dto, LlmOverridesScope::ClientLlm);

        assert_eq!(dto.client_llm.model.as_deref(), Some("new-model"));
        assert_eq!(
            dto.client_llm.api_base.as_deref(),
            Some("https://new.example/v1")
        );
        assert_eq!(dto.saved_models.len(), 1, "saved_models 是别人的字段");
        assert_eq!(dto.executor_llm.model.as_deref(), Some("exec-model"));
        assert_eq!(dto.execution_mode.as_deref(), Some("parallel"));
        with_mem_mut(|m| *m = Default::default());
    }

    /// 反之亦然：写「已保存模型」不动 `client_llm` / `executor_llm` / `execution_mode`。
    #[test]
    fn saved_models_scope_keeps_the_other_blocks_from_the_baseline() {
        with_mem_mut(|m| {
            *m = Default::default();
            m.api_base = "https://stale-cache.example/v1".to_string();
            m.saved_models = vec![serde_json::json!({"label": "mine"})];
        });

        let mut dto = server_baseline();
        merge_scope_into_server_dto(&mut dto, LlmOverridesScope::SavedModels);

        assert_eq!(dto.saved_models.len(), 1);
        assert_eq!(dto.saved_models[0]["label"], "mine");
        assert_eq!(
            dto.client_llm.api_base.as_deref(),
            Some("https://srv.example/v1"),
            "缓存里的 client_llm 不归这个作用域"
        );
        assert_eq!(dto.executor_llm.model.as_deref(), Some("exec-model"));
        with_mem_mut(|m| *m = Default::default());
    }

    #[test]
    fn executor_scope_only_touches_executor_fields() {
        with_mem_mut(|m| {
            *m = Default::default();
            m.executor_api_base = "https://exec2.example/v1".to_string();
            m.executor_model = "exec2".to_string();
        });

        let mut dto = server_baseline();
        merge_scope_into_server_dto(&mut dto, LlmOverridesScope::ExecutorLlm);

        assert_eq!(dto.executor_llm.model.as_deref(), Some("exec2"));
        assert_eq!(dto.client_llm.model.as_deref(), Some("srv-model"));
        assert_eq!(dto.saved_models.len(), 1);
        with_mem_mut(|m| *m = Default::default());
    }

    /// 空白值回写成「无」（`None`），不是空串 —— 服务端 `api_base: ""` 会被当成显式值。
    #[test]
    fn blank_cache_fields_merge_as_absent() {
        with_mem_mut(|m| *m = Default::default());

        let mut dto = server_baseline();
        merge_scope_into_server_dto(&mut dto, LlmOverridesScope::ClientLlm);

        assert_eq!(dto.client_llm.api_base, None);
        assert_eq!(dto.client_llm.model, None);
    }
}
