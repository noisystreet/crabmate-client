//! `GET|POST /workspace`：查询 / 切换工作区根；`GET /workspace[?path=]` 目录列表；
//! `GET/POST /workspace/projects`：项目池查询与切换。

use serde::Deserialize;
use serde_json::{Value, json};

use crabmate_client_api::{
    WorkspaceSetErrorKind, classify_workspace_set_failure, parse_workspace_project_open_body,
    parse_workspace_set_ok_body, paths, percent_encode_unreserved,
};

use crate::serve::client::ServeClient;
use crate::serve::error::TermError;

pub use crabmate_client_api::{
    WorkspaceDirData, WorkspaceDirEntry, WorkspaceInfo, WorkspaceProjectsData, WorkspaceSetError,
};

/// 当前工作区根（`GET /workspace`）。
pub async fn fetch_workspace(client: &ServeClient) -> Result<WorkspaceInfo, TermError> {
    let info: WorkspaceInfo = client.get_json(paths::WORKSPACE).await?;
    if let Some(err) = info.error.as_deref().filter(|s| !s.is_empty()) {
        return Err(TermError::Message(err.to_string()));
    }
    Ok(info)
}

/// `GET /workspace[?path=]` 的请求路径（`rel` 为空取根；相对路径整体 percent-encode）。
#[must_use]
pub fn workspace_dir_path(rel: Option<&str>) -> String {
    match rel.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => format!("{}?path={}", paths::WORKSPACE, percent_encode_unreserved(r)),
        None => paths::WORKSPACE.to_string(),
    }
}

/// 工作区目录列表（`GET /workspace[?path=<相对路径>]`）：`rel` 为空取根目录。
/// 与前端工作区侧栏同构——展开子目录即带路径再拉一次。
pub async fn fetch_workspace_dir(
    client: &ServeClient,
    rel: Option<&str>,
) -> Result<WorkspaceDirData, TermError> {
    let data: WorkspaceDirData = client.get_json(&workspace_dir_path(rel)).await?;
    if let Some(err) = data.error_text() {
        return Err(TermError::Message(err.to_string()));
    }
    Ok(data)
}

/// `GET /workspace/file?path=<相对路径>` 的端点（TUI 本地常量）。
///
/// 不进 `crabmate-client-api::paths`：那里的模块注释已写明 `/workspace/file*` 是单消费者
/// （Desktop 走自己的一套解析），共享一个只有 TUI 用的常量只是名义复用。
const WORKSPACE_FILE: &str = "/workspace/file";

/// 只读视图最多保留的行数。
///
/// 再多的内容终端里也不会有人滚到底，而整份文件（可能几十万行）留在内存里只是浪费；
/// 截断会在视图提示行里明说，不是静默丢弃。
pub const FILE_VIEW_MAX_LINES: usize = 20_000;

/// `GET /workspace/file` 的 UTF-8 JSON 体。
///
/// 字段与 `frontend/src/api/http.rs` 的 `WorkspaceFileReadData`（后端 `WorkspaceFileReadResponse`）
/// 对齐：`content` + 可选 `error`，**没有** `path` 回显 —— 标题就用请求时的相对路径。
/// `content` 在这里是 `Option`：二进制 / 超限时 serve 可能只给 `error`，缺失字段不该让整个
/// 反序列化失败（前端那侧是 `String`，因为它总带着 `error` 的语义走另一条分支）。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WorkspaceFile {
    /// 文本内容；`None` = 服务端没给（通常同时给 `error`）。
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl WorkspaceFile {
    /// 200 体里给的错误（与 `WorkspaceDirData::error_text` 同一口径）。
    #[must_use]
    pub fn error_text(&self) -> Option<&str> {
        self.error.as_deref().filter(|s| !s.trim().is_empty())
    }
}

/// 文件读取请求路径（相对路径整体 percent-encode，与目录列表同一口径）。
#[must_use]
pub fn workspace_file_path(rel: &str) -> String {
    format!(
        "{}?path={}",
        WORKSPACE_FILE,
        percent_encode_unreserved(rel.trim())
    )
}

/// 读取工作区内的文本文件（`GET /workspace/file?path=`）。
///
/// 失败一律转成**面向用户**的一句话：二进制 / 超限 / 不存在都由 serve 在 `error` 里说明，
/// 客户端猜不出「为什么读不到」，所以不自己造诊断。
pub async fn fetch_workspace_file(
    client: &ServeClient,
    rel: &str,
) -> Result<WorkspaceFile, TermError> {
    let data: WorkspaceFile = client.get_json(&workspace_file_path(rel)).await?;
    if let Some(err) = data.error_text() {
        return Err(TermError::Message(err.to_string()));
    }
    if data.content.is_none() {
        return Err(TermError::Message(format!(
            "{rel}: 服务端没有返回内容（空响应，或该 serve 还没有 /workspace/file 路由）"
        )));
    }
    Ok(data)
}

/// 写回工作区内的文本文件（`POST /workspace/file`，`update_only = true`）。
///
/// `update_only`：文件必须已存在 —— `/editor` 打开的本来就是一个存在的文件，保存这条路
/// 不该变成「新建文件」的入口。失败一律把 serve 的 `error` 原文带给用户：体积上限 /
/// 不存在 / 只读是它知道、客户端猜不出的。
pub async fn write_workspace_file(
    client: &ServeClient,
    rel: &str,
    content: &str,
) -> Result<(), TermError> {
    let body = json!({ "path": rel, "content": content, "update_only": true });
    match client.post_json(WORKSPACE_FILE, &body).await {
        Ok(_) => Ok(()),
        Err(TermError::Http { status, body }) => {
            let val: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let msg = val.get("error").and_then(Value::as_str).unwrap_or("");
            Err(TermError::Message(if msg.trim().is_empty() {
                format!("HTTP {status}")
            } else {
                msg.to_string()
            }))
        }
        Err(e) => Err(e),
    }
}

/// 工作区内重命名 / 移动常规文件（`POST /workspace/file/move`，`overwrite = false`）。
///
/// `overwrite` 一律 `false`：TUI 里没有二次确认壳，静默覆盖别人的文件比「这次没成」更糟。
/// 目标已存在时 serve 回 409，这里把它的 `error` 原文带出去（调用方原样印进 transcript）。
///
/// 路径常量取自 `crabmate_client_api::paths::WORKSPACE_FILE_MOVE`：Web 的右键重命名打的是
/// 同一个端点 —— **两个消费者**，与 `/workspace/file*` 那些单消费者端点不同类。
pub async fn move_workspace_file(
    client: &ServeClient,
    from: &str,
    to: &str,
    conversation_id: Option<&str>,
) -> Result<(), TermError> {
    let mut payload = json!({ "from": from, "to": to, "overwrite": false });
    if let Some(cid) = conversation_id.map(str::trim).filter(|s| !s.is_empty()) {
        payload["conversation_id"] = json!(cid);
    }
    match client.post_json(paths::WORKSPACE_FILE_MOVE, &payload).await {
        Ok(_) => Ok(()),
        Err(TermError::Http { status, body }) => {
            let val: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let msg = val.get("error").and_then(Value::as_str).unwrap_or("");
            Err(TermError::Message(if msg.trim().is_empty() {
                format!("HTTP {status}")
            } else {
                msg.to_string()
            }))
        }
        Err(e) => Err(e),
    }
}

/// 会话变更集正文（`GET /workspace/changelog`，issue #845 项 3）。
///
/// 返回的是**服务端那段 Markdown**（形状是过渡期文本，见 `crabmate_client_api::changelist`）；
/// 解析交给共享层的 `parse_changelist_markdown`，两端同一份口径。
/// `conversation_id` 为空 = 整个工作区（不按会话过滤）。
pub async fn fetch_workspace_changelog(
    client: &ServeClient,
    conversation_id: Option<&str>,
) -> Result<String, TermError> {
    let val: Value = client
        .get_json(&paths::workspace_changelog(conversation_id))
        .await?;
    if let Some(err) = val
        .get("error")
        .and_then(Value::as_str)
        .filter(|e| !e.trim().is_empty())
    {
        return Err(TermError::Message(err.to_string()));
    }
    Ok(val
        .get("markdown")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string())
}

/// 切换工作区根（`POST /workspace`，body.path）。空串表示恢复 serve 默认。
///
/// 返回 [`WorkspaceSetError`] 而不是 `TermError`：409 `WORKSPACE_ALREADY_SET`
/// （一实例一工作区）必须能被调用方分辨出来 —— 它不是网络错误，重试也不会成功。
///
/// 走 [`ServeClient::post_json_keep_status`] 而不是 `post_json`：后者把非 2xx 交给
/// `ensure_ok`，那句 `TermError::Message`（`WORKSPACE_ALREADY_SET: …`）把**状态码与
/// `code` 一起丢了**，[`classify_workspace_set_failure`] 于是永远判不出 `AlreadySet`
/// —— 自动复位（[`set_workspace_auto_reset`]）也就永远不触发。
pub async fn set_workspace(client: &ServeClient, path: &str) -> Result<String, WorkspaceSetError> {
    let body = json!({ "path": path });
    match client.post_json_keep_status(paths::WORKSPACE, &body).await {
        Ok((status, text)) => set_workspace_response(status, &text),
        Err(e) => Err(WorkspaceSetError {
            kind: WorkspaceSetErrorKind::Failed,
            message: e.to_string(),
        }),
    }
}

/// [`set_workspace`] 的响应判定（纯函数，可单测）：2xx 解 `{ok,path}`，其余走
/// [`classify_workspace_set_failure`]。
fn set_workspace_response(status: u16, text: &str) -> Result<String, WorkspaceSetError> {
    let val: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return parse_workspace_set_ok_body(&val);
    }
    let err = classify_workspace_set_failure(status, &val);
    // `classify` 只读扁平的 `error` / `message`，取不到就回一句干巴巴的「HTTP 409」——
    // 代理错误页、或只有 `code` 没有文案的 JSON 就把原文丢了。这时改用与其它端点同一条
    // `http_error` 补回状态码与原文（`kind` 仍用 classify 的判定，判定不看文案）。
    if crabmate_client_api::messages::http_error_text(&val).is_none() && !text.trim().is_empty() {
        return Err(WorkspaceSetError {
            kind: err.kind,
            message: super::error::http_error(status, text).to_string(),
        });
    }
    Err(err)
}

/// [`set_workspace_auto_reset`] 的结果：值得对用户说出来的是**有没有先复位过**。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSwitch {
    /// 生效路径（空串＝serve 默认根）。
    pub path: String,
    /// 途中是否先发过一次空路径复位（实例原本绑在别的路径上）。
    pub reset: bool,
}

/// [`set_workspace_auto_reset`] 的失败：分「原绑定没动」与「已复位、新路径没落地」。
///
/// 两者不能都报成「切换失败」：后者的真实根**已经变了**（现在是 serve 默认根），
/// 界面上的目录树与标题必须跟着换，而且原绑定回不来了。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSwitchError {
    /// 复位是否已生效（真＝实例现在停在 serve 默认根，原绑定已丢）。
    pub reset: bool,
    /// 失败原因（带 409 的 `kind`）。
    pub cause: WorkspaceSetError,
}

/// 切换工作区根；遇 `409 WORKSPACE_ALREADY_SET` 自动走「先复位、再设」两步。
///
/// 一实例一工作区：server 对「已绑定别的路径 + 提交不同路径」回 409，原地换根的合法
/// 路径是先发**空路径**复位（server 对空路径永远放行：`handlers.rs` 的
/// `set_workspace_from_raw_path` 把 `raw.is_empty()` 走成显式复位，复位后 `bound`
/// 又是空的，下一次设值才被接受），再设新路径。
///
/// 两步**不是原子的**：复位与新设之间实例根是 serve 默认根，同实例上别的 client
/// （另一条 lane / Desktop / Web）会看到它 —— 所以结果里带 `reset`，由 UI 把这件事
/// 说出来；复位成功而新设失败时根**已经变了**，`reset` 让调用方照样重置目录树。
pub async fn set_workspace_auto_reset(
    client: &ServeClient,
    path: &str,
) -> Result<WorkspaceSwitch, WorkspaceSwitchError> {
    match set_workspace(client, path).await {
        Ok(switched) => Ok(WorkspaceSwitch {
            path: switched,
            reset: false,
        }),
        Err(e) if e.kind == WorkspaceSetErrorKind::AlreadySet => {
            // 复位这一步就失败：原绑定没动（空路径在 server 侧永远放行，这里只可能是
            // 传输/权限问题）。
            set_workspace(client, "")
                .await
                .map_err(|cause| WorkspaceSwitchError {
                    reset: false,
                    cause,
                })?;
            let switched = set_workspace(client, path)
                .await
                .map_err(|cause| WorkspaceSwitchError { reset: true, cause })?;
            Ok(WorkspaceSwitch {
                path: switched,
                reset: true,
            })
        }
        Err(cause) => Err(WorkspaceSwitchError {
            reset: false,
            cause,
        }),
    }
}

/// `GET /workspace/projects`：服务端项目池（enabled / pool_path / projects 名字）。
pub async fn fetch_workspace_projects(
    client: &ServeClient,
) -> Result<WorkspaceProjectsData, TermError> {
    client.get_json(paths::WORKSPACE_PROJECTS).await
}

/// `POST /workspace/projects`：切到项目池内已存在的项目（create=false）。
pub async fn switch_workspace_project(
    client: &ServeClient,
    name: &str,
) -> Result<String, TermError> {
    let body = json!({ "name": name, "create": false });
    let val = client.post_json(paths::WORKSPACE_PROJECTS, &body).await?;
    parse_workspace_project_open_body(&val).map_err(|e| TermError::Message(e.message))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use crabmate_client_api::{WorkspaceSetErrorKind, parse_workspace_set_ok_body};
    use serde_json::json;

    use super::{
        WorkspaceFile, WorkspaceSwitch, set_workspace_auto_reset, set_workspace_response,
        workspace_dir_path,
    };
    use crate::serve::ServeClient;

    #[test]
    fn parses_set_ok() {
        let path = parse_workspace_set_ok_body(&json!({"ok":true,"path":"/tmp/ws"})).unwrap();
        assert_eq!(path, "/tmp/ws");
    }

    #[test]
    fn parses_set_err() {
        let e = parse_workspace_set_ok_body(&json!({"ok":false,"error":"busy"})).unwrap_err();
        assert_eq!(e.message, "busy");
    }

    /// 409 的扁平形状必须判成 `AlreadySet`（不是 `Failed`）—— 自动复位就挂在这一支上。
    ///
    /// 回归点：`set_workspace` 早先走 `post_json` → `ensure_ok`，把这具 body 压成一句
    /// `TermError::Message`，状态码与 `code` 一起丢，这一支永远走不到（409 只会显示成
    /// 普通「切换工作区失败」）。
    #[test]
    fn a_409_body_is_classified_as_already_set() {
        let err = set_workspace_response(
            409,
            r#"{"ok":false,"code":"WORKSPACE_ALREADY_SET","error":"已绑定 /a"}"#,
        )
        .expect_err("409 不是成功");
        assert_eq!(err.kind, WorkspaceSetErrorKind::AlreadySet);
        assert_eq!(err.message, "已绑定 /a");
    }

    /// 体不是 JSON（代理错误页 / 纯文本 403）：判 `Failed`，但状态码与原文不能丢。
    #[test]
    fn a_non_json_error_body_keeps_the_status() {
        let err = set_workspace_response(502, "<html>bad gateway</html>").expect_err("非 2xx");
        assert_eq!(err.kind, WorkspaceSetErrorKind::Failed);
        assert!(err.message.contains("502"), "要带状态码：{}", err.message);
        assert!(
            err.message.contains("bad gateway"),
            "要带原文：{}",
            err.message
        );
    }

    /// JSON 里没有 `error` / `message`（只有 `code`）：也别把原文丢成一句「HTTP 409」。
    #[test]
    fn a_json_body_without_error_text_still_keeps_the_body() {
        let err = set_workspace_response(409, r#"{"ok":false,"code":"SOMETHING_ELSE"}"#)
            .expect_err("非 2xx");
        assert_eq!(err.kind, WorkspaceSetErrorKind::Failed);
        assert!(
            err.message.contains("SOMETHING_ELSE"),
            "体里的 `code` 要留住：{}",
            err.message
        );
    }

    /// 2xx 也得自己说 `ok:true`：`ok:false` 仍是失败，体里的 `error` 透传。
    #[test]
    fn a_2xx_body_still_has_to_say_ok() {
        assert_eq!(
            set_workspace_response(200, r#"{"ok":true,"path":"/b"}"#).unwrap(),
            "/b"
        );
        let err = set_workspace_response(200, r#"{"ok":false,"error":"路径无效"}"#).unwrap_err();
        assert_eq!(err.kind, WorkspaceSetErrorKind::RejectedWithDetail);
        assert_eq!(err.message, "路径无效");
    }

    #[test]
    fn dir_path_root_when_blank() {
        assert_eq!(workspace_dir_path(None), "/workspace");
        assert_eq!(workspace_dir_path(Some("   ")), "/workspace");
    }

    #[test]
    fn dir_path_encodes_rel_subdir() {
        assert_eq!(
            workspace_dir_path(Some("src/lib")),
            "/workspace?path=src%2Flib"
        );
        assert_eq!(
            workspace_dir_path(Some("笔记/说明.md")),
            "/workspace?path=%E7%AC%94%E8%AE%B0%2F%E8%AF%B4%E6%98%8E.md"
        );
    }

    #[test]
    fn file_path_encodes_rel_like_the_dir_list() {
        use super::workspace_file_path;
        assert_eq!(
            workspace_file_path("src/lib.rs"),
            "/workspace/file?path=src%2Flib.rs"
        );
        // 相对路径整体编码；`..` 原样交给 serve 判，客户端不折叠
        assert_eq!(
            workspace_file_path("  ./a/../b.txt  "),
            "/workspace/file?path=.%2Fa%2F..%2Fb.txt"
        );
    }

    #[test]
    fn file_error_text_ignores_blank() {
        let blank = WorkspaceFile {
            error: Some("  ".to_string()),
            ..WorkspaceFile::default()
        };
        assert!(blank.error_text().is_none());
        let real = WorkspaceFile {
            error: Some("binary".to_string()),
            ..WorkspaceFile::default()
        };
        assert_eq!(real.error_text(), Some("binary"));
    }

    #[test]
    fn file_body_matches_the_frontend_shape() {
        // 与 frontend `WorkspaceFileReadData` 同一形状：只有 `content` + `error`，没有路径回显
        let ok: WorkspaceFile = serde_json::from_value(json!({
            "content": "fn main() {}\n",
            "error": null
        }))
        .expect("正常响应");
        assert_eq!(ok.content.as_deref(), Some("fn main() {}\n"));
        assert!(ok.error_text().is_none());

        // 二进制 / 超限：serve 只给 error，缺 content 也不能让整个反序列化失败
        let bad: WorkspaceFile = serde_json::from_value(json!({
            "content": null,
            "error": "二进制文件不支持预览"
        }))
        .expect("错误响应同样要能解析");
        assert_eq!(bad.error_text(), Some("二进制文件不支持预览"));
        assert!(bad.content.is_none());
    }

    /// 假 `POST /workspace` 端点：按 `script` 逐条作答，并把收到的每个请求体按顺序回传
    /// （断言「发了几次、发了什么」）。每条请求一条连接（响应带 `Connection: close`）。
    fn fake_workspace_endpoint(script: Vec<(u16, &'static str)>) -> (u16, mpsc::Receiver<String>) {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (status, body) in script {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                // 逐字节读到头部结束：只为了拿 Content-Length 那点字节。
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if stream.read(&mut byte).unwrap_or(0) == 0 {
                        break;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let len = head
                    .lines()
                    .find_map(|l| {
                        let (name, value) = l.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                let mut got = vec![0u8; len];
                if len > 0 {
                    let _ = stream.read_exact(&mut got);
                }
                let _ = tx.send(String::from_utf8_lossy(&got).into_owned());
                let reason = if status == 200 { "OK" } else { "Conflict" };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        (port, rx)
    }

    fn client_at(port: u16) -> ServeClient {
        ServeClient::new(crate::serve::ConnectionConfig::new(
            format!("http://127.0.0.1:{port}"),
            "",
        ))
        .expect("client")
    }

    fn test_rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt")
    }

    /// 一实例一工作区：409 之后自动走「复位（空路径）→ 再设」，共三次请求。
    #[test]
    fn auto_reset_switches_through_a_409_in_three_requests() {
        let (port, bodies) = fake_workspace_endpoint(vec![
            (
                409,
                r#"{"ok":false,"code":"WORKSPACE_ALREADY_SET","error":"已绑定 /a；换工作区请先复位"}"#,
            ),
            (200, r#"{"ok":true,"path":""}"#),
            (200, r#"{"ok":true,"path":"/b"}"#),
        ]);
        let client = client_at(port);
        let out = test_rt()
            .block_on(set_workspace_auto_reset(&client, "/b"))
            .expect("应切换成功");
        assert_eq!(
            out,
            WorkspaceSwitch {
                path: "/b".into(),
                reset: true
            }
        );
        let sent: Vec<String> = bodies.try_iter().collect();
        assert_eq!(sent.len(), 3, "应为「设 → 复位 → 再设」三次请求：{sent:?}");
        assert_eq!(
            sent[1], r#"{"path":""}"#,
            "第二步必须是空路径复位：{sent:?}"
        );
        assert!(
            sent[0].contains("/b") && sent[2].contains("/b"),
            "两头的载荷都是目标路径：{sent:?}"
        );
    }

    /// 复位成功、新设失败：错误要说清「复位已生效」（根已变，调用方据此仍要重置树）。
    #[test]
    fn auto_reset_failure_reports_that_the_reset_happened() {
        let (port, _bodies) = fake_workspace_endpoint(vec![
            (
                409,
                r#"{"ok":false,"code":"WORKSPACE_ALREADY_SET","error":"已绑定 /a"}"#,
            ),
            (200, r#"{"ok":true,"path":""}"#),
            (200, r#"{"ok":false,"error":"工作区路径无效或不存在"}"#),
        ]);
        let client = client_at(port);
        let err = test_rt()
            .block_on(set_workspace_auto_reset(&client, "/nope"))
            .expect_err("新路径没落地");
        assert!(err.reset, "复位已生效，错误必须标出来");
        assert!(err.cause.message.contains("工作区路径无效或不存在"));
    }

    /// 实例没绑在别处时不凑两步：一次请求，`reset` 为假。
    #[test]
    fn a_plain_switch_stays_one_request() {
        let (port, bodies) = fake_workspace_endpoint(vec![(200, r#"{"ok":true,"path":"/b"}"#)]);
        let client = client_at(port);
        let out = test_rt()
            .block_on(set_workspace_auto_reset(&client, "/b"))
            .expect("ok");
        assert!(!out.reset);
        assert_eq!(out.path, "/b");
        assert_eq!(bodies.try_iter().count(), 1, "不该无谓地多发一次复位");
    }
}
