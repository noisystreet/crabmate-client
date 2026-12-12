//! CrabMate Desktop（Tauri WebView）壳层能力：检测与窗口装饰等。

use std::cell::Cell;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crabmate_client_api::connections::ConnectionStatus;

use crate::external_link::{
    EXTERNAL_LINK_SCHEMES, external_link_scheme, external_link_scheme_allowed,
    notify_unsupported_external_link,
};

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(inline_js = r#"
export function hasTauriInvoke() {
  const direct = globalThis.__TAURI__ && globalThis.__TAURI__.core && globalThis.__TAURI__.core.invoke;
  const internal = globalThis.__TAURI_INTERNALS__ && globalThis.__TAURI_INTERNALS__.invoke;
  return typeof direct === "function" || typeof internal === "function";
}

function tauriInvoke(cmd, args) {
  const invoke =
    (globalThis.__TAURI__ && globalThis.__TAURI__.core && globalThis.__TAURI__.core.invoke) ||
    (globalThis.__TAURI_INTERNALS__ && globalThis.__TAURI_INTERNALS__.invoke);
  if (typeof invoke !== "function") {
    throw new Error("Tauri invoke unavailable");
  }
  return invoke(cmd, args);
}

// #675：探测 `__TAURI__` / `__TAURI_INTERNALS__` 的代码**只此一份**。
// 其余模块的 inline_js 通过 `globalThis.__CM_SHELL_INVOKE__` 拿这个 invoke，
// 不再各自复制一遍探测（曾经散在 confirm_dialog / export / blob_io / 两个 api 模块里，
// 共 13 处）。模块求值在 wasm 实例化时完成，早于任何 UI 代码，所以初始化顺序无需关心。
//
// **只在真有 invoke 时才挂全局**（不是防御性写法，是语义要求）：各处 `has*Invoke()`
// 一律靠 `typeof globalThis.__CM_SHELL_INVOKE__ === "function"` 判断。若像最初那样无条件
// 挂 `tauriInvoke`（它自己永远是个函数），纯浏览器里「有原生对话框」「有安全密钥后端」
// 会全部变成 true —— 于是确认框走一条必然抛异常的路、LLM key / Web Bearer 误判为可持久化。
if (hasTauriInvoke()) {
  globalThis.__CM_SHELL_INVOKE__ = tauriInvoke;
}

// 窗口控制：命令名与函数名都不带 `main` —— 四个命令作用于**发起 IPC 的那个窗口**
// （壳侧注入 `WebviewWindow`，见 desktop 的 `set_window_decorations`）。多窗口下
// 「点关闭关掉的是 main」正是命名误导出来的 bug（#687）。
export function invokeTauriSetWindowDecorations(decorations) {
  return tauriInvoke("set_window_decorations", { decorations });
}

export function invokeTauriWindowMinimize() {
  return tauriInvoke("window_minimize", {});
}

export function invokeTauriWindowToggleMaximize() {
  return tauriInvoke("window_toggle_maximize", {});
}

export function invokeTauriWindowClose() {
  return tauriInvoke("window_close", {});
}

// 外链 scheme 白名单。**权威值由 Rust 在安装时下发**（`setExternalLinkSchemes`，来源
// `crabmate_client_api::external_link::EXTERNAL_LINK_SCHEMES`）—— JS 读不到 Rust 常量，
// 这里留一份同款默认值只为「注入尚未发生」时不至于 fail-open。
let cmExternalLinkSchemes = ["http", "https", "mailto", "tel"];

export function setExternalLinkSchemes(schemes) {
  if (Array.isArray(schemes) && schemes.length > 0) {
    cmExternalLinkSchemes = schemes.map((s) => String(s).toLowerCase());
  }
}

let externalLinkNoticeSink = null;

// 由 Rust 侧注入：白名单外的链接不交给系统打开，但要给用户一句话（#688 期望行为）。
export function setExternalLinkNoticeSink(cb) {
  externalLinkNoticeSink = typeof cb === "function" ? cb : null;
}

function reportUnsupportedExternalLink(scheme) {
  try {
    if (externalLinkNoticeSink) {
      externalLinkNoticeSink(String(scheme || ""));
    }
  } catch (_) {}
}

export function invokeTauriOpenExternalUrl(url) {
  const href = String(url || "");
  let scheme = "";
  try {
    scheme = new URL(href).protocol.replace(":", "").toLowerCase();
  } catch (_) {
    return Promise.resolve();
  }
  if (!cmExternalLinkSchemes.includes(scheme)) {
    // 白名单外**既不发 IPC、也不 window.open**：下面那个兜底会把壳刚拒掉的 URL
    // 再送一次，等于留着后门。只提示。
    reportUnsupportedExternalLink(scheme);
    return Promise.resolve();
  }
  const fallbackOpen = () => {
    try {
      window.open(href, "_blank");
    } catch (_) {}
  };
  try {
    const b = globalThis.CrabMateMobile;
    if (b && typeof b.openExternalUrl === "function") {
      b.openExternalUrl(href);
      return Promise.resolve();
    }
  } catch (_) {}
  try {
    return Promise.resolve(tauriInvoke("open_external_url", { url: href })).catch((err) => {
      // scheme 已在上面筛过，能走到这里的只有壳侧 I/O 失败：留条日志再兜底，别静默吞掉。
      console.warn("open_external_url failed", err);
      fallbackOpen();
    });
  } catch (err) {
    console.warn("open_external_url unavailable", err);
    fallbackOpen();
    return Promise.resolve();
  }
}

export function invokeTauriOsPrefersDarkTheme() {
  return tauriInvoke("os_prefers_dark_theme", {});
}

export function invokeTauriDisconnectRemote() {
  return tauriInvoke("disconnect_remote", {});
}

export function invokeTauriListConnections() {
  return tauriInvoke("list_connections", {});
}

export function invokeTauriRegisterConnection(apiBase, displayName) {
  return tauriInvoke("register_connection", {
    apiBase,
    displayName: displayName ?? null,
  });
}

export function invokeTauriFocusConnection(key) {
  return tauriInvoke("focus_connection", { key });
}

// 改本窗口那条连接行的显示名；空串表示清空 display_name（列表回退到 host:port）。
export function invokeTauriRenameConnection(name) {
  return tauriInvoke("rename_connection", { name });
}

// 上报本窗口的连接状态 / 未读：壳写注册表并广播给所有窗口（左栏「连接」区读它）。
// 状态用字符串字面量（`ConnectionStatus::as_str()`）而不是枚举对象：壳侧按 serde
// 的外部标记反序列化，两边的字面量必须逐字一致。
export function invokeTauriReportConnectionStatus(status) {
  return tauriInvoke("report_connection_status", { status });
}

export function invokeTauriReportConnectionUnread(unread) {
  return tauriInvoke("report_connection_unread", { unread });
}

// 行尾读数：上下文用量短文本 + 在途开关。秒数由壳按 started_at 自己推进 ——
// 这里只报「进入 / 离开在途」与「用量变了」，不要每秒发一次。
export function invokeTauriReportConnectionMetrics(context, busy) {
  return tauriInvoke("report_connection_metrics", {
    context: context ?? null,
    busy,
  });
}

// 只开一个连接页窗口（连哪台 serve 由用户在新窗口里选）；不带基址。
export function invokeTauriOpenConnectWindow(displayName) {
  return tauriInvoke("open_connect_window", {
    displayName: displayName ?? null,
  });
}

// 控制面里**声明过的**实例（只读）。没跑 `crabmatectl supervise --socket` 时返回 []，
// 与「没有可连实例」同义 —— 调用方不要把它当错误显示。
export function invokeTauriCtlListInstances() {
  return tauriInvoke("ctl_list_instances", {});
}

// 重启一条实例（ctl 的 restart）。**同步 op**：壳侧可能占满 50 s，别在 UI 线程上等。
// grace / timeout 传 null 表示用 Server 的默认（各 10 s）；和不得超过 50 s，超了由 Server 拒绝。
export function invokeTauriCtlRestartInstance(name, grace, timeout) {
  return tauriInvoke("ctl_restart_instance", {
    name,
    grace: grace ?? null,
    timeout: timeout ?? null,
  });
}

// 按地址开一条新连接。已有 `open_connection` 命令；控制面「连接」按钮用它，
// 语义与 TUI 的 `/lane attach` 等价：同一台 serve 撞 authority 时壳只聚焦既有窗口。
export function invokeTauriOpenConnection(apiBase, displayName) {
  return tauriInvoke("open_connection", {
    apiBase,
    displayName: displayName ?? null,
  });
}

// 关掉某条连接窗口。Desktop 的「断开」就是它（关窗 = 注销，没有中间态）。
export function invokeTauriCloseConnection(key) {
  return tauriInvoke("close_connection", { key });
}

// 返回 Promise<unlisten|null>。null 表示这个壳没有 event 能力（浏览器 / 老壳），
// 调用方据此退化为「只读一次名单」，而不是当成错误。
export function listenTauriConnectionsChanged(cb) {
  const ev = globalThis.__TAURI__ && globalThis.__TAURI__.event;
  if (!ev || typeof ev.listen !== "function") {
    return Promise.resolve(null);
  }
  return ev.listen("connections_changed", (payload) => {
    cb(JSON.stringify(payload.payload));
  });
}

export function installChatExternalLinkHandler() {
  if (globalThis.__crabmateChatExternalLinkHandlerInstalled) {
    return;
  }
  globalThis.__crabmateChatExternalLinkHandlerInstalled = true;
  document.addEventListener(
    "click",
    (ev) => {
      const target = ev.target;
      if (!target || typeof target.closest !== "function") {
        return;
      }
      const anchor = target.closest("a[href]");
      if (!anchor) {
        return;
      }
      const raw = anchor.getAttribute("href");
      if (!raw || raw.startsWith('#')) {
        return;
      }
      let parsed;
      try {
        parsed = new URL(raw, window.location.href);
      } catch {
        return;
      }
      if (parsed.origin === window.location.origin) {
        return;
      }
      // 白名单外的 scheme 也由这里接管：交给 WebView 去导航的话，导航守卫只会静默
      // `false`（`desktop_main_window.rs` 的 `on_main_navigation`），用户看到的是
      // 「点了没反应」。所以先吞掉点击，再决定是打开还是提示（#688）。
      const scheme = parsed.protocol.replace(":", "").toLowerCase();
      ev.preventDefault();
      ev.stopPropagation();
      if (!cmExternalLinkSchemes.includes(scheme)) {
        reportUnsupportedExternalLink(scheme);
        return;
      }
      void invokeTauriOpenExternalUrl(parsed.href);
    },
    true
  );
}
"#)]
#[cfg(target_arch = "wasm32")]
extern "C" {
    #[wasm_bindgen(js_name = hasTauriInvoke)]
    fn has_tauri_invoke() -> bool;
    #[wasm_bindgen(js_name = invokeTauriSetWindowDecorations)]
    fn invoke_tauri_set_window_decorations(decorations: bool) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriWindowMinimize)]
    fn invoke_tauri_window_minimize() -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriWindowToggleMaximize)]
    fn invoke_tauri_window_toggle_maximize() -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriWindowClose)]
    fn invoke_tauri_window_close() -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriOpenExternalUrl)]
    fn invoke_tauri_open_external_url(url: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriOsPrefersDarkTheme)]
    fn invoke_tauri_os_prefers_dark_theme() -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriDisconnectRemote)]
    fn invoke_tauri_disconnect_remote() -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriListConnections)]
    fn invoke_tauri_list_connections() -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriRegisterConnection)]
    fn invoke_tauri_register_connection(
        api_base: &str,
        display_name: Option<String>,
    ) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriFocusConnection)]
    fn invoke_tauri_focus_connection(key: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriRenameConnection)]
    fn invoke_tauri_rename_connection(name: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriReportConnectionStatus)]
    fn invoke_tauri_report_connection_status(status: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriReportConnectionUnread)]
    fn invoke_tauri_report_connection_unread(unread: bool) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriReportConnectionMetrics)]
    fn invoke_tauri_report_connection_metrics(
        context: Option<String>,
        busy: bool,
    ) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriCtlListInstances)]
    fn invoke_tauri_ctl_list_instances() -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriCtlRestartInstance)]
    fn invoke_tauri_ctl_restart_instance(
        name: &str,
        grace: Option<f64>,
        timeout: Option<f64>,
    ) -> js_sys::Promise;
    #[wasm_bindgen(js_name = invokeTauriCloseConnection)]
    fn invoke_tauri_close_connection(key: &str) -> js_sys::Promise;
    #[wasm_bindgen(js_name = listenTauriConnectionsChanged)]
    fn listen_tauri_connections_changed(cb: &js_sys::Function) -> js_sys::Promise;
    #[wasm_bindgen(js_name = installChatExternalLinkHandler)]
    fn install_chat_external_link_handler();
    #[wasm_bindgen(js_name = setExternalLinkNoticeSink)]
    fn set_external_link_notice_sink(cb: &js_sys::Function);
    #[wasm_bindgen(js_name = setExternalLinkSchemes)]
    fn set_external_link_schemes(schemes: &js_sys::Array);
}

// Native stubs for non-wasm targets (tests / SSR)
#[cfg(not(target_arch = "wasm32"))]
fn has_tauri_invoke() -> bool {
    false
}
#[cfg(not(target_arch = "wasm32"))]
fn install_chat_external_link_handler() {}
#[cfg(not(target_arch = "wasm32"))]
fn set_external_link_notice_sink(_: &js_sys::Function) {}
#[cfg(not(target_arch = "wasm32"))]
fn set_external_link_schemes(_: &js_sys::Array) {}
#[cfg(not(target_arch = "wasm32"))]
fn invoke_tauri_set_window_decorations(_: bool) -> js_sys::Promise {
    js_sys::Promise::resolve(&wasm_bindgen::JsValue::UNDEFINED)
}
#[cfg(not(target_arch = "wasm32"))]
fn invoke_tauri_window_minimize() -> js_sys::Promise {
    js_sys::Promise::resolve(&wasm_bindgen::JsValue::UNDEFINED)
}
#[cfg(not(target_arch = "wasm32"))]
fn invoke_tauri_window_toggle_maximize() -> js_sys::Promise {
    js_sys::Promise::resolve(&wasm_bindgen::JsValue::UNDEFINED)
}
#[cfg(not(target_arch = "wasm32"))]
fn invoke_tauri_window_close() -> js_sys::Promise {
    js_sys::Promise::resolve(&wasm_bindgen::JsValue::UNDEFINED)
}
#[cfg(not(target_arch = "wasm32"))]
fn invoke_tauri_open_external_url(_: &str) -> js_sys::Promise {
    js_sys::Promise::resolve(&wasm_bindgen::JsValue::UNDEFINED)
}
#[cfg(not(target_arch = "wasm32"))]
fn invoke_tauri_os_prefers_dark_theme() -> js_sys::Promise {
    js_sys::Promise::resolve(&wasm_bindgen::JsValue::NULL)
}
#[cfg(not(target_arch = "wasm32"))]
fn invoke_tauri_disconnect_remote() -> js_sys::Promise {
    js_sys::Promise::resolve(&wasm_bindgen::JsValue::UNDEFINED)
}

/// 非 wasm（测试 / SSR）下切窗口是 no-op。
///
/// `list` / `register` / `listen` 全部由 `#[cfg(target_arch = "wasm32")]` 的
/// `install_connections_feed` 独占调用，host 目标上给它们留 stub 只会变成 dead code
/// （`-D warnings` 直接拒），所以这里干脆不定义。
///
/// 但 `focus` / `rename` 与三个 `report_*` 必须留着：它们由**两个目标下都会编译**的代码调用
/// （`view!` 的点击处理、`app_shell_effects::connection_report` 的 `Effect`），
/// 而那条 effect 在 host 上第一条判断就是 `tauri_shell_available()`，不会真的走到这里。
#[cfg(not(target_arch = "wasm32"))]
pub fn tauri_focus_connection(_: &str) {}

#[cfg(not(target_arch = "wasm32"))]
pub fn tauri_report_connection_status(_: ConnectionStatus) {}

#[cfg(not(target_arch = "wasm32"))]
pub fn tauri_report_connection_unread(_: bool) {}

#[cfg(not(target_arch = "wasm32"))]
pub fn tauri_report_connection_metrics(_: Option<String>, _: bool) {}

/// 是否在 **桌面** Tauri WebView 内运行。
/// Android 远程薄客户端虽可能注入 `__TAURI__`，但无本机选目录等桌面命令，须视为非桌面壳。
#[must_use]
pub fn tauri_shell_available() -> bool {
    if crate::mobile_remote::mobile_remote_client() {
        return false;
    }
    has_tauri_invoke()
}

async fn tauri_invoke_void(promise: js_sys::Promise) -> Result<(), String> {
    JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

/// 隐藏系统标题栏（保留应用内最小化/最大化/关闭按钮）。
///
/// 作用于**当前窗口**（IPC 注入调用方 `WebviewWindow`）：每个窗口各自的装饰状态。
pub async fn tauri_set_window_decorations(decorations: bool) -> Result<(), String> {
    tauri_invoke_void(invoke_tauri_set_window_decorations(decorations)).await
}

/// Tauri 启动后始终使用无边框窗口（会话与 IDE 模式一致）。
///
/// 调用方是**当前窗口**的业务 UI，所以这里只去自己的边框：多窗口下各自去各自的。
pub fn tauri_apply_frameless_window_chrome() {
    if !tauri_shell_available() {
        return;
    }
    install_external_link_handler();
    spawn_local(async move {
        let _ = tauri_set_window_decorations(false).await;
    });
}

/// 安装聊天区外链点击处理（桌面 Tauri / 移动端原生桥均可；幂等）。
pub fn ensure_external_link_handler() {
    install_external_link_handler();
}

/// 点击拦截 + JS 侧要用的两个桥（权威 scheme 清单、不支持链接的回传）一次装好 ——
/// 两处调用点因此只需记一个名字。
fn install_external_link_handler() {
    install_chat_external_link_handler();
    install_external_link_js_bridges();
}

/// 把 Rust 侧的权威 scheme 清单下发给 JS，并接回「不支持的外链」事件。
///
/// 清单只此一份（`crabmate_client_api::external_link`）：JS 里那份默认值只兜底「注入尚未
/// 发生」的时刻，真正的判定以这里下发的为准 —— 否则两处手写副本漂移时没有任何信号。
///
/// `forget()` 是刻意的 —— 回调与页面同寿，且安装本身幂等（下面的 `INSTALLED`）。
#[cfg(target_arch = "wasm32")]
fn install_external_link_js_bridges() {
    use wasm_bindgen::{JsCast as _, JsValue};

    thread_local! {
        static INSTALLED: Cell<bool> = const { Cell::new(false) };
    }
    INSTALLED.with(|installed| {
        if installed.get() {
            return;
        }
        installed.set(true);

        let schemes = js_sys::Array::new();
        for scheme in EXTERNAL_LINK_SCHEMES {
            schemes.push(&JsValue::from_str(scheme));
        }
        set_external_link_schemes(&schemes);

        let cb = wasm_bindgen::closure::Closure::<dyn FnMut(String)>::new(|scheme: String| {
            notify_unsupported_external_link(&scheme);
        });
        set_external_link_notice_sink(cb.as_ref().unchecked_ref());
        cb.forget();
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn install_external_link_js_bridges() {}

fn tauri_spawn_window_action(f: fn() -> js_sys::Promise) {
    if !tauri_shell_available() {
        return;
    }
    spawn_local(async move {
        let _ = tauri_invoke_void(f()).await;
    });
}

/// 最小化当前窗口（Tauri）。
pub fn tauri_window_minimize() {
    tauri_spawn_window_action(invoke_tauri_window_minimize);
}

/// 切换当前窗口最大化（Tauri）。
pub fn tauri_window_toggle_maximize() {
    tauri_spawn_window_action(invoke_tauri_window_toggle_maximize);
}

/// 关闭当前窗口（Tauri）。
pub fn tauri_window_close() {
    tauri_spawn_window_action(invoke_tauri_window_close);
}

/// 导航回连接页（桌面 `disconnect_remote`）。
pub fn tauri_disconnect_remote() {
    if !tauri_shell_available() {
        return;
    }
    spawn_local(async move {
        let _ = tauri_invoke_void(invoke_tauri_disconnect_remote()).await;
    });
}

/// 读一次全部连接名单（桌面多窗口协调面 `list_connections`）。
///
/// 壳返回的是**快照数组**（`Vec<ConnectionSnapshot>` 经 serde → JS 数组），不是 JSON
/// 文本，所以这里先 `JSON.stringify` 成文本再交出去：结构仍由
/// `crabmate_client_api::connections::ConnectionSnapshot` 定义，解析属于调用方。
///
/// 为什么不把 `JsValue` 直接交给调用方：`parse_connection_list` 收 `&str`，非 wasm 目标
/// 上的 `cargo test` 也跑同一条解析；改用 `serde-wasm-bindgen` 解析 `JsValue` 会为一条
/// 首帧多引一个依赖。**别把 `as_string()` 单独当成功路径** —— 壳返回数组时它恒为
/// `None`，历史上正是这一条让左栏连接区永远空白（见 `install_connections_feed`）。
#[cfg(target_arch = "wasm32")]
pub async fn tauri_list_connections_json() -> Result<String, String> {
    if !tauri_shell_available() {
        return Err("not in tauri shell".to_string());
    }
    let value = JsFuture::from(invoke_tauri_list_connections())
        .await
        .map_err(|e| format!("{e:?}"))?;
    // 老壳若本来就回文本，原样透传（这是唯一跳过 stringify 的快路径）。
    if let Some(text) = value.as_string() {
        return Ok(text);
    }
    // `null` / `undefined` = 这个壳不认识这个命令：按空名单处理，与「没有连接」同义
    // （空表会退回单条 chip，而「不知道」不该被当成错误）。
    if value.is_null() || value.is_undefined() {
        return Ok("[]".to_string());
    }
    let text: String = js_sys::JSON::stringify(&value)
        .map_err(|e| format!("list_connections result not serializable: {e:?}"))?
        .into();
    Ok(text)
}

/// 订阅 `connections_changed`；回调收到 JSON 文本。
///
/// 返回 `Ok(None)` = 这个壳没有 event 能力（浏览器 / 老壳），调用方应退化为「只读一次
/// 名单」，**不要**当成错误。注册成功返回 `Ok(Some(unlisten))` —— 调用方**必须**在
/// 卸载时调用它：否则回调会继续 `set` 一个已经 drop 的 signal。
#[cfg(target_arch = "wasm32")]
pub async fn tauri_listen_connections_changed(
    cb: js_sys::Function,
) -> Result<Option<wasm_bindgen::JsValue>, String> {
    if !tauri_shell_available() {
        return Ok(None);
    }
    let value = JsFuture::from(listen_tauri_connections_changed(&cb))
        .await
        .map_err(|e| format!("{e:?}"))?;
    if value.is_null() || value.is_undefined() {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

/// 把自己的连接登记进壳的协调面（`register_connection`）。
///
/// 没有这一步，注册表里就只有「用 `open_connection` 开出来的窗口」—— main 窗口自己在
/// 名单里缺席，于是列表永远只有一条（或干脆不切列表）。幂等：重复调用是覆盖，无害。
///
/// 返回 `Result` 而不是 fire-and-forget：调用方要**先登记再取名单**，顺序反了会读到
/// 一份不含自己的列表，`len` 永远差一条。
#[cfg(target_arch = "wasm32")]
pub async fn tauri_register_connection(
    api_base: &str,
    display_name: Option<&str>,
) -> Result<(), String> {
    if !tauri_shell_available() || api_base.trim().is_empty() {
        return Ok(());
    }
    tauri_invoke_void(invoke_tauri_register_connection(
        api_base,
        display_name.map(str::to_string),
    ))
    .await
}

/// 切到某条连接对应的窗口（`focus_connection`）。
#[cfg(target_arch = "wasm32")]
pub fn tauri_focus_connection(key: &str) {
    if !tauri_shell_available() {
        return;
    }
    let key = key.to_string();
    spawn_local(async move {
        let _ = tauri_invoke_void(invoke_tauri_focus_connection(&key)).await;
    });
}

/// 改**本窗口这条**连接的显示名（壳的 `rename_connection`）。
///
/// 只改自己：壳侧那条命令收的是发起窗口自己的 label，没有「改别的窗口那一行」的路径，
/// 所以界面上这个入口只出现在 `is_active` 那行（`nav_rail_connections`）。
///
/// 空名会把 `display_name` 清空，列表那行随 `connection_display_name` 回退到 `host:port`
/// —— 这就是「恢复默认名」，不需要第二条命令。
///
/// fire-and-forget：失败只意味着名字没变，用户能再点一次（与 [`tauri_close_connection`]
/// 同一取舍）。名字不落盘，活到本次运行结束（口径见 issue #415）。
#[cfg(target_arch = "wasm32")]
pub fn tauri_rename_connection(name: &str) {
    if !tauri_shell_available() {
        return;
    }
    let name = name.to_string();
    spawn_local(async move {
        let _ = tauri_invoke_void(invoke_tauri_rename_connection(&name)).await;
    });
}

/// 上报本窗口的连接状态（壳的 `report_connection_status`）。
///
/// fire-and-forget：这是一次**显示层**上报，失败只意味着左栏那行的字形不更新，而
/// 调用它的是一条 `Effect`（没有交互点，也没有能显示错误的位置）。系统通知由壳在
/// 「刚进入等审批」那个边沿自己判 —— 这里只如实上报当前值，不在前端重复判边沿。
#[cfg(target_arch = "wasm32")]
pub fn tauri_report_connection_status(status: ConnectionStatus) {
    if !tauri_shell_available() {
        return;
    }
    let literal = status.as_str();
    spawn_local(async move {
        let _ = tauri_invoke_void(invoke_tauri_report_connection_status(literal)).await;
    });
}

/// 上报本窗口的未读标记（壳的 `report_connection_unread`）。
#[cfg(target_arch = "wasm32")]
pub fn tauri_report_connection_unread(unread: bool) {
    if !tauri_shell_available() {
        return;
    }
    spawn_local(async move {
        let _ = tauri_invoke_void(invoke_tauri_report_connection_unread(unread)).await;
    });
}

/// 上报本窗口的行尾读数（壳的 `report_connection_metrics`）。
///
/// fire-and-forget，与两个 `report_*` 同一个理由：这是一次显示层上报，失败只意味着左栏
/// 行尾不更新，而调用它的是一条 `Effect`（没有能显示错误的位置）。
///
/// **不要每秒调它**：秒数由壳按 `started_at` 推进（`spawn_busy_ticker`），这里只在
/// 「进入 / 离开在途」与「上下文用量变了」时各报一次 —— 每秒 IPC 会让每个窗口每秒多跑
/// 一次序列化，而读数并不会更准。
#[cfg(target_arch = "wasm32")]
pub fn tauri_report_connection_metrics(context: Option<String>, busy: bool) {
    if !tauri_shell_available() {
        return;
    }
    spawn_local(async move {
        let _ = tauri_invoke_void(invoke_tauri_report_connection_metrics(context, busy)).await;
    });
}

/// Tauri `invoke` 的 rejection → 给用户看的一句话。
///
/// 壳侧命令回的是 `Err(String)`，到 JS 就被包成 **`JsValue` 里的一层字符串**；
/// 直接 `{e:?}` 会把这个类型名也写进界面（「重启 worker2 失败：JsValue("…")」）。
/// 取字符串本体，真拿不到（非字符串 rejection）才退回 Debug。
#[cfg(target_arch = "wasm32")]
fn js_error_text(err: wasm_bindgen::JsValue) -> String {
    err.as_string().unwrap_or_else(|| format!("{err:?}"))
}

/// 控制面里声明过的实例（JSON 文本）。
///
/// 与 [`tauri_list_connections_json`] 同一套约定：壳回 `Vec<CtlInstance>`（JS 数组），
/// 所以**不能**只试 `as_string()`；`null` / `undefined` 当空表 —— 老壳不认识这条命令，
/// 而「不认识」与「本机没有可连实例」在界面上是同一件事（一块空分组）。
#[cfg(target_arch = "wasm32")]
pub async fn tauri_ctl_list_instances_json() -> Result<String, String> {
    if !tauri_shell_available() {
        return Err("not in tauri shell".to_string());
    }
    let value = JsFuture::from(invoke_tauri_ctl_list_instances())
        .await
        .map_err(js_error_text)?;
    if let Some(text) = value.as_string() {
        return Ok(text);
    }
    if value.is_null() || value.is_undefined() {
        return Ok("[]".to_string());
    }
    let text: String = js_sys::JSON::stringify(&value)
        .map_err(|e| format!("ctl_list_instances result not serializable: {e:?}"))?
        .into();
    Ok(text)
}

/// 重启一条实例（左栏「可连实例」那行的「重启」）。
///
/// 回的是壳序列化后的 `RestartOutcome` JSON 文本，**不是** `bool`：`restarted` 与
/// `notes` 都要给用户看（`notes` 是「env 丢了 / profile 漂移」的唯一出口）。
///
/// **这个调用可能占满 50 s**（ctl 的 `restart` 是同步 op）：只能在 `spawn_local` 里 await，
/// 界面上要有在途标记，否则看起来就是点了一下没反应。
///
/// 失败（壳回 `Err(String)`）会变成 `Err(..)`，其中已含 Server 的 `code`。
#[cfg(target_arch = "wasm32")]
pub async fn tauri_ctl_restart_instance_json(name: &str) -> Result<String, String> {
    if !tauri_shell_available() {
        return Err("not in tauri shell".to_string());
    }
    // `None` → JS `null` → 壳侧 `Option<u64>` = None（Server 默认各 10 s）。
    let value = JsFuture::from(invoke_tauri_ctl_restart_instance(name, None, None))
        .await
        .map_err(js_error_text)?;
    if let Some(text) = value.as_string() {
        return Ok(text);
    }
    let text: String = js_sys::JSON::stringify(&value)
        .map_err(|e| format!("ctl_restart_instance result not serializable: {e:?}"))?
        .into();
    Ok(text)
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn tauri_ctl_restart_instance_json(_: &str) -> Result<String, String> {
    Err("not in tauri shell".to_string())
}

/// 关掉一条连接窗口（Desktop 的「断开」= 关窗 = 注销）。
///
/// fire-and-forget：失败只意味着那个窗口还在，用户能再点一次；调用方是点击处理，
/// 没有能显示错误的稳定位置。
#[cfg(target_arch = "wasm32")]
pub fn tauri_close_connection(key: &str) {
    if !tauri_shell_available() {
        return;
    }
    let key = key.to_string();
    spawn_local(async move {
        let _ = tauri_invoke_void(invoke_tauri_close_connection(&key)).await;
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub fn tauri_close_connection(_: &str) {}

/// 非 wasm 下改名是 no-op（入口只在桌面壳里渲染，见 `tauri_shell_available`）。
#[cfg(not(target_arch = "wasm32"))]
pub fn tauri_rename_connection(_: &str) {}

/// 在系统默认浏览器中打开 URL。
///
/// 优先级：Android `CrabMateMobile.openExternalUrl` → 桌面 Tauri `open_external_url` → `window.open`。
///
/// 只放行 [`crate::external_link`] 的白名单：聊天区要渲染模型输出的 markdown，把 `file://` /
/// `smb://` / `javascript:` 交给系统处理器，等于让一次「渲染」变成一次「本地路径外发」。
/// 调用方不只有 markdown（设置页 / GitHub 登录也走这里），所以判定放在这个公共入口，
/// 而不是只放在点击拦截器里。
pub fn tauri_open_external_url(url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    if !external_link_scheme_allowed(url) {
        notify_unsupported_external_link(&external_link_scheme(url).unwrap_or_default());
        return;
    }
    if crate::mobile_remote::mobile_remote_open_external_url(url) {
        return;
    }
    if !tauri_shell_available() {
        if let Some(window) = web_sys::window() {
            let _ = window.open_with_url_and_target(url, "_blank");
        }
        return;
    }
    let url = url.to_string();
    spawn_local(async move {
        // JS 桥已在 invoke 失败时 `window.open`；此处再兜底一次，避免 Promise 被吞掉。
        if tauri_invoke_void(invoke_tauri_open_external_url(&url))
            .await
            .is_err()
        {
            if let Some(window) = web_sys::window() {
                let _ = window.open_with_url_and_target(&url, "_blank");
            }
        }
    });
}

/// 拉取桌面侧 OS 明暗提示并写入 [`crate::app_prefs::set_tauri_os_prefers_dark_hint`]。
/// 返回 `Some(dark)` 表示 Linux 侧有明确结果；非 Tauri / 非 Linux 为 `None`。
pub async fn tauri_fetch_os_prefers_dark_hint() -> Option<bool> {
    if !tauri_shell_available() {
        return None;
    }
    let value = JsFuture::from(invoke_tauri_os_prefers_dark_theme())
        .await
        .ok()?;
    if value.is_null() || value.is_undefined() {
        crate::app_prefs::set_tauri_os_prefers_dark_hint(None);
        return None;
    }
    let dark = value.as_bool()?;
    crate::app_prefs::set_tauri_os_prefers_dark_hint(Some(dark));
    Some(dark)
}

#[cfg(test)]
mod tests {
    /// 每个 `wasm_bindgen` 的 `js_name` 绑定，在 inline JS 里都必须有同名 `export`。
    ///
    /// wasm-bindgen 不校验 `inline_js` 模块的导出名：声明了却没有对应的
    /// `export function`，编译期照常通过，只有真正加载 wasm 时才会
    /// `does not provide an export named ...` —— 表现是首帧白屏。2026-11-13 的
    /// `invokeTauriRenameConnection` 就是这样漏的，30 个 mock E2E 全挂在「等 composer 出现」。
    #[test]
    fn every_js_name_binding_is_exported_by_inline_js() {
        const SRC: &str = include_str!("tauri_shell.rs");
        const ATTR: &str = "#[wasm_bindgen(js_name = ";

        let mut missing = Vec::new();
        for chunk in SRC.split(ATTR).skip(1) {
            let name: String = chunk
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            // 只认真正的属性（`js_name = Name)]`），跳过文档里出现的同名字样。
            if !chunk[name.len()..].starts_with(")]") {
                continue;
            }
            let exported = SRC.contains(&format!("export function {name}("))
                || SRC.contains(&format!("export const {name}"));
            if !exported {
                missing.push(name);
            }
        }

        assert!(
            missing.is_empty(),
            "inline JS 缺少这些导出：{missing:?}（加载 wasm 时会首帧白屏）"
        );
    }
}
