//! 全屏 TUI 的 worker 面：键盘事件线程、回合/拉取持久 worker（单 current-thread
//! runtime 串行执行，避免 reqwest 连接池跨多个临时 runtime 复用问题）以及 UI 事件。
//!
//! 拆分出本模块以控制 `mod.rs` 单文件行数（fn-nloc 门禁 ≤ 920）与函数复杂度。

// 非回合 job 的取消封装单独成文件：本模块贴着 920 行上限。
// 子模块按文件位置解析：早期用 `#[path]` 把 cancel / sink / dispatch 留在平铺层，
// 理由是「不想为两个函数新开一层目录」；#644 目录化后它们进了 `worker/`，`#[path]` 随之删除。
mod cancel;

// 全屏 sink（流事件 → UI 事件）也单独成文件：本模块贴着 920 行上限。
mod sink;
// job 分派表（`WorkerJob` → 执行器 + 每个 job 的中断终局键）也单独成文件：
// 本模块贴着 920 行上限，而那张表随 job 数量线性增长。
mod dispatch;

use self::sink::UiSink;

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use crossterm::event::{self, Event, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use tokio::sync::oneshot;

use crabmate_client_api::chat_export::ExportFormat;
use crabmate_client_api::conversation_state::ConversationStateOutcome;
use crabmate_client_api::ctl::{CtlInstance, RestartOutcome};
use crabmate_client_api::prompt_tokens::TiktokenPromptTokensSnapshot;

use crate::conv_export::ExportDone;
use crate::serve::{
    ApprovalGate, AutoAllowOnce, ChatStreamOptions, ChatStreamOutcome,
    ConversationMessagesResponse, ServeClient, SessionIndexApplied, SessionIndexOp, StreamCancel,
    StreamResume, TermError, WebSessionsList, WorkspaceDirData, WorkspaceFile,
    WorkspaceProjectsData, WorkspaceSwitch, WorkspaceSwitchError, run_chat_stream_sink,
};
use crate::turn::{AUTO_RESUME_BACKOFF, AUTO_RESUME_MAX_ATTEMPTS, auto_resume_point};

use self::dispatch::dispatch;
// `pub(super)`：`interrupt.rs` 与 `cancel.rs` 都靠 `super::InterruptKey` 取它。
pub(super) use self::dispatch::InterruptKey;
use super::approve::{APPROVAL_WAIT, ApprovalPrompt, OverlayApprovalGate};
use super::inbound::Inbound;
use super::serve_defaults::ServeDefaults;
use super::settings::{LlmSave, McpSave, PersistedSettings, PrefsSave};
use super::slash_menu::SkillsPayload;

/// 一条实例的 ctl 报告载荷（[`UiEvent::CtlReport`] 的内容）。
///
/// 两个 op 各一支而不是共用 `String`：`status` 与 `restart` 的成功体不同（后者多
/// `restarted` / `notes`），压成文本会提前固化「怎么显示」，也没法各写一条能单测的渲染函数。
pub(super) enum CtlReport {
    /// `{"op":"status"}`：整份 `status_row`。
    Status(Result<CtlInstance, String>),
    /// `{"op":"restart"}`：重启后的状态行 + Server 的 `notes`。
    Restarted(Result<RestartOutcome, String>),
}

/// UI 事件的**载荷**（键盘线程与回合/拉取线程都会产出，但「归谁」由 [`Inbound`] 决定：
/// 全局输入 / 某条 lane 的出站事件 / 外壳动作，见 [`super::inbound`]）。
pub(super) enum UiEvent {
    Key(KeyEvent),
    /// 括号粘贴（bracketed paste）：终端把一次粘贴包成一个事件，**含其中的换行**。
    ///
    /// 与 [`UiEvent::Key`] 分开是因为换行在这条路径上不该被当成提交
    /// （`on_input_key` 里 `KeyCode::Enter => on_submit`）：多行文本要整段进输入框。
    Paste(String),
    /// 鼠标事件（目前只用于右栏工作区目录树的点击/滚轮，见 `mouse.rs`）。
    Mouse(MouseEvent),
    /// 终端尺寸变化：**只作唤醒源，刻意不携带尺寸**。
    /// 真值永远在 draw 前 ioctl 现查（见 `event_loop` 的 `sync_terminal_size`）——
    /// 事件里放一份 w/h 只会诱发「缓存下来省一次 ioctl」这类漏 resize bug。
    Resize,
    Text(String),
    Thinking(String),
    System(String),
    ToolStart {
        tool_call_id: String,
        name: String,
        /// 事件自带的「要执行什么」（`summary` / `argsPreview`）；没有则为空。
        note: Option<String>,
        /// 这一行指哪个文件，取自调用**参数**（`args_path`；issue #845）。
        ///
        /// 与 `ToolEnd.path`（结果信封的 `primary_path`）互补：那个要等工具跑完，
        /// 这个**起点就有** —— 工具还在跑时 `/detail` 的 `o` 就能开文件。
        path: Option<String>,
    },
    ToolEnd {
        tool_call_id: String,
        name: String,
        ok: Option<bool>,
        note: Option<String>,
        /// 工具输出全文（`ToolResultInfo.output` 原样，未截断）；只由 `/detail` 用。
        ///
        /// 与 `note` 分开走：`note` 是工具行**画出来**的那一行摘要，`detail` 只进侧表
        /// （`UiState::tool_details`），不参与渲染，所以它变长不会让任何一帧的排版变重。
        detail: Option<String>,
        /// 这一行工具卡指向的文件（`primary_path`；issue #845 项 4）。
        path: Option<String>,
    },
    Approval {
        prompt: ApprovalPrompt,
    },
    TurnDone {
        outcome: ChatStreamOutcome,
        error: Option<String>,
        /// 传输中断且已拿到 job 句柄时的续流点（`TermError::InterruptedStream`）；
        /// 由 worker 在错误变成字符串之前取出，供 `/resume` 使用。
        interrupted: Option<StreamResume>,
    },
    Sessions(Result<WebSessionsList, String>),
    /// `POST /chat/branch` 的结果：失败**类型化**（`NotFound` 要解绑定、`Conflict` 只提示）。
    TurnBranched(Result<u64, crabmate_client_api::chat_branch::BranchFailure>),
    /// 上下文用量快照（`tiktokenPromptTokens`（`RUN_FINISHED` / `conversation_saved`））：更新状态行上下文段与会话内水位。
    ///
    /// `Box` 是因为它比其它变体大一个量级（7 个 `Option` + 2 个 `String`），没必要让每个
    /// `UiEvent` 都撑到那个尺寸。
    PromptTokens(Box<TiktokenPromptTokensSnapshot>),
    /// 上下文用量**回落**（`timeline_log` 的 `kind=context_trim`）：压缩 / 裁剪后的用量。
    ContextTrim(u32),
    /// 本轮注入的 skill（`timeline_log` 的 `kind=context_inject` 且 `detail.skills` 非空）：
    /// UI 落一行技能行（对齐 Desktop 的 skill 卡，ADR 0003）。
    SkillInject(crabmate_client_api::timeline_skill::SkillInjectInfo),
    /// 澄清问卷题面到达（`clarification_questionnaire`，issue #424）。
    ///
    /// **不是**审批那种阻塞门：UI 只把它记成「待填」，用户在浮层里答完后，
    /// 答案随下一条 `POST /chat/stream` 走 `clarify_questionnaire_answers`。
    Clarify(crabmate_client_api::sse_dispatch::ClarificationQuestionnaireInfo),
    /// 回合末补的用量快照（`GET /conversation/messages` 的 `tiktoken_prompt_tokens`）。
    ///
    /// 与 [`UiEvent::PromptTokens`] 同口径，但**带 `conversation_id`**：这条回包是异步的，
    /// 到达时用户可能已经切走 —— 那个数字属于上一个会话，不能落到当前会话的水位上。
    UsageHydrated {
        conversation_id: String,
        snapshot: Option<TiktokenPromptTokensSnapshot>,
    },
    /// 已持久化会话的历史分页（`GET /conversation/messages`）：只读回放。
    /// 失败只提示，不阻断输入（当前会话仍可继续聊）。
    ConversationHistory {
        conversation_id: String,
        result: Result<ConversationMessagesResponse, String>,
        /// 水合响应自带的用量快照：随回包一起走 `should_apply_reply` 门控
        /// （回包被丢弃时快照也不该生效，与 Web 端同口径）。
        snapshot: Option<TiktokenPromptTokensSnapshot>,
        /// `None` = 最新页（切换会话回放）；`Some` = `/older` 前插页，值即请求用的游标。
        before_index: Option<u32>,
    },
    /// 会话导出结果（`/conv export`）：正文已在 worker 里渲染完，写盘留在 UI 线程
    /// （那边才有 transcript 与报告出口，见 `tui_mode::export`）。
    Exported(Box<ExportDone>),
    /// 会话索引写入（`/conv new` 新建或复用空行 / 首轮后绑定 `conversation_id` / 切走回收）结果。
    SessionIndex {
        result: Result<SessionIndexApplied, String>,
        op: SessionIndexOp,
    },
    /// serve 配置重载结果（`POST /config/reload`）。
    ///
    /// 只有成败一句话：重载后 serve 侧的事实（默认模型 / 工具开关）要等下一次 `/status`
    /// 才反映到状态行，所以这里不携带 `ServeDefaults` —— 携带了就等于假装已经刷新过。
    ConfigReloaded(Result<(), String>),
    /// serve 侧事实（`/status?view=shell` + `/permission`）。
    ///
    /// **带 `conversation_id`**：请求是带着发起时的会话走的（`/permission` 按会话算），回包
    /// 却是异步的 —— 到达时用户可能已经切走或 `/conv new`，那份投影属于上一个会话，落到
    /// 新会话的状态行就是「显示别人的档位」。收口在 [`LaneApp::on_serve_status`]。
    Status {
        conversation_id: Option<String>,
        result: Result<ServeDefaults, String>,
    },
    /// 权限等级意图落盘结果（`POST /conversation/state`）。
    ///
    /// 分两层不是冗余：`Err` = 请求**根本没拿到响应**（建请求 / 网络 / 读 body），
    /// `Ok(outcome)` = 拿到了 HTTP 响应，按共享层分类。合并会凭空造出一个不存在的状态码，
    /// 也就分不清「服务端拒绝了」与「压根没连上」。
    PermissionWritten {
        level: String,
        outcome: Result<ConversationStateOutcome, String>,
        /// 发起时的代数：与 `UiState::permission_generation` 不等即丢弃（连选两档时只有
        /// 最后一次落地，否则慢的那个回包会把界面刷回旧档）。
        generation: u64,
    },
    /// 工作区根路径（`GET /workspace`，随会话刷新顺带拉取；只更新右栏标题，不动目录树）。
    WorkspacePath(Option<String>),
    /// 工作区根目录列表（`GET /workspace`）：路径给右栏标题，entries 给目录树。
    /// `keep` 区分用户手动刷新（保留展开态）与首次/切换工作区（重置）。
    ///
    /// `generation` 与 [`UiEvent::WorkspaceDir`] 同一口径：不符即说明中途切过工作区，
    /// 这条结果属于旧根，必须丢弃 —— 否则旧根的路径与条目会覆盖刚切过去的新根。
    Workspace {
        result: Result<WorkspaceDirData, String>,
        keep: bool,
        generation: u64,
    },
    /// 已展开子目录的列表（`GET /workspace?path=`）结果。
    WorkspaceDir {
        rel: String,
        /// 发起时的 [`UiState::ws_generation`]：回包时代数已变 = 中途切过工作区，
        /// 这条结果属于旧工作区，必须丢弃（否则会把 A 的目录内容写进 B 的缓存）。
        generation: u64,
        result: Result<WorkspaceDirData, String>,
    },
    /// 工作区文件内容（`GET /workspace/file?path=`）结果，供只读编辑器视图使用。
    ///
    /// `generation` 与 [`UiEvent::WorkspaceDir`] 同一口径：回包代已变＝中途切过工作区，
    /// 那条内容属于旧工作区，必须丢弃 —— 否则会把 A 工作区的文件画在 B 的标题下。
    WorkspaceFile {
        rel: String,
        generation: u64,
        result: Result<WorkspaceFile, String>,
    },
    /// `/editor` 保存（`POST /workspace/file`）的回包：成功清脏标，失败把话写进提示行。
    ///
    /// 不过 `ws_generation` 门控：保存是**写**，中途切了工作区也要把结果说清楚
    /// （文件视图那侧还会按 `rel` 再认一次，别把回包安到另一个文件上）。
    EditorSaved {
        rel: String,
        result: Result<(), String>,
        quit_after: bool,
    },
    /// 审批等待超时（[`APPROVAL_WAIT`]）。
    ///
    /// UI 必须据此撤掉浮层：否则它继续画着一个早已按「拒绝」处理掉的请求，
    /// 用户按 Enter 时那条 `answer` 早已断开，静默失败、屏幕上什么都不说。
    ApprovalExpired {
        notice: String,
    },
    /// 项目池列表（`GET /workspace/projects`）。
    WsProjects(Result<WorkspaceProjectsData, String>),
    /// 项目切换（`POST /workspace/projects`）结果：成功为 serve 端工作区路径。
    WsProjectSwitch(Result<String, String>),
    /// `/workspace`（空参）查询结果：serve 当前工作区根。
    WorkspaceQuery(Result<String, String>),
    /// `/changelog` 的回包：已渲染好的 transcript 行（`Err` = serve 原文）。
    WorkspaceChangelog(Result<Vec<String>, String>),
    /// `/mv <from> <to>` 的回包：`Ok(一句话)` = 成了，`Err(serve 原文)` = 没成
    /// （目标已存在是 409，原文直接印给用户，不做二次确认）。
    WorkspaceMv(Result<String, String>),
    /// `/workspace <路径>` 设置结果：成功为生效路径（空串＝serve 默认根）。
    ///
    /// 失败带 `kind`（不是裸字符串）：409 `WORKSPACE_ALREADY_SET` 在自动复位之后基本被
    /// 两步法吃掉，剩下的 `kind` 只用于提示「另起 lane」而非「重试」。`reset` 记录
    /// **有没有先复位过**（切换是自动两步，见 `set_workspace_auto_reset`）。
    WorkspaceSet(Result<WorkspaceSwitch, WorkspaceSwitchError>),
    /// `crabmatectl` 控制面的实例列表（unix socket 上的 `{"op":"list"}`）。
    ///
    /// 失败给**已经面向用户**的文案（`CtlCallError::user_message`）：控制面的三类失败
    /// （连不上 / 读写失败 / 被拒绝）处置各不相同，压成一个裸字符串再让 UI 重新猜分类
    /// 没有意义 —— 分类留在 `serve::ctl`，UI 只负责显示。
    CtlList(Result<Vec<CtlInstance>, String>),
    /// 单条实例的报告（`status` 详情 / `restart` 结局）。
    ///
    /// 两个 op 共用**一个**变体：`mod.rs` 的 `on_msg` 贴着 920 行门禁，一条分派比两条
    /// 省一行；而两者的归属与渲染完全一致 —— 都写进敲命令的那条 lane 的 transcript。
    CtlReport {
        /// 实例名（失败分支也要说得清是哪条）。
        name: String,
        /// 详情或重启结局。
        report: CtlReport,
    },
    /// 启动时 user-data 设置快照（prefs + llm-overrides）拉取结果（合成持久层）。
    UserData(Result<PersistedSettings, String>),
    /// `llm-overrides` 保存结果：`Ok` 回传已应用动作（面板据此清 staged）。
    SavedLlm(Result<LlmSave, String>),
    /// `prefs` 保存结果：`Ok` 回传已应用动作（面板据此清 staged）。
    SavedPrefs(Result<PrefsSave, String>),
    /// 会话存储开关保存结果：`Ok` 回传实际落地的 `sqlite` 值（面板据此更新显示态）。
    SavedStore(Result<bool, String>),
    /// MCP 标量保存结果：`Ok` 回传已应用动作（面板据此清 staged、持久层同步）。
    SavedMcp(Result<McpSave, String>),
    /// 一条 **非回合 job 被打断**（Ctrl+C / 退出 / `/lane cancel`）：它的结果事件
    /// **不会再来**，`key` 指明该平掉哪一个在途标记。
    ///
    /// 必须是独立事件，而不是靠 `System("已中断：…")` 那句提示：在途标记（侧栏的
    /// `ws_root_pending`、设置面板的「保存中」…）没有人会去清，界面就永久停在
    /// 「（加载中…）」/「保存中」—— 前者连 `r` 键都被去重逻辑挡住，只能重启。
    ///
    /// 由 [`super::worker::run_cancellable`] 统一发出，`key` 是它的必填参数。
    Interrupted {
        key: InterruptKey,
    },
    /// skill 目录（`GET /skills`，供 `/` 补全菜单的 skill 候选）。
    Skills(Result<SkillsPayload, String>),
    /// 回合类事件 + **归属会话** + **回合代际**（见 [`TurnSession`]）。
    ///
    /// 只由 [`LaneTx::with_turn`] 产生：回合的正文 / 工具行 / 审批 / 收尾全部经它包一层，
    /// 于是「用户切到别的会话之后才到达的增量」有归属可认（`TuiApp::on_turn_event`），
    /// 而「同一会话的上一轮尾巴」有代际可丢（#898）。
    /// 为什么用包装变体而不拆 `LaneEvent`：`UiEvent` 有 25+ 变体、70+ 处构造与匹配，
    /// 拆开会让每个 struct 变体多补一层括号 —— 与 `Inbound` 用 `FromLane(LaneId, …)`
    /// 包装是同一个理由（issue #347）。
    Turn {
        /// 归属的会话 id（`None` = 首轮还没绑定）。
        session: Option<String>,
        /// 发出这条事件的回合代际（`TurnRequest.attach_generation`）。
        attach_generation: u64,
        ev: Box<UiEvent>,
    },
}

/// 一条 lane（连接）的稳定标识：单调递增、不回收（避免 ABA）。
///
/// 事件归属不再靠这层标签本身决定：`Inbound` 已经把「全局输入 / 某 lane 出站 /
/// 外壳动作」分成三类（见 [`super::inbound`]），`LaneId` 只负责**认出是哪条**。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct LaneId(pub(super) u32);

/// 回合后台任务：由持久 worker 线程串行消费。
pub(super) struct TurnRequest {
    pub opts: ChatStreamOptions,
    pub cancel: StreamCancel,
    pub yes: bool,
    /// 本轮归属的会话：由 [`LaneTx::with_turn`] 贴到每条出站事件上。
    pub session: Option<String>,
    /// 本轮的 attach 代际（`UiState::begin_turn` 抬的那个）：worker 只是把它沿途贴回去，
    /// UI 侧据此丢弃上一轮的迟到事件（#898）。
    pub attach_generation: u64,
}

/// worker 任务：回合 / 会话与工作区刷新 / 状态刷新（复用同一 runtime 与连接池）。
pub(super) enum WorkerJob {
    Turn(Box<TurnRequest>),
    RefreshSessions,
    /// 拉一页已持久化会话历史（只读回放）；`before_index = None` 取最新页。
    ConversationHistory {
        conversation_id: String,
        before_index: Option<u32>,
    },
    /// 回合末补一次用量快照：只取 `GET /conversation/messages` 的 `tiktoken_prompt_tokens`，
    /// 消息正文丢弃（回放另有 [`WorkerJob::ConversationHistory`]）。
    ///
    /// 流帧 `tiktokenPromptTokens` 不一定每轮都来；缺了这一轮，状态行会从新会话基线的
    /// `~12k` 掉回占位 `—`。Desktop 用同一招兜底（流收尾后 `bump_session_hydrate_nonce`）。
    RefreshUsage {
        conversation_id: String,
    },
    /// 导出整段会话（`/conv export`）：翻完所有页 → 渲染 → [`UiEvent::Exported`]。
    ///
    /// 与 [`WorkerJob::ConversationHistory`] 不同：这条要**全量**。
    ExportConversation {
        conversation_id: String,
        format: ExportFormat,
        out_path: Option<String>,
    },
    /// 写会话索引（`GET` → 改 → 全量 `PUT`）：新建空白行 / 绑定 `conversation_id` /
    /// 删除行（删除时会连服务端对话一起清，见 `apply_web_session_op`）。
    SessionIndex(SessionIndexOp),
    /// 拉取根目录列表；`keep` 为 true 时保留展开态与光标（用户手动刷新）。
    ///
    /// `generation` 是**发起时**的 [`super::state::UiState::ws_generation`]：根结果也可能
    /// 晚到（切根前发出的那次），带回来才能被 `ws_root_is_current` 丢掉 —— 否则旧根的
    /// 路径与条目会覆盖刚切过去的新根。
    RefreshWorkspace {
        keep: bool,
        generation: u64,
    },
    /// 展开目录 → 拉取该目录子列表。
    WorkspaceDir {
        rel: String,
        generation: u64,
    },
    /// 拉 serve 侧事实（`/status?view=shell` + `/permission`）。
    ///
    /// **带 `conversation_id`**：`GET /permission` 的生效档是按会话算的（会话列里的意图 +
    /// min 链），裸请求回的是「配置默认档 + 无会话意图」。不带 id 就会在状态行显示一个
    /// 与实际生效档无关的值 —— 实测同一台 serve：裸请求 `approved/config`，带 id
    /// `unrestricted/persisted`。
    RefreshStatus {
        conversation_id: Option<String>,
    },
    /// 项目池列表（`GET /workspace/projects`）。
    WsProjects,
    /// 切换项目池内项目（`POST /workspace/projects`）。
    WsSwitchProject(String),
    /// 查询当前工作区根（`GET /workspace`）：`/workspace` 空参。
    WorkspaceQuery,
    /// 本会话的变更集（`GET /workspace/changelog`，只读）：`/changelog`。
    WorkspaceChangelog {
        conversation_id: Option<String>,
    },
    /// 重命名 / 移动工作区内的常规文件（`POST /workspace/file/move`，`overwrite = false`）。
    WorkspaceMv {
        from: String,
        to: String,
        conversation_id: Option<String>,
    },
    /// 按路径设置工作区根（`POST /workspace`，空串＝恢复 serve 默认）：`/workspace <路径>`。
    WorkspaceSet(String),
    /// 拉取 user-data 设置快照（prefs + llm-overrides）→ 持久层。
    LoadUserSettings,
    /// 保存 llm-overrides：先 GET 再改 `client_llm.{model,api_base}` 再全量 PUT。
    SaveLlm(LlmSave),
    /// 保存 prefs：先 GET 再改 `cm_role/session_mode` 再全量 PUT。
    SavePrefs(PrefsSave),
    /// 切换会话存储（`POST /config/session/conversation-store`；`true` = SQLite）。
    SaveStore(bool),
    /// 保存 MCP 标量（`PUT /user-data/mcp-servers`；只带全局开关 / 工具超时）。
    SaveMcp(McpSave),
    /// 拉 skill 目录（`GET /skills`）：只给 `/` 补全菜单用。
    Skills,
    /// `POST /chat/branch`（issue #422）：序号与 revision 都在 job 内现算（归档会话直接报错）。
    ConvBranch {
        conversation_id: String,
    },
    /// `POST /config/reload`：让 serve 重读磁盘配置（`/config reload`）。
    ///
    /// 走 worker 而不是在事件循环里 await：这条命令**会**等到 serve 重读完才回，
    /// 磁盘慢的时候主线程就卡住了（raw mode 下连 Ctrl+C 都收不到）。
    ConfigReload,
    /// 写会话级权限等级意图（`POST /conversation/state`，空闲态落盘）。
    ///
    /// 与 `/perm` 写下的本地 override 不是一回事：override 只影响**下一条** `/chat`，
    /// 退出进程就没了；这里落库后，下次进同一个会话仍是这一档（Desktop chip 同语义）。
    WritePermission {
        conversation_id: String,
        level: String,
        /// 发起时的代数：连选两档时只有最后一次落地（同 Desktop chip 的 `generation`）。
        generation: u64,
    },
}

/// 发送端与「回合归属」的实现在 `lane_route`：本文件贴着 920 行门禁，而归属既不属于
/// job 调度也不属于事件分派（见该模块头注释）。这里只重导出，调用点路径不变。
pub(super) use super::lane_route::LaneTx;

/// 键盘/鼠标读取线程：阻塞在 `event::read()`，按键与鼠标事件转为 `UiEvent`。
///
/// 这些是**全局输入**（[`Inbound::Input`]）：不属于任何 lane，由外壳交给当前聚焦的那条。
pub(super) fn spawn_key_reader(tx: Sender<Inbound>) {
    thread::spawn(move || {
        loop {
            match event::read() {
                Ok(Event::Key(key)) => {
                    if tx.send(Inbound::Input(UiEvent::Key(key))).is_err() {
                        break;
                    }
                }
                // 括号粘贴：整段粘贴是一个事件（换行也在里面），交给输入框一次性插入。
                Ok(Event::Paste(text)) => {
                    if tx.send(Inbound::Input(UiEvent::Paste(text))).is_err() {
                        break;
                    }
                }
                // 只转发会被处理的那几类：捕获鼠标后终端会持续上报指针移动/拖动，
                // 这类事件每条进 channel 都会让主循环把节流降到 2ms 白刷整帧。
                Ok(Event::Mouse(m)) if is_actionable_mouse(m.kind) => {
                    if tx.send(Inbound::Input(UiEvent::Mouse(m))).is_err() {
                        break;
                    }
                }
                // 尺寸变化只作唤醒源：真值在 `draw_frame` 前现查（`sync_terminal_size`）。
                Ok(Event::Resize(..)) => {
                    if tx.send(Inbound::Input(UiEvent::Resize)).is_err() {
                        break;
                    }
                }
                Ok(Event::Mouse(_)) => {}
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
}

/// 鼠标事件里真正会被 `on_mouse` 处理的那几类；其余在读取线程就丢弃。
///
/// 终端会持续上报指针移动（`Moved`），而 `run_loop` 每收到一条消息就把节流从 50ms
/// 降到 2ms 并整帧重绘 —— 悬停移动因此一条也不该进去（我们开的是 1002 模式：只有
/// 按住键时才产生 `Drag`，与悬停无关）。
///
/// `Drag` / `Up`（左键）是分隔线拖拽要用的（issue #407 P0.5）。它们只在**按住左键**
/// 期间出现，代价是「按住左键在正文里划一下」也会走一趟 `on_mouse` —— 那边认不出
/// 分隔线就什么也不改（见 `LaneApp::on_pane_drag`）。
pub(super) fn is_actionable_mouse(kind: MouseEventKind) -> bool {
    matches!(
        kind,
        MouseEventKind::Down(MouseButton::Left)
            | MouseEventKind::ScrollUp
            | MouseEventKind::ScrollDown
            | MouseEventKind::Drag(MouseButton::Left)
            | MouseEventKind::Up(MouseButton::Left)
    )
}

/// 持久 worker：单 current-thread runtime 串行执行回合与刷新任务，
/// 避免同一 `reqwest::Client` 跨多个临时 runtime 复用的连接池问题；
/// UI 退出（job_tx drop）后 worker 自行退出。
///
/// 返回 job 发送端与 **job 级取消令牌**（issue #348）：令牌交给 lane，`/lane detach` /
/// `/lane cancel` / `/quit` 一律经 `LaneApp::wind_down` 施加，不必知道此刻在跑哪个 job。
pub(super) fn spawn_worker(
    lane: LaneId,
    client: ServeClient,
    tx: Sender<Inbound>,
) -> (Sender<WorkerJob>, JobCancel) {
    let (job_tx, cancel, join) = spawn_worker_inner(lane, client, tx);
    // 生产侧不要 join：lane 退出时线程自己收尾（见 `detach_lane`），进程退出也不等它。
    drop(join);
    (job_tx, cancel)
}

/// [`spawn_worker`] 的实现：多返回一个 `JoinHandle`，只给单测断言「取消后线程真的退出」。
fn spawn_worker_inner(
    lane: LaneId,
    client: ServeClient,
    tx: Sender<Inbound>,
) -> (Sender<WorkerJob>, JobCancel, thread::JoinHandle<()>) {
    let (job_tx, job_rx) = mpsc::channel::<WorkerJob>();
    let cancel = JobCancel::default();
    let worker_cancel = cancel.clone();
    let join = thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("worker runtime");
        let out = LaneTx::new(lane, tx);
        while let Ok(job) = job_rx.recv() {
            dispatch(&rt, &client, &out, &worker_cancel, job);
        }
    });
    (job_tx, cancel, join)
}

/// 每个**非回合** job 的取消令牌槽（issue #348）。
///
/// 为什么不是 lane 级 `Cancel`、也不是循环代数：槽里只放「当前正在跑的那一个 job 的
/// `tx`」，[`Self::cancel`] 就是把它取出来 `send(())` 一次。job 之间的队列等待不参与取消
/// —— 那些 job 还没开始跑，`job_tx` 一关它们根本不会执行 —— 所以不需要代数比较，也没有
/// 「上一代的取消误伤下一次 job」的窗口：[`Self::arm`] 每次都建一条全新的 oneshot 通道。
///
/// 与 [`StreamCancel`] 刻意分开：后者的「第 1 次 = 取消回合 / 第 2 次 = 强退」是 Ctrl+C
/// 的计数语义，而且回合取消得先 `POST /chat/stream/{job}/cancel` 才能在 serve 侧停下。
/// 用 job 级令牌粗暴打断它，会让那次 POST 也一并消失。
#[derive(Clone)]
pub(super) struct JobCancel {
    slot: Arc<Mutex<Option<oneshot::Sender<()>>>>,
    /// 已发出的取消次数。只给单测断言「`wind_down` 真的动了令牌」用，不参与调度。
    #[cfg(test)]
    issued: Arc<std::sync::atomic::AtomicUsize>,
}

impl Default for JobCancel {
    fn default() -> Self {
        Self {
            slot: Arc::new(Mutex::new(None)),
            #[cfg(test)]
            issued: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }
}

impl JobCancel {
    /// 起一个 job：返回它的中断接收端，并把自己登记为「当前 job」。
    ///
    /// 调用方只能在 `select!` **结束之后** [`Self::disarm`]：disarm 会 drop 那个 `tx`，
    /// 仍在等待的 `rx` 会立刻得到 `Err`，被 `select!` 当成「已完成」—— 那就成了假取消。
    pub(super) fn arm(&self) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        *self.slot.lock().expect("job cancel slot") = Some(tx);
        rx
    }

    /// job 结束后清空槽位，免得下一次 `cancel` 打到一个早已完成的 job 上。
    pub(super) fn disarm(&self) {
        self.slot.lock().expect("job cancel slot").take();
    }

    /// 请求中断当前 job；没有在跑的 job 时是空操作（幂等）。
    ///
    /// 语义只能是「**已请求**」：worker 可能刚好在同一刻跑完，回执在这一层无法确定。
    pub(super) fn cancel(&self) {
        if let Some(tx) = self.slot.lock().expect("job cancel slot").take() {
            let _ = tx.send(());
            #[cfg(test)]
            self.issued
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// 是否有一个 job 正在跑（只供措辞用：快照，不保证下一刻仍成立）。
    pub(super) fn is_armed(&self) -> bool {
        self.slot.lock().expect("job cancel slot").is_some()
    }
}

fn run_turn_job(
    rt: &tokio::runtime::Runtime,
    client: &ServeClient,
    job: TurnRequest,
    out: &LaneTx,
) {
    // 本轮回合的**每一条**出站事件（正文 / 思维链 / 工具行 / 审批 / 收尾）都贴会话归属：
    // 用户切走之后到达的增量因此认得出自己的槽（见 `worker::split_turn`）。
    let out = &out.with_turn(job.session.clone(), job.attach_generation);
    let result = rt.block_on(async {
        let mut sink = UiSink::new(out.clone());
        let mut gate: Box<dyn ApprovalGate> = if job.yes {
            Box::new(AutoAllowOnce)
        } else {
            Box::new(OverlayApprovalGate {
                out: out.clone(),
                wait: APPROVAL_WAIT,
            })
        };
        // 传输层中断自动续流（issue #844）：策略与文本模式同源（`turn.rs` 的那两个常量），
        // 此前全屏只能由用户敲 `/resume`。
        let mut opts = job.opts.clone();
        let mut attempts = 0u8;
        loop {
            let res =
                run_chat_stream_sink(client, &opts, &mut sink, gate.as_mut(), Some(&job.cancel))
                    .await;
            let Some(point) = auto_resume_after(attempts, &res, job.cancel.cancel_requested())
            else {
                break res;
            };
            attempts += 1;
            opts.stream_resume = Some(point);
            let _ = out.send(UiEvent::System(format!(
                "流中断，自动续流 {attempts}/{}（job {} · seq {}）",
                AUTO_RESUME_MAX_ATTEMPTS, point.job_id, point.after_seq
            )));
            tokio::time::sleep(AUTO_RESUME_BACKOFF * u32::from(attempts)).await;
        }
    });
    let (outcome, error, interrupted) = split_turn_result(result);
    let _ = out.send(UiEvent::TurnDone {
        outcome,
        error,
        interrupted,
    });
}

/// 回合结果 → (摘要, 错误文案, 续流点)。
///
/// `TermError::InterruptedStream` 在变成字符串之前被拆出来：UI 侧 `/resume`
/// 需要 `job_id` / `after_seq` 两个数字，字符串里只留给人看。用户强退
/// （`TermError::Interrupted`）沿用原语义——不报错，也不留续流点。
fn split_turn_result(
    result: Result<ChatStreamOutcome, TermError>,
) -> (ChatStreamOutcome, Option<String>, Option<StreamResume>) {
    match result {
        Ok(o) => (o, None, None),
        Err(TermError::Interrupted) => (ChatStreamOutcome::default(), None, None),
        Err(e) => {
            // 先借用取续流点，再让错误自己渲染文案：格式串只留在 `TermError` 的
            // Display 里，不会在 worker 这边多一份需要同步修改的副本。
            let (interrupted, conversation_id) = match &e {
                TermError::InterruptedStream {
                    job_id,
                    after_seq,
                    conversation_id,
                    ..
                } => (
                    Some(StreamResume {
                        job_id: *job_id,
                        after_seq: *after_seq,
                    }),
                    conversation_id.clone(),
                ),
                _ => (None, None),
            };
            (
                // 会话 id 在响应头到达时就已经知道，中断不该把它一起丢掉（issue #844）：
                // 接回 outcome，首轮中断也照样能绑上会话。
                ChatStreamOutcome {
                    conversation_id,
                    ..ChatStreamOutcome::default()
                },
                Some(e.to_string()),
                interrupted,
            )
        }
    }
}

/// 全屏的自动续流策略：本体就是 `turn.rs::auto_resume_point`（与文本模式同一份，
/// 次数上限也是同一个常量），这里只多问一句 —— **用户已请求取消就不再重开**。
fn auto_resume_after(
    attempts: u8,
    result: &Result<ChatStreamOutcome, TermError>,
    cancel_requested: bool,
) -> Option<StreamResume> {
    match result {
        Err(e) if !cancel_requested => auto_resume_point(attempts, e),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::super::test_support::test_client_at;
    // dispatch 搬去 `worker/dispatch.rs` 后，这两条取消用例仍直接验证 `run_cancellable`。
    use super::cancel::run_cancellable;
    use super::*;
    use crossterm::event::{MouseButton, MouseEventKind};

    /// 悬停移动一条都不进 channel（否则主循环按 2ms 整帧重绘）；左键拖拽与松开要进来
    /// —— 分隔线改宽靠它们（issue #407 P0.5）。
    #[test]
    fn hover_motion_is_dropped_but_left_drags_get_through() {
        assert!(!is_actionable_mouse(MouseEventKind::Moved));
        assert!(is_actionable_mouse(MouseEventKind::Drag(MouseButton::Left)));
        assert!(is_actionable_mouse(MouseEventKind::Up(MouseButton::Left)));
        // 右键拖拽与改宽无关，仍然丢弃。
        assert!(!is_actionable_mouse(MouseEventKind::Drag(
            MouseButton::Right
        )));
    }

    #[test]
    fn clicks_and_wheel_are_kept() {
        assert!(is_actionable_mouse(MouseEventKind::Down(MouseButton::Left)));
        assert!(is_actionable_mouse(MouseEventKind::ScrollUp));
        assert!(is_actionable_mouse(MouseEventKind::ScrollDown));
    }

    #[test]
    fn non_left_clicks_are_dropped() {
        // 右键 / 中键没有绑定动作，`on_mouse` 也是忽略。
        assert!(!is_actionable_mouse(MouseEventKind::Down(
            MouseButton::Right
        )));
        assert!(!is_actionable_mouse(MouseEventKind::Down(
            MouseButton::Middle
        )));
    }

    /// 真挂起的请求要能被取消打断 —— 这是 issue #348 的核心断言。
    ///
    /// 假 serve 只 accept、不回一个字节：`fetch_web_sessions` 会一直等响应头（真实上限是
    /// `REQUEST_TIMEOUT` 30 s）。取消后 worker 必须在 2 s 内回到 `recv`，否则 detach 一条
    /// 正在刷新的 lane 又要白等一整个超时窗口。
    #[test]
    fn a_hung_request_is_cut_and_the_worker_thread_exits() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let port = listener.local_addr().expect("addr").port();
        // 攥住已建立的连接：drop 掉会被客户端当成断连，请求立即失败，就测不出「挂起」。
        let keep = std::thread::spawn(move || {
            let mut alive = Vec::new();
            for stream in listener.incoming() {
                match stream {
                    Ok(s) => alive.push(s),
                    Err(_) => break,
                }
            }
            alive
        });

        let client = test_client_at(port);
        let (ui_tx, ui_rx) = mpsc::channel();
        let (job_tx, cancel, join) = spawn_worker_inner(LaneId(9), client, ui_tx);
        job_tx.send(WorkerJob::RefreshSessions).expect("入队");

        // 等它真的开跑：`arm` 之后才会进 `select!`。
        let deadline = Instant::now() + Duration::from_secs(10);
        while !cancel.is_armed() {
            assert!(Instant::now() < deadline, "job 没有开始跑");
            std::thread::sleep(Duration::from_millis(5));
        }

        let stopped_at = Instant::now();
        cancel.cancel();
        // 关掉队列：worker 收尾后 `recv` 返回 `Err`，线程退出。
        drop(job_tx);
        drop(ui_rx);
        join.join().expect("worker 线程");
        assert!(
            stopped_at.elapsed() < Duration::from_secs(2),
            "取消后线程应立即退出，实际 {:?}",
            stopped_at.elapsed()
        );
        drop(keep);
    }

    /// 取消要能打断「还没有结果」的 job，并留一行说明（lane 还在时才看得见）。
    #[test]
    fn cancel_interrupts_a_pending_job_and_says_so() {
        let rt = test_runtime();
        let (tx, rx) = mpsc::channel();
        let out = LaneTx::new(LaneId(1), tx);
        let cancel = JobCancel::default();
        let canceller = cancel.clone();
        let kick = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            canceller.cancel();
        });

        let started = Instant::now();
        run_cancellable(
            &rt,
            &cancel,
            "假拉取",
            InterruptKey::WsRoot { generation: 0 },
            std::future::pending::<()>(),
            &out,
        );
        kick.join().expect("canceller");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "取消应立即生效，实际 {:?}",
            started.elapsed()
        );

        match rx
            .recv_timeout(Duration::from_secs(1))
            .expect("应有 system 行")
        {
            Inbound::FromLane(LaneId(1), UiEvent::System(line)) => {
                assert!(line.contains("假拉取"), "{line}");
            }
            _ => panic!("应是带 LaneId 的 system 行"),
        }
        // 第二条必须是**终局事件**：UI 的在途标记只有它能平账。少了它，
        // 一次取消就把侧栏永久钉在「（加载中…）」（`ws_root_pending` 泄漏）。
        match rx
            .recv_timeout(Duration::from_secs(1))
            .expect("中断必须补一条终局事件")
        {
            Inbound::FromLane(LaneId(1), UiEvent::Interrupted { key }) => {
                assert!(
                    matches!(key, InterruptKey::WsRoot { .. }),
                    "终局事件的 key 要能指回那条 job"
                );
            }
            _ => panic!("中断之后没有 UiEvent::Interrupted"),
        }
    }

    /// 空闲时取消是空操作：不能把下一个 job 一起带走。
    #[test]
    fn cancel_while_idle_does_not_hit_the_next_job() {
        let rt = test_runtime();
        let (tx, rx) = mpsc::channel();
        let out = LaneTx::new(LaneId(2), tx);
        let cancel = JobCancel::default();
        cancel.cancel();

        let mut ran = false;
        run_cancellable(
            &rt,
            &cancel,
            "假拉取",
            InterruptKey::Sessions,
            async { ran = true },
            &out,
        );
        assert!(ran, "下一个 job 必须照常跑完");
        assert!(rx.try_recv().is_err(), "不该发中断行");
    }

    /// 中断自动续流：只认「已拿到 job 句柄的传输层中断」、次数有上限、取消后不再重开（#844）。
    #[test]
    fn auto_resume_after_matches_the_text_mode_policy() {
        let interrupted = Err(TermError::InterruptedStream {
            job_id: 5,
            after_seq: 9,
            conversation_id: Some("c1".to_string()),
            cause: "reset".to_string(),
        });
        let p = auto_resume_after(0, &interrupted, false).expect("可续流");
        assert_eq!((p.job_id, p.after_seq), (5, 9));
        assert!(auto_resume_after(AUTO_RESUME_MAX_ATTEMPTS, &interrupted, false).is_none());
        assert!(
            auto_resume_after(0, &interrupted, true).is_none(),
            "用户已请求取消就不该再开下一趟"
        );
        assert!(auto_resume_after(0, &Err(TermError::Interrupted), false).is_none());
        assert!(auto_resume_after(0, &Ok(ChatStreamOutcome::default()), false).is_none());
    }

    /// 中断时 `conversation_id` 不能丢（#844）：随错误一路带回 outcome，首轮也能绑会话。
    #[test]
    fn an_interrupted_turn_keeps_its_conversation_id() {
        let (outcome, error, point) = split_turn_result(Err(TermError::InterruptedStream {
            job_id: 3,
            after_seq: 7,
            conversation_id: Some("c1".to_string()),
            cause: "reset".to_string(),
        }));
        assert_eq!(outcome.conversation_id.as_deref(), Some("c1"));
        assert!(error.unwrap_or_default().contains("interrupted"));
        assert_eq!(point.map(|p| (p.job_id, p.after_seq)), Some((3, 7)));
    }

    fn test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt")
    }
}
