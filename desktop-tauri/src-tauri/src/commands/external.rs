//! 外链：把 http / https / mailto / tel 交给系统浏览器（或邮件客户端）。

use crabmate_client_api::external_link::external_link_scheme_allowed;
use tauri_plugin_opener::OpenerExt;
use url::Url;

/// 打开外部链接。
///
/// 白名单在 `crabmate_client_api::external_link` —— 与 Web UI 的点击拦截共用一份，
/// 免得两端各写一份清单漂移成「一边放行、一边拦住」。
///
/// 这条命令仍**必须**独立再判一次：它绕过了 `opener:default` 那条 ACL（那条约束的是
/// WebView 直接调插件 API），而 `open_external_url` 是本 crate 自己的命令去调 `opener()`。
#[tauri::command]
pub(crate) fn open_external_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let parsed = Url::parse(&url).map_err(|e| format!("invalid url: {e}"))?;
    // 用 `Url::parse` 规范化之后的串判：`HTTP://x` 与 `http://x` 是同一个 scheme。
    if !external_link_scheme_allowed(parsed.as_str()) {
        return Err(format!(
            "unsupported link scheme: {} (only http / https / mailto / tel)",
            parsed.scheme()
        ));
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}
