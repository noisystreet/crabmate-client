//! `GET` / `PUT` / `POST` **`/user-data/*`**（本机用户数据目录，见 `docs/design/user_data_dir.md`）。

use crabmate_client_api::paths;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Request, RequestInit, Response};

use crate::i18n::{self, Locale};
use crate::storage::ChatSession;

use super::browser::{
    api_url_on, auth_headers, auth_headers_for, prepare_api_auth, prepare_api_auth_on, window,
};
use super::connection_scope::{self, ScopeHolder};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserPrefsDto {
    #[serde(default)]
    pub last_workspace_root: Option<String>,
    /// 最近打开的工作区根（新在前；与 `last_workspace_root` 同步为首项）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_workspace_roots: Vec<String>,
    #[serde(default)]
    pub locale: Option<String>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_panel_view: Option<String>,
    #[serde(default)]
    pub side_width: Option<f64>,
    #[serde(default)]
    pub editor_layout_mode: Option<bool>,
    #[serde(default)]
    pub sidebar_rail_collapsed: Option<bool>,
    #[serde(default)]
    pub session_ui_font: Option<String>,
    #[serde(default)]
    pub session_chat_font: Option<String>,
    #[serde(default)]
    pub session_chat_font_size: Option<u32>,
    #[serde(default)]
    pub ide_editor_font: Option<String>,
    #[serde(default)]
    pub ide_editor_font_size: Option<u32>,
    #[serde(default)]
    pub ide_editor_line_numbers: Option<bool>,
    #[serde(default)]
    pub ide_editor_word_wrap: Option<bool>,
    #[serde(default)]
    pub ide_editor_tab_size: Option<u32>,
    #[serde(default)]
    pub bg_decor: Option<bool>,
    /// 聊天主列是否展示本轮 `context_inject` / `context_trim` 旁注；缺省视为关。
    #[serde(default)]
    pub show_turn_context_inject: Option<bool>,
    #[serde(default)]
    pub cm_role: Option<String>,
    #[serde(default)]
    pub session_mode: Option<String>,
    #[serde(default)]
    pub disable_readonly_tool_ttl_cache: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LlmEndpointOverrideDto {
    #[serde(default)]
    pub api_base: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub temperature: Option<String>,
    #[serde(default)]
    pub llm_context_tokens: Option<String>,
    // `llm_thinking_mode` 已改为本机两态（webview `localStorage`），服务端不再存储。
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LlmOverridesDto {
    #[serde(default)]
    pub client_llm: LlmEndpointOverrideDto,
    #[serde(default)]
    pub executor_llm: LlmEndpointOverrideDto,
    #[serde(default)]
    pub execution_mode: Option<String>,
    #[serde(default)]
    pub saved_models: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct WebSessionsDto {
    #[serde(default)]
    sessions: Value,
    #[serde(default)]
    active_session_id: Option<String>,
}

/// 会话列表 PUT 的 JSON body。
///
/// 直接把 `sessions` 序列化成字符串（不经 `serde_json::to_value` 的中间 `Value` 树 —— 那也是
/// 一次整表拷贝）；入参只要求可序列化，调用方给的是只克隆命中项的
/// [`crate::stream_text_overlay::SessionsSnapshotWithOverlay`]（#712）。
fn sessions_put_body_json(
    sessions: &impl Serialize,
    active_id: Option<&str>,
) -> Result<String, String> {
    #[derive(Serialize)]
    struct Body<'a, S: Serialize> {
        sessions: &'a S,
        #[serde(skip_serializing_if = "Option::is_none")]
        active_session_id: Option<String>,
    }
    let body = Body {
        sessions,
        active_session_id: active_id.map(str::to_string),
    };
    serde_json::to_string(&body).map_err(|e| e.to_string())
}

async fn read_ok_json_body<T: for<'de> Deserialize<'de>>(
    resp: Response,
    loc: Locale,
) -> Result<T, String> {
    if !resp.ok() {
        return Err(crate::i18n::api_err_request_failed(loc).to_string());
    }
    let text = JsFuture::from(resp.text().map_err(|e| format!("text: {e:?}"))?)
        .await
        .map_err(|e| format!("read body: {e:?}"))?;
    let s = text
        .as_string()
        .ok_or_else(|| crate::i18n::api_err_body_type(loc).to_string())?;
    serde_json::from_str(&s).map_err(|e| e.to_string())
}

/// 带**显式作用域**的请求执行（#569）：URL 从这一份作用域拼。
async fn fetch_request_json_on<T: for<'de> Deserialize<'de>>(
    scope: &ScopeHolder,
    init: &RequestInit,
    url: &str,
    loc: Locale,
) -> Result<T, String> {
    let url = api_url_on(scope, url);
    let req = Request::new_with_str_and_init(&url, init).map_err(|e| format!("request: {e:?}"))?;
    let w = window().ok_or_else(|| crate::i18n::api_err_no_window(loc).to_string())?;
    let resp_val = JsFuture::from(w.fetch_with_request(&req))
        .await
        .map_err(|e| format!("fetch: {e:?}"))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| crate::i18n::api_err_response_type(loc))?;
    read_ok_json_body(resp, loc).await
}

async fn fetch_request_json<T: for<'de> Deserialize<'de>>(
    init: &RequestInit,
    url: &str,
    loc: Locale,
) -> Result<T, String> {
    fetch_request_json_on(&connection_scope::active_holder(), init, url, loc).await
}

async fn fetch_json_on<T: for<'de> Deserialize<'de>>(
    scope: &ScopeHolder,
    method: &str,
    url: &str,
    loc: Locale,
) -> Result<T, String> {
    let init = RequestInit::new();
    init.set_method(method);
    prepare_api_auth_on(scope, &init).await;
    fetch_request_json_on(scope, &init, url, loc).await
}

async fn fetch_json<T: for<'de> Deserialize<'de>>(
    method: &str,
    url: &str,
    loc: Locale,
) -> Result<T, String> {
    fetch_json_on(&connection_scope::active_holder(), method, url, loc).await
}

/// PUT 失败：尽力读服务器错误体并组装「HTTP {status}[: detail]」消息。
async fn put_no_content_error(resp: Response, loc: Locale) -> Result<String, String> {
    let status = resp.status();
    let detail = JsFuture::from(resp.text().map_err(|e| format!("text: {e:?}"))?)
        .await
        .ok()
        .and_then(|t| t.as_string())
        .unwrap_or_default();
    let msg = if detail.trim().is_empty() {
        format!("{} ({status})", crate::i18n::api_err_request_failed(loc))
    } else {
        format!(
            "{} ({status}): {}",
            crate::i18n::api_err_request_failed(loc),
            detail.trim()
        )
    };
    Ok(msg)
}

/// 带**显式作用域**的 JSON PUT（#569）；`keepalive` 供流结束边界与页面离开时使用。
async fn put_json_no_content_with_keepalive_on(
    scope: &ScopeHolder,
    url: &str,
    body: &str,
    loc: Locale,
    keepalive: bool,
) -> Result<(), String> {
    let init = RequestInit::new();
    init.set_method("PUT");
    prepare_api_auth_on(scope, &init).await;
    if keepalive {
        js_sys::Reflect::set(
            init.as_ref(),
            &wasm_bindgen::JsValue::from_str("keepalive"),
            &wasm_bindgen::JsValue::TRUE,
        )
        .map_err(|e| format!("request keepalive: {e:?}"))?;
    }
    let h = auth_headers_for(scope);
    let _ = h.set("Content-Type", "application/json");
    init.set_headers(&h);
    init.set_body(&wasm_bindgen::JsValue::from_str(body));
    let url = api_url_on(scope, url);
    let req = Request::new_with_str_and_init(&url, &init).map_err(|e| format!("request: {e:?}"))?;
    let w = window().ok_or_else(|| crate::i18n::api_err_no_window(loc).to_string())?;
    let resp_val = JsFuture::from(w.fetch_with_request(&req))
        .await
        .map_err(|e| format!("fetch: {e:?}"))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| crate::i18n::api_err_response_type(loc))?;
    if resp.ok() {
        Ok(())
    } else {
        Err(put_no_content_error(resp, loc).await?)
    }
}

async fn put_json_no_content_on(
    scope: &ScopeHolder,
    url: &str,
    body: &str,
    loc: Locale,
) -> Result<(), String> {
    put_json_no_content_with_keepalive_on(scope, url, body, loc, false).await
}

async fn put_json_no_content(url: &str, body: &str, loc: Locale) -> Result<(), String> {
    put_json_no_content_on(&connection_scope::active_holder(), url, body, loc).await
}

pub async fn fetch_user_data_prefs(loc: Locale) -> Result<UserPrefsDto, String> {
    fetch_json("GET", paths::USER_DATA_PREFS, loc).await
}

pub async fn put_user_data_prefs(prefs: &UserPrefsDto, loc: Locale) -> Result<(), String> {
    let body = serde_json::to_string(prefs).map_err(|e| e.to_string())?;
    put_json_no_content(paths::USER_DATA_PREFS, &body, loc).await
}

pub async fn fetch_llm_overrides(loc: Locale) -> Result<LlmOverridesDto, String> {
    fetch_json("GET", paths::USER_DATA_LLM_OVERRIDES, loc).await
}

pub async fn put_llm_overrides(file: &LlmOverridesDto, loc: Locale) -> Result<(), String> {
    let body = serde_json::to_string(file).map_err(|e| e.to_string())?;
    put_json_no_content(paths::USER_DATA_LLM_OVERRIDES, &body, loc).await
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerEntryDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub has_command: bool,
    #[serde(default)]
    pub has_args: bool,
    #[serde(default)]
    pub has_env: bool,
    #[serde(default)]
    pub has_cwd: bool,
    #[serde(default)]
    pub has_url: bool,
    #[serde(default)]
    pub has_headers: bool,
    #[serde(default)]
    pub has_bearer: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub created_at_ms: i64,
    #[serde(default)]
    pub updated_at_ms: i64,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServersFileDto {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default = "default_true")]
    pub global_enabled: bool,
    #[serde(default = "default_mcp_timeout")]
    pub tool_timeout_secs: u64,
    #[serde(default)]
    pub servers: Vec<McpServerEntryDto>,
}

fn default_mcp_timeout() -> u64 {
    60
}

/// API 反序列化用；部分字段供后续 UI 展示远端工具列表。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct McpRemoteToolSummaryDto {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct McpServerStatusEntryDto {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub enabled: bool,
    pub connected: bool,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub openai_tool_names: Vec<String>,
    #[serde(default)]
    pub remote_tools: Vec<McpRemoteToolSummaryDto>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_error_kind: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct McpServersStatusDto {
    pub global_enabled: bool,
    pub tool_timeout_secs: u64,
    #[serde(default)]
    pub servers: Vec<McpServerStatusEntryDto>,
}

pub async fn fetch_mcp_servers(loc: Locale) -> Result<McpServersFileDto, String> {
    fetch_json("GET", "/user-data/mcp-servers", loc).await
}

pub async fn put_mcp_servers(file: &McpServersFileDto, loc: Locale) -> Result<(), String> {
    let body = serde_json::to_string(file).map_err(|e| e.to_string())?;
    put_json_no_content("/user-data/mcp-servers", &body, loc).await
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct McpServersImportResponseDto {
    pub file: McpServersFileDto,
    pub imported_count: usize,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub skipped_remote: Vec<String>,
}

pub async fn post_mcp_servers_import(
    json_text: &str,
    loc: Locale,
) -> Result<McpServersImportResponseDto, String> {
    let trimmed = json_text.trim();
    if trimmed.is_empty() {
        return Err(i18n::api_err_json_empty(loc).to_string());
    }
    let _: Value = serde_json::from_str(trimmed)
        .map_err(|e| i18n::api_err_json_parse_failed(loc, &e.to_string()))?;
    post_json_body("/user-data/mcp-servers/import", trimmed, loc).await
}

async fn post_json_body<T: for<'de> Deserialize<'de>>(
    url: &str,
    body: &str,
    loc: Locale,
) -> Result<T, String> {
    let init = RequestInit::new();
    init.set_method("POST");
    prepare_api_auth(&init).await;
    let h = auth_headers();
    let _ = h.set("Content-Type", "application/json");
    init.set_headers(&h);
    init.set_body(&wasm_bindgen::JsValue::from_str(body));
    fetch_request_json(&init, url, loc).await
}

pub async fn fetch_mcp_servers_status(loc: Locale) -> Result<McpServersStatusDto, String> {
    fetch_json("GET", "/user-data/mcp-servers/status", loc).await
}

async fn post_json<T: for<'de> Deserialize<'de>>(url: &str, loc: Locale) -> Result<T, String> {
    let init = RequestInit::new();
    init.set_method("POST");
    prepare_api_auth(&init).await;
    fetch_request_json(&init, url, loc).await
}

pub async fn post_mcp_server_probe(
    server_id: &str,
    loc: Locale,
) -> Result<McpServerStatusEntryDto, String> {
    post_json(&format!("/user-data/mcp-servers/{server_id}/probe"), loc).await
}

pub async fn post_mcp_servers_probe_all(
    loc: Locale,
) -> Result<Vec<McpServerStatusEntryDto>, String> {
    post_json("/user-data/mcp-servers/probe-all", loc).await
}

/// 写入或清除远程 MCP Bearer（空串清除）；不经 GET 回显。
pub async fn put_mcp_server_remote_auth(
    server_id: &str,
    bearer_token: &str,
    loc: Locale,
) -> Result<(), String> {
    let body = serde_json::json!({ "bearer_token": bearer_token }).to_string();
    put_json_no_content(
        &format!("/user-data/mcp-servers/{server_id}/remote-auth"),
        &body,
        loc,
    )
    .await
}

/// 带**显式作用域**的会话列表读取（#569）：每条 lane 读自己那台 serve 的桶。
pub async fn fetch_current_web_sessions_on(
    scope: &ScopeHolder,
    loc: Locale,
) -> Result<(Vec<ChatSession>, Option<String>), String> {
    let dto: WebSessionsDto =
        fetch_json_on(scope, "GET", paths::USER_DATA_WORKSPACE_SESSIONS, loc).await?;
    let sessions: Vec<ChatSession> = match dto.sessions {
        Value::Array(arr) => {
            let mut out = Vec::new();
            for v in arr {
                if let Ok(s) = serde_json::from_value::<ChatSession>(v) {
                    out.push(s);
                }
            }
            out
        }
        _ => Vec::new(),
    };
    Ok((sessions, dto.active_session_id))
}

/// 写回会话列表。`sessions` 只要求可序列化（#712：调用方给的是只克隆命中项的
/// [`crate::stream_text_overlay::SessionsSnapshotWithOverlay`]，不再整表深拷贝）。
pub async fn put_current_web_sessions(
    sessions: &impl Serialize,
    active_id: Option<&str>,
    loc: Locale,
) -> Result<(), String> {
    let json = sessions_put_body_json(sessions, active_id)?;
    put_json_no_content_on(
        &connection_scope::active_holder(),
        paths::USER_DATA_WORKSPACE_SESSIONS,
        &json,
        loc,
    )
    .await
}

/// 流结束边界的 best-effort 持久化；`keepalive` 允许页面立即刷新时继续发送小型会话快照。
pub async fn put_current_web_sessions_keepalive(
    sessions: &impl Serialize,
    active_id: Option<&str>,
    loc: Locale,
) -> Result<(), String> {
    put_current_web_sessions_keepalive_on(
        &connection_scope::active_holder(),
        sessions,
        active_id,
        loc,
    )
    .await
}

/// 带**显式作用域**的流结束边界写回（#569）。
pub async fn put_current_web_sessions_keepalive_on(
    scope: &ScopeHolder,
    sessions: &impl Serialize,
    active_id: Option<&str>,
    loc: Locale,
) -> Result<(), String> {
    let json = sessions_put_body_json(sessions, active_id)?;
    put_json_no_content_with_keepalive_on(
        scope,
        paths::USER_DATA_WORKSPACE_SESSIONS,
        &json,
        loc,
        true,
    )
    .await
}
