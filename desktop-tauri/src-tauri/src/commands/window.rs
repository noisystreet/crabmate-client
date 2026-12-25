//! 窗口控制与主题：这几个命令都作用于**发起 IPC 的那个窗口**。

use tauri::WebviewWindow;

use crate::desktop_lifecycle;
use crate::desktop_main_window;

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
pub(crate) fn set_window_decorations(
    window: WebviewWindow,
    decorations: bool,
) -> Result<(), String> {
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
pub(crate) fn window_minimize(app: tauri::AppHandle, window: WebviewWindow) -> Result<(), String> {
    if hides_to_tray(window.label(), desktop_lifecycle::tray_available(&app)) {
        window.hide().map_err(|e| e.to_string())
    } else {
        window.minimize().map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub(crate) fn window_toggle_maximize(window: WebviewWindow) -> Result<(), String> {
    if window.is_maximized().map_err(|e| e.to_string())? {
        window.unmaximize().map_err(|e| e.to_string())
    } else {
        window.maximize().map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub(crate) fn window_close(window: WebviewWindow) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

/// 与建窗逻辑一致：Linux 读 portal / gsettings / GTK / KDE；其它平台 `None`（前端用 matchMedia）。
#[tauri::command]
pub(crate) fn os_prefers_dark_theme() -> Option<bool> {
    crate::os_theme::os_prefers_dark_theme()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
