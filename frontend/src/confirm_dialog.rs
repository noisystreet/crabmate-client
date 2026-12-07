//! 浏览器 / Tauri / 移动 WebView 通用确认框。
//!
//! 桌面与 Android WebView 上 `window.confirm` 常无效或恒为 false；优先 Tauri 原生对话框，
//! 否则使用壳层内嵌确认框（由 [`register_shell_confirm`] 在启动时挂接）。

use std::cell::Cell;

use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_futures::JsFuture;

use crate::app::ide::confirm::{IdeConfirmSignals, ide_confirm_user};

#[wasm_bindgen(inline_js = r#"
// 唯一的 `__TAURI*` 探测在 `crate::tauri_shell`（#675）；这里只取它的结果。
// 名字统一叫 `tauriInvoke`：`scripts/check-tauri-ipc.sh` 按「`tauriInvoke` 后面紧跟
// 双引号字面量」提取前端调用了哪些命令，改名会让门禁把这条命令判成死命令。
function tauriInvoke(cmd, args) {
  const invoke = globalThis.__CM_SHELL_INVOKE__;
  if (typeof invoke !== "function") {
    throw new Error("shell invoke unavailable");
  }
  return invoke(cmd, args);
}

export function hasTauriInvokeForConfirm() {
  return typeof globalThis.__CM_SHELL_INVOKE__ === "function";
}

export function invokeTauriConfirmDialog(message) {
  return tauriInvoke("confirm_delete_session_via_dialog", { message });
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = hasTauriInvokeForConfirm)]
    fn has_tauri_invoke_for_confirm() -> bool;
    #[wasm_bindgen(js_name = invokeTauriConfirmDialog)]
    fn invoke_tauri_confirm_dialog(message: &str) -> js_sys::Promise;
}

thread_local! {
    static SHELL_CONFIRM: Cell<Option<IdeConfirmSignals>> = const { Cell::new(None) };
}

/// 在 App 启动时注册壳层确认框信号（可重复调用以覆盖）。
pub fn register_shell_confirm(signals: IdeConfirmSignals) {
    SHELL_CONFIRM.set(Some(signals));
}

async fn confirm_via_shell_or_window(message: &str, ok_label: &str, cancel_label: &str) -> bool {
    if let Some(signals) = SHELL_CONFIRM.get() {
        return ide_confirm_user(
            signals,
            message.to_string(),
            ok_label.to_string(),
            cancel_label.to_string(),
        )
        .await;
    }
    web_sys::window()
        .and_then(|w| w.confirm_with_message(message).ok())
        .unwrap_or(false)
}

/// 用户确认返回 `true`；取消或对话框不可用返回 `false`。
///
/// `ok_label` / `cancel_label` 仅用于壳层内嵌确认框；Tauri 原生对话框仍用系统默认按钮。
pub async fn confirm_user_message(message: &str, ok_label: &str, cancel_label: &str) -> bool {
    if has_tauri_invoke_for_confirm() {
        match JsFuture::from(invoke_tauri_confirm_dialog(message)).await {
            Ok(v) => return v.as_bool().unwrap_or(false),
            // 桥接/命令失败时回退壳层确认，避免删除静默无响应
            Err(_) => {
                return confirm_via_shell_or_window(message, ok_label, cancel_label).await;
            }
        }
    }
    confirm_via_shell_or_window(message, ok_label, cancel_label).await
}

/// 仅用页内确认框（不走 Tauri「删除会话」原生对话框），以便自定义按钮文案。
pub async fn confirm_in_page(message: &str, ok_label: &str, cancel_label: &str) -> bool {
    confirm_via_shell_or_window(message, ok_label, cancel_label).await
}
