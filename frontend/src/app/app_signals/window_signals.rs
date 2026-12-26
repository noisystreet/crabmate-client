//! **窗口级**状态（#561）：一个 WebView 窗口共享的那组信号。
//!
//! 判据只有一条：**切到另一条 lane 时，这个值该不该变？** 不该变 → 留在这里；该变 →
//! 放进 [`super::LaneSignals`]。
//!
//! 这一层在 TUI 里没有对应物 —— TUI 是单终端，主题 / 语言 / 列宽都在 `LaneApp.st` 里
//! 跟着 lane 走。Web 侧必须多这一层：窗口只有一个，切 lane 时布局与偏好不该跳。
//!
//! **为什么这个结构存在**：它把「哪些属于窗口」写进类型，而不是留在 `AppSignals` 的
//! 平铺字段里靠注释约定。多 lane 时 [`super::AppSignals::new_lane`] 拿它做模板，复制
//! 出的每一份 lane 共享同一批 signal 句柄（`RwSignal` 是 Copy，`ResizeSignals` 用 `Rc`
//! 克隆），于是偏好天然共享、连接级状态天然隔离。
//!
//! **有意偏离 TUI 的一处**：列宽（`resize` / `shell_ui.side_width`）与设置面板留在窗口级。
//! TUI 把它们放在 `LaneApp` 里，但那边切 lane 只是换一屏文字；Web 切 lane 若连布局宽度都
//! 换，视觉上会「跳」，而宽度本来就只跟窗口大小有关。
//!
//! # 加字段时注意
//!
//! 窗口级字段在**两处**各声明一遍：这里，以及 [`super::AppSignals`] 的平铺字段。
//! 加第 7 个窗口级字段时两处都要改 —— 只改这里的话 [`super::AppSignals::new_lane`] 不会
//! 复制它，多 lane 时那条字段就不再共享，而且**不会报编译错误**。
//!
//! 例外是 [`PrefsSyncSignals`]（`#856`）：它同样窗口级一份，但**不挂**在 `AppSignals` 上
//! —— 句柄经 [`super::WorkspaceSignals`] 的 `user_prefs_*` 字段转发（那几个字段的读法沿用
//! `#851` 的写法，调用点一处没动）。

use leptos::prelude::*;

use super::{
    IdeChromeSignals, IdeEditorSignals, ModalSignals, ResizeSignals, ShellUISignals, SidebarSignals,
};
use crate::user_prefs_sync_state::{PrefsServerHead, UserPrefsSyncPhase};

#[derive(Clone)]
pub struct WindowSignals {
    pub shell_ui: ShellUISignals,
    pub sidebar: SidebarSignals,
    pub modal: ModalSignals,
    pub ide_editor: IdeEditorSignals,
    pub ide_chrome: IdeChromeSignals,
    pub resize: ResizeSignals,
    /// `/user-data/prefs` 的同步状态（`#856`）：**窗口级一份**，经
    /// [`super::WorkspaceSignals`] 的 `user_prefs_*` 字段转发给各 lane
    /// （所以窗口级字段的「两处声明」在这里是 `WorkspaceSignals`，不在 `AppSignals`）。
    pub prefs_sync: PrefsSyncSignals,
}

impl WindowSignals {
    pub fn new() -> Self {
        Self {
            shell_ui: ShellUISignals::new(),
            sidebar: SidebarSignals::new(),
            modal: ModalSignals::new(),
            ide_editor: IdeEditorSignals::new(),
            ide_chrome: IdeChromeSignals::new(),
            resize: ResizeSignals::new(),
            prefs_sync: PrefsSyncSignals::new(),
        }
    }
}

impl Default for WindowSignals {
    fn default() -> Self {
        Self::new()
    }
}

/// `/user-data/prefs` 的同步状态 —— **窗口级一份**，所有 lane 共用（`#856`）。
///
/// 值本身（`shell_ui` 的主题 / 语言 / 列宽…）本来就是窗口级的，同步状态却曾经跟着 lane
/// 各持一份。于是两条 lane 各挂一个写回 `Effect`、各持一份对齐点：共用同一批值、都往
/// 「当前前台」写，互相顶掉 `revision`；而新建 lane 的那一刻前台还是旧那条，它的对齐点
/// 干脆来自**另一台 serve**（拿 worker1 的 `revision` 去写 worker2：新 serve 409，老
/// serve 连 `If-Match` 的预检头都不放行 ⇒ `fetch` 直接 reject）。
///
/// 判据同 [`WindowSignals`]：切 lane 时这组状态**不该**变 —— 它描述的是「窗口这份偏好
/// 已经和服务端对齐到哪一版」。
#[derive(Clone, Copy)]
pub struct PrefsSyncSignals {
    /// `GET /user-data/prefs` 同步阶段（见 [`UserPrefsSyncPhase`]）。
    pub phase: RwSignal<UserPrefsSyncPhase>,
    /// 最近一次 GET 失败原因（`LoadFailed` 时展示）。
    pub load_err: RwSignal<Option<String>>,
    /// 最近一次 PUT 失败原因（`SaveFailed` 时展示）。
    pub save_err: RwSignal<Option<String>>,
    /// 递增以触发 `GET /user-data/prefs`（首启为 1；失败重试 / **切 lane** 时 +1）。
    pub reload_nonce: RwSignal<u64>,
    /// 与服务端对齐过的那一版 prefs（值 + `revision` + **属于哪条连接**，`#851` / `#856`）。
    ///
    /// 409 重读时要靠它回答「本地改了什么」——`overlay_local_changes` 的 `base`；
    /// 写回时靠它取 `If-Match`。`None` = 还没成功 GET 过，或者这份对齐点属于**另一条
    /// 连接**（[`crate::user_prefs_sync_state::aligned_head`]）。
    pub server_head: RwSignal<Option<PrefsServerHead>>,
}

impl PrefsSyncSignals {
    pub fn new() -> Self {
        Self {
            phase: RwSignal::new(UserPrefsSyncPhase::Pending),
            load_err: RwSignal::new(None),
            save_err: RwSignal::new(None),
            reload_nonce: RwSignal::new(1),
            server_head: RwSignal::new(None),
        }
    }
}

impl Default for PrefsSyncSignals {
    fn default() -> Self {
        Self::new()
    }
}
