//! `GET` / `PUT` / `POST` **`/user-data/*`**（本机用户数据目录，见 `docs/design/user_data_dir.md`）。

use crabmate_client_api::paths;
use crabmate_client_api::user_data_write::{UserDataWriteOutcome, classify_user_data_write};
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
    /// 写版本（`#851` / Server #1621 乐观锁）：`GET` 回的值，`PUT` 时作为 `If-Match: "<n>"`。
    ///
    /// `Option` 而不是 `u64`：**`None` = 老 serve 没有这个字段** ⇒ 不带 `If-Match`
    /// （行为与之前一致）。用 `0` 表示「没拿到」会把「新 serve 的初始 revision 0」一起吞掉。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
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
pub(crate) fn sessions_put_body_json(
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

/// PUT 失败：尽力读服务器错误体，文案交给 [`put_error_text`]（两处 PUT 用同一份拼法）。
async fn put_no_content_error(resp: Response, loc: Locale) -> Result<String, String> {
    let status = resp.status();
    let detail = JsFuture::from(resp.text().map_err(|e| format!("text: {e:?}"))?)
        .await
        .ok()
        .and_then(|t| t.as_string())
        .unwrap_or_default();
    Ok(put_error_text(status, &detail, loc))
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

/// 零参壳（读前台 lane 的作用域）：**条件** `PUT`，回 `(status, ETag 头, body 文本)`。
///
/// 本文件只有这一处「零参 + 读作用域」的入口（`scripts/active_scope_budget.txt` 的
/// ratchet）：[`put_json_no_content`] 与 [`put_user_data_prefs_value`] 都从这里走，
/// 不再各自读一次 `active_holder()`。
async fn put_json_conditional(
    url: &str,
    body: &str,
    if_match: Option<u64>,
    loc: Locale,
) -> Result<(u16, Option<String>, String), String> {
    put_json_conditional_on(&connection_scope::active_holder(), url, body, if_match, loc).await
}

async fn put_json_no_content(url: &str, body: &str, loc: Locale) -> Result<(), String> {
    let (status, _, detail) = put_json_conditional(url, body, None, loc).await?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(put_error_text(status, &detail, loc))
    }
}

/// 非 2xx 的文案：「{请求失败} ({status})[: detail]」—— 与 [`put_no_content_error`] 同形。
fn put_error_text(status: u16, detail: &str, loc: Locale) -> String {
    let base = crate::i18n::api_err_request_failed(loc);
    let detail = detail.trim();
    if detail.is_empty() {
        format!("{base} ({status})")
    } else {
        format!("{base} ({status}): {detail}")
    }
}

/// `GET /user-data/prefs`（前台口径：设置页 / `client_llm_storage` 这些「用户正在前台
/// 操作」的路径）。
pub async fn fetch_user_data_prefs(loc: Locale) -> Result<UserPrefsDto, String> {
    fetch_json("GET", paths::USER_DATA_PREFS, loc).await
}

/// `GET /user-data/prefs` 的**显式作用域**版本（`#856`）。
///
/// prefs 同步（`user_prefs_sync`）必须用它：那条链路有自己的状态机（门闸 / 对齐点），
/// 打哪台 serve 由它自己的 lane 决定，不能读「此刻的前台」—— 新建 lane 的那一刻前台
/// 还是旧那条，读到的 `revision` 会被拿去写另一台 serve。
pub async fn fetch_user_data_prefs_on(
    scope: &ScopeHolder,
    loc: Locale,
) -> Result<UserPrefsDto, String> {
    fetch_json_on(scope, "GET", paths::USER_DATA_PREFS, loc).await
}

/// 这条连接的身份（基址指纹）—— prefs 的对齐点按它归属（`#856`）。
///
/// 对齐点里的 `revision` 只对**同一台 serve** 有效：换一台就必须先读一次，否则
/// `If-Match` 要么 409（新 serve），要么连预检头都不被放行（老 serve ⇒ `fetch` reject）。
#[must_use]
pub(crate) fn prefs_conn_key(scope: &ScopeHolder) -> String {
    super::browser::current_conn_fp_on(scope)
}

/// **条件** `PUT`（`#851`）：可带 `If-Match: "<n>"`，且**不**把非 2xx 当 `Err` ——
/// 回 `(status, ETag 头, body 文本)`，判定交给 `client_api::user_data_write`。
///
/// 为什么不复用 [`put_json_no_content_with_keepalive_on`]：那边把非 2xx 压成一个
/// 「HTTP {status}: {body}」字符串，`USER_DATA_CONFLICT` 那个 code 与写后 revision 的
/// `ETag` 就都没了 —— 而「冲突要重读重合并重试」正是靠这两个值判定的。
///
/// `if_match: None` = 不带该头 = 无条件写（老 serve / 旧行为）。
async fn put_json_conditional_on(
    scope: &ScopeHolder,
    url: &str,
    body: &str,
    if_match: Option<u64>,
    loc: Locale,
) -> Result<(u16, Option<String>, String), String> {
    let init = RequestInit::new();
    init.set_method("PUT");
    prepare_api_auth_on(scope, &init).await;
    let h = auth_headers_for(scope);
    let _ = h.set("Content-Type", "application/json");
    if let Some(revision) = if_match {
        // 只发单个强 ETag：Server 对弱 ETag / 列表回 400 `INVALID_IF_MATCH`。
        let _ = h.set("If-Match", &format!("\"{revision}\""));
    }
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
    let status = resp.status();
    // `ETag` 只有在 Server 的 CORS `expose_headers` 里列了才读得到（Server #1621 已加）；
    // 读不到就是 `None` —— 下一个版本的 If-Match 只能靠重读拿。
    let etag = resp
        .headers()
        .get("etag")
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let text = JsFuture::from(resp.text().map_err(|e| format!("text: {e:?}"))?)
        .await
        .ok()
        .and_then(|t| t.as_string())
        .unwrap_or_default();
    Ok((status, etag, text))
}

/// `PUT /user-data/prefs`（body 已是 JSON 值，**条件写**：`#851`）。
///
/// `if_match` 必须是紧邻那次 `GET`（或上一次成功写）的 `revision`：两者同源，冲突才会
/// 当场暴露成 409 而不是静默覆盖别人的改动。`revision` 只走请求头 —— body 里会被摘掉。
///
/// 收 JSON 值而不是 DTO：冲突重试的 body 是「只把本地改过的键叠到重读结果上」的合并值
/// （`client_api::user_data_write::overlay_local_changes`），未必能还原成一份 DTO。
pub async fn put_user_data_prefs_value(
    body: &serde_json::Value,
    if_match: Option<u64>,
    loc: Locale,
) -> Result<UserDataWriteOutcome, String> {
    let text = prefs_put_text(body);
    let (status, etag, resp_body) =
        put_json_conditional(paths::USER_DATA_PREFS, &text, if_match, loc).await?;
    Ok(classify_user_data_write(
        status,
        etag.as_deref(),
        &resp_body,
    ))
}

/// 写回 body 的文本形态：`revision` 是版本凭据不是数据，只走 `If-Match` 头（`#851`）。
fn prefs_put_text(body: &serde_json::Value) -> String {
    let mut body = body.clone();
    if let Some(obj) = body.as_object_mut() {
        obj.remove("revision");
    }
    body.to_string()
}

/// [`put_user_data_prefs_value`] 的**显式作用域**版本（`#856`）：`If-Match` 必须与
/// 「这一发请求打的 serve」同源，prefs 同步因此要传自己那条 lane 的 scope。
pub async fn put_user_data_prefs_value_on(
    scope: &ScopeHolder,
    body: &serde_json::Value,
    if_match: Option<u64>,
    loc: Locale,
) -> Result<UserDataWriteOutcome, String> {
    let text = prefs_put_text(body);
    let (status, etag, resp_body) =
        put_json_conditional_on(scope, paths::USER_DATA_PREFS, &text, if_match, loc).await?;
    Ok(classify_user_data_write(
        status,
        etag.as_deref(),
        &resp_body,
    ))
}

/// `PUT /user-data/prefs`（全量 DTO；见 [`put_user_data_prefs_value`]）。
pub async fn put_user_data_prefs(
    prefs: &UserPrefsDto,
    if_match: Option<u64>,
    loc: Locale,
) -> Result<UserDataWriteOutcome, String> {
    let body = serde_json::to_value(prefs).map_err(|e| e.to_string())?;
    put_user_data_prefs_value(&body, if_match, loc).await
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

/// 写回会话列表（body 已由 [`sessions_put_body_json`] 序列化好）。
///
/// **为什么收的是 JSON 串而不是「可序列化的借用」**（#752）：调用方手里只有 `sessions` 信号里的
/// 一份借用表，得先在 `with_untracked` 里序列化完再 `await`。改用 `get_untracked()` 跨 `await`
/// 会把整份会话表（全部消息正文）深拷贝一遍 —— 那次拷贝只为跟过 `await`。
/// `keepalive` 供流结束边界与页面离开时使用（页面立即刷新也能把快照发完）。
///
/// **不带 `If-Match`**（有意，`#851` 的决定）：`sessions` 是整表数组 + `active_session_id`，
/// 没有可用的逐键合并；revision 还按工作区桶走（`current`），切桶后旧 revision 必 409，
/// 拿它重试会把旧桶的表写进新桶；而且这三个写点都是 fire-and-forget，409 没有可见错误位。
/// 口径与理由见 `crabmate_client_api::user_data_write` 的模块文档。
pub(crate) async fn put_current_web_sessions_json(
    json: &str,
    keepalive: bool,
    loc: Locale,
) -> Result<(), String> {
    put_json_no_content_with_keepalive_on(
        &connection_scope::active_holder(),
        paths::USER_DATA_WORKSPACE_SESSIONS,
        json,
        loc,
        keepalive,
    )
    .await
}
