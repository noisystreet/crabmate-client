//! `/workspace/projects` 与项目池相关 API。

use crabmate_client_api::{
    WorkspaceSetError, WorkspaceSetErrorKind, WorkspaceSwitch, WorkspaceSwitchError,
    WorkspaceSwitchStep, classify_workspace_set_failure, parse_workspace_set_ok_body, paths,
    workspace_switch_step,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Request, RequestInit, Response};

use crate::i18n::Locale;

use super::browser::{api_url, auth_headers, prepare_api_auth, window};
use super::http::{fetch_json, fetch_json_with_body};
use super::http_error::ui;

#[derive(Serialize)]
struct WorkspaceSetBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorkspaceProjectsListResponse {
    pub enabled: bool,
    #[serde(default)]
    pub pool_path: Option<String>,
    #[serde(default)]
    pub projects: Vec<String>,
}

#[derive(Serialize)]
struct WorkspaceProjectPostBody {
    name: String,
    create: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WorkspaceProjectPostResponse {
    pub ok: bool,
    /// 服务端校验后的项目名（成功路径当前仅用 `path` 更新 UI）。
    #[allow(dead_code)]
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub error: Option<String>,
}

/// `GET /workspace/projects`：项目池是否启用及已有项目列表。
pub async fn fetch_workspace_projects(
    loc: Locale,
) -> Result<WorkspaceProjectsListResponse, String> {
    ui(fetch_json("GET", paths::WORKSPACE_PROJECTS, None, loc).await)
}

/// `POST /workspace/projects`：创建（可选）并切换到命名项目工作区。
pub async fn post_workspace_project(
    name: &str,
    create: bool,
    loc: Locale,
) -> Result<WorkspaceProjectPostResponse, String> {
    let body = serde_json::to_string(&WorkspaceProjectPostBody {
        name: name.to_string(),
        create,
    })
    .map_err(|e| e.to_string())?;
    ui(fetch_json_with_body("POST", paths::WORKSPACE_PROJECTS, &body, loc).await)
}

/// `POST /workspace` 原始响应：`(resp.ok(), status, body text)`。
async fn post_workspace_raw(body: &str, loc: Locale) -> Result<(bool, u16, String), String> {
    let init = RequestInit::new();
    init.set_method("POST");
    prepare_api_auth(&init).await;
    let h = auth_headers();
    let _ = h.set("Content-Type", "application/json");
    init.set_headers(&h);
    init.set_body(&JsValue::from_str(body));
    let req = Request::new_with_str_and_init(&api_url(paths::WORKSPACE), &init)
        .map_err(|e| format!("request: {:?}", e))?;
    let w = window().ok_or_else(|| crate::i18n::api_err_no_window(loc).to_string())?;
    let resp_val = JsFuture::from(w.fetch_with_request(&req))
        .await
        .map_err(|e| format!("fetch: {:?}", e))?;
    let resp: Response = resp_val
        .dyn_into()
        .map_err(|_| crate::i18n::api_err_response_type(loc))?;
    let status = resp.status();
    let text = JsFuture::from(resp.text().map_err(|e| format!("text: {:?}", e))?)
        .await
        .map_err(|e| format!("read body: {:?}", e))?;
    let s = text
        .as_string()
        .ok_or_else(|| crate::i18n::api_err_body_type(loc).to_string())?;
    Ok((resp.ok(), status, s))
}

// `WorkspaceSetError`（`kind` + `message`）来自共享层 —— 本地那份 `WorkspaceSetFailure`
// 与它逐字段同形，已删。`AlreadySet`（一实例一工作区：实例已绑在别的路径）**必须**与
// 普通失败分开：显式切换据此自动复位（[`post_workspace_set_rebind`]），后台回放据此
// 安静放弃（它不该改实例的绑定）。

/// 响应判定：2xx 看 `ok`/`path`；非 2xx 走共享分类器（`status` + **顶层** `code`，
/// 不看文案 —— 与 TUI 同一份口径，`classify_workspace_set_failure`）。
fn parse_workspace_set_classified(
    resp_ok: bool,
    status: u16,
    body: &str,
    loc: Locale,
) -> Result<String, WorkspaceSetError> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Err(WorkspaceSetError {
            kind: WorkspaceSetErrorKind::Failed,
            message: crate::i18n::api_err_request_failed(loc).to_string(),
        });
    };
    if resp_ok {
        return parse_workspace_set_ok_body(&v).map_err(|e| {
            let message = match e.kind {
                WorkspaceSetErrorKind::RejectedWithoutDetail => {
                    crate::i18n::api_err_workspace_set_failed(loc).to_string()
                }
                // `AlreadySet` / `Failed` 只由**非 2xx** 的分类给出（2xx 分支不会产生）；
                // 显式列出而不是用 `_`，将来加变体时由编译器在这里提醒。
                WorkspaceSetErrorKind::RejectedWithDetail
                | WorkspaceSetErrorKind::AlreadySet
                | WorkspaceSetErrorKind::Failed => e.message,
            };
            WorkspaceSetError {
                kind: e.kind,
                message,
            }
        });
    }
    let e = classify_workspace_set_failure(status, &v);
    Err(WorkspaceSetError {
        kind: e.kind,
        message: e.message,
    })
}

/// 一次 `POST /workspace` 的往返（**不**自动复位）：body → 分类后的结果。
async fn post_workspace_set_body(
    body: &WorkspaceSetBody,
    loc: Locale,
) -> Result<String, WorkspaceSetError> {
    let text = serde_json::to_string(body).map_err(|e| WorkspaceSetError {
        kind: WorkspaceSetErrorKind::Failed,
        message: e.to_string(),
    })?;
    let (resp_ok, status, s) =
        post_workspace_raw(&text, loc)
            .await
            .map_err(|message| WorkspaceSetError {
                kind: WorkspaceSetErrorKind::Failed,
                message,
            })?;
    parse_workspace_set_classified(resp_ok, status, &s, loc)
}

/// 只带路径的 body。`path: None` = 复位到 serve 默认根（body 里干脆不出现 `path`）。
fn workspace_set_path_body(path: Option<&str>) -> WorkspaceSetBody {
    WorkspaceSetBody {
        path: path.map(str::to_string),
        project: None,
    }
}

/// `POST /workspace`（支持 `project` 字段）。失败只回文案。`path: None` = 恢复默认根。
pub async fn post_workspace_set_inner(
    path: Option<String>,
    project: Option<String>,
    loc: Locale,
) -> Result<String, String> {
    post_workspace_set_body(&WorkspaceSetBody { path, project }, loc)
        .await
        .map_err(|f| f.message)
}

/// 带 `kind` 的同一次调用：用在**后台回放**（切会话恢复该会话存的根）—— 遇 `AlreadySet`
/// 要能安静放弃，而不是弹错误或把实例绑定改掉。
pub async fn post_workspace_set_checked(
    path: String,
    loc: Locale,
) -> Result<String, WorkspaceSetError> {
    post_workspace_set_body(&workspace_set_path_body(Some(&path)), loc).await
}

// `WorkspaceSwitch` / `WorkspaceSwitchError` 的形状同样在共享层（与 TUI 同一份）：成功带
// `reset`，**失败也带** `reset` —— 少了后者，「复位已生效、新设失败」就被压成一句裸文案，
// 界面停在旧根上（本端早先正是如此）。

/// 显式切换（用户动作：根输入框 / 文件夹选择 / `/workspace <path>`）：遇
/// `409 WORKSPACE_ALREADY_SET` 自动「复位（空路径）→ 再设」。
///
/// 编排的判定在共享层（`workspace_switch_step`）—— 与 TUI 同一份；这里只做 IO。
/// 一实例一工作区，原地换根的唯一合法路径就是这两步（server 对空路径永远放行）。两步
/// **不是原子的**：之间实例根是 serve 默认根，同实例的其它 client（另一个窗口 / 另一条
/// lane）看得见那一刻 —— 所以只有用户的显式切换走这条，后台回放不走（
/// `post_workspace_set_checked`），且返回值里的 `reset` 让调用方把这件事说出来。
pub async fn post_workspace_set_rebind(
    path: String,
    loc: Locale,
) -> Result<WorkspaceSwitch, WorkspaceSwitchError> {
    let mut reset = false;
    loop {
        let outcome = post_workspace_set_body(&workspace_set_path_body(Some(&path)), loc).await;
        match workspace_switch_step(reset, outcome) {
            WorkspaceSwitchStep::Switched(sw) => return Ok(sw),
            WorkspaceSwitchStep::Failed(e) => return Err(e),
            WorkspaceSwitchStep::ResetThenRetry => {
                if let Err(cause) =
                    post_workspace_set_body(&workspace_set_path_body(None), loc).await
                {
                    // 复位这一步就失败：原绑定没动。
                    return Err(WorkspaceSwitchError {
                        reset: false,
                        cause,
                    });
                }
                reset = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{WorkspaceSetError, parse_workspace_set_classified};
    use crate::i18n::Locale;
    use crabmate_client_api::WorkspaceSetErrorKind;

    #[test]
    fn workspace_set_ok_returns_path() {
        let out = parse_workspace_set_classified(
            true,
            200,
            r#"{"ok":true,"path":"/tmp/ws"}"#,
            Locale::En,
        )
        .unwrap();
        assert_eq!(out, "/tmp/ws");
    }

    #[test]
    fn workspace_set_ok_false_uses_error_field() {
        let err =
            parse_workspace_set_classified(true, 200, r#"{"ok":false,"error":"busy"}"#, Locale::En)
                .unwrap_err();
        assert_eq!(err.message, "busy");
        assert_eq!(err.kind, WorkspaceSetErrorKind::RejectedWithDetail);
    }

    /// 409 + 顶层 `WORKSPACE_ALREADY_SET` 必须判成 `AlreadySet` —— 自动复位就挂在这一支上。
    #[test]
    fn workspace_set_409_is_classified_as_already_set() {
        let err = parse_workspace_set_classified(
            false,
            409,
            r#"{"ok":false,"code":"WORKSPACE_ALREADY_SET","error":"该实例已绑定工作区 /abs/p"}"#,
            Locale::En,
        )
        .unwrap_err();
        assert_eq!(err.kind, WorkspaceSetErrorKind::AlreadySet);
        assert_eq!(err.message, "该实例已绑定工作区 /abs/p");
    }

    /// 别的非 2xx（403 越界 / 400 非法路径）是普通失败，**不**许触发复位。
    #[test]
    fn workspace_set_http_error_prefers_body_error() {
        let err =
            parse_workspace_set_classified(false, 403, r#"{"error":"forbidden"}"#, Locale::En)
                .unwrap_err();
        assert_eq!(err.message, "forbidden");
        assert_eq!(err.kind, WorkspaceSetErrorKind::Failed);
    }

    /// 409 但没有那个 `code`（形状漂移）：仍按 `Failed`，不能猜成 `AlreadySet`。
    #[test]
    fn workspace_set_409_without_the_code_stays_failed() {
        let err = parse_workspace_set_classified(false, 409, r#"{"error":"boom"}"#, Locale::En)
            .unwrap_err();
        assert_eq!(err.kind, WorkspaceSetErrorKind::Failed);
        assert_eq!(err.message, "boom");
    }

    #[test]
    fn workspace_set_http_error_fallback_status() {
        let err = parse_workspace_set_classified(false, 502, r#"{}"#, Locale::En).unwrap_err();
        assert_eq!(err.message, "HTTP 502");
    }

    /// 体不是 JSON：旧行为是一句 i18n 的「请求失败」，`kind` 为 `Failed`（不回退出 2xx 路径）。
    #[test]
    fn workspace_set_non_json_body_is_a_plain_failure() {
        let err: WorkspaceSetError =
            parse_workspace_set_classified(false, 502, "<html>bad gateway</html>", Locale::En)
                .unwrap_err();
        assert_eq!(err.kind, WorkspaceSetErrorKind::Failed);
        assert!(!err.message.is_empty());
    }
}
