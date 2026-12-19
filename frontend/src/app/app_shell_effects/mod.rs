//! `App` 级副作用：首启加载会话、`/user-data` 与 DOM 偏好同步、`Escape` 分层关闭等。
//!
//! 从 `app/mod.rs` 抽出，使根组件以「声明信号 + 调用 `wire_*`」为主。
//!
//! ## 子模块与「隐式订阅」边界
//!
//! - **会话 JSON / 首启 / `GET /web-ui`**：已迁至 **`crate::app::chat::session_storage`**，由 **`chat::wire::chat_session_lifecycle`** 按序注册。
//! - [`escape`]：`keydown` 回调内统一 **`get_untracked()`** 读面板开关，避免单个巨型 `Effect` 订阅全部 UI 状态。
//! - [`settings_llm_open`]：仅在设置页面打开时填充草稿；**`status_data` 用 `get_untracked`**，避免订阅 `/status` 刷新导致重复填充。
//!
//! **注册顺序**仍见 [`crate::app::shell::bootstrap::bootstrap_app_shell`]（及 [`crate::app::shell::init::init_app_shell`]）。

mod approval_follow;
mod connection_report;
mod context_menu;
mod escape;
mod ide_hotkeys;
mod keyboard_inset;
mod lane_busy_clock;
mod mobile_nav_swipe;
mod mobile_side_swipe;
mod persist_prefs;
mod session_delete_hotkey;
mod settings_llm_open;
mod sync_dom;
mod viewport;

pub use approval_follow::wire_approval_expanded_follows_pending;
pub use connection_report::{ConnectionReportSignals, wire_connection_status_report};
pub use context_menu::wire_suppress_native_context_menu;
pub use escape::{ShellEscapeSignals, wire_escape_key_layered_dismiss};
pub use ide_hotkeys::{IdeEditorHotkeySignals, wire_ide_editor_hotkeys};
pub use keyboard_inset::wire_visual_viewport_keyboard_inset;
pub(crate) use keyboard_inset::{on_composer_focus_keep_visible, on_mobile_focus_keep_visible};
// 只转出跨模块要用的：`next_turn_started` 由 `connection_report` 直接从子模块取，在这里再转一手
// 会被 `unused_imports` 判成死代码。`now_ms` 只有 `debug_assertions` 下的 `plan_tui_sync` 计时在用
// （#741 观测），所以也只在那个 cfg 下转出 —— 否则 release 构建同样是一条 unused_imports。
#[cfg(debug_assertions)]
pub(crate) use lane_busy_clock::now_ms;
pub(crate) use lane_busy_clock::{busy_secs_from, wire_lane_busy_clock};
pub use mobile_nav_swipe::{WireMobileNavEdgeSwipeSignals, wire_mobile_nav_edge_swipe};
pub use mobile_side_swipe::{WireMobileSideEdgeSwipeSignals, wire_mobile_side_edge_swipe};
pub use persist_prefs::wire_close_shell_chrome_when_ide_layout;
pub use session_delete_hotkey::{SessionDeleteHotkeySignals, wire_session_delete_hotkey};
pub use settings_llm_open::{WireSettingsLlmDraftsSignals, wire_settings_llm_drafts_on_open};
pub use sync_dom::{
    WireSyncThemeSignals, wire_sync_bg_decor_to_storage_and_dom, wire_sync_locale_html_lang,
    wire_sync_session_typography_to_storage_and_dom, wire_sync_tauri_shell_dom,
    wire_sync_theme_to_storage_and_dom,
};
pub use viewport::{WireNarrowViewportSignals, wire_narrow_viewport_layout};
