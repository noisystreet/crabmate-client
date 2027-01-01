//! `crabmate-tui tui`：全屏模式（M3–M4）；`let _ = tx.send(..)` 的约定见 [`worker_jobs`]。
//!
//! 布局（仿 Desktop）：左栏会话 + 主区流式 transcript +
//! **右栏工作区目录树（宽屏默认显示；Ctrl+W 聚焦右栏浏览）** + 底栏（多行）输入 +
//! 审批浮层 + 底部状态栏。回合/拉取在持久 worker 线程的 current-thread tokio runtime 中
//! 串行执行（`run_chat_stream_sink` / `fetch_web_sessions` / `fetch_workspace_dir` /
//! `fetch_workspace_projects` / `/status`），避免全屏事件循环与 IO 互相阻塞。raw mode 下
//! Ctrl+C 是按键事件，取消经 [`StreamCancel`] 走"外部取消"通道，不复用文本模式的
//! `ctrl_c` 信号路径。
mod approve;
mod background;
mod background_cmd;
mod body_cache;
// 正文区左键点击的分派（链接 / 折叠 / 兜底）：`on_mouse` 与本文件都贴着门禁，
// 单独成文件后两边都有余量。这里不需要 `#[path]`：模块名与文件名一致（`body_click.rs`），
// 目录模块（本文件）的同级 `mod` 声明默认就解析到它 —— 属性只是冗余。
mod body_click;
// 澄清问卷浮层（issue #424）：绘制 + 多题编辑 + 必填校验，独立成文件
// 以免 `overlay.rs` / `state.rs` 撞 920 行门禁。
mod clarify;
mod clipboard;
// `controls` / `tool_summary` 提到 `pub(crate)`：清除词与控制字符剥离在 crate 根也要用。
pub(crate) mod controls;
mod conv_cmd;
mod ctl;
mod detail;
mod drafts;
mod empty_shell; // 未连接界面（一条 lane 都没有时的那块屏）
// `/editor` 的 markdown 预览单独成文件：`editor_view.rs` 与 `md.rs` 都贴着门禁，而这一块
// 是「复用的 md 管线 + 自己的缓存」，自成一件。
mod editor_md;
mod editor_view;
mod event_loop;
mod exit_flush;
// `/conv export` 的门控与报告：`mod.rs` 贴着 920 行门禁，命令本身另有 3 道门要写。
mod export;
mod help;
mod history;
mod hotkeys;
mod inbound;
mod info_cmd;
mod input_keys;
mod interrupt;
mod lane_cmd;
mod lane_list;
mod layout;
mod links;
mod md;
mod mouse;
mod mouse_drag;
mod palette;
mod pane_drag;
mod pane_render;
mod pane_store;
mod pane_width;
mod parked;
mod paste;
mod pending_lane;
mod permission_intent;
mod pulse;
mod read_jobs;
mod render;
mod resume;
mod serve_defaults;
mod session_index;
mod session_listing;
mod session_refresh;
mod settings;
mod settings_panel;
mod usage_diag;
// 「本地行为」栏的 `CM_TUI_*` 生效值（只读；调运行时同一个判定函数）。
mod settings_panel_env;
mod shell;
mod sidebar_keys;
mod sidebar_window;
mod skill_line;
mod slash_menu;
mod spinner;
mod state;
mod status;
mod status_info;
mod status_stack;
mod status_thinking;
// `caps` 子命令要打印探测结果，`main` 侧需直接读（见 `term_image.rs` 头注释）。
mod lane_route;
pub(crate) mod term_image;
#[cfg(test)]
mod test_support;
mod text;
pub(crate) mod tool_summary;
mod turn_send;
mod turn_state;
mod usage_hydrate;
mod wind_down;
mod worker;
mod worker_ctl;
mod worker_jobs;
mod workspace_cmd;
mod workspace_keys;
mod workspace_tree;
mod ws_event;
mod ws_file_kind;
mod ws_row;
mod ws_sidebar;
mod ws_truncate;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::borrow::Cow;
use std::sync::mpsc::{Receiver, Sender};

use crate::serve::{ApprovalDecision, ChatStreamOutcome, ServeClient, StreamCancel, StreamResume};

use self::approve::decision_summary;
use self::controls::{Control, clear_word, parse_control, set_mode_field, set_override_field};
use self::hotkeys::is_ctrl_c;
use self::inbound::Inbound;
use self::lane_route::TurnSession;
use self::pending_lane::PendingLanes;
use self::settings::PersistedSettings;
use self::settings_panel::SettingsPanel;
use self::shell::LaneTemplate;
use self::worker::{JobCancel, LaneId, UiEvent, WorkerJob};
use super::SessionPrefs;
use state::{Focus, LineKind, UiState};

// 入口 re-export：`startup::run_tui_cmd` 调 `tui_mode::run_tui`（实现在 `shell`）。
pub use self::shell::run_tui;
// 连接数上限与启动校验也放 `shell`（装配 lane 的那一层），调用方只留一行。
pub(crate) use self::shell::check_lane_capacity;

/// 一条连接（lane）的完整 UI 状态与依赖。
///
/// 由原 `TuiApp` 整体改名而来：`tui_mode` 下近 400 处 `self.st` / `self.cancel` 等
/// 访问因此**一行都不用改**。多 lane 只在外层 [`TuiApp`] 增一层路由，见
/// `docs/design/tui_multi_server.md` §4.1。
struct LaneApp<'a> {
    /// 本条 lane 的标识：SSE 流事件按它分发（见外层 [`TuiApp::on_msg`]）。
    id: LaneId,
    /// 左栏下半 lane 列表里显示的名字。W2 用 `local`；W3 起来自 profile 名。
    label: String,
    /// 本条 lane 的连接。
    ///
    /// `Cow` 而非 `&'a ServeClient`：启动装配借 `startup` 那份（零拷贝），运行期
    /// `/lane attach|new|attach-url` 造出来的没有可借对象，只能自己持有（Deref 到 `&ServeClient`）。
    client: Cow<'a, ServeClient>,
    /// 本条 lane 自己的表达层（`/model` `/mode` `/role` `/perm` 与 CLI 初值）。
    ///
    /// **自有而非借用**：多 lane 各自一份，`/model` 只影响当前 lane；
    /// `&mut` 借用会让第二条 lane 无法构造（见 `docs/design/tui_multi_server.md` §4.1）。
    overrides: SessionPrefs,
    yes: bool,
    /// `--no-keyring`：设置面板里 API 密钥行禁写（也不参与 key_set 判定）。
    no_keyring: bool,
    st: UiState,
    /// 会话级输入草稿：切会话 / 新建时换入换出（见 `drafts`）。
    drafts: drafts::Drafts,
    /// UI 事件发送端：读请求 `spawn` 出去后自己回包，不经 worker 队列。
    ///
    /// 接收端**不在这里**：所有 lane 共用一个通道，`rx` 由外层 [`TuiApp`] 独占持有，
    /// 否则多条 lane 会彼此抢消息（见 `docs/design/tui_multi_server.md` §4.2）。
    tx: Sender<Inbound>,
    job_tx: Sender<WorkerJob>,
    job_cancel: JobCancel,
    cancel: Option<StreamCancel>,
    /// 本条 lane 发起的**进程级**退出请求（`/quit`、第二次 Ctrl+C、`quit_pending` 落地）。
    ///
    /// 语义是「退出整个 TUI」（摘单条用 `/lane detach`），所以消费方是外壳：
    /// `TuiApp::exit_requested` 扫**全部** lane —— 只判当前 lane 会让后台 lane 的请求
    /// 一直悬着，直到用户切过去才突然退出（issue #338）。
    exit: bool,
    /// `/quit`（`/exit`、`/q` 同义）请求在回合结束后退出（回合进行中先取消并等待）。
    quit_pending: bool,
    /// transcript 物理行的行级缓存（只重建变化的行，见 `body_cache`）。
    body: body_cache::BodyCache,
    /// 设置面板（`/settings` / F2 打开；`None` = 关闭）。
    panel: Option<SettingsPanel>,
    /// serve user-data 设置快照（启动拉取 / 保存成功后更新；随轮与状态行合成用）。
    persisted: Option<PersistedSettings>,
    /// 上一帧的终端尺寸：鼠标命中检测要按同一套分区重算矩形。
    last_size: (u16, u16),
    /// 正在拖拽的分隔线（`None` = 没在拖；按下开始、松开结束，见 `pane_drag`）。
    ///
    /// 放 `LaneApp` 而不是 `UiState`：它是一次指针手势的中间态，不是可渲染的界面状态 ——
    /// 放 `st` 里会让「同尺寸同内容的两帧」不再相等，反而更难判「要不要重绘」。
    pane_drag: Option<pane_drag::PaneDrag>,
    /// 右栏左键的双击识别（`/editor` 视图下双击文件行 = 打开它，见 [`mouse::ClickTracker`]）。
    ///
    /// 与 `pane_drag` 同处一层、同样的理由：一次指针手势的中间态，不是可渲染状态。
    ws_click: mouse::ClickTracker,
    /// 上次**落盘**的两栏列宽（`pane_store`，issue #407 的 P2）。
    ///
    /// 同时充当「宽度是否变过」的判据：只在 `st.pane` 与它不同时落盘（左键松开是
    /// 高频动作），写失败时**不**更新它，于是下一次手势会再试。
    pane_saved: pane_width::PaneWidths,
    /// 落盘失败的提示是否已经说过。
    ///
    /// 每拖一次就报一次会把 transcript 刷成日志；但完全不说是更坏的选择 ——
    /// 用户会以为宽度存下来了，下次启动回到默认却查不出原因。
    pane_save_warned: bool,
    /// 列宽落到哪个文件（装配时解析一次，随 lane 持有；见 `pane_store`）。
    pane_store: pane_store::PaneStore,
    /// `/conv new` 的会话索引状态（新建 / 在途 / 待起名 / 待绑定，见 `session_index`）。
    index: session_index::UiIndexState,
    /// 可 `/resume` 的断点（serve 侧 job 可能仍在跑；保留规则见 `resume` 模块）。
    resume: Option<resume::ResumePoint>,
    /// 在途回合的原始输入：回合结束后据此决定要不要留断点（`/resume` 需重发同一轮）。
    sent_turn: Option<resume::TurnEcho>,
    /// `/background` 设置的 kitty 像素背景；`None` = 不画（默认关闭）。
    bg: Option<background::Background>,
    /// 外壳级控制面通道；`None` = 未启用（`/ctl` 会说明原因）。
    ///
    /// 只存**通道**不存 socket：socket 是全局资源，由 `worker_ctl` 那个线程独占并在
    /// 那里串行调用（issue #350）；归属靠消息里的 `LaneId` 认。
    ctl: Option<worker_ctl::CtlHandle>,
    /// 回合结束、待外壳统一发送的会话刷新意图（见 [`session_refresh`]）。
    ///
    /// 只置位、不在这里发请求：每条 lane 每轮各发一次 `RefreshSessions` 就是 N 倍
    /// 扇出，外壳按窗口合并后再发（issue #349）。
    session_refresh_pending: bool,
    /// 有一次 `/conv export` 在途。只做「一次一个」的门：回包一律落盘（见 `export.rs`）。
    export_in_flight: bool,
    /// 后台 lane 有新输出、用户还没看（左栏那一行的未读点）。由外壳置位 / 清零。
    unread: bool,
    /// 在途回合的开始时刻（左栏显示耗时）；`None` = 空闲。从**发出**算起：首 token 之前的排队与建连同样是等。
    turn_started: Option<std::time::Instant>,
    /// 被切走的会话：transcript 与在途回合都留在这里继续接收事件（见 [`parked`]）。
    parked: parked::ParkedSessionMap,
    /// 借位态（停泊槽的会话正换进 `st` 处理事件）：`TurnDone` 据此不自动发排队消息。
    in_borrow: bool,
}

/// 多 lane 外壳：持有 N 条 lane 与当前聚焦的那条。
///
/// 键盘 / 鼠标输入路由给当前 lane，SSE 与回合同步结果按 `LaneId` 分发；lane 的新增
/// （`/lane attach|new`）与切换都是**外壳动作** —— 单条 lane 无权改 `lanes`，
/// 否则每条都得知道全局有几条（见 `docs/design/tui_multi_server.md` §4.2）。
struct TuiApp<'a> {
    lanes: Vec<LaneApp<'a>>,
    /// 当前聚焦的 lane 下标（`lanes` 为空时无意义）。
    active: usize,
    /// 所有 lane 共用的事件通道接收端：全进程只有这一个消费者，按标签分发。
    rx: Receiver<Inbound>,
    /// 新增 lane 的装配模板（见 [`LaneTemplate`]）。
    template: LaneTemplate,
    /// 下一条 lane 的编号。**不复用**已退出 lane 的号：`LaneId` 单调递增才没有 ABA。
    next_lane_id: u32,
    /// 回合结束后的会话刷新收敛点：各 lane 置意图位，这里按窗口合并后统一发。
    session_refresh: session_refresh::SessionRefresh,
    /// 待就绪的 lane（`◌` / `✗`）：还不是连接，所以不进 `lanes`，详见 [`pending_lane`]。
    pending: PendingLanes,
    empty: empty_shell::EmptyState,
}

impl<'a> TuiApp<'a> {
    /// 事件入口：三种来源各走各的路（见 [`Inbound`]）。
    ///
    /// 分类由**类型**保证，不靠调用方记得包一层（issue #347）：lane 的出站事件只能经
    /// `LaneTx` 变成 [`Inbound::FromLane`]，外壳动作走 [`Inbound::Shell`]，键盘 / 鼠标 /
    /// 粘贴 / 尺寸是 [`Inbound::Input`]。
    fn on_msg(&mut self, msg: Inbound) {
        // 没有 lane 时走未连接界面（下面每一支都假定当前 lane 存在）。
        if self.lanes.is_empty() {
            return self.on_empty_msg(msg);
        }
        match msg {
            // 全局输入：作用于**当前** lane。切 lane 与点 lane 列表是外壳动作，必须在
            // 进入 lane 之前拦截（lane 无权切自己，否则每条都要知道全局有几条）。
            Inbound::Input(ev) => {
                if let UiEvent::Key(k) = &ev {
                    match hotkeys::of(k) {
                        Some(hotkeys::TopHotkey::NextLane) => return self.switch_lane(1),
                        Some(hotkeys::TopHotkey::PrevLane) => return self.switch_lane(-1),
                        Some(hotkeys::TopHotkey::GotoLane(n)) => return self.goto_lane(n),
                        // 跳到在等审批的那条：同样必须在外壳层做（要知道全局有几条、
                        // 谁在等），而且不能让这次按键漏进 lane 的输入框。
                        Some(hotkeys::TopHotkey::NextApproval) => {
                            return self.focus_next_approval();
                        }
                        // F7：重开收起过的问卷。没有待填问卷时 `reopen_clarify` 是 no-op，
                        // 但按键仍在这里吃掉 —— F7 没有第二含义，漏进输入框只会更好奇。
                        Some(hotkeys::TopHotkey::ReopenClarify) => {
                            self.lane_mut().reopen_clarify();
                            return;
                        }
                        _ => {}
                    }
                }
                // 左栏下半的 lane 列表：点一下切过去，这次点击不进入 lane。
                if let UiEvent::Mouse(m) = &ev
                    && let Some(idx) = self.lane_at_click(m)
                {
                    self.active = idx;
                    return;
                }
                self.lane_mut().on_msg(ev);
            }
            // 某条 lane 的出站事件：拆归属 + 三件全局动作 + 按 id 分发，全在 `lane_route`。
            Inbound::FromLane(id, ev) => self.on_lane_event(id, ev),
            Inbound::Shell(ev) => self.on_shell(ev),
        }
    }
}

impl LaneApp<'_> {
    /// 先把 body 缓存推到最新：流式期只重建被改动的那一行，其余行复用。
    fn prepare_body(&mut self, terminal_width: u16) {
        let width = render::chat_body_width(self.st.pane_layout(), terminal_width);
        self.body.ensure(&self.st, width);
    }
}

impl LaneApp<'_> {
    fn on_ctrl_c(&mut self) {
        // 第一次 = 取消（走统一收尾：卡在审批浮层时也立刻撤掉，否则 gate 要等满
        // `APPROVAL_WAIT` 才收尾，而屏幕早已写着「正在取消回合…」—— issue #346）；
        // 第二次 = 强退。空闲 lane 上直接退出 —— 但导出没有取消通道，别让它顺手退掉整个 TUI。
        if export::on_ctrl_c(self) {
            return;
        }
        if !self.request_stop("正在取消回合…（再按一次 Ctrl+C 强退）") {
            self.exit = true;
        }
    }

    fn use_selected(&mut self) {
        // 选中的正是 `/conv new` 刚建、还没发过消息的空行：它已经是当前会话，
        // 「使用」它等于原地打转（`switch_to_conv` 还会把这条空行回收掉）。
        if session_index::selection_is_pending_blank(
            self.index.local_new_session.as_deref(),
            &self.st.sessions,
            self.st.selected,
        ) {
            self.st.push_line(
                LineKind::System,
                "这就是当前新会话（还没有 server conversation_id）：直接输入即可",
            );
            return;
        }
        let Some(resume) = self.st.selected_resume() else {
            // 选中的是「切走时留住的那条未绑定会话行」（issue #845）：它没有
            // `server_conversation_id`，`selected_resume()` 只会给 `None` —— 得在拒绝之前
            // 认出来，否则用户看到的是「该会话还没有 server conversation_id」这种死路。
            if self.selected_is_kept_unbound_row() {
                self.return_to_kept_unbound();
                return;
            }
            self.st.push_line(
                LineKind::System,
                "该会话还没有 server conversation_id：先发一条消息（首轮结束会自动绑定）",
            );
            return;
        };
        let title = self
            .st
            .sessions
            .get(self.st.selected)
            .map(|r| r.title.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("(untitled)")
            .to_string();
        self.switch_to_conv(resume, Some(&title));
    }

    /// 切到指定 `conversation_id`：**回合进行中也允许切走**（与 Desktop 同口径）。
    ///
    /// 在途回合连同它的 transcript 一起进停泊槽（见 [`parked`]）：之后到达的增量按归属
    /// 写回槽里，切回来直接接上，不重发历史请求。
    fn switch_to_conv(&mut self, resume: String, title: Option<&str>) {
        // 必须在停泊之前抓住「切换前那个视图」的绑定：`park_current_session` 之后
        // `st.conversation_id` 已是空白，回放失败时就不知道该退回哪里（早先正是在
        // `replay_into` 里读它，于是切换路径上 prev 永远是 `None`，失败只能退到新会话）。
        let prev = self.st.conversation_id.clone();
        // 切走前回收「/conv new 建的空行」并把服务端 active 指过去（对齐 Web reclaim）
        // —— 例外：那条未绑定会话还有东西可回去时只留行 + 改 active（issue #845）。
        let next_row = self.row_id_for_conversation(&resume);
        self.leave_current_for_switch(next_row);
        // 权限意图属于**上一个**会话：切走即清（同 Desktop 的 owner 规则）。留着它等于把
        // 「为 A 选的档」静默用到 B —— 选低了会报错，选高了不会。`/mode` `/role` 不清。
        self.overrides.permission_level = None;
        // 草稿按会话换入换出：当前内容存回旧会话，再取目标会话那一份（见 `drafts`）。
        // **必须在停泊之前**：`swap_draft_in` 用当前的 `st.conversation_id` 判定存回谁的槽。
        self.swap_draft_in(Some(&resume));
        // 旧会话整体进停泊槽（transcript / 在途 cancel / 断点 / 起跑时刻一起走），
        // 于是回合进行中切走也不会把它的增量丢进新会话的屏幕。
        self.park_current_session();
        self.st.focus = Focus::Input;
        // 目标会话若正在停泊槽里（刚从这里切走）→ 直接接上；否则清空后回放它的历史。
        if !self.restore_parked_session(&Some(resume.clone())) {
            history::replay_into(self, resume, title, prev);
        }
        // 权限投影同样是**按会话**算的：宁可短暂不显示，也别拿上一个会话的档位撑场面。
        self.forget_permission_view();
    }

    fn refresh_sessions(&mut self) {
        if self.job_tx.send(WorkerJob::RefreshSessions).is_err() {
            self.st
                .push_line(LineKind::System, "刷新会话失败：worker 已退出");
        }
    }

    /// 聚焦右栏工作区目录树（Ctrl+W / 会话栏 w）；根列表未就绪时先拉一次。
    fn focus_workspace(&mut self) {
        if !self.st.ws_ready && !self.st.ws_root_pending {
            self.st.ws_begin_root_fetch();
            self.refresh_workspace(false);
        }
        self.st.focus = Focus::Workspace;
    }

    /// 拉 serve 侧事实（`/status` + `/permission`），**带当前会话**（见 `WorkerJob::RefreshStatus`）。
    pub(super) fn refresh_status(&mut self) {
        if self
            .job_tx
            .send(WorkerJob::RefreshStatus {
                conversation_id: self.st.conversation_id.clone(),
            })
            .is_err()
        {
            self.st
                .push_line(LineKind::System, "刷新状态失败：worker 已退出");
        }
    }

    /// 启动时拉取一次 user-data 设置快照（prefs + llm-overrides）→ 持久层。
    fn load_user_settings(&mut self) {
        if self.job_tx.send(WorkerJob::LoadUserSettings).is_err() {
            self.st
                .push_line(LineKind::System, "拉取设置失败：worker 已退出");
        }
    }

    /// 回车 / Ctrl+O：先按控制斜杠处理，否则提交消息（回合在跑则保留输入并提示）。
    fn on_submit(&mut self) {
        let text = self.st.current_input();
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if let Some(control) = parse_control(&trimmed) {
            self.st.take_input();
            self.apply_control(control);
            return;
        }
        if self.st.running() {
            // 忙时不再丢弃：文本进排队槽，回合正常结束后自动发出（Esc 清队）。
            self.queue_submit(&trimmed);
            return;
        }
        self.st.take_input();
        self.start_turn(&trimmed);
    }

    fn apply_control(&mut self, control: Control) {
        match control {
            Control::Quit => {
                // 忙时先取消并等这一轮收尾，走与 Ctrl+C 同一个收尾入口（**撤审批浮层**
                // 也在里面 —— 少了它，卡审批的回合要等满 `APPROVAL_WAIT` 才收尾，
                // 退出就白等 600 s，issue #346）；已经在取消中则直接退出。
                let stopping = self.request_stop(
                    "正在取消回合…完成后退出整个 TUI（所有连接；只摘一条用 /lane detach，再按一次 Ctrl+C 强退）",
                );
                if !stopping {
                    self.exit = true;
                }
                if self.st.running() {
                    self.quit_pending = true;
                }
            }
            Control::Help => self.st.show_help(),
            Control::Find(arg) => self.do_find(arg),
            Control::Fold(arg) => self.st.fold_command(arg.as_deref()),
            Control::Detail(arg) => self.st.open_detail_command(arg.as_deref()),
            Control::Background(arg) => self.set_background(arg),
            Control::Copy(arg) => self.copy_last(arg),
            Control::Ctl => self.fetch_ctl_list(),
            Control::Lane(Ok(cmd)) => self.lane_command(cmd),
            // 用法提示写进 transcript：命令在输入框里已经消失，不留痕等于什么都没发生。
            Control::Lane(Err(usage)) => self.st.push_line(LineKind::System, &usage),
            Control::Workspace(arg) => self.workspace_command(arg),
            Control::Editor(arg) => self.editor_command(arg),
            Control::Changelog => self.changelog_command(),
            Control::Mv(arg) => self.mv_command(arg),
            Control::Chat => self.editor_close(),
            Control::Resume => self.resume_turn(),
            Control::Older => history::load_older(self),
            Control::Model(arg) => {
                let echo = set_override_field(&mut self.overrides.model, arg, "model");
                self.st.push_line(LineKind::System, &echo);
            }
            Control::Mode(arg) => {
                let echo = set_mode_field(&mut self.overrides.session_mode, arg);
                self.st.push_line(LineKind::System, &echo);
            }
            Control::Role(arg) => {
                let echo = set_override_field(&mut self.overrides.agent_role, arg, "role");
                self.st.push_line(LineKind::System, &echo);
            }
            Control::Perm(arg) => self.submit_permission_slash(arg),
            Control::Status => {
                self.refresh_status();
                self.st.push_line(LineKind::System, "正在刷新 serve 状态…");
            }
            Control::Settings => self.open_settings(),
            Control::Info(cmd) => self.apply_info_control(cmd),
            other @ (Control::ConvNew
            | Control::ConvRefresh
            | Control::ConvFilter(_)
            | Control::ConvTurn(_)
            | Control::ConvUse(_)
            | Control::ConvUnknown(_)
            | Control::ConvExport(_)) => self.apply_conv_control(other),
        }
    }

    /// `/find`：设置搜索词/跳下一处/清除（Ctrl+E 之外的本地只读命令）。
    fn do_find(&mut self, arg: Option<String>) {
        match arg {
            Some(t) if clear_word(&t) => {
                self.st.clear_search();
                self.st.push_line(LineKind::System, "搜索已清除");
            }
            Some(term) => {
                if self.st.start_search(&term) == 0 {
                    let needle = self.st.search_term().unwrap_or(&term);
                    self.st.push_line(
                        LineKind::System,
                        &format!("「{needle}」无匹配（新内容到达后可再 /find 跳转）"),
                    );
                }
            }
            None => {
                if !self.st.search_active() {
                    self.st.push_line(
                        LineKind::System,
                        "当前无搜索词：/find <词> 开始搜索（/find 空参跳下一处）",
                    );
                } else if self.st.next_search_hit().is_none() {
                    self.st.push_line(LineKind::System, "无更多匹配行");
                }
            }
        }
    }

    fn on_key(&mut self, key: KeyEvent) {
        // 键盘接管：焦点不再算「鼠标点出来的」，侧栏底部的按键提示行随之恢复
        // （鼠标点击后不画那条提示，见 `UiState::pane_hint_visible`）。
        self.st.focus_by_pointer = false;
        // 审批浮层优先：只认决策键与「看完整命令」的键（Ctrl+E 展开 / 展开后滚动），
        // 其余输入一律忽略（防多重审批叠栈）。
        if self.st.approval.is_some() {
            self.on_approval_key(&key);
            return;
        }
        // 非阻塞模态浮层（问卷 / 工具详情）先吃键；阻塞门审批已在上一个分支拦下。
        if self.consume_modal_key(&key) {
            return;
        }
        if is_ctrl_c(&key) {
            self.on_ctrl_c();
            return;
        }
        // 权限档位菜单（状态行 `perm` 段点开）：模态浮层，先吃方向键 / Enter / Esc。
        if self.on_permission_menu_key(&key) {
            return;
        }
        // 顶层快捷键（F6 设置 / F3 状态栈）：打包成一个判定，给这条 if 链腾出 CCN。
        if self.on_hotkey(&key) {
            return;
        }
        // 设置面板打开：按键全部交给面板（不再走 Workspace/Sidebar/输入分发）。
        if self.panel.is_some() {
            self.on_settings_key(key);
            return;
        }
        if self.st.focus == Focus::Workspace {
            self.on_workspace_key(key);
            return;
        }
        if self.st.focus == Focus::Sidebar {
            self.on_sidebar_key(key);
            return;
        }
        // composer 的 `/` 补全菜单打开时先吃方向键 / Tab / Enter / Esc（对齐 Desktop 浮层）。
        if self.on_slash_menu_key(&key) {
            return;
        }
        self.on_input_key(key);
    }

    /// 顶层（与焦点无关）快捷键的分派：F6 设置面板 / F3 状态栈 / Ctrl+Y 复制。
    ///
    /// 判定表在 [`hotkeys`]：这里只按结果分派，不再往上面那条 if 链（和本方法的
    /// 历史实现）里加分支 —— 两者都贴着 CCN≤10 门禁。
    fn on_hotkey(&mut self, key: &KeyEvent) -> bool {
        // 折叠导航（`Ctrl+G` 进、`↑/↓/Enter/Esc` 留在里面）是**显式模式**而不是热键，
        // 但同样与焦点无关：挂在 `on_input_key` 里会让「焦点在侧栏时按 Ctrl+G 毫无反应」
        // —— `on_key` 在焦点不是 Input 时根本不走那条分支。
        // 放在这里还意味着它**先于** `/` 补全菜单（后者在焦点分支之后）：导航里按 ↑/↓
        // 是换摘要、不是选补全项，两个宿主不该同时在线。
        // 设置面板是模态，而 `on_hotkey` 早于 `panel.is_some()` 分支（F6 要能从面板里
        // 关掉它），所以这里显式让开。
        if self.panel.is_none() && self.st.fold_nav_key(key) {
            return true;
        }
        match hotkeys::of(key) {
            Some(hotkeys::TopHotkey::Settings) => self.toggle_settings(),
            Some(hotkeys::TopHotkey::StatusStack) => self.st.toggle_status_stack(),
            Some(hotkeys::TopHotkey::Copy) => self.copy_last(None),
            Some(hotkeys::TopHotkey::ToggleView) => self.toggle_view(),
            // 切 lane / 跳待审批 / 直达第 n 条都是外壳动作，`TuiApp::on_msg` 已拦截；
            // 到不了这里也按「已消费」兜住，免得方向键 / 数字键再漏给输入框。
            // 不再逐条列举：新增的 lane 级热键本来就该在 `on_msg` 拦，列在这里只会
            // 跟着每一处新热键一起改（`mod.rs` 贴着 920 行门禁）。
            Some(_) => {}
            None => return false,
        }
        true
    }
    /// `/` 补全菜单接管按键；返回 `true` 表示已消费。只在前缀态里成立，所以
    /// `/zzz`（无候选）之类不会把方向键从 transcript 滚动里抢走。
    fn on_slash_menu_key(&mut self, key: &KeyEvent) -> bool {
        self.st.slash_menu_open() && self.slash_menu_key(key)
    }

    /// F6 开关设置面板：关闭时若脏字段则先弹确认（Esc 同语义）。
    fn toggle_settings(&mut self) {
        if self.panel.is_none() {
            // 面板接管键盘：会话栏那次「待确认删除」留到回来再按 y 就是误删，先作废。
            self.st.confirm_delete = None;
            self.open_settings();
        } else {
            self.on_settings_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        }
    }

    /// 关闭审批浮层并把决策回传 SSE gate；写一条结果系统行。
    /// `via_ctrl_abort`：Ctrl+C/D 触发的拒绝不等于取消回合，提示用户还需再按一次。
    fn answer_approval(&mut self, decision: ApprovalDecision, via_ctrl_abort: bool) {
        let Some(overlay) = self.st.approval.take() else {
            return;
        };
        let preview = overlay.preview();
        let _ = overlay.answer.send(decision);
        let summary = decision_summary(&decision);
        self.st
            .push_line(LineKind::System, &format!("{summary}命令审批：{preview}"));
        if matches!(decision, ApprovalDecision::Deny) && via_ctrl_abort {
            self.st.push_line(
                LineKind::System,
                "回合仍在跑：再按一次 Ctrl+C 可取消当前回合",
            );
        }
    }

    fn on_turn_done(
        &mut self,
        outcome: ChatStreamOutcome,
        error: Option<String>,
        interrupted: Option<StreamResume>,
    ) {
        // 排队处置取决于这一轮怎么结束：先记标志（下面会复位 / move 走 error）；中断也算非正常。
        let cancelled = self.st.cancel_sent;
        let failed = error.is_some() || interrupted.is_some();
        self.st.release_turn();
        self.st.cancel_sent = false;
        self.cancel = None;
        self.turn_started = None;
        // 断点：只有「serve 侧 job 可能仍在跑」才留（规则与 repl 同源，见 `resume`）。
        self.record_turn_outcome(&outcome, interrupted);
        // 诊断（#472）：本轮有没有收到用量快照。必须在下面 `if let Some(cid)` **之前**取 ——
        // 那里会把 `outcome.conversation_id` move 走。每轮一条，供「状态行冻住」时对照。
        self.st.turn_usage_diag.record_turn_end(
            outcome.conversation_id.as_deref(),
            self.st.has_usage_snapshot(),
        );
        // 只读的设置面板随回合结束自动解锁（保留面板，不需重开）。
        if let Some(panel) = self.panel.as_mut() {
            panel.unlock_after_turn();
        }
        if let Some(cid) = outcome.conversation_id {
            // 收下 id；换了会话就顺带带新 id 重拉权限投影（理由见 `adopt_turn_conversation`）。
            self.adopt_turn_conversation(&cid);
            // `/conv new` 建的本地行还没有服务端 id：首轮结束就补上（左栏 `>` 与
            // `/conv use`、Web 端续聊都靠它）。
            self.bind_new_session(&cid);
            // 没有待认领的行时（典型：重启后没按 `/conv new` 直接发消息），
            // 按 cid 反查左栏行补标题；有认领行的路径已在 `start_turn` 起过名。
            self.retitle_by_conversation(&cid);
            // cid 一到，新会话的 `~` 基线就不再适用（`UiState::context_text` 只认「无 cid」）：
            // 这一轮若没带实测，补一次用量水合，否则状态行会从 `~12k` 掉回占位 `—`。
            self.hydrate_usage_if_unmeasured(&cid);
        }
        if let Some(msg) = error {
            self.st
                .push_line(LineKind::System, &format!("回合出错：{msg}"));
        }
        // 回合后会话列表可能变化（新会话绑定 id / 标题）。只置意图位，由外壳按窗口
        // 合并后统一发（issue #349）。
        self.session_refresh_pending = true;
        if self.quit_pending {
            self.exit = true;
            return;
        }
        // 忙时排队的下一句：正常结束才自动发出（取消 / 出错退回输入框，见 `drafts`）。
        // 一轮结束：把这轮的执行过程折成一条摘要（issue #369）。放在排队消息之前 ——
        // 那条消息若立刻发出，新一轮的过程行应当接在这条摘要之后。
        self.st.fold_after_turn(cancelled, failed);
        self.flush_queued_after_turn(failed, cancelled);
        // 澄清问卷（issue #424）：到达时没弹（会挡住正在写的 transcript），此刻才展开。
        // **排在排队消息之后**：那一句会立刻开一个新回合（`running` 又为真），
        // `open_clarify_after_turn` 会因此让位 —— 否则浮层盖住新一段 transcript，
        // 而 Enter 还会在没有守卫的路径上再发一轮。
        self.open_clarify_after_turn();
    }

    fn on_msg(&mut self, msg: UiEvent) {
        match msg {
            // 回合归属包装：外层（`TuiApp::on_msg`）已用 `lane_route::split_turn` 拆过；
            // 走到这里说明某条路径漏拆，就地拆开交给归属分派 —— 静默丢弃会让那一轮的
            // 正文凭空消失，比多一次递归难查得多。
            UiEvent::Turn {
                session,
                attach_generation,
                ev,
            } => self.on_turn_event(TurnSession::of(session, attach_generation), *ev),
            UiEvent::Key(key) => self.on_key(key),
            // 粘贴整段进输入框（不改焦点、不提交）：见 `paste` 模块头注释。
            UiEvent::Paste(text) => self.on_paste(text),
            // 鼠标：右栏工作区目录树的点击/滚轮（审批凥层/设置面板打开时内部直接忽略）。
            UiEvent::Mouse(m) => self.on_mouse(m),
            // 尺寸变化只为唤醒：真值在 `draw_frame` 前现查（`sync_terminal_size`），变体不带尺寸。
            UiEvent::Resize => {}
            UiEvent::Text(delta) => {
                self.st.turn_usage_diag.mark_model_output();
                // 回合生命周期（#898）：正文增量 → 共享 `SseControl::ModelTextDelta`。
                self.st.turn_stream_model_output();
                self.st.stream_delta(LineKind::Assistant, &delta);
            }
            UiEvent::Skills(result) => self.st.set_skills(result),
            UiEvent::TurnBranched(result) => self.on_turn_branched(result),
            UiEvent::Thinking(delta) => {
                self.st.turn_usage_diag.mark_model_output();
                self.st.turn_stream_model_output();
                self.st.stream_delta(LineKind::Thinking, &delta);
            }
            UiEvent::System(line) => self.st.push_line(LineKind::System, line.trim()),
            UiEvent::PromptTokens(snap) => {
                // 本轮收到过实测（#472 的逐轮判定要用）：任一帧即可，分类器不按帧类型过滤。
                self.st.turn_usage_diag.mark_measured();
                self.st.set_prompt_tokens(*snap);
            }
            // 回合末补拉的用量：带 cid，回包晚到（用户已切走）就丢弃，不挂到当前会话上。
            UiEvent::UsageHydrated {
                conversation_id,
                snapshot,
            } => self.on_usage_hydrated(&conversation_id, snapshot),
            // 压缩 / 裁剪后水位回落（ADR 0005）：只增不减会让数字虚高。顺带落一行说明
            // （#478）—— 否则用户只看到 `ctx` 自己变小，没有任何可读的原因。
            UiEvent::ContextTrim(after) => self.st.note_context_trim(after),
            // 本轮注入的 skill（ADR 0003）：与 Desktop 的 skill 卡同义——只要 detail 里有
            // skills 就成行，不受「显示每轮注入」开关影响。
            UiEvent::SkillInject(info) => self
                .st
                .push_line(LineKind::Skill, &skill_line::skill_line_text(&info)),
            // 澄清问卷（issue #424）：**先记状态，不立刻弹**。问卷是 Server 在工具成功后
            // 补发的，此刻本轮往往还在流 —— 浮层会盖住正在写的 transcript。`TurnDone`
            // 时再展开（见 `on_turn_done`）。落一行 System 让用户在流结束前就知道有事要办。
            UiEvent::Clarify(info) => self.begin_clarify(info),
            UiEvent::ToolStart {
                tool_call_id,
                name,
                note,
                path,
            } => {
                self.st.turn_usage_diag.mark_model_output();
                self.st.turn_stream_tool_declared();
                let row = self.st.tool_start(&tool_call_id, &name, note.as_deref());
                // 起点就记下**参数侧**的文件（#845）：工具还在跑时 `/detail` 的 `o` 已经能开。
                // 结果那帧**若带** `primary_path`，下方会覆写它（`None` 是 no-op —— 不会把这条抹掉）。
                self.st.remember_tool_path(row, path.as_deref());
            }
            UiEvent::ToolEnd {
                tool_call_id,
                name,
                ok,
                note,
                detail,
                path,
            } => {
                self.st.turn_usage_diag.mark_model_output();
                self.st.turn_stream_tool_result();
                let row =
                    self.st
                        .tool_end(&tool_call_id, &name, ok, note.as_deref(), detail.as_deref());
                // 这一行指哪个文件：`/detail` 浮层里按 `o` 就靠它（issue #845 项 4）。
                self.st.remember_tool_path(row, path.as_deref());
            }
            UiEvent::Approval { prompt } => {
                // 审批浮层优先级高于设置面板：面板（只读）开着时先关掉再弹审批，
                // 避免按键被面板截走导致审批悬挂。
                self.panel = None;
                // 审批期间只认决策键，会话栏的待确认删除留到审批结束就是误删。
                self.st.confirm_delete = None;
                self.st.begin_approval(&prompt.req, prompt.answer);
            }
            UiEvent::ApprovalExpired { notice } => {
                // 浮层还挂着就撤掉：它手里那条 `answer` 已断开，留着只会误导 ——
                // 用户按 Enter 会静默失败，而屏幕上仍显示「等你确认」。
                self.st.approval = None;
                self.st.push_line(LineKind::System, &notice);
            }
            UiEvent::TurnDone {
                outcome,
                error,
                interrupted,
            } => self.on_turn_done(outcome, error, interrupted),
            UiEvent::Sessions(result) => match result {
                Ok(list) => {
                    self.st.active_session_id = list.active_session_id;
                    self.st.replace_sessions(list.sessions);
                    // 待定位的新建行只能在刷新回来的列表里按 id 找（见 `session_index`）。
                    self.apply_pending_select();
                    // 启动后第一次拿到列表：默认回放 serve 侧正在用的会话（左栏也标成在用），
                    // 只做一次；要开新对话 `/conv new`（见 `history::replay_startup_conversation`）。
                    history::replay_startup_conversation(self);
                }
                Err(e) => {
                    self.st
                        .push_line(LineKind::System, &format!("拉取会话列表失败：{e}"));
                }
            },
            UiEvent::ConversationHistory {
                conversation_id,
                before_index,
                result,
                snapshot,
            } => history::on_result(self, &conversation_id, before_index, result, snapshot),
            // 导出正文已在 worker 里渲染好：这里清在途标记后落盘（归属见 `export.rs`）。
            UiEvent::Exported(done) => export::on_result(self, *done),
            UiEvent::SessionIndex { result, op } => self.on_session_index(result, op),
            UiEvent::Status {
                conversation_id,
                result,
            } => self.on_serve_status(conversation_id, result),
            UiEvent::PermissionWritten {
                level,
                outcome,
                generation,
            } => self.on_permission_written(&level, outcome, generation),
            UiEvent::WorkspacePath(path) => self.st.workspace_path = path,
            UiEvent::Workspace {
                result,
                keep,
                generation,
            } => self.on_workspace_root(result, keep, generation),
            // 目录 / 文件两类拉取结果共用一道 `ws_generation` 门控，实现见 `ws_event`：
            // 代数不符就丢弃（中途切过工作区，旧结果属于旧工作区）。
            ev @ (UiEvent::WorkspaceDir { .. }
            | UiEvent::WorkspaceFile { .. }
            | UiEvent::EditorSaved { .. }) => self.on_ws_event(ev),
            UiEvent::WsProjects(result) => self.st.ws_pick_projects(result),
            UiEvent::WsProjectSwitch(result) => self.on_ws_project_switch(result),
            UiEvent::WorkspaceQuery(result) => self.on_workspace_query(result),
            UiEvent::WorkspaceMv(result) => self.on_workspace_mv(result),
            UiEvent::WorkspaceChangelog(result) => self.on_workspace_changelog(result),
            UiEvent::WorkspaceSet(result) => self.on_workspace_set(result),
            UiEvent::CtlList(result) => ctl::on_ctl_list(self, result),
            UiEvent::CtlReport { name, report } => ctl::on_ctl_report(self, name, report),
            UiEvent::UserData(result) => self.on_user_data(result),
            UiEvent::SavedLlm(result) => self.on_settings_saved_llm(result),
            UiEvent::SavedPrefs(result) => self.on_settings_saved_prefs(result),
            UiEvent::SavedStore(result) => self.on_settings_saved_store(result),
            UiEvent::SavedMcp(result) => self.on_settings_saved_mcp(result),
            UiEvent::Interrupted { key } => self.on_interrupt(key),
            UiEvent::ConfigReloaded(result) => self.on_config_reloaded(result),
        }
    }

    fn start_turn(&mut self, message: &str) {
        // 普通回合意味着上一份问卷的那一轮已作废（否则之后每轮结束都会再弹出来）。
        self.discard_stale_clarify();
        // `/conv new` 建的空行还没有名字：首条消息就是它的标题（与 Web 同规则）。
        self.retitle_new_session_for_first_turn(message);
        let opts = self.build_turn_opts(message, None);
        self.st.push_line(LineKind::User, message);
        self.dispatch_turn(opts);
    }

    /// 提交澄清问卷（issue #424）：与 [`Self::start_turn`] 同一条路径，只多一份答案。
    ///
    /// 单独一个函数而不是给 `start_turn` 加 `Option` 参数：问卷提交是**唯一**会带
    /// `clarify_questionnaire_answers` 的入口，加参数会让另外十来处调用点都要写 `None`。
    fn start_turn_with_clarify(&mut self, message: &str, answers: serde_json::Value) {
        self.retitle_new_session_for_first_turn(message);
        let mut opts = self.build_turn_opts(message, None);
        opts.clarify_questionnaire_answers = Some(answers);
        self.st.push_line(LineKind::User, message);
        self.dispatch_turn(opts);
    }

    /// 右栏状态栈占用的行数：**渲染与鼠标命中必须用同一份**。
    ///
    /// `draw` 是自由函数、`on_mouse` 是方法，两处各算一遍的话，行数一漂就是
    /// 「点击右栏点到了别的行」或「状态栈底部空一行」—— 都属于难归因的症状。
    pub(super) fn status_stack_rows(&self) -> u16 {
        // 内宽取**本帧终端**夹取后的右栏宽：`render::draw` 里算行数用的是同一个值。
        // 两处若一处用用户选择、一处用夹取结果，栈就会差一行，而鼠标点段正是按行号命中。
        let layout = self.st.pane_layout().clamped(self.last_size.0);
        status_stack::stack_rows(
            &self.status_info(),
            layout.widths.right.saturating_sub(2) as usize,
            self.st.status_stack_collapsed,
        )
    }
}
