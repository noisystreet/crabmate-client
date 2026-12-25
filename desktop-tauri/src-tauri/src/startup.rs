//! 壳的启动编排：`Builder` 组装、插件注册、`setup` 里的状态初始化与建窗。
//!
//! #689：这段原是 `main.rs` 的一部分 —— 10 个 IPC 命令与启动分支混在一个文件里，
//! 读「壳怎么起」得先翻过命令实现。命令现在在 `commands/`（`file_dialog` / `window` /
//! `external`），这里只剩启动。

use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tauri_plugin_window_state::StateFlags;

use crate::commands;
use crate::desktop_connections;
use crate::desktop_ctl;
use crate::desktop_lifecycle;
use crate::desktop_log;
use crate::desktop_main_window;
use crate::os_theme;

fn desktop_window_state_flags() -> StateFlags {
    StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED
}

/// 连接页默认建议地址（本机常见 `serve` 端口；用户可改）。
const DEFAULT_SUGGESTED_SERVE_URL: &str = "http://127.0.0.1:8080/";

/// 自动化 / 显式跳过：不展示连接页，直接打开 **`CM_DESKTOP_SERVE_URL`**（须已有 `serve`）。
///
/// 同时是「无人工可点对话框」的信号：启动失败时不弹阻塞框，否则自动化会永远卡在那里。
fn skip_connect_page() -> bool {
    std::env::var("CM_DESKTOP_SKIP_CONNECT").is_ok_and(|v| !v.is_empty() && v != "0")
}

pub(crate) fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "0")
}

/// 连接页预填：`CM_DESKTOP_SUGGESTED_URL` → 默认本机 8080。
fn suggested_serve_url() -> String {
    env_nonempty("CM_DESKTOP_SUGGESTED_URL")
        .unwrap_or_else(|| DEFAULT_SUGGESTED_SERVE_URL.to_string())
}

/// 跳过连接页时必填的已运行 `serve` URL。
fn direct_serve_url() -> Result<String, String> {
    env_nonempty("CM_DESKTOP_SERVE_URL").ok_or_else(|| {
        "跳过连接页时须设置 CM_DESKTOP_SERVE_URL（指向已运行的 crabmate serve，例如 http://127.0.0.1:8080/）。桌面壳不再拉起后端。"
            .to_string()
    })
}

/// 托盘「退出」。业务 UI 没有对应入口 —— #675 删掉了从不被调用的 `quit_desktop_app` 命令。
pub(crate) fn request_desktop_quit(app: &tauri::AppHandle) {
    app.exit(0);
}

/// 单窗启动：直接建 `main`（连接页或 DirectUi），先藏后定位再显示，无独立闪屏。
fn open_main_window(app: &tauri::AppHandle) -> Result<(), String> {
    if skip_connect_page() {
        let url = direct_serve_url()?;
        desktop_main_window::create_main_window_from_url(app, url)
    } else {
        desktop_main_window::create_main_window_connect_page(app, Some(suggested_serve_url()))
    }
}

/// `main` 的全部内容：插件 → `invoke_handler` → 窗口事件 → `setup` → `run`。
pub(crate) fn run() {
    // 先装 panic hook 与日志文件：后面任何一个 `eprintln!` 都要能落进
    // `desktop.log`（从 `.desktop` 启动时 stderr 没有去处）。
    desktop_log::init();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            desktop_lifecycle::focus_existing_instance(app);
        }))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                // 几何恢复由 `create_main_window_*` 在 `show()` 前后同步处理，
                // 避免插件异步 restore 造成默认尺寸闪一下。
                .skip_initial_state(desktop_main_window::MAIN_WINDOW_LABEL)
                .with_state_flags(desktop_window_state_flags())
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init());
    builder
        .invoke_handler(tauri::generate_handler![
            commands::file_dialog::save_text_file_via_dialog,
            commands::file_dialog::save_bytes_file_via_dialog,
            commands::file_dialog::pick_workspace_folder_via_dialog,
            commands::file_dialog::confirm_delete_session_via_dialog,
            commands::external::open_external_url,
            commands::window::set_window_decorations,
            commands::window::window_minimize,
            commands::window::window_toggle_maximize,
            commands::window::window_close,
            commands::window::os_prefers_dark_theme,
            crabmate_connect::connect_remote,
            crabmate_connect::disconnect_remote,
            crabmate_connect::get_suggested_server_url,
            crabmate_connect::get_recent_connect_urls,
            crabmate_connect::clear_recent_connect_urls,
            crabmate_connect::remove_recent_connect_url,
            crabmate_connect::get_connect_bearer,
            crabmate_connect::set_connect_bearer,
            crabmate_connect::get_llm_secret,
            crabmate_connect::set_llm_secret,
            desktop_connections::list_connections,
            desktop_connections::open_connection,
            desktop_connections::open_connect_window,
            desktop_connections::register_connection,
            desktop_connections::report_connection_status,
            desktop_connections::report_connection_unread,
            desktop_connections::report_connection_metrics,
            desktop_connections::rename_connection,
            desktop_connections::focus_connection,
            desktop_connections::close_connection,
            // 控制面查询与重启：左栏「可连实例」分组的数据源（`desktop_ctl` 头注释
            // 说明为什么这份 socket IO 不在共享层，以及为什么只做 list / restart）。
            desktop_ctl::ctl_list_instances,
            desktop_ctl::ctl_restart_instance,
        ])
        .on_window_event(|window, event| {
            // 窗口销毁 = 那条连接没了。只摘自己那条，并广播给剩下的窗口。
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let app = window.app_handle();
                if let Some(state) = app.try_state::<desktop_connections::ConnectionRegistry>() {
                    state.remove(window.label());
                    desktop_connections::broadcast(app);
                }
            }
        })
        .setup(move |app| {
            desktop_lifecycle::setup_tray(app);
            os_theme::spawn_linux_color_scheme_watcher(app.handle().clone());
            app.manage(crabmate_connect::SuggestedServerUrl::default());
            app.manage(crabmate_connect::AllowedServeOrigin::default());
            app.manage(desktop_connections::ConnectionRegistry::default());

            // 行尾读数的秒级推进（左栏「连接」区的在途耗时）。必须在 `manage` 之后：
            // 线程第一次醒来时注册表得已经就位，否则它会当成「应用正在收尾」直接退。
            desktop_connections::spawn_busy_ticker(app.handle().clone());
            // `connect_remote` 住在 crabmate-connect、注册表住在这里，依赖方向不允许反向引用，
            // 所以用闭包把「同一台 serve 是否已有窗口」这个查询注入过去。
            // 闭包持 `AppHandle` 再取 state：`ConnectionRegistry` 不是 `Clone`，
            // 而 `State<'_, T>` 借用 `App`，捕不进 `'static` 闭包。
            let probe_handle = app.handle().clone();
            app.manage(crabmate_connect::ExistingConnectionProbe::new(
                move |label: &str, authority: &str| {
                    probe_handle
                        .try_state::<desktop_connections::ConnectionRegistry>()
                        .and_then(|state| state.existing_window_for_authority(label, authority))
                },
            ));

            if let Err(e) = open_main_window(app.handle()) {
                desktop_log::error(&format!("[crabmate-desktop] startup failed: {e}"));
                if !skip_connect_page() {
                    app.dialog()
                        .message(format!(
                            "{e}\n\n请先在本机或远程启动 crabmate serve，再在连接页填写地址。"
                        ))
                        .title("CrabMate Desktop")
                        .kind(MessageDialogKind::Error)
                        .blocking_show();
                }
                return Err(e.into());
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build tauri app")
        .run(|_app_handle, _event| {
            // 壳不再持有后端子进程；Exit 无需额外回收。
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_state_flags_include_geometry() {
        let flags = desktop_window_state_flags();
        assert!(flags.contains(StateFlags::SIZE));
        assert!(flags.contains(StateFlags::POSITION));
        assert!(flags.contains(StateFlags::MAXIMIZED));
    }
}
