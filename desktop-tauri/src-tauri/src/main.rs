#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// 原生对话框等一次性 channel 的 `let _ = tx.send(..)`：接收端若已放弃等待
// （用户取消 / 窗口关闭），`send` 必然失败且没有恢复手段，忽略是预期行为。

mod desktop_connections;
mod desktop_ctl;
mod desktop_lifecycle;
mod desktop_log;
mod desktop_main_window;
mod os_theme;

use crabmate_client_api::external_link::external_link_scheme_allowed;
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FilePath, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_window_state::StateFlags;
use url::Url;

pub(crate) fn desktop_window_state_flags() -> StateFlags {
    StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED
}

/// 连接页默认建议地址（本机常见 `serve` 端口；用户可改）。
const DEFAULT_SUGGESTED_SERVE_URL: &str = "http://127.0.0.1:8080/";

/// 自动化 / 显式跳过：不展示连接页，直接打开 **`CM_DESKTOP_SERVE_URL`**（须已有 `serve`）。
///
/// 同时是「无人工可点对话框」的信号：启动失败时不弹阻塞框，否则自动化会永远卡在那里。
pub(crate) fn skip_connect_page() -> bool {
    std::env::var("CM_DESKTOP_SKIP_CONNECT").is_ok_and(|v| !v.is_empty() && v != "0")
}

fn env_nonempty(name: &str) -> Option<String> {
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

/// 保存类命令的落盘上限：文本与图片共用一个值。
///
/// 上限在**两条**命令之间共享，而不是各自写一个 —— #688 的成因之一就是文本那条没有上限。
const MAX_SAVE_BYTES: usize = 16 * 1024 * 1024;

// 外链白名单在 `crabmate_client_api::external_link` —— 与 Web UI 的点击拦截共用一份，
// 免得两端各写一份清单漂移成「一边放行、一边拦住」。
//
// 这条命令仍**必须**独立再判一次：它绕过了 `opener:default` 那条 ACL（那条约束的是
// WebView 直接调插件 API），而 `open_external_url` 是本 crate 自己的命令去调 `opener()`。

fn check_save_size(bytes: usize) -> Result<(), String> {
    if bytes > MAX_SAVE_BYTES {
        return Err(format!(
            "save payload too large (limit {MAX_SAVE_BYTES} bytes)"
        ));
    }
    Ok(())
}

/// `FilePath` → 本地路径。
///
/// `origin` 只进报错文案：同一段转换在保存框与选目录框各有一份，用户看到的消息要能说清
/// 是哪个框出了问题。
fn file_path_to_path(file_path: FilePath, origin: &str) -> Result<std::path::PathBuf, String> {
    match file_path {
        FilePath::Path(path) => Ok(path),
        FilePath::Url(url) => url
            .to_file_path()
            .map_err(|_| format!("{origin} returned a non-file URL")),
    }
}

fn save_dialog_basename(name: &str) -> String {
    let Some(last) = name.rsplit(['/', '\\']).find(|s| !s.is_empty()) else {
        return String::new();
    };
    last.chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        .take(80)
        .collect()
}

/// 保存框预填名：清洗后什么都不剩时退回 `fallback`。
fn save_dialog_name(default_name: &str, fallback: &str) -> String {
    let name = save_dialog_basename(default_name);
    if name.is_empty() {
        fallback.to_string()
    } else {
        name
    }
}

/// 落盘放到阻塞线程池。
///
/// 两个保存命令都在 Tauri 的异步 executor 上跑，而一次 `std::fs::write` 最多要写
/// `MAX_SAVE_BYTES`（16 MiB）；磁盘慢时那几百毫秒里，同一 executor 上的其它
/// 命令（各窗口的 IPC）都得排队。处理方式与 `desktop_ctl` 的 ctl 命令一致。
async fn write_file_blocking(path: std::path::PathBuf, bytes: Vec<u8>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || std::fs::write(&path, bytes))
        .await
        .map_err(|e| format!("write task failed: {e}"))?
        .map_err(|e| format!("write file failed: {e}"))
}

/// 两条保存命令的共同骨架：大小预检 → 弹保存框 → 阻塞线程池落盘。`Ok(false)` = 用户取消。
///
/// 抽出骨架不只是去重：文件名清洗与大小上限现在**只存在这一条路径上**，新增保存类命令
/// 无从绕过。#688 的成因正是两条命令各写一遍 —— 较常用的文本那条因此漏了清洗与上限。
async fn save_via_dialog(
    app: tauri::AppHandle,
    suggested_name: &str,
    bytes: Vec<u8>,
) -> Result<bool, String> {
    check_save_size(bytes.len())?;
    let (tx, rx) = tokio::sync::oneshot::channel::<Option<FilePath>>();
    app.dialog()
        .file()
        .set_file_name(suggested_name)
        .save_file(move |picked| {
            let _ = tx.send(picked);
        });

    let picked = rx
        .await
        .map_err(|e| format!("save dialog channel failed: {e}"))?;
    let Some(file_path) = picked else {
        return Ok(false);
    };
    let path = file_path_to_path(file_path, "save dialog")?;
    write_file_blocking(path, bytes).await?;
    Ok(true)
}

#[tauri::command]
async fn save_text_file_via_dialog(
    app: tauri::AppHandle,
    default_name: String,
    content: String,
) -> Result<bool, String> {
    let name = save_dialog_name(&default_name, "crabmate.txt");
    save_via_dialog(app, &name, content.into_bytes()).await
}

#[tauri::command]
async fn save_bytes_file_via_dialog(
    app: tauri::AppHandle,
    default_name: String,
    content_base64: String,
) -> Result<bool, String> {
    let name = save_dialog_name(&default_name, "image.png");
    // 先解码再弹框：解码失败（含超限）不该让用户白选一次路径。
    let bytes = decode_save_payload(&content_base64)?;
    save_via_dialog(app, &name, bytes).await
}

fn decode_save_payload(content_base64: &str) -> Result<Vec<u8>, String> {
    // base64 长度预检：别为一个注定被拒的输入先分配两倍内存。
    if content_base64.len() > MAX_SAVE_BYTES.saturating_mul(2) {
        return Err("save payload too large".to_string());
    }
    let bytes = decode_save_base64(content_base64)?;
    check_save_size(bytes.len())?;
    Ok(bytes)
}

fn decode_save_base64(s: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .map_err(|e| format!("invalid base64: {e}"))
}

#[tauri::command]
async fn pick_workspace_folder_via_dialog(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel::<Option<FilePath>>();
    app.dialog().file().pick_folder(move |picked| {
        let _ = tx.send(picked);
    });

    let picked = rx
        .await
        .map_err(|e| format!("pick folder dialog channel failed: {e}"))?;

    Ok(match picked {
        None => None,
        Some(file_path) => Some(
            file_path_to_path(file_path, "pick folder")?
                .to_string_lossy()
                .into_owned(),
        ),
    })
}

#[tauri::command]
fn open_external_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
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

/// 托盘「退出」。业务 UI 没有对应入口 —— #675 删掉了从不被调用的 `quit_desktop_app` 命令。
pub(crate) fn request_desktop_quit(app: &tauri::AppHandle) {
    app.exit(0);
}

/// 与建窗逻辑一致：Linux 读 portal / gsettings / GTK / KDE；其它平台 `None`（前端用 matchMedia）。
#[tauri::command]
fn os_prefers_dark_theme() -> Option<bool> {
    os_theme::os_prefers_dark_theme()
}

/// 窗口控制命令一律作用于**发起 IPC 的那个窗口**：Tauri 2 会把调用方的 `WebviewWindow`
/// 注入进来，无需（也不该）按 label 反查。
///
/// 这四个命令曾经全部按 `MAIN_WINDOW_LABEL` 查窗口（#687）：多窗口下点「关闭」关掉的是
/// `main`、自己留在原地；`main` 已经关掉时返回 `Err("main window not found")`，而前端把
/// 结果丢给 `let _ =`，于是表现为「点了没反应」。去掉边框同理——每个窗口各自去掉自己的，
/// 不能只改 `main`。
///
/// 所以命名是 `window_*` 而不是 `main_window_*`：后者会被读成「进程级唯一窗口」，
/// 而 `MAIN_WINDOW_LABEL` 现在只用于进程级的事（生命周期 / 主题 / Bearer 分槽）。
#[tauri::command]
fn set_window_decorations(window: WebviewWindow, decorations: bool) -> Result<(), String> {
    window
        .set_decorations(decorations)
        .map_err(|e| e.to_string())
}

/// 「最小化」是否走隐藏到托盘。
///
/// **只对 `main` 成立**：托盘的「显示/隐藏」与左键动作都只切 `main`
/// （`desktop_lifecycle::toggle_main_window`，且 `main` 不在时连兜底也查不到窗口）。
/// 别的窗口藏起来就没有唤回路径 —— 而它可能就是最后一个窗口（关掉 `main` 之后），
/// 于是「应用在跑、托盘图标在、窗口回不来」。连接窗口因此退回普通任务栏最小化。
fn hides_to_tray(label: &str, tray_available: bool) -> bool {
    tray_available && label == desktop_main_window::MAIN_WINDOW_LABEL
}

#[tauri::command]
fn window_minimize(app: tauri::AppHandle, window: WebviewWindow) -> Result<(), String> {
    if hides_to_tray(window.label(), desktop_lifecycle::tray_available(&app)) {
        window.hide().map_err(|e| e.to_string())
    } else {
        window.minimize().map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn window_toggle_maximize(window: WebviewWindow) -> Result<(), String> {
    if window.is_maximized().map_err(|e| e.to_string())? {
        window.unmaximize().map_err(|e| e.to_string())
    } else {
        window.maximize().map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn window_close(window: WebviewWindow) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

#[tauri::command]
async fn confirm_delete_session_via_dialog(
    app: tauri::AppHandle,
    message: String,
) -> Result<bool, String> {
    let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
    app.dialog()
        .message(message)
        .title("确认删除会话")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "删除".to_string(),
            "取消".to_string(),
        ))
        .show(move |confirmed| {
            let _ = tx.send(confirmed);
        });
    rx.await
        .map_err(|e| format!("confirm dialog channel failed: {e}"))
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

fn main() {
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
            save_text_file_via_dialog,
            save_bytes_file_via_dialog,
            pick_workspace_folder_via_dialog,
            confirm_delete_session_via_dialog,
            open_external_url,
            set_window_decorations,
            window_minimize,
            window_toggle_maximize,
            window_close,
            os_prefers_dark_theme,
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
    use tauri_plugin_dialog::FilePath;
    use tauri_plugin_window_state::StateFlags;
    use url::Url;

    #[test]
    fn window_state_flags_include_geometry() {
        let flags = desktop_window_state_flags();
        assert!(flags.contains(StateFlags::SIZE));
        assert!(flags.contains(StateFlags::POSITION));
        assert!(flags.contains(StateFlags::MAXIMIZED));
    }

    /// 隐藏到托盘只对 `main` 成立（托盘只切 `main`）：其它窗口藏起来就唤不回来。
    #[test]
    fn only_the_main_window_hides_to_tray() {
        assert!(hides_to_tray(desktop_main_window::MAIN_WINDOW_LABEL, true));
        // 连接窗口（label 运行期分配，如 `prod-2`）：托盘能发现的只有 `main`。
        assert!(!hides_to_tray("prod", true));
        assert!(!hides_to_tray("prod-2", true));
        // 没有托盘：任何窗口都只是普通最小化（藏起来就真没了）。
        assert!(!hides_to_tray(
            desktop_main_window::MAIN_WINDOW_LABEL,
            false
        ));
    }

    #[test]
    fn save_dialog_basename_strips_path() {
        assert_eq!(save_dialog_basename("a/b/c.png"), "c.png");
        assert_eq!(save_dialog_basename("../x.png"), "x.png");
        assert!(save_dialog_basename("///").is_empty());
    }

    #[test]
    fn save_dialog_basename_keeps_cjk() {
        assert_eq!(save_dialog_basename("笔记/说明.txt"), "说明.txt");
        assert_eq!(save_dialog_basename("你好"), "你好");
    }

    /// 清洗后什么都不剩才走兜底：有名字时不能被兜底名盖掉用户的导出文件名。
    #[test]
    fn save_names_fall_back_only_when_nothing_survives_sanitising() {
        assert_eq!(save_dialog_name("notes/会话.md", "x.txt"), "会话.md");
        assert_eq!(save_dialog_name("", "x.txt"), "x.txt");
        assert_eq!(save_dialog_name("///", "x.txt"), "x.txt");
        // 全是非法字符：清洗完是空串，与「没给名字」等价。
        assert_eq!(save_dialog_name("<>", "x.txt"), "x.txt");
    }

    /// 边界：恰好等于上限放行，多一个字节即拒。
    #[test]
    fn save_size_is_capped_inclusively_at_the_limit() {
        assert!(check_save_size(0).is_ok());
        assert!(check_save_size(MAX_SAVE_BYTES).is_ok());
        assert!(check_save_size(MAX_SAVE_BYTES + 1).is_err());
    }

    #[test]
    fn a_file_url_becomes_a_local_path_and_a_remote_url_does_not() {
        let local = FilePath::Url(Url::parse("file:///tmp/x.txt").expect("用例应是合法 URL"));
        assert_eq!(
            file_path_to_path(local, "save dialog").expect("file: 可转换"),
            std::path::Path::new("/tmp/x.txt")
        );

        let remote = FilePath::Url(Url::parse("https://example.com/x").expect("用例应是合法 URL"));
        let error = file_path_to_path(remote, "pick folder").expect_err("非 file: 应拒绝");
        // 文案要能说清是哪个框出的问题：两个框共用这段转换。
        assert!(error.contains("pick folder"), "{error}");
        assert!(error.contains("non-file URL"), "{error}");
    }
}
