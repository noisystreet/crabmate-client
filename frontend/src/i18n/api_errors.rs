use super::Locale;

// --- API / 存储错误（设置、分支、审批等回显）---

pub fn api_err_workspace_set_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "设置失败",
        Locale::En => "Workspace update failed",
    }
}

pub fn api_err_request_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "请求失败",
        Locale::En => "Request failed",
    }
}

fn api_err_http_401_guide(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "请在设置 →「Web API 共享密钥」填入与 CM_WEB_API_BEARER_TOKEN 相同的值（不是模型 API_KEY）"
        }
        Locale::En => {
            "Open Settings → “Web API shared secret” and enter the same value as CM_WEB_API_BEARER_TOKEN (not the LLM API_KEY)"
        }
    }
}

/// HTTP 非 2xx 时的回显：`detail` 为空且为 404 时提示重启 `serve`；401 引导 Web Bearer。
pub fn api_err_http_status(l: Locale, status: u16, detail: &str) -> String {
    let base = api_err_request_failed(l);
    let detail = detail.trim();
    if status == 401 {
        let guide = api_err_http_401_guide(l);
        if detail.is_empty() {
            return format!("{base} (401): {guide}");
        }
        return format!("{base} (401): {detail} — {guide}");
    }
    if detail.is_empty() {
        if status == 404 {
            return match l {
                Locale::ZhHans => {
                    format!("{base} (404)：接口不存在，请重新编译并重启 crabmate serve 后刷新页面")
                }
                Locale::En => {
                    format!(
                        "{base} (404): API route not found; rebuild and restart crabmate serve, then reload"
                    )
                }
            };
        }
        if status == 405 {
            return match l {
                Locale::ZhHans => {
                    format!(
                        "{base} (405)：HTTP 方法不被允许，请重新编译并重启 crabmate serve 后刷新页面"
                    )
                }
                Locale::En => {
                    format!(
                        "{base} (405): method not allowed; rebuild and restart crabmate serve, then reload"
                    )
                }
            };
        }
        return format!("{base} ({status})");
    }
    format!("{base} ({status}): {detail}")
}

pub fn api_err_no_response_body(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "无响应体",
        Locale::En => "Empty response body",
    }
}

/// `GET /conversation/messages` 失败：本地缓存可能仍显示，须让用户知道未与服务端对齐。
pub fn api_err_conversation_messages_fetch_failed(l: Locale, detail: &str) -> String {
    let detail = detail.trim();
    match l {
        Locale::ZhHans => {
            if detail.is_empty() {
                "拉取会话消息失败，仍显示本地缓存".to_string()
            } else {
                format!("拉取会话消息失败，仍显示本地缓存：{detail}")
            }
        }
        Locale::En => {
            if detail.is_empty() {
                "Failed to fetch conversation messages; still showing local cache".to_string()
            } else {
                format!(
                    "Failed to fetch conversation messages; still showing local cache: {detail}"
                )
            }
        }
    }
}

/// 服务端 `messages` 非空但客户端解析为 0 条：保留本地时间线并提示 ParseFailed。
pub fn api_err_conversation_messages_parse_failed(
    l: Locale,
    raw_count: usize,
    revision: u64,
    conversation_id: &str,
    sample_roles: &[String],
) -> String {
    let roles = if sample_roles.is_empty() {
        match l {
            Locale::ZhHans => "无".to_string(),
            Locale::En => "none".to_string(),
        }
    } else {
        sample_roles.join(", ")
    };
    let cid = conversation_id.trim();
    match l {
        Locale::ZhHans => {
            if cid.is_empty() {
                format!(
                    "会话消息解析失败（服务端 {raw_count} 条，客户端 0 条），仍显示本地缓存；revision={revision}；样本角色={roles}"
                )
            } else {
                format!(
                    "会话消息解析失败（服务端 {raw_count} 条，客户端 0 条），仍显示本地缓存；revision={revision}；conversation_id={cid}；样本角色={roles}"
                )
            }
        }
        Locale::En => {
            if cid.is_empty() {
                format!(
                    "Conversation message parse failed ({raw_count} server rows, 0 client rows); still showing local cache; revision={revision}; sample roles={roles}"
                )
            } else {
                format!(
                    "Conversation message parse failed ({raw_count} server rows, 0 client rows); still showing local cache; revision={revision}; conversation_id={cid}; sample roles={roles}"
                )
            }
        }
    }
}

/// 服务端无此会话（过期 / mock SSE 假 id 等）。自动水合应软忽略并保留本地缓存，勿钉死状态栏。
#[must_use]
pub fn conversation_messages_err_is_not_found(detail: &str) -> bool {
    detail.contains("CONVERSATION_NOT_FOUND")
}

pub fn api_err_branch_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "分支请求未成功",
        Locale::En => "Branch request did not succeed",
    }
}

/// 服务端已按分支截断，但本地镜像没跟上 —— 下一次水合会把服务端已丢弃的尾条带回本地。
#[must_use]
pub fn api_err_branch_local_mirror_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "服务端已切换分支，但本地会话未能同步；请刷新页面重新加载会话",
        Locale::En => {
            "The server switched the branch, but the local session did not sync; reload the page"
        }
    }
}

/// 本地侧找不到目标会话或消息（并发切换 / 列表已变）：请求都没发出，用户只会看到「点了没反应」。
#[must_use]
pub fn api_err_local_target_missing(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "会话或消息已变化，未能完成操作；请重试",
        Locale::En => {
            "The session or message has changed, so the action did not complete; try again"
        }
    }
}

pub fn api_err_approval_failed(l: Locale, status: u16) -> String {
    match l {
        Locale::ZhHans => format!("审批请求失败 {status}"),
        Locale::En => format!("Approval request failed ({status})"),
    }
}

// --- 流式 / SSE 错误 ---

pub fn api_err_stream_gone(l: Locale) -> String {
    match l {
        Locale::ZhHans => "流式任务已结束或不在服务端内存中，无法重连".to_string(),
        Locale::En => {
            "Stream job has ended or is no longer in server memory; cannot resume".to_string()
        }
    }
}

/// 流结束得毫无征兆：既没读到终态帧，也没有可续流的 job id（#780）。
///
/// 这句话的前提是「**我们这边**没等到终态帧」——不是「回合跑完了」。
pub fn api_err_stream_unterminated(l: Locale) -> String {
    match l {
        Locale::ZhHans => "流已中断：没有收到结束帧（无法续流）".to_string(),
        Locale::En => "Stream interrupted before an end frame arrived (cannot resume)".to_string(),
    }
}

/// 判断是否为「续流的 job 已不在服务端内存」（`410 STREAM_JOB_GONE`）。
///
/// 这种情形下服务端那一轮已跑完并落盘（或 serve 重启过），消费方应以**服务端会话**
/// 为真相去 hydrate，而不是当成一次失败（#780）。
///
/// 用**前缀**匹配而不是整句相等：错误文案后面可能被追加诊断尾巴
/// （`[request_id=…] [conv=…] [at=…]`），整句相等会在那一刻静默失效（410 又变成弹「对话失败」）。
pub fn is_stream_gone_error(e: &str) -> bool {
    let t = e.trim();
    t.starts_with("流式任务已结束或不在服务端内存中，无法重连")
        || t.to_ascii_lowercase()
            .starts_with("stream job has ended or is no longer in server memory; cannot resume")
}

pub fn api_err_stream_reader(l: Locale) -> String {
    match l {
        Locale::ZhHans => "流读取器初始化失败".to_string(),
        Locale::En => "Failed to initialize stream reader".to_string(),
    }
}

pub fn api_err_stream_stopped(l: Locale) -> String {
    match l {
        Locale::ZhHans => "流已停止".to_string(),
        Locale::En => "Stream stopped".to_string(),
    }
}

/// 判断是否为「流已停止」哨兵错误（解析器在 `RUN_ERROR` 等事件后中断流的错误）。
///
/// 该错误由 [`api_err_stream_stopped`] 按语言本地化（"流已停止" / "Stream stopped"），
/// 消费方据此静默收尾、避免按普通错误二次触发 `on_error` 覆盖已写好的错误文案。
/// 历史上消费方与硬编码小写英文 `"stream stopped"` 比较，任何语言下都不匹配
/// （英文为 `"Stream stopped"`），导致二次触发 `on_error`；此处按大小写不敏感收敛。
pub fn is_stream_stopped_error(e: &str) -> bool {
    let t = e.trim();
    t == "流已停止" || t.eq_ignore_ascii_case("stream stopped")
}

pub fn api_err_stream_read(e: &wasm_bindgen::JsValue) -> String {
    format!("read await: {:?}", e)
}

// --- HTTP 通用错误 ---

pub fn api_err_no_window(l: Locale) -> String {
    match l {
        Locale::ZhHans => "window 对象不可用".to_string(),
        Locale::En => "window object unavailable".to_string(),
    }
}

// --- fetch 传输错误（`format_fetch_transport_error`）---

pub fn api_err_transport_fetch_failed(l: Locale, detail: &str) -> String {
    match l {
        Locale::ZhHans => format!("fetch 失败: {detail}"),
        Locale::En => format!("fetch failed: {detail}"),
    }
}

/// 无 API 基址（同 Origin 相对路径）时附加的指引。
pub fn api_err_transport_no_base_hint(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "。当前无 API 基址（相对路径会打到 tauri.localhost）。请从连接页重新连接，确认 hash 含 cm_api_base。"
        }
        Locale::En => {
            ". No API base is set (relative paths resolve to tauri.localhost). Reconnect from the connect page and confirm the hash includes cm_api_base."
        }
    }
}

/// 常见「不可达 / CORS」错误串时的附加指引。
pub fn api_err_transport_unreachable_hint(l: Locale, base: &str) -> String {
    match l {
        Locale::ZhHans => format!(
            "。请确认 serve 可达（基址 {base}），且 CORS 放行 Linux WebView Origin `tauri://localhost`（及 `http://tauri.localhost`）；当前 Server 默认已含二者——若你显式清空了 CM_WEB_CORS_ALLOWED_ORIGINS 请 unset；勿用 0.0.0.0 作连接地址。"
        ),
        Locale::En => format!(
            ". Please confirm serve is reachable (base {base}) and CORS allows the Linux WebView origin `tauri://localhost` (and `http://tauri.localhost`); the Server includes both by default — if you explicitly cleared CM_WEB_CORS_ALLOWED_ORIGINS, unset it; do not use 0.0.0.0 as the connect address."
        ),
    }
}

pub fn api_err_response_type(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "响应类型错误",
        Locale::En => "Unexpected response type",
    }
}

pub fn api_err_body_type(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "响应体类型错误",
        Locale::En => "Unexpected body type",
    }
}

// --- API 层本地化（原先硬编码中文，英文界面下外显中文）---

pub fn api_err_json_empty(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "JSON 为空",
        Locale::En => "JSON is empty",
    }
}

pub fn api_err_json_parse_failed(l: Locale, detail: &str) -> String {
    match l {
        Locale::ZhHans => format!("JSON 解析失败: {detail}"),
        Locale::En => format!("JSON parse failed: {detail}"),
    }
}

pub fn api_err_dir_name_empty(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "目录名不能为空",
        Locale::En => "Directory name cannot be empty",
    }
}

pub fn api_err_stream_cancel_rejected(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "流式取消被拒绝",
        Locale::En => "stream cancel rejected",
    }
}

pub fn api_err_config_reload_ok(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "配置已热重载",
        Locale::En => "Configuration hot-reloaded",
    }
}

pub fn api_err_config_reload_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "配置热重载失败",
        Locale::En => "Configuration hot-reload failed",
    }
}

/// 分支请求时服务端不认识该 conversation_id（HTTP 404）。
pub fn api_err_branch_not_found(l: Locale) -> String {
    match l {
        Locale::ZhHans => "会话不存在或已过期".to_string(),
        Locale::En => "Conversation not found or expired".to_string(),
    }
}

/// 分支请求时 conversation revision 冲突（HTTP 409）。
pub fn api_err_branch_conflict(l: Locale) -> String {
    match l {
        Locale::ZhHans => "会话 revision 冲突".to_string(),
        Locale::En => "Conversation revision conflict".to_string(),
    }
}

// --- 本机安全存储（钥匙串 / Android Keystore）---

pub fn api_err_secure_store_unavailable(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "无本机安全存储后端",
        Locale::En => "No local secure-storage backend",
    }
}

pub fn api_err_keystore_write_llm_key_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "Android Keystore 写入模型密钥失败",
        Locale::En => "Failed to write the model API key to the Android Keystore",
    }
}

pub fn api_err_keystore_write_bearer_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "Android Keystore 写入 Web API Bearer 失败",
        Locale::En => "Failed to write the Web API Bearer to the Android Keystore",
    }
}

pub fn api_err_keychain_write_failed(l: Locale, detail: &str) -> String {
    match l {
        Locale::ZhHans => format!("系统钥匙串写入失败: {detail}"),
        Locale::En => format!("Failed to write to the system keychain: {detail}"),
    }
}

pub fn api_err_github_token_store_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "GitHub token 未能写入本机安全存储",
        Locale::En => "Failed to write the GitHub token to local secure storage",
    }
}

pub fn api_err_github_token_readback_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "GitHub token 写入后读回校验失败",
        Locale::En => "GitHub token read-back verification failed after write",
    }
}

pub fn api_err_github_refresh_token_store_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "GitHub refresh token 未能写入本机安全存储",
        Locale::En => "Failed to write the GitHub refresh token to local secure storage",
    }
}

pub fn api_err_github_refresh_token_readback_failed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "GitHub refresh token 写入后读回校验失败",
        Locale::En => "GitHub refresh token read-back verification failed after write",
    }
}

/// 设备流回调里壳端未拿到 `access_token`（Server 未按约定下发）。
pub fn api_err_github_access_token_missing(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "壳端未收到 access_token（请确认 X-CrabMate-GitHub-Token-Delivery）",
        Locale::En => {
            "The shell did not receive access_token (check X-CrabMate-GitHub-Token-Delivery)"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 哨兵识别须与 [`api_err_stream_stopped`] 的两种语言一致，否则中文环境下
    /// 消费方按普通错误二次触发 `on_error`，覆盖已写好的错误文案。
    #[test]
    fn stream_stopped_sentinel_matches_both_locales() {
        assert!(is_stream_stopped_error(&api_err_stream_stopped(
            Locale::ZhHans
        )));
        assert!(is_stream_stopped_error(&api_err_stream_stopped(Locale::En)));
        assert!(!is_stream_stopped_error("other error"));
        assert!(!is_stream_stopped_error(""));
    }

    /// 「续流的 job 已经不在服务端内存」这个哨兵必须认得出两种语言（#780）——
    /// 认不出就会被当成普通失败弹「对话失败」，而它其实该去 hydrate 服务端会话。
    #[test]
    fn stream_gone_sentinel_matches_both_locales() {
        assert!(is_stream_gone_error(&api_err_stream_gone(Locale::ZhHans)));
        assert!(is_stream_gone_error(&api_err_stream_gone(Locale::En)));
        assert!(!is_stream_gone_error(&api_err_stream_stopped(
            Locale::ZhHans
        )));
        assert!(!is_stream_gone_error(""));
        // 带诊断尾巴也认得出（前缀匹配）：整句相等会在那一刻静默失效，410 退回弹「对话失败」。
        assert!(is_stream_gone_error(&format!(
            "{} [conv=c1] [at=2026-12-20T02:00:00Z]",
            api_err_stream_gone(Locale::ZhHans)
        )));
        assert!(is_stream_gone_error(&format!(
            "{} [request_id=cm-1]",
            api_err_stream_gone(Locale::En)
        )));
    }

    /// 两种语言都要有文案，且不能与 `stream_gone` 认成同一个（否则 410 会被当普通错误）。
    #[test]
    fn stream_unterminated_has_its_own_text() {
        for l in [Locale::ZhHans, Locale::En] {
            assert!(!api_err_stream_unterminated(l).is_empty());
            assert!(!is_stream_gone_error(&api_err_stream_unterminated(l)));
            assert!(!is_stream_stopped_error(&api_err_stream_unterminated(l)));
        }
    }
}
