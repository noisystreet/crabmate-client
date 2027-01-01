//! 壳布局常量、侧栏视图枚举与状态栏展示合并逻辑（持久化在 **`/user-data/prefs`**）。

use std::sync::atomic::{AtomicI8, Ordering};

use crabmate_client_api::context_axis::new_session_baseline_prompt_tokens;
use crabmate_client_api::resolve_layer;

use crate::api::StatusData;

/// 主题 slug 的**名字表在共享层**（`crabmate_client_api::theme_slug`）：Web 偏好值与 TUI 的
/// `THEME_NAMES` 同一份出处（见 `docs/design/client_shared_logic.md` §4.30）——
/// 命名约定（浅色 `xxx-light` / 深色 `xxx-dark`、深色基线 `crabmate-dark` 由
/// `styles/tokens.css` 的 `:root` 提供）也写在那里。
///
/// 本模块只留**要依 OS/浏览器**的两件事：[`resolve_data_theme_slug`]（`system` 解析成
/// 深/浅）与 [`theme_css_is_light`]（Android 壳按后缀切状态栏图标）。
pub use crabmate_client_api::theme_slug::{
    DEFAULT_THEME_SLUG, THEME_CSS_SLUGS, THEME_SLUGS, THEME_SYSTEM, normalize_theme_slug,
};

/// Tauri 桌面侧 `os_prefers_dark_theme` 提示：`-1` 未知，`0` 浅，`1` 深。
/// Linux WebKit 的 `matchMedia` 常忽略 GNOME `prefer-dark`，需以此覆盖。
static TAURI_OS_DARK_HINT: AtomicI8 = AtomicI8::new(-1);

/// 由桌面 invoke 结果写入；`None` 表示清除提示、回退 matchMedia。
pub fn set_tauri_os_prefers_dark_hint(dark: Option<bool>) {
    let v = match dark {
        None => -1,
        Some(false) => 0,
        Some(true) => 1,
    };
    TAURI_OS_DARK_HINT.store(v, Ordering::Relaxed);
}

/// OS 是否偏好深色；无 `window` / `matchMedia` / Tauri 提示时返回 `None`。
#[must_use]
pub fn system_prefers_color_scheme_dark() -> Option<bool> {
    match TAURI_OS_DARK_HINT.load(Ordering::Relaxed) {
        0 => return Some(false),
        1 => return Some(true),
        _ => {}
    }
    let mql = match_media_list("(prefers-color-scheme: dark)")?;
    Some(media_query_list_matches(&mql))
}

fn match_media_list(query: &str) -> Option<js_sys::Object> {
    // 宿主 `cargo test` 非 wasm：js-sys Reflect 会 panic。
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = query;
        None
    }
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast;
        let window = web_sys::window()?;
        let f = js_sys::Reflect::get(
            window.as_ref(),
            &wasm_bindgen::JsValue::from_str("matchMedia"),
        )
        .ok()?;
        let f = f.dyn_into::<js_sys::Function>().ok()?;
        let v = f
            .call1(window.as_ref(), &wasm_bindgen::JsValue::from_str(query))
            .ok()?;
        if v.is_null() || v.is_undefined() {
            return None;
        }
        v.dyn_into::<js_sys::Object>().ok()
    }
}

fn media_query_list_matches(mql: &js_sys::Object) -> bool {
    js_sys::Reflect::get(mql.as_ref(), &wasm_bindgen::JsValue::from_str("matches"))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// 将偏好 slug 解析为 CSS `data-theme`（`system` → `crabmate-dark` / `crabmate-light`）。
#[must_use]
pub fn resolve_data_theme_slug(pref: &str) -> String {
    let pref = normalize_theme_slug(pref);
    let css = if pref == THEME_SYSTEM {
        match system_prefers_color_scheme_dark() {
            Some(true) => "crabmate-dark".to_string(),
            Some(false) | None => "crabmate-light".to_string(),
        }
    } else {
        pref
    };
    if THEME_CSS_SLUGS.contains(&css.as_str()) {
        css
    } else {
        DEFAULT_THEME_SLUG.to_string()
    }
}

/// CSS 预设 slug 是否为浅色主题（命名约定 `xxx-light` / `xxx-dark`）。
///
/// 供 Android 壳切换系统状态栏 / 导航栏图标明暗：浅色主题需深色图标。
#[must_use]
pub fn theme_css_is_light(css_slug: &str) -> bool {
    css_slug.ends_with("-light")
}

pub const DEFAULT_SIDE_WIDTH: f64 = 280.0;
pub const MIN_SIDE_WIDTH: f64 = 200.0;
pub const MAX_SIDE_WIDTH: f64 = 560.0;
/// 为左侧对话列预留的最小宽度（视口过窄时仍允许侧栏拖到 `MIN_SIDE_WIDTH`，由 flex 挤压主列）。
pub const MIN_CHAT_RESERVE_PX: f64 = 240.0;

/// 响应式主断点（单源）：窄屏 `@media (max-width: 本值)`、互补 `@media (min-width: 本值 + 1)`。
/// 样式层无法在 `@media` 条件里用 `var()`，故允许受约束的重复，由 `scripts/check-css-breakpoints.sh` 门禁校验。
pub const MOBILE_LAYOUT_BREAKPOINT_PX: u32 = 768;

/// `matchMedia` 查询串，供壳层窄屏检测与 DOM `data-narrow-viewport` 同步。
#[must_use]
pub fn mobile_layout_media_query() -> String {
    format!("(max-width: {MOBILE_LAYOUT_BREAKPOINT_PX}px)")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SidePanelView {
    None,
    Workspace,
    Tasks,
    /// 思维与工具调试台（与工作区共用右列宽度与 `side-pane` 布局）。
    DebugConsole,
}

/// 状态栏「模型」：本机保存的 `client_llm.model` 非空时优先，否则用 `/status`。
///
/// 两层取值的顺序判定在共享层（`setting_layer::resolve_layer`：stored ＞ serve 默认）：
/// Desktop 没有本进程 override（设置写入的是存储），所以第一层恒为 `None`。
pub fn status_bar_effective_model(server: Option<&StatusData>, stored_model: &str) -> String {
    let stored = stored_model.trim();
    let stored = (!stored.is_empty()).then_some(stored);
    resolve_layer(None, stored, server.map(|d| d.model.as_str()))
        .value
        .map_or_else(|| "-".to_string(), str::to_string)
}

/// 状态栏「上下文窗口 token 上限」：本机 `client_llm.llm_context_tokens` 非空且可解析为正数时优先，否则用 `/status`。
///
/// 归一化在本端：只有解析得出的**正数**算「存了」（`0` / 非数字与空串一样当未设置），
/// 顺序判定交共享层 —— 与 TUI 面板行同一个「谁赢」。
#[must_use]
pub fn status_bar_effective_llm_context_tokens(
    server: Option<&StatusData>,
    stored_llm_context_tokens: &str,
) -> u32 {
    let stored = stored_llm_context_tokens
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0);
    resolve_layer(None, stored, server.map(|d| d.llm_context_tokens))
        .value
        .unwrap_or(0)
}

/// 新会话（尚无服务端 `conversation_id`）时状态栏用的 system-only prompt token 粗估。
#[must_use]
pub fn status_bar_new_session_baseline_prompt_tokens(
    server: Option<&StatusData>,
    selected_agent_role: Option<&str>,
) -> Option<u32> {
    let sd = server?;
    new_session_baseline_prompt_tokens(
        &sd.tiktoken_new_session_baseline_by_agent_role,
        selected_agent_role,
        sd.default_agent_role_id.as_deref(),
    )
}

/// 尚无服务端水合 tiktoken 时底栏「上下文」用量：有 `server_conversation_id` 则等待水合（`None`），否则回落 `GET /status` 基线。
#[must_use]
pub fn status_bar_context_used_tokens_without_hydrate(
    has_server_conversation_id: bool,
    server: Option<&StatusData>,
    selected_agent_role: Option<&str>,
) -> Option<u32> {
    if has_server_conversation_id {
        None
    } else {
        status_bar_new_session_baseline_prompt_tokens(server, selected_agent_role)
    }
}

/// Web 状态栏「default」选项对应 `None`。
///
/// 服务端 `active_agent_role` 与配置 `default_agent_role_id` 相同时，语义上是默认档而非用户显式点选的下拉项。
#[must_use]
pub fn status_bar_selected_agent_role_from_persisted(
    persisted: Option<&str>,
    default_agent_role_id: Option<&str>,
) -> Option<String> {
    let p = persisted?.trim();
    if p.is_empty() {
        return None;
    }
    if default_agent_role_id.is_some_and(|d| d == p) {
        return None;
    }
    Some(p.to_string())
}

pub fn clamp_side_width_for_viewport(w: f64) -> f64 {
    let win = web_sys::window()
        .and_then(|win| win.inner_width().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(1200.0);
    let max_w = (win - MIN_CHAT_RESERVE_PX).clamp(MIN_SIDE_WIDTH, MAX_SIDE_WIDTH);
    w.clamp(MIN_SIDE_WIDTH, max_w)
}

#[cfg(test)]
mod theme_slug_tests {
    use super::{
        DEFAULT_THEME_SLUG, THEME_CSS_SLUGS, THEME_SYSTEM, normalize_theme_slug,
        resolve_data_theme_slug, theme_css_is_light,
    };

    #[test]
    fn unknown_theme_falls_back_to_default() {
        assert_eq!(normalize_theme_slug("nope"), DEFAULT_THEME_SLUG);
    }

    #[test]
    fn legacy_theme_slug_falls_back_to_default() {
        // 旧 slug 不兼容，直接回退新默认（约定见 `THEME_SLUGS` 文档）。
        assert_eq!(normalize_theme_slug("light"), DEFAULT_THEME_SLUG);
        assert_eq!(normalize_theme_slug("dark"), DEFAULT_THEME_SLUG);
        assert_eq!(normalize_theme_slug("material"), DEFAULT_THEME_SLUG);
        assert_eq!(normalize_theme_slug("high-contrast"), DEFAULT_THEME_SLUG);
        assert_eq!(normalize_theme_slug("shadcn"), DEFAULT_THEME_SLUG);
    }

    #[test]
    fn trims_whitespace() {
        assert_eq!(normalize_theme_slug(" crabmate-dark \n"), "crabmate-dark");
    }

    #[test]
    fn crabmate_dark_accepted() {
        assert_eq!(normalize_theme_slug("crabmate-dark"), "crabmate-dark");
    }

    #[test]
    fn crabmate_light_accepted() {
        assert_eq!(normalize_theme_slug("crabmate-light"), "crabmate-light");
    }

    #[test]
    fn material_dark_accepted() {
        assert_eq!(normalize_theme_slug("material-dark"), "material-dark");
    }

    #[test]
    fn high_contrast_dark_accepted() {
        assert_eq!(
            normalize_theme_slug("high-contrast-dark"),
            "high-contrast-dark"
        );
    }

    #[test]
    fn shadcn_dark_accepted() {
        assert_eq!(normalize_theme_slug("shadcn-dark"), "shadcn-dark");
    }

    #[test]
    fn shadcn_light_accepted() {
        assert_eq!(normalize_theme_slug("shadcn-light"), "shadcn-light");
        assert!(THEME_CSS_SLUGS.contains(&"shadcn-light"));
    }

    #[test]
    fn system_pref_accepted() {
        assert_eq!(normalize_theme_slug("system"), THEME_SYSTEM);
    }

    #[test]
    fn resolve_non_system_unchanged() {
        assert_eq!(resolve_data_theme_slug("material-dark"), "material-dark");
        assert!(THEME_CSS_SLUGS.contains(&"material-dark"));
    }

    #[test]
    fn resolve_system_is_css_dark_or_light() {
        // 非 wasm 测到无 window → crabmate-light；wasm 浏览器测可能为 crabmate-dark/light。
        let resolved = resolve_data_theme_slug("system");
        assert!(
            resolved == "crabmate-dark" || resolved == "crabmate-light",
            "got {resolved}"
        );
        assert!(!THEME_CSS_SLUGS.contains(&THEME_SYSTEM));
    }

    #[test]
    fn theme_css_is_light_follows_slug_suffix() {
        assert!(theme_css_is_light("shadcn-light"));
        assert!(theme_css_is_light("crabmate-light"));
        assert!(!theme_css_is_light("shadcn-dark"));
        assert!(!theme_css_is_light("crabmate-dark"));
        assert!(!theme_css_is_light("material-dark"));
        assert!(!theme_css_is_light("high-contrast-dark"));
    }
}

#[cfg(test)]
mod status_baseline_prompt_tokens_tests {
    use std::collections::BTreeMap;

    use crabmate::cm_api_contract::StatusShellView;

    use super::{
        status_bar_context_used_tokens_without_hydrate,
        status_bar_new_session_baseline_prompt_tokens,
    };

    fn sample_status() -> StatusShellView {
        let mut baselines = BTreeMap::new();
        baselines.insert(String::new(), 1200);
        baselines.insert("coder".into(), 1500);
        baselines.insert("default".into(), 1180);
        StatusShellView {
            status: "ok".into(),
            model: "deepseek-chat".into(),
            api_base: "https://api.deepseek.com/v1".into(),
            agent_role_ids: vec!["coder".into(), "default".into()],
            default_agent_role_id: Some("default".into()),
            default_session_mode: "act".into(),
            agent_role_default_session_modes: BTreeMap::new(),
            context_char_budget: 32_000,
            llm_context_tokens: 64_000,
            effective_context_char_budget: 32_000,
            tiktoken_prompt_counting_model: "gpt-4".into(),
            tiktoken_new_session_baseline_by_agent_role: baselines,
            executor_model: String::new(),
            executor_api_base: String::new(),
            planner_executor_mode: "single_agent".into(),
            conversation_store_sqlite_path_configured: true,
            conversation_store_sqlite_active: true,
            permission_level_default: String::new(),
            permission_level_max: String::new(),
            // client-contract-v0.3.0 新增可选预算视图；本夹具只关心基线表，故留空。
            context_budget: None,
        }
    }

    #[test]
    fn baseline_lookup_by_selected_role() {
        let sd = sample_status();
        assert_eq!(
            status_bar_new_session_baseline_prompt_tokens(Some(&sd), Some("coder")),
            Some(1500)
        );
    }

    #[test]
    fn baseline_falls_back_to_default_agent_role_id() {
        let sd = sample_status();
        assert_eq!(
            status_bar_new_session_baseline_prompt_tokens(Some(&sd), None),
            Some(1180)
        );
    }

    #[test]
    fn baseline_falls_back_to_empty_role_key() {
        let mut sd = sample_status();
        sd.default_agent_role_id = None;
        assert_eq!(
            status_bar_new_session_baseline_prompt_tokens(Some(&sd), None),
            Some(1200)
        );
    }

    #[test]
    fn without_server_conversation_id_uses_status_baseline() {
        let sd = sample_status();
        assert_eq!(
            status_bar_context_used_tokens_without_hydrate(false, Some(&sd), Some("coder")),
            Some(1500)
        );
    }

    #[test]
    fn with_server_conversation_id_waits_for_hydrate_not_baseline() {
        let sd = sample_status();
        assert_eq!(
            status_bar_context_used_tokens_without_hydrate(true, Some(&sd), Some("coder")),
            None
        );
    }
}

#[cfg(test)]
mod status_shell_view_contract_tests {
    use crabmate::cm_api_contract::StatusShellView;

    /// 与 `/status?view=shell` 的 wire 形状一致（snake_case）；`context_budget` 由
    /// 契约 `client-contract-v0.3.0` 新增且可选，旧 Server 不带该键。
    fn shell_view_json(with_budget: bool) -> serde_json::Value {
        let mut v = serde_json::json!({
            "status": "ok",
            "model": "deepseek-chat",
            "api_base": "https://api.deepseek.com/v1",
            "agent_role_ids": ["default"],
            "default_agent_role_id": "default",
            "default_session_mode": "act",
            "agent_role_default_session_modes": {},
            "context_char_budget": 32000,
            "llm_context_tokens": 64000,
            "effective_context_char_budget": 32000,
            "tiktoken_prompt_counting_model": "gpt-4",
            "tiktoken_new_session_baseline_by_agent_role": {},
            "executor_model": "",
            "executor_api_base": "",
            "planner_executor_mode": "single_agent",
            "conversation_store_sqlite_path_configured": true,
            "conversation_store_sqlite_active": true,
            "permission_level_default": "",
            "permission_level_max": "",
        });
        if with_budget {
            v["context_budget"] = serde_json::json!({
                "context_window_tokens": 64000,
                "max_input_tokens": 58000,
                "trigger_tokens": 48000,
                "target_tokens": 40000,
            });
        }
        v
    }

    #[test]
    fn budget_fields_are_readable_when_the_server_sends_them() {
        let parsed: StatusShellView = serde_json::from_value(shell_view_json(true))
            .expect("shell view with context_budget parses");
        let budget = parsed.context_budget.expect("context_budget is present");
        assert_eq!(budget.context_window_tokens, 64000);
        assert_eq!(budget.max_input_tokens, 58000);
        assert_eq!(budget.trigger_tokens, 48000);
        assert_eq!(budget.target_tokens, 40000);
    }

    #[test]
    fn a_missing_budget_keeps_the_old_shape_parsable() {
        let parsed: StatusShellView = serde_json::from_value(shell_view_json(false))
            .expect("shell view without context_budget parses");
        assert!(parsed.context_budget.is_none());
    }
}

#[cfg(test)]
mod status_bar_agent_role_tests {
    use super::status_bar_selected_agent_role_from_persisted;

    #[test]
    fn default_role_id_maps_to_ui_none() {
        assert_eq!(
            status_bar_selected_agent_role_from_persisted(Some("main"), Some("main")),
            None
        );
    }

    #[test]
    fn explicit_named_role_preserved() {
        assert_eq!(
            status_bar_selected_agent_role_from_persisted(Some("coder"), Some("main")).as_deref(),
            Some("coder")
        );
    }
}

/// 状态栏两个「本机存储 ＞ `/status` 默认」的槽：#896 起顺序判定交共享层
/// （`crabmate_client_api::resolve_layer`），但**归一化留端** —— 这两条钉的不是顺序
/// （顺序在共享层的 `setting_layer` 用例里），而是各自的「什么算存了」：
/// `model` 只 trim（空白算没给），`llm_context_tokens` 只认正数（`0` / 非数字和空串一样让位）。
#[cfg(test)]
mod status_bar_setting_layer_tests {
    use super::{status_bar_effective_llm_context_tokens, status_bar_effective_model};
    use crate::api::StatusData;

    fn server(model: &str, llm_context_tokens: u32) -> StatusData {
        serde_json::from_value(serde_json::json!({
            "status": "ok",
            "model": model,
            "api_base": "http://127.0.0.1:8080",
            "llm_context_tokens": llm_context_tokens,
        }))
        .expect("契约必填字段齐全时应当解析成功")
    }

    #[test]
    fn model_prefers_the_stored_value_then_falls_back_to_status() {
        let sd = server("server-model", 64000);
        assert_eq!(
            status_bar_effective_model(Some(&sd), "  stored-model  "),
            "stored-model"
        );
        assert_eq!(status_bar_effective_model(Some(&sd), "   "), "server-model");
        assert_eq!(status_bar_effective_model(None, ""), "-");
        // 没有 `/status` 时本机存的照样生效（不因缺 server 退到占位符）。
        assert_eq!(
            status_bar_effective_model(None, "stored-model"),
            "stored-model"
        );
    }

    #[test]
    fn context_tokens_take_only_a_positive_stored_number() {
        let sd = server("server-model", 64000);
        assert_eq!(
            status_bar_effective_llm_context_tokens(Some(&sd), " 32000 "),
            32000
        );
        // `0` 与解析不出的串都算「没存」→ 让位给 `/status`；没有 server 时是 0。
        assert_eq!(
            status_bar_effective_llm_context_tokens(Some(&sd), "0"),
            64000
        );
        assert_eq!(
            status_bar_effective_llm_context_tokens(Some(&sd), "abc"),
            64000
        );
        assert_eq!(status_bar_effective_llm_context_tokens(None, ""), 0);
        assert_eq!(
            status_bar_effective_llm_context_tokens(None, "32000"),
            32000
        );
    }
}
