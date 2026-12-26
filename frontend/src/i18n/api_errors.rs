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

/// `/user-data/prefs` 的冲突重试用尽（`#851`）：别的窗口一直在写，这次没救回来。
///
/// 措辞要给「能做什么」（稍后重试），不要只说「冲突」—— 用户看见的是设置面板里的
/// 保存失败提示，得知道**设置没有存进去**。
pub fn api_err_prefs_conflict_exhausted(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "偏好被其他窗口反复改写（冲突重试已用尽），请稍后重试",
        Locale::En => {
            "Preferences keep being changed by another window (conflict retries exhausted); retry later"
        }
    }
}

/// 401 文案的**连接上下文**：这条连接打的是哪台 serve、它的凭据槽里有没有值。
///
/// 多连接（单窗口多 lane / 多窗口）时「去设置里填密钥」不够用：用户不知道该在**哪条**
/// 连接上填，也分不清「没配过」和「配了但两边不是同一个值」—— 这两个字段正是那两件事
/// 的判据。取值由拿得到那条 lane 作用域的调用点负责（`api/http_scoped.rs::send_json`）；
/// 本模块保持纯函数：不读 `ACTIVE`、不碰 IO。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiErrAuthContext {
    /// 这条连接的基址（已规范化）；空串 = 与页面同 Origin，文案里就不点名。
    pub api_base: String,
    /// 这条连接的凭据槽里是否已有非空 Bearer。
    pub bearer_set: bool,
}

/// `（http://127.0.0.1:8081）` / ` (http://127.0.0.1:8081)`；基址为空时不给括号。
fn api_err_401_target(l: Locale, base: &str) -> String {
    let t = base.trim();
    if t.is_empty() {
        return String::new();
    }
    match l {
        Locale::ZhHans => format!("（{t}）"),
        Locale::En => format!(" ({t})"),
    }
}

/// 设置入口的**单一来源**：路径里的两级标题直接取设置页自己的 i18n 标签
/// （`settings_section_connection_title` / `settings_block_web_api_bearer`）。
///
/// 手写一份「设置 →「连接」→「Web API 共享密钥」」等于把菜单名复制进错误文案：设置页改了
/// 分区名或块名，这里就变成一条指不到任何东西的引导，而没人会想起来 grep 它。
pub fn web_api_bearer_settings_path(l: Locale) -> String {
    let section = super::settings_section_connection_title(l);
    let block = super::settings_block_web_api_bearer(l);
    match l {
        Locale::ZhHans => format!("设置 →「{section}」→「{block}」"),
        Locale::En => format!("Settings → “{section}” → “{block}”"),
    }
}

/// 401 且**这条连接还没存过密钥**：点名是哪台 serve，以及在哪条连接上填什么。
fn api_err_http_401_guide_missing(l: Locale, base: &str) -> String {
    let target = api_err_401_target(l, base);
    let path = web_api_bearer_settings_path(l);
    match l {
        Locale::ZhHans => format!(
            "本连接的 serve{target}要求 Web API 共享密钥，而这条连接还没保存：在这条连接上打开 {path}，填入该 serve 的 CM_WEB_API_BEARER_TOKEN（或它系统钥匙串里的 web_api_bearer，`crabmate web-bearer status` 可查）——不是模型 API_KEY；多条连接各存一份，保存后本页自动重试"
        ),
        Locale::En => format!(
            "the serve of this connection{target} requires the Web API shared secret and this connection has none saved: open {path} on this connection and enter that serve's CM_WEB_API_BEARER_TOKEN (or its keyring web_api_bearer — `crabmate web-bearer status` says whether it is set) — not the LLM API_KEY. Each connection keeps its own copy; saving retries automatically."
        ),
    }
}

/// 401 且**这条连接存过密钥**：两边不是同一个值（serve 侧换过密钥，或填的是另一台的）。
fn api_err_http_401_guide_rejected(l: Locale, base: &str) -> String {
    let target = api_err_401_target(l, base);
    let path = web_api_bearer_settings_path(l);
    match l {
        Locale::ZhHans => format!(
            "这条连接保存的 Web API 共享密钥被它的 serve{target}拒绝：它与该 serve 当前生效的 CM_WEB_API_BEARER_TOKEN（config 的 web_api_bearer_token / 系统钥匙串 web_api_bearer）不是同一个值。核对后在这条连接上打开 {path} 重新保存（serve 侧换过密钥就得重填）"
        ),
        Locale::En => format!(
            "the Web API shared secret saved on this connection was rejected by its serve{target}: it differs from that serve's current CM_WEB_API_BEARER_TOKEN (config web_api_bearer_token / keyring web_api_bearer). Check it, then open {path} on this connection and save it again (a rotated secret must be re-entered)."
        ),
    }
}

/// 没有连接上下文的兜底引导（拿不到作用域的调用点）：仍然指路到同一条设置路径。
fn api_err_http_401_guide_plain(l: Locale) -> String {
    let path = web_api_bearer_settings_path(l);
    match l {
        Locale::ZhHans => format!(
            "在这条连接上打开 {path}，填入该 serve 的 CM_WEB_API_BEARER_TOKEN（或它系统钥匙串里的 web_api_bearer，`crabmate web-bearer status` 可查）——不是模型 API_KEY；多条连接各存一份，保存后本页自动重试"
        ),
        Locale::En => format!(
            "open {path} on this connection and enter that serve's CM_WEB_API_BEARER_TOKEN (or its keyring web_api_bearer — `crabmate web-bearer status` says whether it is set) — not the LLM API_KEY. Each connection keeps its own copy; saving retries automatically."
        ),
    }
}

fn api_err_http_401_guide(l: Locale, auth: Option<&ApiErrAuthContext>) -> String {
    match auth {
        Some(c) if c.bearer_set => api_err_http_401_guide_rejected(l, c.api_base.as_str()),
        Some(c) => api_err_http_401_guide_missing(l, c.api_base.as_str()),
        None => api_err_http_401_guide_plain(l),
    }
}

/// HTTP 非 2xx 时的回显：`detail` 为空且为 404 时提示重启 `serve`；401 引导 Web Bearer。
///
/// 没有连接上下文时走这条（`api_err_http_status_with_auth` 的 `None` 分支）。
pub fn api_err_http_status(l: Locale, status: u16, detail: &str) -> String {
    api_err_http_status_with_auth(l, status, detail, None)
}

/// [`api_err_http_status`] 的**带连接上下文**版本：401 时点名是哪台 serve，并区分
/// 「这条连接没存过密钥」与「存了但不匹配」两种引导（措辞不同，动作也不同）。
pub fn api_err_http_status_with_auth(
    l: Locale,
    status: u16,
    detail: &str,
    auth: Option<&ApiErrAuthContext>,
) -> String {
    let base = api_err_request_failed(l);
    let detail = detail.trim();
    if status == 401 {
        let guide = api_err_http_401_guide(l, auth);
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

    fn auth_ctx(base: &str, bearer_set: bool) -> ApiErrAuthContext {
        ApiErrAuthContext {
            api_base: base.to_string(),
            bearer_set,
        }
    }

    /// 401 的引导要分清「这条连接还没存过密钥」与「存了但不匹配」—— 两件事该做的动作
    /// 不同（去填 vs 先核对再重填），而且都要点名**是哪台 serve**：多连接时用户才知道
    /// 该在哪条连接上动手。
    #[test]
    fn http_401_guide_splits_missing_from_rejected_and_names_the_serve() {
        for l in [Locale::ZhHans, Locale::En] {
            let missing = api_err_http_status_with_auth(
                l,
                401,
                "",
                Some(&auth_ctx("http://127.0.0.1:8081", false)),
            );
            let rejected = api_err_http_status_with_auth(
                l,
                401,
                "",
                Some(&auth_ctx("http://127.0.0.1:8081", true)),
            );

            assert!(missing.contains("http://127.0.0.1:8081"));
            assert!(rejected.contains("http://127.0.0.1:8081"));
            assert_ne!(
                missing, rejected,
                "「没配过」与「配了不匹配」不能给同一句话"
            );
            // 两条都指到同一条设置路径（由设置页自己的标签拼出，见 web_api_bearer_settings_path）。
            let path = web_api_bearer_settings_path(l);
            assert!(missing.contains(&path), "{missing}");
            assert!(rejected.contains(&path), "{rejected}");
        }
    }

    /// 指路的设置路径必须由设置页自己的标签拼出：硬写一份菜单名，改标题时这里就会
    /// 留下一条指不到任何东西的引导。
    #[test]
    fn settings_path_is_built_from_the_settings_labels() {
        for l in [Locale::ZhHans, Locale::En] {
            let path = web_api_bearer_settings_path(l);
            assert!(
                path.contains(crate::i18n::settings_section_connection_title(l)),
                "{path}"
            );
            assert!(
                path.contains(crate::i18n::settings_block_web_api_bearer(l)),
                "{path}"
            );
        }
    }

    /// 冲突文案两种语言都要有、且不能是空串（空串会让失败提示看起来像「没失败」）。
    #[test]
    fn prefs_conflict_text_exists_in_both_locales() {
        for l in [Locale::ZhHans, Locale::En] {
            assert!(!api_err_prefs_conflict_exhausted(l).trim().is_empty());
        }
    }

    /// 基址为空（与页面同 Origin）时不给空括号；没有上下文时仍要有可执行的引导。
    #[test]
    fn http_401_guide_survives_without_a_base_or_context() {
        for l in [Locale::ZhHans, Locale::En] {
            let same_origin =
                api_err_http_status_with_auth(l, 401, "denied", Some(&auth_ctx("  ", false)));
            assert!(!same_origin.contains("（）"), "{same_origin}");
            assert!(!same_origin.contains("()"), "{same_origin}");

            let plain = api_err_http_status(l, 401, "");
            assert!(plain.contains(&web_api_bearer_settings_path(l)), "{plain}");
        }
    }

    /// 非 401 的文案不该被连接上下文改动（否则 404/405 的说明会被悄悄换掉）。
    #[test]
    fn auth_context_only_touches_the_401_branch() {
        let ctx = auth_ctx("http://127.0.0.1:8081", false);
        for status in [400, 404, 405, 500, 503] {
            for l in [Locale::ZhHans, Locale::En] {
                assert_eq!(
                    api_err_http_status_with_auth(l, status, "", Some(&ctx)),
                    api_err_http_status(l, status, ""),
                    "{status}"
                );
            }
        }
    }
}
