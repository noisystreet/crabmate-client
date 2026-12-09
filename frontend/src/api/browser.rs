//! 浏览器侧共享：`window` / 受保护 API 的鉴权头 / API 基址。
//!
//! Web API Bearer 须同时存在于：
//! - **服务端** `CM_WEB_API_BEARER_TOKEN` / `web_api_bearer_token`（校验用）
//! - **本页**内存：请求头 `Authorization` / `X-API-Key`
//!
//! 持久化：
//! - **官方壳**：仅本机钥匙串 / Android Keystore（见 [`super::web_api_bearer_local`]）；**禁止**明文 `localStorage`
//! - **纯浏览器**：可选 `localStorage` 引导键（弱存储）
//!
//! 与侧栏「模型 API 密钥」(`client_llm`，本机钥匙串/Keystore) 不是同一字段。
//!
//! **API 基址**（路径 A Phase 2）：空 = 同 Origin 相对路径；非空时拼到 `/chat/stream` 等路径前。
//! 可选构建期默认：`option_env!("CRABMATE_API_BASE")`。
//! - **键缺失**：用构建期默认。
//! - **键存在**（含显式空串）：以 localStorage 为准（清空后不再回落到构建期默认）。

use std::cell::RefCell;

use web_sys::{Headers, Window};

use super::connection_scope;
use super::storage_scope;

// 键名只有一处来源（[`super::storage_scope`]）：它们要和「本页属于哪个连接」组合成
// 分域键，散开定义就会出现「一个键分了域、另一个没分」的半迁移状态。
pub(crate) use super::storage_scope::{API_BASE_URL_KEY, WEB_API_BEARER_TOKEN_KEY};

thread_local! {
    /// 壳内 GitHub user token（由 `github_secrets_local` 水合）；浏览器路径保持空，靠 Cookie。
    ///
    /// 留在本模块而不进 [`connection_scope`]：它属于**账号**，不属于某台 `serve` ——
    /// 换一条连接不该把 Device Flow 的结果丢掉。
    static REQUEST_GITHUB_TOKEN: RefCell<String> = const { RefCell::new(String::new()) };
}

pub fn window() -> Option<Window> {
    web_sys::window()
}

fn write_local_storage_item(key: &str, value: &str) {
    let Some(w) = window() else {
        return;
    };
    let Ok(Some(storage)) = w.local_storage() else {
        return;
    };
    let t = value.trim();
    if t.is_empty() {
        let _ = storage.remove_item(key);
    } else {
        let _ = storage.set_item(key, t);
    }
}

/// 基址指纹（读内存里的 scope，**不**触发磁盘读取）。
///
/// 「除基址以外」的连接绑定键用它定域：那些键的域依赖基址，而基址本身要读盘。基址键
/// 因此单独走锚（见 [`read_api_base_local_storage_raw_on`]），其余键读内存里已决定的
/// 基址 —— 否则就是「读基址要先知道基址」的循环。
///
/// #558 项 7 起它只以**显式 holder** 形式存在：指纹属于某一条 lane（钥匙串槽位与
/// `localStorage` 域都按它分域），读 `ACTIVE` 的零参口会让后台 lane 拿到前台的指纹。
///
/// 零参路径原本隐含一步「先把基址水合出来」，这里必须复现 —— 否则拿一份还没定基址的
/// holder 算指纹会得到「同 Origin」，把别台的值读成自己的（#558 记录的那个坑）。
/// 只对 ACTIVE 那一份补这步：别的 lane 的基址由它自己的启动路径决定，跨 lane 顺手
/// 水合别人等于把「这条 lane 连的是谁」改掉了。
#[must_use]
pub(crate) fn current_conn_fp_on(holder: &connection_scope::ScopeHolder) -> String {
    if !holder.is_base_settled() && connection_scope::is_active(holder) {
        hydrate_api_base_once_on(holder);
    }
    // 契约：**非前台**的 holder 必须已由它自己的启动路径定过基址。没有这道断言时，
    // 一条还没 `set_api_base` 的后台 lane 会拿空基址算出「同 Origin」的指纹 —— 于是
    // 静默读写到错误的分域键与钥匙串槽位，症状是「配置/凭据串了台」，离原因很远。
    debug_assert!(
        holder.is_base_settled(),
        "非前台的 holder 必须先 set_api_base（或水合）再读写分域键"
    );
    crabmate_client_api::connection_scope::api_base_fingerprint(&holder.api_base())
}

fn local_storage() -> Option<web_sys::Storage> {
    window()?.local_storage().ok().flatten()
}

/// 写一个条目（空值 = 删除该键），与 `write_local_storage_item` 同口径但复用已取的
/// `storage`，避免一次写多个键时反复 `local_storage()`。
fn write_item(storage: &web_sys::Storage, key: &str, value: &str) {
    let t = value.trim();
    if t.is_empty() {
        let _ = storage.remove_item(key);
    } else {
        let _ = storage.set_item(key, t);
    }
}

/// 读**指定 holder** 存储域里的一个键（#558 项 3b）。
///
/// 连接分域读：连接级键（`base#label@fp`）优先；缺失才回落到一级键（`base#label`）
/// 与旧裸键。**一级键命中就直接采用、不回填**；只有命中旧裸键才回填连接级键
/// （一次性迁移，判据见 [`super::storage_scope::resolve_scoped_read`]）。
///
/// 分工：一级键 =「这个窗口最近一次连接」的值，本身可用；连接级键 =「这个窗口连这一台时」
/// 的值。给一级键也补一份 `@fp` 副本，等于在没有锚的情况下替它认领一台 serve —— 那正是
/// 「切台串配置」要避免的事。旧裸键（分域之前写的）没有归属，才必须搬进连接级键，
/// 否则等于把用户的配置重置成默认值。幂等性由「连接级键存在即不再回落」保证。
///
/// 不分域（纯浏览器 / Android / 未注入标识）时用历史键名，一次读取就是全部答案 ——
/// 这条分支让单连接语义与迁移前的字节完全一致。
///
/// 域后缀取自 `holder`，不再问壳注入的那个连接标识：单窗口多 lane 时一个页面
/// 有多份 holder，而注入值只有一个 —— 用全局值定域会让两条 lane 读写同一个命名空间。
/// 单 lane 时 `holder.storage_label()` 就等于注入值，字节与改动前一致。
#[must_use]
pub(crate) fn read_scoped_local_storage_raw_on(
    holder: &connection_scope::ScopeHolder,
    base_key: &str,
) -> Option<String> {
    let storage = local_storage()?;
    let Some(label) = holder.storage_label() else {
        return storage.get_item(base_key).ok().flatten();
    };
    let conn_key =
        storage_scope::scoped_key_with_fp(base_key, Some(&label), &current_conn_fp_on(holder));
    if let Some(found) = storage.get_item(&conn_key).ok().flatten() {
        return Some(found);
    }
    let window_key = storage_scope::scoped_key_with_fp(base_key, Some(&label), "");
    let window_level = storage.get_item(&window_key).ok().flatten();
    let legacy = storage.get_item(base_key).ok().flatten();
    let (value, backfill) = storage_scope::resolve_scoped_read(window_level, legacy);
    if backfill && let Some(v) = value.as_deref() {
        // 不要换成 `write_item`：它把空串折成删除，而这里的空串是「显式同 Origin」的
        // **值**，折掉就等于把用户「清空过基址」这件事丢了 —— 下次启动会回落成构建期
        // 默认。`resolve_scoped_read` 的单测只覆盖纯函数，守不住这一行。
        let _ = storage.set_item(&conn_key, v);
    }
    value
}

/// 写**指定 holder** 的存储域：连接级键 + 一级键（空值删除，与
/// [`write_local_storage_item`] 同口径）。
///
/// 一级键写的是「这个窗口最近一次连接」：旧版本读它，指纹概念之前的回退路径也读它。
pub(crate) fn write_scoped_local_storage_raw_on(
    holder: &connection_scope::ScopeHolder,
    base_key: &str,
    value: &str,
) {
    let Some(storage) = local_storage() else {
        return;
    };
    let Some(label) = holder.storage_label() else {
        write_local_storage_item(base_key, value);
        return;
    };
    let conn_key =
        storage_scope::scoped_key_with_fp(base_key, Some(&label), &current_conn_fp_on(holder));
    let window_key = storage_scope::scoped_key_with_fp(base_key, Some(&label), "");
    write_item(&storage, &conn_key, value);
    write_item(&storage, &window_key, value);
}

fn base_window_key(label: &str) -> String {
    storage_scope::scoped_key_with_fp(API_BASE_URL_KEY, Some(label), "")
}

fn base_conn_key(label: &str, fp: &str) -> String {
    storage_scope::scoped_key_with_fp(API_BASE_URL_KEY, Some(label), fp)
}

fn base_anchor_key(label: &str) -> String {
    storage_scope::scoped_key_with_fp(storage_scope::CONN_FP_ANCHOR_KEY, Some(label), "")
}

/// 一级基址键当前属于哪一台（锚）；`None` = 还没写过（升级前 / 首次）。
fn read_base_anchor(storage: &web_sys::Storage, label: &str) -> Option<String> {
    storage
        .get_item(&base_anchor_key(label))
        .ok()
        .flatten()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// 已有锚：按锚定域读连接级键；缺失时按判定决定是否借用一级值并回填。
fn read_base_with_anchor(storage: &web_sys::Storage, label: &str, fp: &str) -> Option<String> {
    let conn_key = base_conn_key(label, fp);
    let conn_level = storage.get_item(&conn_key).ok().flatten();
    let window_level = storage.get_item(&base_window_key(label)).ok().flatten();
    let (value, backfill) =
        storage_scope::resolve_conn_read(conn_level, window_level, Some(fp), fp);
    if backfill && let Some(v) = value.as_deref() {
        let _ = storage.set_item(&conn_key, v);
    }
    value
}

/// 还没有锚（升级 / 首次）：一级键 → 旧裸键；读到值就按它的指纹建连接级键并落锚。
///
/// 这一步是「读基址要先知道基址」的破局点：基址的域**由它自己的值算出来**，所以只能
/// 先读到一个候选值，再用它定域。完成一次之后就有锚了，后续读都走
/// [`read_base_with_anchor`]。
fn adopt_unanchored_base(storage: &web_sys::Storage, label: &str) -> Option<String> {
    let window_level = storage.get_item(&base_window_key(label)).ok().flatten();
    let legacy = storage.get_item(API_BASE_URL_KEY).ok().flatten();
    let (value, backfill_window) = storage_scope::resolve_scoped_read(window_level, legacy);
    let v = value.as_deref()?;
    let fp = crabmate_client_api::connection_scope::api_base_fingerprint(v);
    let _ = storage.set_item(&base_conn_key(label, &fp), v);
    let _ = storage.set_item(&base_anchor_key(label), &fp);
    if backfill_window {
        let _ = storage.set_item(&base_window_key(label), v);
    }
    value
}

/// 读**指定 holder** 存储域里的基址原始值（#558 项 3b；`None` = 无 storage / 键缺失）。
///
/// 基址键的域**由它自己的值算出来**（[`adopt_unanchored_base`]），所以这里只换
/// 「域后缀」与「指纹」，回退链一行不动。
fn read_api_base_local_storage_raw_on(holder: &connection_scope::ScopeHolder) -> Option<String> {
    let storage = local_storage()?;
    let Some(label) = holder.storage_label() else {
        return storage.get_item(API_BASE_URL_KEY).ok().flatten();
    };
    match read_base_anchor(&storage, &label) {
        Some(fp) => read_base_with_anchor(&storage, &label, &fp),
        None => adopt_unanchored_base(&storage, &label),
    }
}

/// 把基址写进**指定 holder** 的存储域（#558 项 3b）。
///
/// 这是 3b 真正修掉的那一处：`set_api_base_url_with(holder, …)` 过去把值写进指定的
/// holder，却按**全局注入值**决定写哪个 `localStorage` 域 —— 多 lane 时就成了
/// 「内存是这条 lane 的、盘是那个窗口的」。
fn write_api_base_local_storage_on(holder: &connection_scope::ScopeHolder, normalized: &str) {
    let Some(storage) = local_storage() else {
        return;
    };
    let Some(label) = holder.storage_label() else {
        // 显式空串保留键，避免刷新后回落到 `CRABMATE_API_BASE`。
        let _ = storage.set_item(API_BASE_URL_KEY, normalized);
        return;
    };
    // 三个键一起写：连接级（本次的真值）、一级（「最近一次连接」，旧版本与 TUI 之外
    // 的回退路径读它）、锚（告诉下一次读「一级键现在指向哪台」）。
    let fp = crabmate_client_api::connection_scope::api_base_fingerprint(normalized);
    let _ = storage.set_item(&base_conn_key(&label, &fp), normalized);
    let _ = storage.set_item(&base_window_key(&label), normalized);
    let _ = storage.set_item(&base_anchor_key(&label), &fp);
}

/// 读**指定 holder** 存储域里的 Bearer（#558 项 3b）。
pub(crate) fn read_local_storage_web_api_bearer_on(
    holder: &connection_scope::ScopeHolder,
) -> Option<String> {
    read_scoped_local_storage_raw_on(holder, WEB_API_BEARER_TOKEN_KEY).and_then(|v| {
        let t = v.trim().to_string();
        if t.is_empty() { None } else { Some(t) }
    })
}

pub(crate) fn write_local_storage_web_api_bearer(token: &str) {
    write_local_storage_web_api_bearer_on(&connection_scope::active_holder(), token);
}

/// [`write_local_storage_web_api_bearer`] 的**显式 holder** 版本（#558 项 3b）。
pub(crate) fn write_local_storage_web_api_bearer_on(
    holder: &connection_scope::ScopeHolder,
    token: &str,
) {
    write_scoped_local_storage_raw_on(holder, WEB_API_BEARER_TOKEN_KEY, token);
}

pub(crate) fn clear_local_storage_web_api_bearer() {
    clear_local_storage_web_api_bearer_on(&connection_scope::active_holder());
}

/// [`clear_local_storage_web_api_bearer`] 的**显式 holder** 版本（#558 项 3b）。
///
/// 两处都清：这条 lane 的分域键 + 旧裸键（分域之前写下的同名键）。
///
/// **裸键是整页共享的**，不是 per-lane：它只承载「分域之前的那一份」值，两条 lane
/// 期望不同 Bearer 这件事它从来表达不了。所以只有**前台**那一份负责收尾 —— 否则
/// 后台 lane 还没迁移时，它唯一的迁移源就被别的 lane 删掉了。单 lane 时 `holder`
/// 就是 ACTIVE，行为与改动前一致。
pub(crate) fn clear_local_storage_web_api_bearer_on(holder: &connection_scope::ScopeHolder) {
    write_scoped_local_storage_raw_on(holder, WEB_API_BEARER_TOKEN_KEY, "");
    if connection_scope::is_active(holder) {
        write_local_storage_item(WEB_API_BEARER_TOKEN_KEY, "");
    }
}

/// 仅写进程内内存（及已水合标记）；不触碰 localStorage。
pub(crate) fn set_web_api_bearer_token_memory_only(token: &str) {
    // trim 与「置已水合」都在 `connection_scope::set_bearer` 里。
    connection_scope::set_bearer(token);
}

fn hydrate_web_api_bearer_once() {
    hydrate_web_api_bearer_once_on(&connection_scope::active_holder());
}

/// [`hydrate_web_api_bearer_once`] 的**显式 holder** 版本（#558 项 3b）。
///
/// 「已水合」标记与读取都在这一份上：A 读过盘不代表 B 读过（标记 per-holder），
/// 读的也是这一份的存储域（域 per-holder）。
fn hydrate_web_api_bearer_once_on(holder: &connection_scope::ScopeHolder) {
    if holder.is_bearer_settled() {
        return;
    }
    holder.mark_bearer_settled();
    // 官方壳：不从明文 LS 水合（由启动路径的 `hydrate_web_api_bearer_into(&scope)` 异步补齐）。
    if super::web_api_bearer_local::secure_web_api_bearer_backend_available() {
        return;
    }
    if let Some(t) = read_local_storage_web_api_bearer_on(holder) {
        if holder.bearer().is_empty() {
            holder.set_bearer(&t);
        }
    }
}

/// 规范化 API 基址：去空白与尾 `/`；非法时返回空（回退同 Origin）。
#[must_use]
pub fn normalize_api_base_url(raw: &str) -> String {
    crabmate_client_api::normalize_api_base(raw)
}

fn build_time_api_base_default() -> String {
    option_env!("CRABMATE_API_BASE")
        .map(normalize_api_base_url)
        .unwrap_or_default()
}

/// 由 localStorage 原始值与构建期默认决定基址（纯函数，便于单测）。
///
/// - `ls_raw == None`：键缺失或不可用 → 构建期默认
/// - `ls_raw == Some(_)`：键存在 → 规范化后的值（空 = 同 Origin）
#[must_use]
pub fn resolve_api_base_url(ls_raw: Option<&str>, build_default: &str) -> String {
    match ls_raw {
        Some(raw) => normalize_api_base_url(raw),
        None => normalize_api_base_url(build_default),
    }
}

/// 决定**这一份**作用域的基址（首次访问时才读盘）。
///
/// #569：基址必须按 holder 决定。多 lane 时如果还问「当前前台那份 settle 了吗」，
/// 第二条 lane 的请求会一直用第一条的基址 —— 它的 UI 上写着 B 台地址，数据全是 A 台的。
fn hydrate_api_base_once_on(holder: &connection_scope::ScopeHolder) {
    if holder.is_base_settled() {
        return;
    }
    // 先置「已决定」再读盘：后面不管读到什么都算数（包括「读到空、用构建期默认」），
    // 不该因为一次空的读取就每次访问都重打一次 `localStorage`。
    holder.mark_base_settled();
    let chosen = resolve_api_base_url(
        read_api_base_local_storage_raw_on(holder).as_deref(),
        &build_time_api_base_default(),
    );
    // 已经把值写进来的路径（URL hash 交接 / 设置页）不能被这里覆盖。
    if holder.api_base().is_empty() {
        holder.set_api_base(&chosen);
    }
}

/// 设置本页访问 CrabMate HTTP API 的 Bearer。
///
/// - **官方壳**：仅内存，并清除明文 `localStorage`（持久化已在连接页 / 设置异步写入钥匙串）
/// - **纯浏览器**：内存 + `localStorage` 弱引导键
///
/// 值须与服务端 `CM_WEB_API_BEARER_TOKEN` **完全一致**。
pub fn set_web_api_bearer_token(token: &str) {
    let t = token.trim().to_string();
    set_web_api_bearer_token_memory_only(&t);
    let secure = super::web_api_bearer_local::secure_web_api_bearer_backend_available();
    if super::web_api_bearer_local::should_persist_web_api_bearer_to_local_storage(secure) {
        write_local_storage_web_api_bearer(&t);
    } else {
        clear_local_storage_web_api_bearer();
    }
}

/// 当前内存中的 Web API Bearer（浏览器路径必要时从 `localStorage` 冷启动注入）。
#[must_use]
pub fn web_api_bearer_token() -> String {
    hydrate_web_api_bearer_once();
    connection_scope::bearer()
}

/// 是否已配置非空 Web API Bearer（本页）。
#[must_use]
pub fn web_api_bearer_token_is_set() -> bool {
    !web_api_bearer_token().trim().is_empty()
}

/// 设置远程 `serve` API 基址（空 = 同 Origin）。写入内存 + `localStorage`（空串仍保留键）。
pub fn set_api_base_url(base: &str) {
    set_api_base_url_with(&connection_scope::active_holder(), base);
}

/// [`set_api_base_url`] 的**显式 holder** 版本（#558）：写进指定的那一份 scope。
///
/// 设置页走这条：它是「前台天然唯一」的调用点，所以取 `active_holder()` 传进来 ——
/// 但写成显式参数之后，将来每条 lane 各带自己的 holder 也只改调用方一处。
pub fn set_api_base_url_with(holder: &connection_scope::ScopeHolder, base: &str) {
    let t = normalize_api_base_url(base);
    // `set_api_base` 同时置「已决定」：调用方不用记得两步都做。
    holder.set_api_base(&t);
    // 盘上的域也跟这份 holder 走（#558 项 3b）：否则「内存是这条 lane 的、盘是那个
    // 窗口的」，多 lane 时会互相覆盖。
    write_api_base_local_storage_on(holder, &t);
}

/// **指定作用域**的 API 基址（无尾 `/`）；空表示同 Origin 相对路径。
///
/// #569 的正解入口：每条 lane 传自己那份 holder，请求才不会漏到前台的另一条 lane。
#[must_use]
pub fn api_base_url_on(holder: &connection_scope::ScopeHolder) -> String {
    hydrate_api_base_once_on(holder);
    holder.api_base()
}

/// 当前 API 基址（无尾 `/`）；空表示同 Origin 相对路径。
///
/// 这是「**前台默认** holder」的口径（#558 收窄后）：跨 lane 的请求走
/// [`api_base_url_on`]，别用这一条。
#[must_use]
pub fn api_base_url() -> String {
    api_base_url_on(&connection_scope::active_holder())
}

/// 从已规范化的 `http(s)://` API 基址取出 host（不含端口）。
#[must_use]
pub fn api_base_host(base: &str) -> Option<&str> {
    let rest = base
        .trim()
        .strip_prefix("https://")
        .or_else(|| base.trim().strip_prefix("http://"))?;
    let authority = rest.split('/').next().unwrap_or(rest);
    if authority.is_empty() {
        return None;
    }
    if let Some(inner) = authority.strip_prefix('[') {
        return inner.split(']').next().filter(|s| !s.is_empty());
    }
    match authority.rsplit_once(':') {
        Some((h, port)) if !h.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => Some(h),
        _ => Some(authority),
    }
}

/// API 基址是否指向本机 loopback（与桌面壳共享同一文件系统）。
///
/// 空基址（同 Origin）**不算** loopback：桌面壳 Origin 是 `tauri.localhost`，不是 serve 工作区盘。
#[must_use]
pub fn api_base_host_is_loopback(base: &str) -> bool {
    let Some(host) = api_base_host(base) else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// WebKit 常把 CORS / 不可达写成不透明的 `TypeError: Load failed`。
pub fn format_fetch_transport_error(e: &wasm_bindgen::JsValue) -> String {
    let detail = e
        .as_string()
        .or_else(|| {
            js_sys::Reflect::get(e, &wasm_bindgen::JsValue::from_str("message"))
                .ok()
                .and_then(|v| v.as_string())
        })
        .unwrap_or_else(|| format!("{e:?}"));
    let base = api_base_url();
    let loc = crate::i18n::load_locale_from_storage();
    let mut msg = crate::i18n::api_err_transport_fetch_failed(loc, &detail);
    if base.is_empty() {
        msg.push_str(crate::i18n::api_err_transport_no_base_hint(loc));
    } else {
        let lower = detail.to_ascii_lowercase();
        if lower.contains("load failed")
            || lower.contains("failed to fetch")
            || lower.contains("networkerror")
        {
            msg.push_str(&crate::i18n::api_err_transport_unreachable_hint(loc, &base));
        }
    }
    msg
}

/// 把 `/…` 路径接到 `base` 上（纯函数：无 IO、不读全局 current scope）。
///
/// 已是 `http(s)://` 绝对 URL 时原样返回；`path` 为空按 `/`；缺前导 `/` 时补上。
#[must_use]
pub fn join_api_path(base: &str, path: &str) -> String {
    let p = path.trim();
    if p.starts_with("http://") || p.starts_with("https://") {
        return p.to_string();
    }
    let p = if p.is_empty() {
        "/"
    } else if p.starts_with('/') {
        p
    } else {
        // 容错：缺前导 `/` 时补上
        return join_api_path(base, &format!("/{p}"));
    };
    if base.is_empty() {
        p.to_string()
    } else {
        format!("{base}{p}")
    }
}

/// 把 API 路径接到**这一份**作用域的基址上（#569）。
///
/// 每条 lane 的请求都该走这条：`api_url` 那份零参口径读的是「当前前台」，后台 lane
/// 的轮询借它就打到别人家的 serve 上。
#[must_use]
pub fn api_url_on(holder: &connection_scope::ScopeHolder, path: &str) -> String {
    join_api_path(&api_base_url_on(holder), path)
}

/// 将以 `/` 开头的 API 路径接到**前台**基址上；基址为空则原样返回 `path`。
///
/// 已是 `http(s)://` 绝对 URL 时原样返回。首次调用会先决定基址（保持原有水合语义）。
/// 跨 lane 的调用点请用 [`api_url_on`]。
#[must_use]
pub fn api_url(path: &str) -> String {
    api_url_on(&connection_scope::active_holder(), path)
}

/// 壳 Device Flow 成功后写入，供 `auth_headers` 附加 `X-CrabMate-GitHub-Token`。
pub(crate) fn set_request_github_token(token: &str) {
    REQUEST_GITHUB_TOKEN.with(|c| *c.borrow_mut() = token.trim().to_string());
}

pub(crate) fn clear_request_github_token() {
    REQUEST_GITHUB_TOKEN.with(|c| c.borrow_mut().clear());
}

/// 发起受保护 API 请求前调用：壳内先完成 Bearer + GitHub token 水合，再 [`apply_api_auth_for`]。
pub async fn prepare_api_auth(init: &web_sys::RequestInit) {
    prepare_api_auth_on(&connection_scope::active_holder(), init).await;
}

/// [`prepare_api_auth`] 的**显式 holder** 版本（#558）。
///
/// 关键不变式：**水合写进哪一份**，header 就必须取自**同一份**。两者错开就会拿空
/// Bearer 发请求 —— 401，而且看起来像「serve 的密钥配错了」。
pub async fn prepare_api_auth_on(
    holder: &connection_scope::ScopeHolder,
    init: &web_sys::RequestInit,
) {
    ensure_web_api_bearer_hydrated_for_request_on(holder).await;
    ensure_github_token_hydrated_for_request().await;
    apply_api_auth_for(holder, init);
}

/// 供不经 [`prepare_api_auth`] 组装 headers 的路径（如 SSE）在发请求前调用。
pub async fn ensure_web_api_bearer_hydrated_for_request() {
    ensure_web_api_bearer_hydrated_for_request_on(&connection_scope::active_holder()).await;
}

/// [`ensure_web_api_bearer_hydrated_for_request`] 的**显式 holder** 版本（#558）。
pub async fn ensure_web_api_bearer_hydrated_for_request_on(holder: &connection_scope::ScopeHolder) {
    super::web_api_bearer_local::ensure_web_api_bearer_hydrated_into(holder).await;
}

pub async fn ensure_github_token_hydrated_for_request() {
    super::github_secrets_local::ensure_github_token_hydrated().await;
}

pub fn auth_headers() -> Headers {
    // 保持旧语义：零参路径会触发 Bearer 水合（纯浏览器冷启动仍靠它取引导键）。
    auth_headers_with_bearer(&web_api_bearer_token())
}

/// [`auth_headers`] 的**显式 holder** 版本（#558）：凭证取自**这一份** scope。
///
/// **不**触发水合 —— 调用方应已走过
/// [`ensure_web_api_bearer_hydrated_for_request_on`]，否则这一份里的 Bearer 可能还是
/// 空的（那正是 401 的来源）。
pub fn auth_headers_for(holder: &connection_scope::ScopeHolder) -> Headers {
    auth_headers_with_bearer(&holder.bearer())
}

/// [`apply_api_auth`] 的**显式 holder** 版本（#558）。
pub fn apply_api_auth_for(holder: &connection_scope::ScopeHolder, init: &web_sys::RequestInit) {
    init.set_mode(web_sys::RequestMode::Cors);
    init.set_credentials(web_sys::RequestCredentials::Include);
    init.set_headers(&auth_headers_for(holder));
}

fn auth_headers_with_bearer(bearer: &str) -> Headers {
    let h = Headers::new().expect("Headers::new");
    if let Some(creds) = crabmate_client_api::web_api_credential_pair(bearer) {
        let _ = h.set(
            crabmate_client_api::HEADER_AUTHORIZATION,
            &creds.authorization,
        );
        let _ = h.set(crabmate_client_api::HEADER_X_API_KEY, &creds.api_key);
    }
    REQUEST_GITHUB_TOKEN.with(|c| {
        if let Some(gh) = crabmate_client_api::github_token_header_value(c.borrow().as_str()) {
            let _ = h.set(crabmate_client_api::HEADER_GITHUB_TOKEN, gh);
        }
    });
    h
}

/// 错误串是否像 **Web API 共享密钥** 校验失败（非模型 `API_KEY`）。
#[must_use]
pub fn is_web_api_credential_error(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    if low.contains("llm_api_key_required") {
        return false;
    }
    low.contains("web api")
        || low.contains("x-api-key")
        || low.contains("web bearer")
        || low.contains("web_api")
        || (low.contains("缺少或无效") && low.contains("凭证"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_api_path_handles_the_four_shapes() {
        // 空基址 = 同 Origin：原样给出路径。
        assert_eq!(join_api_path("", "/status"), "/status");
        // 有基址就拼上去（基址已规范化，无尾斜杠）。
        assert_eq!(
            join_api_path("http://127.0.0.1:8080", "/status"),
            "http://127.0.0.1:8080/status"
        );
        // 绝对 URL 不拼。
        assert_eq!(
            join_api_path("http://a:1", "https://b:2/x"),
            "https://b:2/x"
        );
        // 空路径按 `/`；缺前导斜杠补上（#558 之前的行为，不能漂）。
        assert_eq!(join_api_path("http://a:1", "  "), "http://a:1/");
        assert_eq!(join_api_path("http://a:1", "status"), "http://a:1/status");
    }

    #[test]
    fn detects_server_web_api_credential_message() {
        assert!(is_web_api_credential_error(
            "请求失败 (401): 缺少或无效的 Web API 凭证（Authorization: Bearer 或 X-API-Key）"
        ));
        assert!(is_web_api_credential_error(
            "Request failed (401): missing or invalid Web API credentials"
        ));
    }

    #[test]
    fn detects_http_401_guide_from_api_err() {
        let zh = crate::i18n::api_err_http_status(
            crate::i18n::Locale::ZhHans,
            401,
            "缺少或无效的 Web API 凭证（Authorization: Bearer 或 X-API-Key）",
        );
        assert!(is_web_api_credential_error(&zh));
        let en = crate::i18n::api_err_http_status(crate::i18n::Locale::En, 401, "");
        assert!(is_web_api_credential_error(&en));
    }

    #[test]
    fn normalize_api_base_strips_slash_and_rejects_relative() {
        assert_eq!(
            normalize_api_base_url("https://api.example.com/v1/"),
            "https://api.example.com/v1"
        );
        assert_eq!(normalize_api_base_url("  "), "");
        assert_eq!(normalize_api_base_url("/only-path"), "");
        assert_eq!(normalize_api_base_url("ftp://x"), "");
    }

    #[test]
    fn api_base_host_is_loopback_only_for_local_serve() {
        assert!(api_base_host_is_loopback("http://127.0.0.1:8080"));
        assert!(api_base_host_is_loopback("http://localhost:8080"));
        assert!(api_base_host_is_loopback("http://[::1]:8080"));
        assert!(!api_base_host_is_loopback(""));
        assert!(!api_base_host_is_loopback("https://api.example.com"));
        assert!(!api_base_host_is_loopback("http://192.168.1.10:8080"));
        assert_eq!(
            api_base_host("https://api.example.com/v1"),
            Some("api.example.com")
        );
        assert_eq!(api_base_host("http://[::1]:8080"), Some("::1"));
    }

    #[test]
    fn resolve_api_base_prefers_explicit_empty_over_build_default() {
        assert_eq!(
            resolve_api_base_url(None, "http://build.example:8080"),
            "http://build.example:8080"
        );
        assert_eq!(
            resolve_api_base_url(Some(""), "http://build.example:8080"),
            ""
        );
        assert_eq!(
            resolve_api_base_url(
                Some(" http://127.0.0.1:8080/ "),
                "http://build.example:8080"
            ),
            "http://127.0.0.1:8080"
        );
    }

    #[test]
    fn api_url_empty_base_keeps_relative() {
        // 测试线程未 hydrate 浏览器 storage；直接测拼接逻辑
        assert_eq!(
            {
                let path = "/chat/stream";
                let base = "";
                if base.is_empty() {
                    path.to_string()
                } else {
                    format!("{base}{path}")
                }
            },
            "/chat/stream"
        );
        assert_eq!(
            {
                let path = "/chat/stream";
                let base = "http://127.0.0.1:8080";
                format!("{base}{path}")
            },
            "http://127.0.0.1:8080/chat/stream"
        );
    }
}
