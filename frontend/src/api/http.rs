//! JSON over `fetch`：工作区、任务、上传、会话分支与审批等（不含 `/chat/stream` SSE）。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Request, RequestInit, Response};

use crate::app::chat::upload::src::relative_auth_image_src;
use crate::i18n::{self, Locale};

use crabmate::cm_api_contract::StatusShellView;
use crabmate::cm_api_contract::workspace::{WorkspaceFileWriteBody, WorkspaceFileWriteResponse};
use crabmate_client_api::{http_error_text, paths};

use super::browser::{
    api_url, auth_headers, format_fetch_transport_error, prepare_api_auth, window,
};
use super::connection_scope::ScopeHolder;

fn truncate_to_char_boundary(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorkspaceEntry {
    pub name: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorkspaceData {
    pub path: String,
    pub entries: Vec<WorkspaceEntry>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TaskItem {
    pub id: String,
    pub title: String,
    pub done: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TasksData {
    #[serde(default)]
    pub items: Vec<TaskItem>,
}

/// `GET /status?view=shell` 响应（与 [`crabmate::cm_api_contract::StatusShellView`] 一致）。
pub type StatusData = StatusShellView;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct GithubRepoContextData {
    /// `gh repo view` 是否成功（CLI 已认证）；打开仓库页只依赖 `url`。
    #[serde(default)]
    #[allow(dead_code)]
    pub connected: bool,
    #[serde(default)]
    #[allow(dead_code)]
    pub is_git_repo: bool,
    #[serde(default)]
    #[allow(dead_code)]
    pub gh_available: bool,
    pub repo: Option<String>,
    pub url: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub default_branch: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub current_branch: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub error: Option<String>,
}

fn default_markdown_render_true() -> bool {
    true
}

fn default_apply_assistant_display_filters_true() -> bool {
    true
}

/// `GET /web-ui`：服务端由环境变量导出的 CSR 展示开关（无 TOML 字段）。
#[derive(Debug, Clone, Deserialize)]
pub struct WebUiConfig {
    /// 为 `false` 时关闭聊天气泡与变更集模态的 Markdown 渲染（纯文本 HTML 转义）。
    #[serde(default = "default_markdown_render_true")]
    pub markdown_render: bool,
    /// 为 `false` 时助手消息按存储原文展示（不剥 `agent_reply_plan`、不拆内联思维链标记）；与导出、搜索一致。
    #[serde(default = "default_apply_assistant_display_filters_true")]
    pub apply_assistant_display_filters: bool,
}

pub async fn fetch_workspace(
    scope: &ScopeHolder,
    path: Option<&str>,
    loc: Locale,
) -> Result<WorkspaceData, String> {
    let url = match path {
        Some(p) if !p.trim().is_empty() => {
            format!("{}?path={}", paths::WORKSPACE, urlencoding::encode(p))
        }
        _ => paths::WORKSPACE.to_string(),
    };
    fetch_json_on(scope, "GET", &url, None, loc).await
}

/// `GET /workspace/file?path=…`：读取工作区内文本文件（与后端 `WorkspaceFileReadResponse` 一致）。
#[derive(Debug, Clone, Deserialize)]
pub struct WorkspaceFileReadData {
    pub content: String,
    pub error: Option<String>,
}

pub async fn fetch_workspace_file(
    path: &str,
    encoding: Option<&str>,
    loc: Locale,
) -> Result<WorkspaceFileReadData, String> {
    let mut url = format!("/workspace/file?path={}", urlencoding::encode(path));
    if let Some(enc) = encoding.filter(|e| !e.trim().is_empty()) {
        url.push_str("&encoding=");
        url.push_str(&urlencoding::encode(enc.trim()));
    }
    fetch_json("GET", &url, None, loc).await
}

/// 序列化 `POST /workspace/file` 的请求体。
///
/// 形状直接取契约 `crabmate::cm_api_contract::workspace::WorkspaceFileWriteBody`，
/// 本仓**不再**自建镜像 —— 手写一份就得跟着契约字段改名/增删同步改，而 frontend 其余
/// 契约类型（如 `WorkspaceGitStatusResponse`）早就是直接消费契约的。
///
/// 差异须知：契约类型的四个 bool 没有 `skip_serializing_if`，`false` 也会显式发出；
/// 服务端对它们都是 `#[serde(default)]`，缺省与显式 `false` 等价。
fn workspace_file_write_json(body: &WorkspaceFileWriteBody) -> Result<String, String> {
    serde_json::to_string(body).map_err(|e| e.to_string())
}

/// 保存工作区文件（创建或覆盖；与后端 `WorkspaceFileWriteBody` 默认语义一致）。
pub async fn post_workspace_file_write(
    path: String,
    content: String,
    loc: Locale,
) -> Result<(), String> {
    post_workspace_file_write_opts(path, content, false, false, loc).await
}

/// 带 `create_only` / `update_only` 标志的工作区文件写入。
pub async fn post_workspace_file_write_opts(
    path: String,
    content: String,
    create_only: bool,
    update_only: bool,
    loc: Locale,
) -> Result<(), String> {
    let body = workspace_file_write_json(&WorkspaceFileWriteBody {
        path,
        content,
        create_only,
        update_only,
        create_directory: false,
        parents: false,
    })?;
    let r: WorkspaceFileWriteResponse =
        fetch_json_with_body("POST", "/workspace/file", &body, loc).await?;
    if let Some(e) = r.error {
        return Err(e);
    }
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
struct WorkspaceDirOpResponse {
    error: Option<String>,
}

#[derive(Serialize)]
struct WorkspaceDirCreatePayload {
    path: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    parents: bool,
}

#[derive(Serialize)]
struct WorkspaceDirDeletePayload {
    path: String,
    delete: bool,
    confirm: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    recursive: bool,
}

fn http_error_status_code(err: &str) -> Option<u16> {
    let open = err.find('(')?;
    let close = err.find(')')?;
    err.get(open + 1..close)?.parse().ok()
}

fn is_workspace_dir_route_unavailable(err: &str) -> bool {
    matches!(http_error_status_code(err), Some(404 | 405))
}

fn is_create_directory_field_unsupported(err: &str) -> bool {
    http_error_status_code(err) == Some(422) && err.contains("create_directory")
}

/// 旧后端无目录 API 时：写入 `{path}/.gitkeep`（`create_dir_all` 会创建父目录）。
async fn post_workspace_dir_via_gitkeep(path: String, loc: Locale) -> Result<(), String> {
    let path = path.trim().trim_end_matches('/');
    if path.is_empty() {
        return Err(i18n::api_err_dir_name_empty(loc).to_string());
    }
    let keep = format!("{path}/.gitkeep");
    match post_workspace_file_write_opts(keep, String::new(), true, false, loc).await {
        Ok(()) => Ok(()),
        Err(e) if e.contains("已存在") || e.to_ascii_lowercase().contains("already exists") => {
            Ok(())
        }
        Err(e) => Err(e),
    }
}

async fn post_workspace_dir_via_dir_route(
    path: &str,
    parents: bool,
    loc: Locale,
) -> Result<(), String> {
    let body = serde_json::to_string(&WorkspaceDirCreatePayload {
        path: path.to_string(),
        parents,
    })
    .map_err(|e| e.to_string())?;
    let r: WorkspaceDirOpResponse =
        fetch_json_with_body("POST", "/workspace/dir", &body, loc).await?;
    if let Some(e) = r.error {
        return Err(e);
    }
    Ok(())
}

async fn post_workspace_dir_via_file_route(
    path: String,
    parents: bool,
    loc: Locale,
) -> Result<(), String> {
    let body = workspace_file_write_json(&WorkspaceFileWriteBody {
        path,
        content: String::new(),
        create_only: false,
        update_only: false,
        create_directory: true,
        parents,
    })?;
    let r: WorkspaceFileWriteResponse =
        fetch_json_with_body("POST", "/workspace/file", &body, loc).await?;
    if let Some(e) = r.error {
        return Err(e);
    }
    Ok(())
}

/// `POST /workspace/dir`：在工作区内创建目录（专用路由 → `create_directory` → `.gitkeep` 兼容）。
pub async fn post_workspace_dir(path: String, parents: bool, loc: Locale) -> Result<(), String> {
    match post_workspace_dir_via_dir_route(path.as_str(), parents, loc).await {
        Ok(()) => return Ok(()),
        Err(e) if is_workspace_dir_route_unavailable(&e) => {}
        Err(e) => return Err(e),
    }
    match post_workspace_dir_via_file_route(path.clone(), parents, loc).await {
        Ok(()) => return Ok(()),
        Err(e) if is_create_directory_field_unsupported(&e) => {}
        Err(e) if is_workspace_dir_route_unavailable(&e) => {}
        Err(e) => return Err(e),
    }
    post_workspace_dir_via_gitkeep(path, loc).await
}

/// `DELETE /workspace/file?path=…`：删除工作区内的文件（不支持目录）。
pub async fn delete_workspace_file(path: &str, loc: Locale) -> Result<(), String> {
    let url = format!("/workspace/file?path={}", urlencoding::encode(path));
    let r: WorkspaceDirOpResponse = fetch_json("DELETE", &url, None, loc).await?;
    if let Some(e) = r.error {
        return Err(e);
    }
    Ok(())
}

/// `DELETE /conversation/{conversation_id}`：删除服务端已持久化会话（幂等 204）。
///
/// Best-effort：调用方在本地删除侧栏索引后发起，失败不得回滚本地删除。
pub async fn delete_server_conversation(conversation_id: &str, loc: Locale) -> Result<(), String> {
    delete_no_content(&paths::conversation_delete(conversation_id), loc).await
}

/// 无响应体 `DELETE`：2xx 即成功（如 `/conversation/{id}` 返回 204），不解析 body。
async fn delete_no_content(url: &str, loc: Locale) -> Result<(), String> {
    let init = RequestInit::new();
    init.set_method("DELETE");
    prepare_api_auth(&init).await;
    let url = api_url(url);
    let req =
        Request::new_with_str_and_init(&url, &init).map_err(|e| format!("request: {:?}", e))?;
    let resp = do_fetch(&req, loc).await?;
    if resp.ok() {
        return Ok(());
    }
    let status = resp.status();
    let body = read_response_text(&resp, loc).await.unwrap_or_default();
    Err(http_status_error(status, &body, loc))
}

/// `DELETE /workspace/dir?path=…&confirm=true&recursive=…`：删除工作区目录。
/// 旧后端无 `DELETE` 时回退为 `POST /workspace/dir`（JSON `delete=true`）。
pub async fn delete_workspace_dir(path: &str, recursive: bool, loc: Locale) -> Result<(), String> {
    match delete_workspace_dir_via_delete(path, recursive, loc).await {
        Ok(()) => Ok(()),
        Err(e) if is_workspace_dir_route_unavailable(&e) => {
            delete_workspace_dir_via_post(path, recursive, loc).await
        }
        Err(e) => Err(e),
    }
}

async fn delete_workspace_dir_via_delete(
    path: &str,
    recursive: bool,
    loc: Locale,
) -> Result<(), String> {
    let mut url = format!(
        "/workspace/dir?path={}&confirm=true",
        urlencoding::encode(path)
    );
    if recursive {
        url.push_str("&recursive=true");
    }
    let r: WorkspaceDirOpResponse = fetch_json("DELETE", &url, None, loc).await?;
    if let Some(e) = r.error {
        return Err(e);
    }
    Ok(())
}

async fn delete_workspace_dir_via_post(
    path: &str,
    recursive: bool,
    loc: Locale,
) -> Result<(), String> {
    let body = serde_json::to_string(&WorkspaceDirDeletePayload {
        path: path.to_string(),
        delete: true,
        confirm: true,
        recursive,
    })
    .map_err(|e| e.to_string())?;
    let r: WorkspaceDirOpResponse =
        fetch_json_with_body("POST", "/workspace/dir", &body, loc).await?;
    if let Some(e) = r.error {
        return Err(e);
    }
    Ok(())
}

/// 与 **`session_workspace_changelist`** 注入模型正文同源（Markdown）。
#[derive(Debug, Deserialize)]
pub struct WorkspaceChangelogResponse {
    pub revision: u64,
    #[serde(default)]
    pub markdown: String,
    #[serde(default)]
    pub error: Option<String>,
}

/// `GET /workspace/changelog`：可选 `conversation_id` 与 Web 会话作用域对齐。
pub async fn fetch_workspace_changelog(
    scope: &ScopeHolder,
    conversation_id: Option<&str>,
    loc: Locale,
) -> Result<WorkspaceChangelogResponse, String> {
    let url = match conversation_id {
        Some(id) if !id.trim().is_empty() => format!(
            "/workspace/changelog?conversation_id={}",
            urlencoding::encode(id.trim())
        ),
        _ => "/workspace/changelog".to_string(),
    };
    fetch_json_on(scope, "GET", &url, None, loc).await
}

/// `POST /workspace`：设置当前 Web 会话工作区根。`path: None` 表示恢复服务端默认（`run_command_working_dir`）。
/// 成功返回规范化后的路径字符串（可能为空，表示默认）。
pub async fn post_workspace_set(path: Option<String>, loc: Locale) -> Result<String, String> {
    super::http_workspace_projects::post_workspace_set_inner(path, None, loc).await
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SkillListItem {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SkillsListData {
    pub enabled: bool,
    #[serde(default)]
    pub skills_dir: String,
    #[serde(default)]
    pub skills_user_dir: String,
    #[serde(default)]
    pub skills_system_dir: String,
    #[serde(default)]
    pub skills: Vec<SkillListItem>,
    #[serde(default)]
    pub error: Option<String>,
}

pub async fn fetch_skills(loc: Locale) -> Result<SkillsListData, String> {
    fetch_json("GET", paths::SKILLS, None, loc).await
}

pub async fn fetch_tasks(scope: &ScopeHolder, loc: Locale) -> Result<TasksData, String> {
    fetch_json_on(scope, "GET", "/tasks", None, loc).await
}

pub async fn fetch_status(scope: &ScopeHolder, loc: Locale) -> Result<StatusData, String> {
    fetch_json_on(scope, "GET", paths::STATUS_SHELL, None, loc).await
}

/// `GET /tools/jobs/{id}`：轮询后台任务状态（`run_command` 的 `async:true`）。
/// `404`/`410`（不存在/已过期）与网络错误均以 `Err` 返回，由调用方停止轮询。
pub async fn fetch_tool_job_status(
    scope: &ScopeHolder,
    tool_job_id: &str,
    loc: Locale,
) -> Result<crate::sse_dispatch::ToolJobState, String> {
    let url = format!("/tools/jobs/{tool_job_id}");
    fetch_json_on(scope, "GET", &url, None, loc).await
}

/// `GET /tools/jobs/{id}/output?cursor=`：后台任务实时输出增量轮询（`tail -f`）。
/// `cursor=None` 从最早可用起；服务端按 `cursor` 返回 `items`/`truncated`/`eof`。
/// `404`/`410`（不存在/已过期）与网络错误均以 `Err` 返回，由调用方停止轮询。
pub async fn fetch_tool_job_output(
    scope: &ScopeHolder,
    tool_job_id: &str,
    cursor: Option<u64>,
    loc: Locale,
) -> Result<crate::sse_dispatch::ToolJobOutputPoll, String> {
    let url = match cursor {
        Some(c) => format!("/tools/jobs/{tool_job_id}/output?cursor={c}"),
        None => format!("/tools/jobs/{tool_job_id}/output"),
    };
    fetch_json_on(scope, "GET", &url, None, loc).await
}

/// `POST /tools/jobs/{id}/cancel`：取消后台任务。返回取消后状态
/// （`cancelled`）；已是 `cancelled` 幂等 200，其它终态 409 不覆盖。
pub async fn post_tool_job_cancel(
    scope: &ScopeHolder,
    tool_job_id: &str,
    loc: Locale,
) -> Result<String, String> {
    #[derive(Deserialize)]
    struct CancelBody {
        status: String,
    }
    let url = format!("/tools/jobs/{tool_job_id}/cancel");
    let body: CancelBody = fetch_json_with_body_on(scope, "POST", &url, "{}", loc).await?;
    Ok(body.status)
}

/// `POST /chat/stream/{job_id}/cancel`：停止服务端回合（仅 abort SSE 不够）。
/// 旧服务端无此路由时失败，由调用方忽略。任务已结束为 **410** `STREAM_JOB_GONE`。
pub async fn post_chat_stream_cancel(job_id: u64, loc: Locale) -> Result<(), String> {
    #[derive(Deserialize)]
    struct CancelBody {
        #[serde(default)]
        cancelled: bool,
    }
    let url = paths::chat_stream_cancel(&job_id.to_string());
    let body: CancelBody = fetch_json_with_body("POST", &url, "{}", loc).await?;
    if body.cancelled {
        Ok(())
    } else {
        Err(i18n::api_err_stream_cancel_rejected(loc).into())
    }
}

/// `POST /config/reload`：热重载服务端 `AgentConfig`（与 REPL `/config reload` 同源）。
pub async fn post_config_reload(loc: Locale) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Body {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        message: String,
    }
    let body: Body = fetch_json_with_body("POST", "/config/reload", "{}", loc).await?;
    if body.ok {
        Ok(if body.message.trim().is_empty() {
            i18n::api_err_config_reload_ok(loc).into()
        } else {
            body.message
        })
    } else {
        Err(if body.message.trim().is_empty() {
            i18n::api_err_config_reload_failed(loc).into()
        } else {
            body.message
        })
    }
}

pub async fn fetch_github_repo_context(loc: Locale) -> Result<GithubRepoContextData, String> {
    fetch_json("GET", "/github/repo-context", None, loc).await
}

pub async fn fetch_web_ui_config(loc: Locale) -> Result<WebUiConfig, String> {
    fetch_json("GET", "/web-ui", None, loc).await
}

pub async fn save_tasks(data: &TasksData, loc: Locale) -> Result<TasksData, String> {
    let body = serde_json::to_string(data).map_err(|e| e.to_string())?;
    fetch_json_with_body("POST", "/tasks", &body, loc).await
}

// #569：按作用域发请求的四个入口单独成文件（本文件贴着 920 行门禁）。
pub(crate) use super::http_scoped::{
    fetch_json, fetch_json_on, fetch_json_with_body, fetch_json_with_body_on,
};

pub(crate) fn http_error_detail_from_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Some(msg) = http_error_text(&v) {
            let code = v.get("code").and_then(|x| x.as_str());
            let request_id = v.get("request_id").and_then(|x| x.as_str());
            return format_api_error_detail(&msg, code, request_id);
        }
    }
    if trimmed.len() <= 240 {
        trimmed.to_string()
    } else {
        format!("{}…", truncate_to_char_boundary(trimmed, 240))
    }
}

fn format_api_error_detail(message: &str, code: Option<&str>, request_id: Option<&str>) -> String {
    let mut out = message.to_string();
    if let Some(c) = code.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!(" ({c})"));
    }
    if let Some(r) = request_id.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!(" [request_id={r}]"));
    }
    out
}

/// 读取响应文本（`resp.text()` + await + 转 String），错误信息与各调用点一致。
pub(crate) async fn read_response_text(resp: &Response, loc: Locale) -> Result<String, String> {
    let text = JsFuture::from(resp.text().map_err(|e| format!("text: {:?}", e))?)
        .await
        .map_err(|e| format!("read body: {:?}", e))?;
    text.as_string()
        .ok_or_else(|| crate::i18n::api_err_body_type(loc).to_string())
}

/// 错误响应时的尽力读取：读不到（await 失败 / 非文本）就返回空串（供直接回显服务器错误体）。
async fn response_text_fallback(resp: &Response) -> Result<String, String> {
    let text = JsFuture::from(resp.text().map_err(|e| format!("text: {:?}", e))?).await;
    Ok(text.ok().and_then(|v| v.as_string()).unwrap_or_default())
}

/// 执行 `Request` 并把 fetch 结果转成 `Response`（`do_fetch_json` / `delete_no_content` 共用）。
pub(crate) async fn do_fetch(req: &Request, loc: Locale) -> Result<Response, String> {
    let w = window().ok_or_else(|| crate::i18n::api_err_no_window(loc).to_string())?;
    let resp_val = JsFuture::from(w.fetch_with_request(req))
        .await
        .map_err(|e| format_fetch_transport_error(&e))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| crate::i18n::api_err_response_type(loc))?;
    Ok(resp)
}

/// 非 2xx 响应的错误消息（`do_fetch_json` / `delete_no_content` 同源，含 `error` detail 提取）。
pub(crate) fn http_status_error(status: u16, body: &str, loc: Locale) -> String {
    crate::i18n::api_err_http_status(loc, status, http_error_detail_from_body(body).as_str())
}

pub(super) async fn do_fetch_json<T: for<'de> Deserialize<'de>>(
    req: Request,
    loc: Locale,
) -> Result<T, String> {
    let resp = do_fetch(&req, loc).await?;
    let status = resp.status();
    let s = read_response_text(&resp, loc).await?;
    if !(200..300).contains(&status) {
        return Err(http_status_error(status, &s, loc));
    }
    serde_json::from_str(&s).map_err(|e| e.to_string())
}

#[derive(Debug, serde::Deserialize)]
pub struct UploadedFileInfo {
    pub url: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub filename: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub mime: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub size: u64,
}

#[derive(Debug, serde::Deserialize)]
pub struct UploadResponseBody {
    pub files: Vec<UploadedFileInfo>,
}

/// `POST /upload`：`multipart/form-data`，字段名任意；返回的 `url` 为 `/uploads/...`。
pub async fn upload_files_multipart(
    form: &web_sys::FormData,
    loc: Locale,
) -> Result<Vec<String>, String> {
    let files = upload_files_multipart_raw(form, loc).await?;
    Ok(files.into_iter().map(|f| f.url).collect())
}

/// `POST /upload` 原始版本：返回完整 `UploadedFileInfo` 列表（供 trait 抽象使用）。
pub async fn upload_files_multipart_raw(
    form: &web_sys::FormData,
    loc: Locale,
) -> Result<Vec<UploadedFileInfo>, String> {
    let w = window().ok_or_else(|| crate::i18n::api_err_no_window(loc).to_string())?;
    let init = RequestInit::new();
    init.set_method("POST");
    prepare_api_auth(&init).await;
    init.set_body(form);
    let req = Request::new_with_str_and_init(&api_url("/upload"), &init)
        .map_err(|e| format!("request: {:?}", e))?;
    let resp_val = JsFuture::from(w.fetch_with_request(&req))
        .await
        .map_err(|e| format_fetch_transport_error(&e))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| crate::i18n::api_err_response_type(loc))?;
    if !resp.ok() {
        let text = match response_text_fallback(&resp).await {
            Ok(s) => s,
            Err(e) => return Err(e),
        };
        return Err(text);
    }
    let s = read_response_text(&resp, loc).await?;
    let body: UploadResponseBody = serde_json::from_str(&s).map_err(|e| e.to_string())?;
    Ok(body.files)
}

#[derive(Debug, Serialize)]
struct ChatBranchBody {
    conversation_id: String,
    before_user_ordinal: u64,
    expected_revision: u64,
}

#[derive(Debug, Deserialize)]
pub struct ChatBranchResponse {
    pub ok: bool,
    #[serde(default)]
    pub revision: u64,
}

/// `POST /chat/branch` 可能返回的错误类型。
#[derive(Debug, Clone)]
pub enum ChatBranchError {
    /// 后端不认识该 `conversation_id`（HTTP 404），文案已本地化。
    NotFound(String),
    /// revision 冲突（HTTP 409），文案已本地化。
    Conflict(String),
    /// 其它错误。
    Other(String),
}

impl ChatBranchError {
    fn from_response(resp: &Response, loc: Locale) -> Self {
        match resp.status() {
            404 => ChatBranchError::NotFound(i18n::api_err_branch_not_found(loc)),
            409 => ChatBranchError::Conflict(i18n::api_err_branch_conflict(loc)),
            _ => ChatBranchError::Other(crate::i18n::api_err_request_failed(loc).to_string()),
        }
    }

    pub fn as_deref(&self) -> &str {
        match self {
            ChatBranchError::NotFound(s) | ChatBranchError::Conflict(s) => s,
            ChatBranchError::Other(s) => s,
        }
    }
}

impl std::fmt::Display for ChatBranchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_deref())
    }
}

impl std::error::Error for ChatBranchError {}

/// `POST /chat/branch`：服务端按 `before_user_ordinal` 截断持久化会话（须 `conversation_store_sqlite_path` 等已启用）。
/// `GET /conversation/messages`：拉取服务端已持久化会话（与 `conversation_id` + `revision` 对齐）。
pub async fn fetch_conversation_messages(
    scope: &ScopeHolder,
    conversation_id: &str,
    params: crate::app::chat::hydrate::conversation_messages_page::ConversationMessagesFetchParams,
    loc: Locale,
) -> Result<crate::app::chat::hydrate::conversation_hydrate::ConversationMessagesResponse, String> {
    let enc = urlencoding::encode(conversation_id);
    let mut url = format!("/conversation/messages?conversation_id={enc}");
    if let Some(limit) = params.limit.filter(|&n| n > 0) {
        url.push_str(&format!("&limit={limit}"));
        if let Some(before) = params.before_index {
            url.push_str(&format!("&before_index={before}"));
        }
    }
    fetch_json_on(scope, "GET", &url, None, loc).await
}

fn parse_chat_branch_ok_body(body: &str, loc: Locale) -> Result<u64, ChatBranchError> {
    let r: ChatBranchResponse =
        serde_json::from_str(body).map_err(|e| ChatBranchError::Other(e.to_string()))?;
    if !r.ok {
        return Err(ChatBranchError::Other(
            crate::i18n::api_err_branch_failed(loc).to_string(),
        ));
    }
    Ok(r.revision)
}

async fn read_ok_response_text(resp: Response) -> Result<String, ChatBranchError> {
    let text = JsFuture::from(
        resp.text()
            .map_err(|e| ChatBranchError::Other(format!("text: {:?}", e)))?,
    )
    .await
    .map_err(|e| ChatBranchError::Other(format!("read body: {:?}", e)))?;
    text.as_string()
        .ok_or_else(|| ChatBranchError::Other("body not string".to_string()))
}

pub async fn post_chat_branch(
    conversation_id: &str,
    before_user_ordinal: u64,
    expected_revision: u64,
    loc: Locale,
) -> Result<u64, ChatBranchError> {
    let body = serde_json::to_string(&ChatBranchBody {
        conversation_id: conversation_id.to_string(),
        before_user_ordinal,
        expected_revision,
    })
    .map_err(|e| ChatBranchError::Other(e.to_string()))?;
    let w = window().ok_or_else(|| ChatBranchError::Other("no window".to_string()))?;
    let init = RequestInit::new();
    init.set_method("POST");
    prepare_api_auth(&init).await;
    let h = auth_headers();
    let _ = h.set("Content-Type", "application/json");
    init.set_headers(&h);
    init.set_body(&wasm_bindgen::JsValue::from_str(&body));
    let req = Request::new_with_str_and_init(&api_url(paths::CHAT_BRANCH), &init)
        .map_err(|e| ChatBranchError::Other(format!("req: {:?}", e)))?;
    let resp_val = JsFuture::from(w.fetch_with_request(&req))
        .await
        .map_err(|e| ChatBranchError::Other(format_fetch_transport_error(&e)))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| ChatBranchError::Other("not Response".to_string()))?;
    if !resp.ok() {
        return Err(ChatBranchError::from_response(&resp, loc));
    }
    let s = read_ok_response_text(resp).await?;
    parse_chat_branch_ok_body(&s, loc)
}

pub async fn submit_chat_approval(
    session_id: &str,
    decision: &str,
    loc: Locale,
) -> Result<(), String> {
    let body = serde_json::to_string(&crabmate_client_api::ChatApprovalRequestBody {
        approval_session_id: session_id.to_string(),
        decision: decision.to_string(),
    })
    .map_err(|e| e.to_string())?;
    let init = RequestInit::new();
    init.set_method("POST");
    prepare_api_auth(&init).await;
    let h = auth_headers();
    let _ = h.set("Content-Type", "application/json");
    init.set_headers(&h);
    init.set_body(&wasm_bindgen::JsValue::from_str(&body));
    let req = Request::new_with_str_and_init(&api_url(paths::CHAT_APPROVAL), &init)
        .map_err(|e| format!("req: {:?}", e))?;
    let w = window().ok_or_else(|| crate::i18n::api_err_no_window(loc).to_string())?;
    let resp_val = JsFuture::from(w.fetch_with_request(&req))
        .await
        .map_err(|e| format_fetch_transport_error(&e))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| crate::i18n::api_err_response_type(loc))?;
    if !resp.ok() {
        return Err(crate::i18n::api_err_approval_failed(loc, resp.status()));
    }
    Ok(())
}

/// 鉴权拉取光栅图并生成 blob URL（工作区 raw 或 `/uploads/`）。
/// 只接受相对路径，避免把 Bearer 发到任意 `http(s)` 地址。
pub(crate) async fn fetch_auth_raster_image_blob_url(src: &str) -> Option<String> {
    let src = relative_auth_image_src(src)?;
    let resp = fetch_ok_response(src).await?;
    if !response_is_raster_image(&resp) {
        return None;
    }
    blob_object_url(resp).await
}

async fn fetch_ok_response(src: &str) -> Option<Response> {
    let init = RequestInit::new();
    init.set_method("GET");
    prepare_api_auth(&init).await;
    let req = Request::new_with_str_and_init(&api_url(src), &init).ok()?;
    let resp_val = JsFuture::from(window()?.fetch_with_request(&req))
        .await
        .ok()?;
    let resp: Response = resp_val.dyn_into().ok()?;
    resp.ok().then_some(resp)
}

fn response_is_raster_image(resp: &Response) -> bool {
    let ctype = resp
        .headers()
        .get("content-type")
        .ok()
        .flatten()
        .unwrap_or_default()
        .to_ascii_lowercase();
    ctype.starts_with("image/") && !ctype.contains("svg")
}

async fn blob_object_url(resp: Response) -> Option<String> {
    let blob = JsFuture::from(resp.blob().ok()?).await.ok()?;
    let blob: web_sys::Blob = blob.dyn_into().ok()?;
    web_sys::Url::create_object_url_with_blob(&blob).ok()
}

#[cfg(test)]
mod tests {
    use super::{http_error_detail_from_body, workspace_file_write_json};
    use crabmate::cm_api_contract::workspace::WorkspaceFileWriteBody;

    #[test]
    fn http_error_detail_truncates_utf8_safely() {
        let body = format!("{}你", "a".repeat(239));
        let detail = http_error_detail_from_body(&body);

        assert!(detail.ends_with('…'));
        assert!(detail.is_char_boundary(detail.len()));
    }

    /// 契约类型没有 `skip_serializing_if`，所以四个 bool 即使为 `false` 也会显式发出。
    ///
    /// 这是改用契约类型后唯一可见的差异（服务端对它们是 `#[serde(default)]`，
    /// 缺省与显式 `false` 等价）。钉住它，免得以后有人把「报文里多了
    /// `create_only:false`」当成回归去「修」。
    #[test]
    fn file_write_body_serializes_flags_explicitly() {
        let json = workspace_file_write_json(&WorkspaceFileWriteBody {
            path: "src/lib.rs".to_string(),
            content: "fn main() {}".to_string(),
            create_only: false,
            update_only: true,
            create_directory: false,
            parents: false,
        })
        .expect("序列化不应失败");
        let v: serde_json::Value = serde_json::from_str(&json).expect("应为合法 JSON");

        assert_eq!(v["path"], "src/lib.rs");
        assert_eq!(v["content"], "fn main() {}");
        assert_eq!(v["update_only"], true);
        assert_eq!(v["create_only"], false);
        assert_eq!(v["create_directory"], false);
        assert_eq!(v["parents"], false);
    }
}
