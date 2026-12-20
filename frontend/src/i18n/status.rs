use super::Locale;

// --- 状态栏 ---

pub fn status_fetch_error(l: Locale, err: &str) -> String {
    match l {
        Locale::ZhHans => format!("无法加载状态（/status）：{err}"),
        Locale::En => format!("Failed to load status (/status): {err}"),
    }
}

pub fn status_retry(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "重试",
        Locale::En => "Retry",
    }
}

pub fn prefs_load_failed(l: Locale, err: &str) -> String {
    match l {
        Locale::ZhHans => format!("无法加载偏好（/user-data/prefs）：{err}"),
        Locale::En => format!("Failed to load preferences (/user-data/prefs): {err}"),
    }
}

pub fn prefs_save_failed(l: Locale, err: &str) -> String {
    match l {
        Locale::ZhHans => format!("偏好保存失败：{err}"),
        Locale::En => format!("Failed to save preferences: {err}"),
    }
}

pub fn status_open_web_api_settings(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "填写 Web Bearer",
        Locale::En => "Set Web Bearer",
    }
}

pub fn status_loading_aria(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "加载状态",
        Locale::En => "Loading status",
    }
}

pub fn status_chip_model(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "模型",
        Locale::En => "Model",
    }
}

/// 状态栈 `serve` 段的标签。
///
/// 两端同词、不翻译：TUI 的段 label 就是 `serve`，而这一项说的正是「连的是哪台 serve」——
/// 译成「服务端」反而要多一层对照，且右列宽度里少两列。
pub fn status_chip_serve(_: Locale) -> &'static str {
    "serve"
}

/// `serve` 段在空基址时的值：浏览器与 serve 同 Origin（没有显式基址）。
///
/// 留空读起来像「没连上」，而这是**正常**形态 —— `make web-release` 那一份就是如此。
pub fn status_chip_same_origin(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "同源",
        Locale::En => "same origin",
    }
}

pub fn status_chip_context(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "会话",
        Locale::En => "Conversation",
    }
}

/// 左栏第二个分组的标题：控制面里声明过、还没连上的实例。
///
/// 与「连接」并列但语义不同 —— 上面那组是**已经连上的窗口**，这组是**还能连的实例**。
/// 用「可连」而不是「可用」：`ready` 之外的状态也会出现在这里（带「启动中」/「不可连」
/// 后缀），说「可用」就成了假话。
pub fn ctl_group_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "可连实例",
        Locale::En => "Available instances",
    }
}

/// 左栏「本窗口的 lane」分组标题（#561 S3b）。
///
/// 措辞带「本窗口」是刻意的：别的窗口里有几条 lane，这里看不到（§6.5 方案 B 的降级，
/// 已写进 `client_capability_matrix.md`）。
pub fn lane_rail_title(l: Locale) -> &'static str {
    // 与 TUI 的 lane 列表标题同词（`crates/crabmate-tui/src/tui_mode/lane_list.rs` 的
    // `连接 [n/8] ▲k`）：同一个读数在两端不能叫两个名字。
    match l {
        Locale::ZhHans => "连接",
        Locale::En => "Lanes",
    }
}

/// lane 行右键菜单里的「断开连接」。
///
/// 与 TUI 的 `/lane detach` 同一个动作：**只摘本窗口这条连接**，serve 进程与 ctl 声明都不动。
pub fn lane_ctx_disconnect(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "断开连接",
        Locale::En => "Disconnect",
    }
}

/// 断开一条 lane 之后的那句提示（窗口级 `notice`，在状态栏停几秒）。
pub fn lane_detached_notice(l: Locale, name: &str) -> String {
    match l {
        Locale::ZhHans => format!("已断开「{name}」"),
        Locale::En => format!("Disconnected {name}"),
    }
}

/// 只剩一条 lane 时不许断 —— 与 TUI `/lane detach` 同一句口径（「这是唯一的连接，不能摘掉」）。
pub fn lane_detach_last_lane(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "这是唯一的连接，不能断开",
        Locale::En => "This is the only connection; it can't be disconnected",
    }
}

/// 左栏「其它窗口」分组：只有壳侧还挂着别的 Desktop 窗口时才出现（单窗口多 lane 的常态下没有）。
pub fn other_windows_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "其它窗口",
        Locale::En => "Other windows",
    }
}

/// 「连接」按钮：把一条 ctl 实例开成新的连接窗口。
pub fn ctl_row_connect(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "连接",
        Locale::En => "Connect",
    }
}

/// 「关闭」按钮：关掉一条已有的连接窗口（Desktop 的「断开」就是它）。
pub fn ctl_row_close(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "关闭",
        Locale::En => "Close",
    }
}

/// 连接行右键菜单的「重命名」项（只出现在本窗口那一行：壳侧只能改自己）。
pub fn connection_rename_action(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "重命名",
        Locale::En => "Rename",
    }
}

/// 改名弹窗的标题。
pub fn connection_rename_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "改连接名字",
        Locale::En => "Rename this connection",
    }
}

/// 改名弹窗的输入框标签。
pub fn connection_rename_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "名字",
        Locale::En => "Name",
    }
}

/// 改名弹窗的输入提示：空值是「恢复默认名」，不是「没填」。
pub fn connection_rename_placeholder(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "留空则显示 host:port",
        Locale::En => "Leave empty to show host:port",
    }
}

/// 改名弹窗的口径说明：**必须写明不跨重启**，否则用户会以为「改了没生效」。
///
/// 名字只活在壳的注册表里（`ConnectionRegistry`），没有落盘 —— 这是 issue #415 定下的
/// 「本机不持久化」口径；真要跨重启保留，得先决定写 `user-data`（Server 契约层）。
pub fn connection_rename_hint(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "只改显示名：窗口、会话与草稿都不受影响。名字活到本次运行结束，重启后回到连接时那个名字。"
        }
        Locale::En => {
            "Display name only: the window, its sessions and drafts are untouched. The name lives until this run ends; a restart brings back the name it connected with."
        }
    }
}

/// 改名弹窗的保存按钮。
pub fn connection_rename_save(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "保存",
        Locale::En => "Save",
    }
}

/// 实例状态：正在启动（`observed == starting`）。
pub fn ctl_state_starting(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "启动中",
        Locale::En => "Starting",
    }
}

/// 实例状态：不可连，附带原因（服务端 `last_error` 优先，其次 `observed` 原文）。
pub fn ctl_state_unavailable(l: Locale, reason: &str) -> String {
    match l {
        Locale::ZhHans => format!("不可连（{reason}）"),
        Locale::En => format!("unavailable ({reason})"),
    }
}

/// 刷新按钮的 `title`：这份列表是只读查询，壳不会推送变化。
pub fn ctl_refresh_tooltip(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "重新查询 crabmatectl 的实例列表（只读，不会自动刷新）",
        Locale::En => "Re-query crabmatectl instances (read-only, no push updates)",
    }
}

/// 「重启」按钮：请 ctl 重启这条实例（同步 op，最长约 50 s）。
pub fn ctl_row_restart(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "重启",
        Locale::En => "Restart",
    }
}

/// 在途时按钮上的字：说清「已经点过了」，否则用户会以为没反应并再点一次。
pub fn ctl_row_restarting(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "重启中…",
        Locale::En => "Restarting…",
    }
}

/// 「重启」按钮的 `title`：这个动作会**换进程**，连着的窗口会掉线。
pub fn ctl_restart_tooltip(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "请 ctl 重启这条实例（先停再起，同步执行，最长约 50 s）；连着的窗口会掉线，需要重连"
        }
        Locale::En => {
            "Ask ctl to restart this instance (stop then start, synchronous, up to ~50 s); connected windows drop and need a reconnect"
        }
    }
}

/// 重启成功的结论行（`notes` 由调用方拼在后面）。
pub fn ctl_restart_done(l: Locale, name: &str) -> String {
    match l {
        Locale::ZhHans => format!("{name} 已重启"),
        Locale::En => format!("{name} restarted"),
    }
}

/// `restarted = false`：不是失败，但也**不是**「重启成功」，照 Server 的说法写。
pub fn ctl_restart_unchanged(l: Locale, name: &str) -> String {
    match l {
        Locale::ZhHans => format!("{name} 未重启（Server 回 restarted = false）"),
        Locale::En => format!("{name} was not restarted (server answered restarted = false)"),
    }
}

/// 重启失败：带上 Server 的 `code`（`reason` 里已含），不让界面只剩「没反应」。
pub fn ctl_restart_failed(l: Locale, name: &str, reason: &str) -> String {
    match l {
        Locale::ZhHans => format!("重启 {name} 失败：{reason}"),
        Locale::En => format!("Restarting {name} failed: {reason}"),
    }
}

/// 壳回的 JSON 读不懂（老壳 / 契约漂移）：说清「出了什么」而不是静默。
pub fn ctl_restart_bad_reply(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "重启回执读不懂（壳与前端契约不一致）：刷新一下再看实例状态",
        Locale::En => {
            "Unreadable restart reply (shell/frontend contract mismatch); refresh and check the instance"
        }
    }
}

/// 左栏连接行的 `title`（单连接时这一行同时是「改基址」的入口）：完整基址 + 改它的去处。
///
/// 为什么把原文重复一遍：行内正文本只留 `host:port` / 用户起的名字，而用户点开它的
/// 动机常常就是「完整的那个地址是什么」。空基址时说「同源」而不是留空——
/// 空字符串的 tooltip 等于什么都没说。
pub fn connection_row_tooltip(l: Locale, base: &str) -> String {
    let base = base.trim();
    match l {
        Locale::ZhHans => {
            if base.is_empty() {
                "未设置 serve 基址：请求发往本页同源地址。点此打开设置 → 连接。".to_string()
            } else {
                format!("当前 serve 基址：{base}。点此打开设置 → 连接。")
            }
        }
        Locale::En => {
            if base.is_empty() {
                "No serve base URL set: requests go to this page's own origin. Click to open Settings → Connection."
                    .to_string()
            } else {
                format!("Current serve base URL: {base}. Click to open Settings → Connection.")
            }
        }
    }
}

/// 状态栏「会话」芯片的悬停提示（同时也是无障碍名）。
///
/// 只留一句「点击查看详细用量」：`used / max_input` 的构成、灰段 / brand 段、峰值水位与
/// 计费偏差这些口径都已经在点开后的用量页里（图例 + 旁注，`context_usage_page.rs`），
/// 整段塞进 tooltip 既盖住界面，又会被当 `aria-label` 逐字念出来。
pub fn status_chip_context_tooltip(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "点击查看详细用量",
        Locale::En => "Click to view detailed usage",
    }
}

pub fn status_role_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "角色",
        Locale::En => "Role",
    }
}

/// 权限菜单的无障碍名。
pub fn status_perm_menu_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "切换权限等级",
        Locale::En => "Switch permission level",
    }
}

/// 悬停说明：明确「点一下能切」，否则用户会以为它和模型名一样只是读数。
pub fn status_perm_title_attr(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "当前权限等级，点一下切换",
        Locale::En => "Current permission level — click to switch",
    }
}

/// 未知等级时点 chip 的提示：不弹空菜单，要把原因说清（与 TUI 的
/// `permission level: serve status not loaded yet — try again in a moment` 同一条）。
pub fn status_perm_unknown_note(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "读不到当前权限等级（serve 未提供 /permission 或请求失败），正在重试",
        Locale::En => {
            "Permission level unknown (no /permission on this serve, or the request failed) — retrying"
        }
    }
}

/// 状态栏「思考模式」开关标签。
pub fn status_chip_thinking(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "思考",
        Locale::En => "Think",
    }
}

/// 状态栈「主区视图」chip 的标签（值固定为 `chat` / `file`，与 TUI 同词）。
///
/// 只本地化标签、不本地化值：TUI 状态栈也有这个段（label `view`，值 `chat` / `file`），
/// 值两端一致才方便对照；标签跟随各端排版惯例（TUI 要凑 5 列定宽，Web 侧栏是横向 chip）。
pub fn status_chip_view(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "视图",
        Locale::En => "View",
    }
}

/// 状态栏「思考模式」开关 `title`（悬停提示）。
pub fn status_thinking_tooltip(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "思考模式：仅本机生效（on/off）；开启时随聊天请求发送 llm_thinking_mode=on"
        }
        Locale::En => {
            "Thinking mode: local-only (on/off); sends llm_thinking_mode=on with chat when on"
        }
    }
}

pub fn status_mode_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "模式",
        Locale::En => "Mode",
    }
}

pub fn status_session_mode_title(l: Locale, mode: &str) -> String {
    match (l, mode) {
        (Locale::ZhHans, "ask") => "Ask（只读）".into(),
        (Locale::ZhHans, "plan") => "Plan（只读规划）".into(),
        (Locale::ZhHans, "act") => "Act（执行）".into(),
        (Locale::En, "ask") => "Ask (read-only)".into(),
        (Locale::En, "plan") => "Plan (read-only)".into(),
        (Locale::En, "act") => "Act (execute)".into(),
        (Locale::ZhHans, _) => format!("模式：{mode}"),
        (Locale::En, _) => format!("Mode: {mode}"),
    }
}

pub fn status_session_mode_switched(l: Locale, mode: &str) -> String {
    let title = status_session_mode_title(l, mode);
    match l {
        Locale::ZhHans => format!("已切换会话模式为 {title}"),
        Locale::En => format!("Switched session mode to {title}"),
    }
}

pub fn status_role_title_attr(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "Agent 角色（对标 CLI /agent set）",
        Locale::En => "Agent role (same as CLI /agent set)",
    }
}

pub fn status_default_option(l: Locale, id: Option<&str>) -> String {
    match l {
        Locale::ZhHans => match id {
            Some(i) => format!("default ({i})"),
            None => "default".to_string(),
        },
        Locale::En => match id {
            Some(i) => format!("default ({i})"),
            None => "default".to_string(),
        },
    }
}

pub fn status_unavailable(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "/status 不可用",
        Locale::En => "/status unavailable",
    }
}

pub fn status_error_prefix(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "错误: ",
        Locale::En => "Error: ",
    }
}

/// 点到了无法交给系统浏览器 / 邮件客户端 / 拨号器打开的链接。
///
/// 带 scheme 而不带原 URL：原 URL 可能很长（也常带 token），状态栏放不下也没必要。
pub fn external_link_unsupported(l: Locale, scheme: &str) -> String {
    let scheme = if scheme.is_empty() { "?" } else { scheme };
    match l {
        Locale::ZhHans => format!("不支持在该浏览器外打开的链接（{scheme}）"),
        Locale::En => format!("Cannot open {scheme} links outside the browser"),
    }
}

pub fn status_tool_running(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "工具执行中…",
        Locale::En => "Running tools…",
    }
}

/// 用户点击「停止」后，工具占位气泡上替代「执行中」的短标签。
pub fn status_tool_stopped_user(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已终止",
        Locale::En => "Stopped",
    }
}

/// 无在途 SSE 时收口僵尸「执行中」工具卡（流已结束未收到 `tool_result`、或重启后从 user-data 恢复）。
pub fn status_tool_interrupted_stale(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已中断",
        Locale::En => "Interrupted",
    }
}

/// 「已中断」的补充说明：**流已结束**仍未收到这条工具的 `tool_result`（回合被截断/取消）。
///
/// 与 [`status_tool_interrupted_why_restored`] 分开：两者收口时机不同，排查方向也不同 ——
/// 这条对着 serve 日志的时间轴查「那一刻发生了什么」，那条多半是上一次会话留下的行。
pub fn status_tool_interrupted_why_stream_ended(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "流已结束仍未收到该工具的返回",
        Locale::En => "stream ended without this tool's result",
    }
}

/// 「已中断」的补充说明：**重启 / 从本地恢复**时它仍停在执行中。
pub fn status_tool_interrupted_why_restored(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "恢复时该工具仍停在执行中",
        Locale::En => "still running when the session was restored",
    }
}

/// 已结束但服务端没给成败（共享词表 `ToolOutcome::Unknown`，issue #727）。
///
/// TUI 那一端用 `?` 表示同一档；Desktop 目前不会走到（它总能从会话行判出成败），
/// 但共享词表要求每一档都有措辞 —— 少一条就编译不过，正是要它逼着补。
pub fn status_tool_unknown(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "结果不明",
        Locale::En => "Result unknown",
    }
}

pub fn status_model_running(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "生成中",
        Locale::En => "Generating",
    }
}

pub fn status_ready(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "就绪",
        Locale::En => "Ready",
    }
}

/// Android 13+ 未授予通知权限：前台保活通知 / 审批 heads-up 不可见。
pub fn android_stream_keepalive_notify_needed(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "未授予通知权限：后台保活与命令审批提醒不可用。可在系统设置中允许通知。",
        Locale::En => {
            "Notifications are off: background keep-alive and approval alerts are unavailable. Enable notifications in system settings."
        }
    }
}

// --- 上下文用量可视化页 ---

pub fn context_usage_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "上下文用量",
        Locale::En => "Context usage",
    }
}

pub fn context_usage_back(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "返回",
        Locale::En => "Back",
    }
}

pub fn context_usage_badge(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "只读",
        Locale::En => "Read-only",
    }
}

pub fn context_usage_no_data(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "无数据",
        Locale::En => "No data",
    }
}

pub fn context_usage_empty(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "当前会话暂无上下文用量数据。",
        Locale::En => "No context usage data for the current session.",
    }
}

pub fn context_usage_note_refresh(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "数据随每轮对话刷新；固定开销（工具 JSON / 网关开销）为 tiktoken 粗估，可能与网关计费有偏差。"
        }
        Locale::En => {
            "Refreshed each turn; fixed overhead (tool JSON / provider overhead) is a tiktoken estimate and may differ from provider billing."
        }
    }
}

pub fn context_usage_note_estimate(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "当前为基线估算（尚无精确用量），条以虚线标示。",
        Locale::En => "Showing a baseline estimate (no precise usage yet); the bar is dashed.",
    }
}

pub fn context_usage_note_reverse(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "条为当前构成；虚线标出会话内滚动峰值，顶部数字取该峰值，正常对话中单调不减，仅在切换会话或服务端压缩 / 裁剪历史后回落。"
        }
        Locale::En => {
            "The bar shows the current composition; the dashed line marks the session's rolling peak and the headline figure is that peak — monotonically non-decreasing during normal chat and only dropping on session switch or after the server compacts / trims the history."
        }
    }
}

pub fn context_usage_reserved_note(l: Locale, tokens: u32) -> String {
    match l {
        Locale::ZhHans => {
            format!("已预留输出预算 {tokens} tokens（与窗口占用关系未确认，未计入条内）。")
        }
        Locale::En => format!(
            "Reserved output budget {tokens} tokens (its relation to window occupancy is unconfirmed and not counted in the bar)."
        ),
    }
}

/// 条 `aria-label`：说明条为「当前构成」，并在存在峰值虚线时一并说明峰值。
pub fn context_usage_bar_aria(l: Locale, current: &str, peak: Option<&str>) -> String {
    match (l, peak) {
        (Locale::ZhHans, Some(p)) => {
            format!("上下文用量条：当前构成 {current}；虚线标出会话内峰值 {p}")
        }
        (Locale::ZhHans, None) => format!("上下文用量条：当前构成 {current}"),
        (Locale::En, Some(p)) => format!(
            "Context usage bar: current composition {current}; the dashed line marks the session peak {p}"
        ),
        (Locale::En, None) => format!("Context usage bar: current composition {current}"),
    }
}

/// 分段名称（按 key 查表；未知 key 回退到「其他」）。
pub fn context_usage_bucket_name(l: Locale, key: &str) -> String {
    match l {
        Locale::ZhHans => context_usage_bucket_name_zh(key),
        Locale::En => context_usage_bucket_name_en(key),
    }
    .to_string()
}

fn context_usage_bucket_name_zh(key: &str) -> &'static str {
    match key {
        "tool-schema" => "工具定义",
        "other-fixed" => "其他固定开销",
        "message" => "会话内容",
        "attachment" => "附件",
        "used" => "已用",
        "remaining" => "剩余",
        _ => "其他",
    }
}

fn context_usage_bucket_name_en(key: &str) -> &'static str {
    match key {
        "tool-schema" => "Tool schema",
        "other-fixed" => "Other fixed",
        "message" => "Messages",
        "attachment" => "Attachments",
        "used" => "Used",
        "remaining" => "Remaining",
        _ => "Other",
    }
}
