//! 壳层偏好经 **`/user-data/prefs`** 读写（不再使用 `localStorage`）。
//!
//! # 三条不变式（`#856`，多 lane 窗口）
//!
//! 1. **状态是窗口级一份**（`WindowSignals::prefs_sync`）：值与同步状态（phase / 对齐点 /
//!    nonce）都描述「窗口这份偏好和服务端对齐到哪一版」。每 lane 各持一份会变成两条写入者
//!    共用同一批值、互相顶掉 `revision`。
//! 2. **只有前台那条 lane 读 / 写**（`LanePhase::Foreground` 门控）：后台 lane 读了会把
//!    另一台 serve 的 prefs 写进窗口信号；写了就是往别人的 serve 写。
//! 3. **对齐点按连接归属**（[`PrefsServerHead`] + [`aligned_head`]）：`revision` 只对同一台
//!    serve 有效。借用别台的 `revision` 会让 `If-Match` 撞 409，或在**老 serve**（CORS 不
//!    放行 `If-Match`）被预检直接拒掉 —— 浏览器只给一个不透明 `TypeError`，右下角就是
//!    `偏好保存失败：fetch: JsValue(...)`。
//!
//! 切 lane 由 `LaneSet::set_active` 递增 `user_prefs_reload_nonce` 触发重读（前台那份 scope
//! 真的换了才递增）；所有 prefs 请求都显式带本 lane 的 `scope`（`*_on(&app.scope, …)`），
//! 不读 `ACTIVE`。

use crabmate_client_api::lane_phase::LanePhase;
use crabmate_client_api::session_mode::is_known_mode;
use crabmate_client_api::user_data_write::{
    RetryAction, UserDataWriteOutcome, next_retry, overlay_local_changes,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::user_data::{
    UserPrefsDto, fetch_user_data_prefs_on, prefs_conn_key, put_user_data_prefs_value_on,
};
use crate::app::app_signals::AppSignals;
use crate::app_prefs::SidePanelView;
use crate::i18n::Locale;
use crate::user_prefs_sync_state::{
    PrefsServerHead, UserPrefsSyncPhase, aligned_head, head_after_write, user_prefs_allows_persist,
    user_prefs_load_attempt_finished,
};
const PERSIST_DEBOUNCE_MS: u32 = 400;

fn side_panel_from_slug(s: &str) -> SidePanelView {
    match s.trim() {
        "none" | "hidden" => SidePanelView::None,
        "tasks" => SidePanelView::Tasks,
        "pull_requests" | "github" | "workspace" => SidePanelView::Workspace,
        "debug" => SidePanelView::DebugConsole,
        _ => SidePanelView::Workspace,
    }
}

fn side_panel_slug(v: SidePanelView) -> &'static str {
    match v {
        SidePanelView::None => "none",
        SidePanelView::Workspace => "workspace",
        SidePanelView::Tasks => "tasks",
        SidePanelView::DebugConsole => "debug",
    }
}

/// IDE 模式下侧栏由 CSS 隐藏，勿把 `collapsed=true` 写入 prefs（旧版进入 IDE 时会误设为 true）。
fn effective_sidebar_rail_collapsed_for_persist(app: &AppSignals) -> bool {
    if app.shell_ui.editor_layout_mode.get_untracked() {
        return false;
    }
    app.sidebar.sidebar_rail_collapsed.get_untracked()
}

fn shell_layout_fields_for_prefs_sync(
    narrow_or_mobile: bool,
    side_panel: SidePanelView,
) -> Option<String> {
    if crate::app::shell::prefs_storage::shell_layout_prefs_sync_to_server(narrow_or_mobile) {
        Some(side_panel_slug(side_panel).to_string())
    } else {
        None
    }
}

pub fn build_prefs_dto(app: &AppSignals) -> UserPrefsDto {
    let narrow_or_mobile = crate::app::shell::prefs_storage::narrow_or_mobile_shell_layout(
        app.shell_ui.is_narrow_viewport.get_untracked(),
    );
    let side_panel_view = shell_layout_fields_for_prefs_sync(
        narrow_or_mobile,
        app.shell_ui.side_panel_view.get_untracked(),
    );
    UserPrefsDto {
        // 本地构造的 DTO 不带版本凭据：`If-Match` 走的是「对齐过的那一版」的 `revision`
        // （见 `persist_prefs_with_retry`），`revision` 也从不随 body 写回去（`#851`）。
        revision: None,
        locale: Some(
            app.shell_ui
                .locale
                .get_untracked()
                .storage_slug()
                .to_string(),
        ),
        theme: Some(app.shell_ui.theme.get_untracked()),
        side_panel_view,
        side_width: Some(app.shell_ui.side_width.get_untracked()),
        editor_layout_mode: Some(app.shell_ui.editor_layout_mode.get_untracked()),
        sidebar_rail_collapsed: Some(effective_sidebar_rail_collapsed_for_persist(app)),
        session_ui_font: Some(app.shell_ui.session_ui_font.get_untracked()),
        session_chat_font: Some(app.shell_ui.session_chat_font.get_untracked()),
        session_chat_font_size: Some(
            crate::app::session::typography_prefs::clamp_session_chat_font_size(
                app.shell_ui.session_chat_font_size.get_untracked(),
            ) as u32,
        ),
        ide_editor_font: Some(app.ide_editor.font_slug.get_untracked()),
        ide_editor_font_size: Some(app.ide_editor.font_size_px.get_untracked().round() as u32),
        ide_editor_line_numbers: Some(app.ide_editor.line_numbers.get_untracked()),
        ide_editor_word_wrap: Some(app.ide_editor.word_wrap.get_untracked()),
        ide_editor_tab_size: Some(app.ide_editor.tab_size.get_untracked() as u32),
        bg_decor: Some(app.shell_ui.bg_decor.get_untracked()),
        show_turn_context_inject: Some(app.shell_ui.show_turn_context_inject.get_untracked()),
        cm_role: app
            .llm_settings
            .selected_agent_role
            .get_untracked()
            .filter(|s| !s.trim().is_empty()),
        session_mode: {
            let m = app
                .llm_settings
                .selected_session_mode
                .get_untracked()
                .trim()
                .to_ascii_lowercase();
            if is_known_mode(&m) { Some(m) } else { None }
        },
        disable_readonly_tool_ttl_cache: Some(
            !crate::api::client_llm_storage::load_readonly_tool_ttl_cache_follow_server_from_memory(
            ),
        ),
        last_workspace_root: app
            .workspace
            .recent_workspace_roots
            .get_untracked()
            .first()
            .cloned(),
        recent_workspace_roots: app.workspace.recent_workspace_roots.get_untracked(),
    }
}

fn apply_shell_appearance_prefs(app: &AppSignals, dto: &UserPrefsDto) {
    // `theme` 缺失（新用户 / 服务端未存）时落默认主题：否则信号会停在首帧的深色基线，
    // 新用户就得不到默认主题。
    let theme = match dto.theme.as_deref() {
        Some(t) => crate::app_prefs::normalize_theme_slug(t),
        None => crate::app_prefs::DEFAULT_THEME_SLUG.to_string(),
    };
    app.shell_ui.theme.set(theme);
    if let Some(b) = dto.bg_decor {
        app.shell_ui.bg_decor.set(b);
    }
    if let Some(b) = dto.show_turn_context_inject {
        app.shell_ui.show_turn_context_inject.set(b);
    }
    if let Some(ref loc) = dto.locale {
        let l = Locale::from_storage_slug(loc);
        app.shell_ui.locale.set(l);
        crate::i18n::set_current_locale(l);
    }
}

fn apply_shell_layout_prefs(app: &AppSignals, dto: &UserPrefsDto) {
    let skip_server_layout = crate::mobile_remote::mobile_remote_client();
    if !skip_server_layout {
        if let Some(ref sp) = dto.side_panel_view {
            app.shell_ui.side_panel_view.set(side_panel_from_slug(sp));
        }
    }
    if let Some(w) = dto.side_width {
        // 保留磁盘原始宽度（不在加载时按视口夹取回写，避免启动瞬间窄视口把偏好改小）；
        // 视口安全夹取只在渲染与拖拽时进行，窗口变宽后仍能恢复到原宽度。
        app.shell_ui.side_width.set(w);
    }
    if let Some(m) = dto.editor_layout_mode {
        app.shell_ui.editor_layout_mode.set(m);
    }
    if let Some(c) = dto.sidebar_rail_collapsed {
        let in_editor = dto.editor_layout_mode.unwrap_or(false);
        app.sidebar
            .sidebar_rail_collapsed
            .set(if in_editor && c { false } else { c });
    }
}

fn apply_shell_chrome_prefs(app: &AppSignals, dto: &UserPrefsDto) {
    apply_shell_appearance_prefs(app, dto);
    apply_shell_layout_prefs(app, dto);
}

fn apply_session_typography_prefs(app: &AppSignals, dto: &UserPrefsDto) {
    if let Some(ref f) = dto.session_ui_font {
        app.shell_ui
            .session_ui_font
            .set(crate::app::session::typography_prefs::normalize_session_ui_font(f));
    }
    if let Some(ref f) = dto.session_chat_font {
        app.shell_ui
            .session_chat_font
            .set(crate::app::session::typography_prefs::normalize_session_chat_font(f));
    }
    if let Some(n) = dto.session_chat_font_size {
        app.shell_ui
            .session_chat_font_size
            .set(crate::app::session::typography_prefs::clamp_session_chat_font_size(n as f64));
    }
}

fn apply_shell_prefs_dto(app: &AppSignals, dto: &UserPrefsDto) {
    apply_shell_chrome_prefs(app, dto);
    apply_session_typography_prefs(app, dto);
    app.workspace
        .recent_workspace_roots
        .set(crate::user_data_bootstrap::recent_roots_from_prefs(dto));
}

fn apply_ide_editor_prefs_dto(app: &AppSignals, dto: &UserPrefsDto) {
    if let Some(ref f) = dto.ide_editor_font {
        app.ide_editor
            .font_slug
            .set(crate::app::ide::editor_prefs::normalize_font_slug(f));
    }
    if let Some(n) = dto.ide_editor_font_size {
        app.ide_editor
            .font_size_px
            .set((n as f64).clamp(10.0, 28.0));
    }
    if let Some(ln) = dto.ide_editor_line_numbers {
        app.ide_editor.line_numbers.set(ln);
    }
    if let Some(ww) = dto.ide_editor_word_wrap {
        app.ide_editor.word_wrap.set(ww);
    }
    if let Some(ts) = dto.ide_editor_tab_size {
        app.ide_editor.tab_size.set(ts.clamp(2, 8) as u8);
    }
}

fn apply_llm_prefs_dto(
    app: &AppSignals,
    dto: &UserPrefsDto,
    prefs_session_mode_present: StoredValue<bool>,
) {
    if let Some(ref r) = dto.cm_role {
        let t = r.trim();
        if !app.llm_settings.agent_role_user_override.get_untracked() {
            app.llm_settings.selected_agent_role.set(if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            });
        }
    }
    let mut prefs_had_session_mode = false;
    if let Some(ref m) = dto.session_mode {
        let t = m.trim().to_ascii_lowercase();
        if is_known_mode(&t) {
            prefs_had_session_mode = true;
            if !app.llm_settings.session_mode_user_override.get_untracked() {
                app.llm_settings.selected_session_mode.set(t);
            }
        }
    }
    prefs_session_mode_present.set_value(prefs_had_session_mode);
    if let Some(d) = dto.disable_readonly_tool_ttl_cache {
        let follow = !d;
        crate::api::client_llm_storage::set_readonly_tool_ttl_cache_follow_server_in_memory(follow);
        app.llm_settings
            .readonly_tool_ttl_cache_follow_server
            .set(follow);
    }
}

fn apply_prefs_dto(
    app: &AppSignals,
    dto: &UserPrefsDto,
    prefs_session_mode_present: StoredValue<bool>,
) {
    apply_shell_prefs_dto(app, dto);
    apply_ide_editor_prefs_dto(app, dto);
    apply_llm_prefs_dto(app, dto, prefs_session_mode_present);
}

/// prefs DTO → JSON 值（**摘掉 `revision`**：它是版本凭据不是数据，`#851`）。
///
/// 基线与本地两边都走这个函数，逐键比较才对得上 —— 否则「只有基线有 `revision`」会被
/// 算成「本地改过这个键」，合并结果就带上一份陈旧的版本号。
fn prefs_dto_value(dto: &UserPrefsDto) -> serde_json::Value {
    let mut v = serde_json::to_value(dto).unwrap_or(serde_json::Value::Null);
    if let Some(obj) = v.as_object_mut() {
        obj.remove("revision");
    }
    v
}

fn prefs_write_failed_text(status: u16, code: Option<&str>, loc: Locale) -> String {
    let base = crate::i18n::api_err_request_failed(loc);
    match code {
        Some(c) => format!("{base} ({status} / {c})"),
        None => format!("{base} ({status})"),
    }
}

/// 与**这条连接**对齐的起点：`(基线值, If-Match 的 revision)`。
///
/// 对齐点（`user_prefs_server_head`）属于别台 serve、或根本没有时，先读一次这台 serve
/// 的 prefs 拿 `revision`（`#856`）：
/// - 拿别台 serve 的 `revision` 去撞：新 serve 回 409（白跑一轮重读合并），老 serve 连
///   `If-Match` 这个预检头都不放行 ⇒ `fetch` 直接 reject（右下角 `偏好保存失败`）；
/// - 干脆不带 `If-Match`：等于回到无条件整份覆盖，会把对方刚写的偏好静默盖掉。
///
/// 先读一次 = 两条都不占：基线是刚读到的这一版，`If-Match` 与它同源。
///
/// 对齐点在时不再读：老 serve 的对齐点 `revision` 是 `None`（见 [`PrefsServerHead`]），
/// 那样写回照旧是不带 `If-Match` 的无条件写，但**不必每次写前白读一次**。
async fn aligned_prefs_base(
    app: &AppSignals,
    conn: &str,
    loc: Locale,
) -> Result<(serde_json::Value, Option<u64>), String> {
    if let Some(h) = aligned_head(app.workspace.user_prefs_server_head.get_untracked(), conn) {
        return Ok((h.value, h.revision));
    }
    let fresh = fetch_user_data_prefs_on(&app.scope, loc).await?;
    Ok((prefs_dto_value(&fresh), fresh.revision))
}

/// 把本地 prefs 写回服务端（带 `If-Match` 的乐观写，`#851`；作用域按**本 lane**取，`#856`）。
///
/// - 起点：与这条连接对齐过的那一版（值 + `revision`）；没对齐过就先读一次
///   （[`aligned_prefs_base`]）—— 判断按**连接指纹**，不是按「这一版在不在」。
/// - 首次：本地整份 DTO + 对齐点的 `revision`；`revision` 为 `None`
///   （老 serve / 还没对齐过）就不带 `If-Match` —— 与之前的行为一致。
/// - `409 USER_DATA_CONFLICT`：这次写与上次对齐之间**别的窗口写过** ⇒ 重读，再用
///   [`overlay_local_changes`]（base = 对齐过的那版、local = 本地现在、fresh = 刚读到）
///   只把**本地改过的键**叠上去，然后带新 `revision` 重试（上限与退避见 `next_retry`）。
/// - 成功：对齐点交给 [`head_after_write`]（刚写下去的那份 + 写后 `revision` + 这条连接；
///   写后读不到 `ETag` 时按「这 serve 有没有 revision」分两种处置）；若这次是
///   合并写（走过 409），还要让加载路径把服务端那份拉回界面（见下面 `attempts > 0`）。
///
/// 为什么非要 base：本地是全量构造（[`build_prefs_dto`]），没有 base 就只能整份覆盖 ——
/// 那只是把一次 409 换成一次**静默覆盖**别人的改动。
async fn persist_prefs_with_retry(app: &AppSignals, loc: Locale) -> Result<(), String> {
    let conn = prefs_conn_key(&app.scope);
    let (base, mut if_match) = aligned_prefs_base(app, &conn, loc).await?;
    let mut body = prefs_dto_value(&build_prefs_dto(app));
    let mut attempts = 0u8;
    loop {
        match put_user_data_prefs_value_on(&app.scope, &body, if_match, loc).await? {
            UserDataWriteOutcome::Ok { revision } => {
                // 对齐点：写后 `revision` 来自响应头 `ETag`；读不到时由
                // [`head_after_write`] 决定是清掉（有 revision 的 serve）还是照存（老 serve）。
                app.workspace.user_prefs_server_head.set(head_after_write(
                    &conn,
                    body,
                    revision,
                    if_match.is_some(),
                ));
                if attempts > 0 {
                    // 这次是**合并写**（走过 409）：服务端那份是「别人的改动 + 我的改动」，
                    // 但本地信号里那些别人改过的键还是旧值。不拉回来，下一次本地改动就会
                    // 把它们按「本地改过」写回去 —— 等于晚一拍覆盖。走既有加载路径
                    // （GET → apply_prefs_dto → 同时把对齐点也校准成服务端那份）。
                    app.workspace
                        .user_prefs_reload_nonce
                        .update(|n| *n = n.wrapping_add(1));
                }
                return Ok(());
            }
            UserDataWriteOutcome::Conflict => match next_retry(attempts) {
                RetryAction::GiveUp => {
                    return Err(crate::i18n::api_err_prefs_conflict_exhausted(loc).to_string());
                }
                RetryAction::Retry { after_ms } => {
                    attempts = attempts.saturating_add(1);
                    TimeoutFuture::new(after_ms).await;
                    let fresh = fetch_user_data_prefs_on(&app.scope, loc).await?;
                    let fresh_value = prefs_dto_value(&fresh);
                    if_match = fresh.revision;
                    let local = prefs_dto_value(&build_prefs_dto(app));
                    body = overlay_local_changes(&base, &local, &fresh_value);
                }
            },
            UserDataWriteOutcome::Failed { status, code } => {
                return Err(prefs_write_failed_text(status, code.as_deref(), loc));
            }
        }
    }
}

/// 从服务端拉取偏好并写入信号（由 `user_prefs_reload_nonce` 触发）。
///
/// 只由**前台那条 lane** 调用（门控见 [`wire_load_user_prefs_from_server`]）：prefs 的
/// 值与同步状态都是**窗口级**的，后台 lane 跟着读只会把另一台 serve 的那份写进窗口。
fn spawn_user_prefs_load(app: &AppSignals, prefs_session_mode_present: StoredValue<bool>) {
    if app.workspace.user_prefs_sync_phase.get_untracked() == UserPrefsSyncPhase::Loading {
        return;
    }
    app.workspace
        .user_prefs_sync_phase
        .set(UserPrefsSyncPhase::Loading);
    app.workspace.user_prefs_load_err.set(None);
    let app = app.clone();
    let scope = app.scope.clone();
    spawn_local(async move {
        let loc = app.shell_ui.locale.get_untracked();
        match fetch_user_data_prefs_on(&scope, loc).await {
            Ok(dto) => {
                // 对齐点（`#851`）：这一版的值 + `revision` 是之后 `If-Match` 的依据；
                // `#856` 起还记下**它属于哪条连接**（读的是本 lane 的 scope）。
                // 老 serve 的 body 没有 `revision` ⇒ 存 `None`（写的时候不带 `If-Match`），
                // 但**仍然记下对齐点** —— 否则每次写前都要为「对齐」白读一次。
                let conn = prefs_conn_key(&scope);
                app.workspace
                    .user_prefs_server_head
                    .set(Some(PrefsServerHead {
                        conn,
                        value: prefs_dto_value(&dto),
                        revision: dto.revision,
                    }));
                apply_prefs_dto(&app, &dto, prefs_session_mode_present);
                crate::app::shell::prefs_storage::apply_loaded_prefs_to_dom(&app);
                app.workspace.user_prefs_load_err.set(None);
                app.workspace
                    .user_prefs_sync_phase
                    .set(UserPrefsSyncPhase::Ready);
            }
            Err(e) => {
                app.workspace.user_prefs_load_err.set(Some(e));
                app.workspace
                    .user_prefs_sync_phase
                    .set(UserPrefsSyncPhase::LoadFailed);
            }
        }
        crate::app::shell::prefs_storage::apply_platform_shell_ui_on_entry(&app);
    });
}

/// 首启从服务端加载偏好并写入信号（随后由 DOM sync Effect 反映到页面）。
pub fn wire_load_user_prefs_from_server(app: AppSignals) {
    let prefs_session_mode_present = StoredValue::new(false);
    Effect::new({
        let app = app.clone();
        move |_| {
            let _ = app.workspace.user_prefs_reload_nonce.get();
            // 只有**前台那条 lane** 读（`#856`）：值与同步状态都是窗口级的，后台 lane
            // 读了会把另一台 serve 的 prefs 写进窗口信号。切 lane 时 `set_active`
            // 会把 nonce +1 并推进 `phase`，那时新前台的这条 Effect 才会重跑。
            if app.phase.get() != LanePhase::Foreground {
                return;
            }
            spawn_user_prefs_load(&app, prefs_session_mode_present);
        }
    });
    wire_role_default_session_mode_when_status_ready(app.clone(), prefs_session_mode_present);
    wire_user_prefs_auto_retry_on_init(app);
}

/// `initialized` 后若首启 GET 仍失败，自动再试一次（不阻塞聊天门闸）。
fn wire_user_prefs_auto_retry_on_init(app: AppSignals) {
    let auto_retried = StoredValue::new(false);
    Effect::new(move |_| {
        // 只有前台那条 lane 补（`#856`）：phase 与 nonce 都是**窗口级**的，后台 lane 跟着
        // 递增 nonce 只会让前台那条多发一次 GET（还可能先把 `auto_retried` 这个每 lane 的
        // 额度烧掉）。
        if app.phase.get() != LanePhase::Foreground {
            return;
        }
        if !app.initialized.get() {
            return;
        }
        if app.workspace.user_prefs_sync_phase.get() != UserPrefsSyncPhase::LoadFailed {
            return;
        }
        if auto_retried.get_value() {
            return;
        }
        auto_retried.set_value(true);
        app.workspace
            .user_prefs_reload_nonce
            .update(|n| *n = n.wrapping_add(1));
    });
}

/// prefs 未记忆 mode 时，待 `/status` 就绪后按当前角色补默认一次（companion → ask 等）。
fn wire_role_default_session_mode_when_status_ready(
    app: AppSignals,
    prefs_session_mode_present: StoredValue<bool>,
) {
    let applied = StoredValue::new(false);
    Effect::new(move |_| {
        // 同 `#856` 的门控：读的是**窗口级**的 prefs phase（前台那条 lane 读来的那份），
        // 后台 lane 不该拿它给自己的 `selected_session_mode` 定默认 —— 等它变前台再补。
        if app.phase.get() != LanePhase::Foreground {
            return;
        }
        if !user_prefs_load_attempt_finished(app.workspace.user_prefs_sync_phase.get()) {
            return;
        }
        let Some(status) = app.status.status_data.get() else {
            return;
        };
        if applied.get_value() || prefs_session_mode_present.get_value() {
            return;
        }
        if app.llm_settings.session_mode_user_override.get_untracked() {
            return;
        }
        let role = app.llm_settings.selected_agent_role.get_untracked();
        if let Some(m) = crate::app::session_mode_defaults::default_session_mode_for_agent_role(
            &status,
            role.as_deref(),
        ) {
            app.llm_settings.selected_session_mode.set(m);
            applied.set_value(true);
        }
    });
}

/// 偏好变更防抖写入 `/user-data/prefs`。
pub fn wire_persist_user_prefs_to_server(app: AppSignals) {
    let debounce_tick = StoredValue::new(Arc::new(AtomicU64::new(0)));

    Effect::new(move |_| {
        // 须等首启 GET 成功（或此前已成功同步），否则空 `recent_workspace_roots` 会覆盖磁盘上的最近列表。
        if !user_prefs_allows_persist(app.workspace.user_prefs_sync_phase.get()) {
            return;
        }
        // 只有**前台那条 lane** 写（`#856`）：后台 lane 一样订阅窗口级 `shell_ui`，
        // 两条 lane 各写一次只会互相顶掉对方的 `revision`（冲突重试还会用尽）。
        if app.phase.get() != LanePhase::Foreground {
            return;
        }
        let _ = app.shell_ui.theme.get();
        let _ = app.shell_ui.bg_decor.get();
        let _ = app.shell_ui.show_turn_context_inject.get();
        let _ = app.shell_ui.locale.get();
        let _ = app.shell_ui.side_panel_view.get();
        let _ = app.shell_ui.side_width.get();
        let _ = app.shell_ui.editor_layout_mode.get();
        let _ = app.sidebar.sidebar_rail_collapsed.get();
        let _ = app.shell_ui.session_ui_font.get();
        let _ = app.shell_ui.session_chat_font.get();
        let _ = app.shell_ui.session_chat_font_size.get();
        let _ = app.ide_editor.font_slug.get();
        let _ = app.ide_editor.font_size_px.get();
        let _ = app.ide_editor.line_numbers.get();
        let _ = app.ide_editor.word_wrap.get();
        let _ = app.ide_editor.tab_size.get();
        let _ = app.llm_settings.selected_agent_role.get();
        let _ = app.llm_settings.selected_session_mode.get();
        let _ = app.workspace.recent_workspace_roots.get();

        let ctr = debounce_tick.get_value();
        let prev = ctr.fetch_add(1, Ordering::Relaxed);
        let tick = prev.wrapping_add(1);
        let ctr2 = Arc::clone(&ctr);
        let app2 = app.clone();
        spawn_local(async move {
            TimeoutFuture::new(PERSIST_DEBOUNCE_MS).await;
            if ctr2.load(Ordering::Relaxed) != tick {
                return;
            }
            if !user_prefs_allows_persist(app2.workspace.user_prefs_sync_phase.get_untracked()) {
                return;
            }
            // 防抖这 400ms 里可能已经切走了（`#856`）：那时候这条 lane 不再是前台，
            // 写下去就成了「后台 lane 往别人的 serve 写」。
            if app2.phase.get_untracked() != LanePhase::Foreground {
                return;
            }
            let loc = app2.shell_ui.locale.get_untracked();
            match persist_prefs_with_retry(&app2, loc).await {
                Ok(()) => {
                    app2.workspace.user_prefs_save_err.set(None);
                    if app2.workspace.user_prefs_sync_phase.get_untracked()
                        == UserPrefsSyncPhase::SaveFailed
                    {
                        app2.workspace
                            .user_prefs_sync_phase
                            .set(UserPrefsSyncPhase::Ready);
                    }
                }
                Err(e) => {
                    app2.workspace.user_prefs_save_err.set(Some(e));
                    app2.workspace
                        .user_prefs_sync_phase
                        .set(UserPrefsSyncPhase::SaveFailed);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::side_panel_from_slug;
    use crate::app_prefs::SidePanelView;

    /// `revision` 不进基线的值里：它是版本凭据，留在值里会被逐键比较算成「本地改过」。
    #[test]
    fn prefs_value_drops_the_revision_credential() {
        use super::prefs_dto_value;
        use crate::api::user_data::UserPrefsDto;

        let dto = UserPrefsDto {
            theme: Some("dark".into()),
            revision: Some(7),
            ..Default::default()
        };
        let v = prefs_dto_value(&dto);
        assert!(v.get("revision").is_none(), "revision 不是 prefs 的数据");
        assert_eq!(v.get("theme").unwrap(), "dark");
    }

    #[test]
    fn side_panel_hidden_slugs_map_to_none() {
        for s in ["none", "hidden", " none ", "hidden "] {
            assert_eq!(side_panel_from_slug(s), SidePanelView::None, "slug {s:?}");
        }
    }

    #[test]
    fn side_panel_workspace_slugs() {
        for s in ["workspace", "github", "pull_requests"] {
            assert_eq!(side_panel_from_slug(s), SidePanelView::Workspace);
        }
    }

    #[test]
    fn cross_client_get_platform_apply_put_omits_device_local_layout_on_mobile() {
        use super::shell_layout_fields_for_prefs_sync;
        use crate::app::shell::prefs_storage::{
            platform_side_panel_on_entry, shell_layout_prefs_sync_to_server,
        };

        let server_side = SidePanelView::Tasks;
        let narrow_or_mobile = true;

        assert!(!shell_layout_prefs_sync_to_server(narrow_or_mobile));
        let ui_side = platform_side_panel_on_entry(narrow_or_mobile, server_side);
        assert_eq!(ui_side, SidePanelView::None);

        let dto_side = shell_layout_fields_for_prefs_sync(narrow_or_mobile, ui_side);
        assert!(dto_side.is_none());
    }

    #[test]
    fn desktop_layout_prefs_still_sync_to_server() {
        use super::shell_layout_fields_for_prefs_sync;
        use crate::app::shell::prefs_storage::platform_side_panel_on_entry;

        let server_side = SidePanelView::Tasks;
        let narrow_or_mobile = false;

        let ui_side = platform_side_panel_on_entry(narrow_or_mobile, server_side);
        assert_eq!(ui_side, SidePanelView::Tasks);

        let dto_side = shell_layout_fields_for_prefs_sync(narrow_or_mobile, ui_side);
        assert_eq!(dto_side.as_deref(), Some("tasks"));
    }
}
