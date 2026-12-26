//! 带 HTTP status 的请求错误值（#746）。
//!
//! 从前 `http_error_status_code` 从回显文案里 `(` … `)` 反解 status —— 文案是给人看的
//! （i18n 组装、detail 自己还可能带括号），反解只是「status 被丢掉了」的后遗症。
//! [`ApiHttpError`] 把 status 留在值里，`/workspace/dir` / `/workspace/file` 那条
//! 「404/405 换条路 → 422 不认 `create_directory` → `.gitkeep`」的回退链直接读字段。
//!
//! 到 UI 边界的公开签名仍是 `Result<_, String>`：`From<ApiHttpError> for String` 取
//! `message`，故文案与改造前逐字符相同。

use crate::i18n::{ApiErrAuthContext, Locale};

use super::http::http_error_detail_from_body;

/// 一次 JSON 请求失败：`status` 是 serve 的回应码（非 2xx 响应才有；`None` = 传输层失败 /
/// JSON 解析失败 / 200 带业务 `error` 字段），`message` 是给用户看的文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ApiHttpError {
    pub(crate) status: Option<u16>,
    pub(crate) message: String,
}

impl ApiHttpError {
    /// 非 2xx 响应：文案与 `i18n::api_err_http_status` 同源（i18n 文案 + detail 提取）。
    ///
    /// `auth` 是 401 文案的**连接上下文**（这条 lane 打哪台 serve、有没有存过密钥）：
    /// 只有 `do_fetch_json` 手上有那条 lane 的作用域，其它状态码不看它。
    pub(crate) fn from_status(
        status: u16,
        body: &str,
        loc: Locale,
        auth: Option<&ApiErrAuthContext>,
    ) -> Self {
        Self {
            status: Some(status),
            message: crate::i18n::api_err_http_status_with_auth(
                loc,
                status,
                http_error_detail_from_body(body).as_str(),
                auth,
            ),
        }
    }

    /// 没有 status 的错误（传输层 / 解析 / 业务 `error` 字段）。
    pub(crate) fn message_only(message: String) -> Self {
        Self {
            status: None,
            message,
        }
    }

    /// 旧后端没有这条路由 / 不接受这个方法 → 调用方可以换条路再试（`/workspace/dir` 的回退链）。
    pub(crate) fn route_unavailable(&self) -> bool {
        matches!(self.status, Some(404 | 405))
    }

    /// 旧后端不认识 `POST /workspace/file` 的 `create_directory` 字段 → 走 `.gitkeep`。
    ///
    /// 字段名只能读文案：422 的 detail 是 serve 的自由文本，契约里没有可判的 code。
    pub(crate) fn create_directory_unsupported(&self) -> bool {
        self.status == Some(422) && self.message.contains("create_directory")
    }
}

impl From<ApiHttpError> for String {
    fn from(e: ApiHttpError) -> String {
        e.message
    }
}

/// `?` 在返回 `Result<_, ApiHttpError>` 的函数里接住一个 `Result<_, String>`（无 status）。
impl From<String> for ApiHttpError {
    fn from(message: String) -> Self {
        Self::message_only(message)
    }
}

/// 到 UI 边界：丢弃 status、只留文案（走 `From<ApiHttpError> for String`）。
///
/// 尾部表达式没法用 `?` 接（外层没有 `Result<_, String>` 可落）时用它：
/// `ui(fetch_json(...).await)`。
pub(crate) fn ui<T>(r: Result<T, ApiHttpError>) -> Result<T, String> {
    r.map_err(String::from)
}

#[cfg(test)]
mod tests {
    use super::ApiHttpError;
    use crate::i18n::Locale;

    /// 不带连接上下文的构造（这些用例关心的不是 401 文案）。
    fn from_status(status: u16, body: &str, loc: Locale) -> ApiHttpError {
        ApiHttpError::from_status(status, body, loc, None)
    }

    /// status 读的是字段，不是文案：500 的响应不会因为文案里有括号数字被当成别的状态。
    ///
    /// 旧实现 `err.find('(')` 取文案里第一个括号做 parse。`api_err_http_status` 的文案恰好
    /// 把状态码放在最前，所以真正会错的是**业务 `error` 串**（200 带 `error`，没有状态码前缀）
    /// 里自带的括号数字 —— 见下一条用例的 `目录已存在 (405)`。
    #[test]
    fn status_comes_from_the_field_not_the_text() {
        let e = from_status(500, r#"{"error":"see (404) in the log"}"#, Locale::ZhHans);

        assert_eq!(e.status, Some(500));
        assert!(!e.route_unavailable());
        assert!(e.message.contains("请求失败 (500)"));
    }

    #[test]
    fn route_unavailable_is_only_404_or_405() {
        for s in [404, 405] {
            assert!(
                from_status(s, "", Locale::ZhHans).route_unavailable(),
                "{s}"
            );
        }
        for s in [200, 400, 500] {
            assert!(
                !from_status(s, "", Locale::ZhHans).route_unavailable(),
                "{s}"
            );
        }
        // 业务 `error` 串（200 带 `error`，没有状态码前缀）里自带括号数字：
        // 旧反解 `find('(')` 会 parse 出 405 → 静默换路（`create_directory` / `.gitkeep`），
        // 真错误被掩掉。现在 status 是 `None`，只当普通错误抛给用户。
        assert!(!ApiHttpError::message_only("目录已存在 (405)".into()).route_unavailable());
    }

    #[test]
    fn create_directory_unsupported_needs_422_and_the_field_name() {
        let body = r#"{"error":"extra not permitted: create_directory"}"#;

        assert!(from_status(422, body, Locale::ZhHans).create_directory_unsupported());
        // 422 但文案没提字段 → 是真错误，不该被当成「旧后端不认这个字段」静默回退
        assert!(
            !from_status(422, r#"{"error":"bad path"}"#, Locale::ZhHans)
                .create_directory_unsupported()
        );
        // 文案提了字段但状态码不是 422 → 不是那条判断
        assert!(!from_status(500, body, Locale::ZhHans).create_directory_unsupported());
    }

    #[test]
    fn into_string_yields_the_rendered_message() {
        let e = from_status(404, "", Locale::En);
        let message = e.message.clone();

        assert_eq!(String::from(e), message);
    }

    /// 连接上下文要一路走到文案里（`send_json` → `do_fetch_json` → `from_status`）：
    /// 少了这一跳，401 就退回那句不提 serve、也不分「没配过 / 不匹配」的泛泛引导。
    #[test]
    fn auth_context_reaches_the_401_message() {
        use crate::i18n::ApiErrAuthContext;

        let ctx = ApiErrAuthContext {
            api_base: "http://127.0.0.1:8081".to_string(),
            bearer_set: false,
        };
        let body = r#"{"code":"UNAUTHORIZED","message":"缺少或无效的 Web API 凭证"}"#;
        let with_ctx = ApiHttpError::from_status(401, body, Locale::ZhHans, Some(&ctx));

        assert_eq!(with_ctx.status, Some(401));
        assert!(with_ctx.message.contains("http://127.0.0.1:8081"));
        assert_ne!(
            with_ctx.message,
            from_status(401, "", Locale::ZhHans).message
        );
        // 非 401 不受上下文影响（否则 404/405 的说明会被换掉）。
        assert_eq!(
            ApiHttpError::from_status(404, "", Locale::ZhHans, Some(&ctx)).message,
            from_status(404, "", Locale::ZhHans).message
        );
    }
}
