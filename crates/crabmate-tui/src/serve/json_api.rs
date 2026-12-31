//! 通用 JSON GET/POST（Bearer 与 health/approval 同源鉴权）。

use reqwest::header::{CONTENT_TYPE, ETAG, HeaderValue, IF_MATCH};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::serve::client::{REQUEST_TIMEOUT, ServeClient};
use crate::serve::error::TermError;

impl ServeClient {
    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, TermError> {
        let url = self.url(path)?;
        let resp = self
            .http()
            .get(&url)
            .headers(self.auth_headers()?)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        let text = self.read_success_text(resp).await?;
        serde_json::from_str(&text)
            .map_err(|e| TermError::Message(format!("decode JSON from {path}: {e}")))
    }

    /// `GET`，但把 **404 当成「该端点不存在」**（`Ok(None)`）而不是错误。
    ///
    /// 只用于能力探测型端点：老 serve 没有 `/permission`，那个 404 是它唯一的信号；
    /// 当成错误渲染，界面上就变成"有权限等级但读取失败"，与真相相反。
    pub async fn get_json_optional<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<Option<T>, TermError> {
        let url = self.url(path)?;
        let resp = self
            .http()
            .get(&url)
            .headers(self.auth_headers()?)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let text = self.read_success_text(resp).await?;
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| TermError::Message(format!("decode JSON from {path}: {e}")))
    }

    pub async fn post_json(&self, path: &str, body: &Value) -> Result<Value, TermError> {
        let url = self.url(path)?;
        let mut headers = self.auth_headers()?;
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let resp = self
            .http()
            .post(&url)
            .headers(headers)
            .json(body)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        self.ensure_ok(status, &text)?;
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text)
            .map_err(|e| TermError::Message(format!("decode JSON from {path}: {e}")))
    }

    /// `POST`，但**不**把非 2xx 压成 `TermError`：回 `(status, body 文本)`。
    ///
    /// 与 [`Self::put_json_conditional`] 同一个理由：`ensure_ok` 会把
    /// `409 {"ok":false,"code":"WORKSPACE_ALREADY_SET",…}` 压成一句
    /// `TermError::Message`（`WORKSPACE_ALREADY_SET: …`），**状态码与 `code` 一起没了** ——
    /// 而「一实例一工作区」的判定（`classify_workspace_set_failure`）与随之而来的自动复位
    /// 正是靠这两个值，不是靠文案。判定交给调用方（`serve::workspace`）。
    pub async fn post_json_keep_status(
        &self,
        path: &str,
        body: &Value,
    ) -> Result<(u16, String), TermError> {
        let url = self.url(path)?;
        let mut headers = self.auth_headers()?;
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let resp = self
            .http()
            .post(&url)
            .headers(headers)
            .json(body)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        Ok((status, text))
    }

    /// `PUT` 无内容响应端点（如 `/user-data/*` 全量保存）：2xx 即成功，不解析 body。
    pub async fn put_json_no_content(&self, path: &str, body: &Value) -> Result<(), TermError> {
        let url = self.url(path)?;
        let mut headers = self.auth_headers()?;
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let resp = self
            .http()
            .put(&url)
            .headers(headers)
            .json(body)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        self.ensure_ok(status, &text)
    }

    /// **条件** `PUT`（`#851` 乐观锁）：可带 `If-Match: "<revision>"`，且**不**把非 2xx
    /// 当错误抛出 —— 回 `(status, ETag 头, body 文本)`。
    ///
    /// 为什么不像 [`Self::put_json_no_content`] 那样 `ensure_ok`：那会把 409 压成一个
    /// `TermError::Message` 文本，`USER_DATA_CONFLICT` 那个 code 与「写后 revision」的
    /// `ETag` 就都拿不到了 —— 而「冲突要重读重试」正是靠这两个值判定的。判定交给
    /// `crabmate_client_api::user_data_write::classify_user_data_write`。
    ///
    /// `if_match: None` = 不带该头 = 无条件写（老 serve 与本仓旧行为一致）。
    pub async fn put_json_conditional(
        &self,
        path: &str,
        body: &Value,
        if_match: Option<u64>,
    ) -> Result<(u16, Option<String>, String), TermError> {
        let url = self.url(path)?;
        let mut headers = self.auth_headers()?;
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if let Some(revision) = if_match {
            // 只发单个强 ETag：Server 对弱 ETag / 列表回 400 `INVALID_IF_MATCH`
            // （那份 400 还会把「版本必须相等」这层保护变成一次失败写）。
            let value = HeaderValue::from_str(&format!("\"{revision}\""))
                .map_err(|e| TermError::Message(format!("If-Match 头非法：{e}")))?;
            headers.insert(IF_MATCH, value);
        }
        let resp = self
            .http()
            .put(&url)
            .headers(headers)
            .json(body)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        let status = resp.status().as_u16();
        // 先取头再 `text()`：后者消费掉 `resp`。
        let etag = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let text = resp.text().await.unwrap_or_default();
        Ok((status, etag, text))
    }

    /// `DELETE` 无内容响应端点（如 `/conversation/{id}` 幂等 204）：2xx 即成功，不解析 body。
    pub async fn delete_no_content(&self, path: &str) -> Result<(), TermError> {
        let url = self.url(path)?;
        let resp = self
            .http()
            .delete(&url)
            .headers(self.auth_headers()?)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        self.ensure_ok(status, &text)
    }

    async fn read_success_text(&self, resp: reqwest::Response) -> Result<String, TermError> {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        self.ensure_ok(status, &text)?;
        Ok(text)
    }

    /// 2xx 视为成功；否则按响应体组装错误（见 [`ServeClient::error_for`]：401 且本连接
    /// 没有 Bearer 时会补一句成因）。
    fn ensure_ok(&self, status: reqwest::StatusCode, text: &str) -> Result<(), TermError> {
        if status.is_success() {
            return Ok(());
        }
        Err(self.error_for(status.as_u16(), text))
    }
}
