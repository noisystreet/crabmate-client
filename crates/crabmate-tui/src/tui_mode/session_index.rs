//! `/conv new` 与会话列表登记：把 TUI 新建的会话写回 serve user-data 索引
//! （`/user-data/workspaces/current/sessions`，与 Web / Desktop 同一份，跨端可见）。
//!
//! 拆出本模块以压住 `mod.rs` 行数门禁（≤ 920 行）；索引的纯逻辑与 IO 见
//! [`crate::serve::sessions`]。

use super::LaneApp;
use super::state::{Focus, LineKind};
use super::worker::WorkerJob;
use crate::serve::{
    DEFAULT_SESSION_TITLE, SessionIndexApplied, SessionIndexOp, SessionListRow,
    conversation_id_for_resume, is_default_session_title, title_from_user_prompt,
};

/// `/conv new` 该怎么做（纯判定，见 [`decide_new_session`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NewSessionDecision {
    /// 上一次新建还在写（结果未回）：忽略本次，避免连按插出多行空会话。
    IgnoreInFlight,
    /// 复用上一轮新建、仍未绑定 `conversation_id` 的空行。
    ReuseBlank,
    /// 插入新的空白会话行。
    InsertBlank,
}

/// 决定 `/conv new` 该怎么做。
///
/// `sessions` 是左栏当前快照。只有「快照非空且里面没有待绑定行」才认定该行已被
/// 别的端删除并重新插入；快照为空（还没加载 / 刷新失败 / 真的没会话）时**不做**
/// 这个推断，宁可复用——重复插出的空会话会写进 Web 端侧栏，代价更高。
pub(super) fn decide_new_session(
    pending: bool,
    local_new_session: Option<&str>,
    sessions: &[SessionListRow],
) -> NewSessionDecision {
    if pending {
        return NewSessionDecision::IgnoreInFlight;
    }
    match local_new_session {
        Some(id) if sessions.is_empty() || sessions.iter().any(|r| r.id == id) => {
            NewSessionDecision::ReuseBlank
        }
        _ => NewSessionDecision::InsertBlank,
    }
}

/// 左栏选中的是否正是 `/conv new` 建的那条空行（它已经是当前会话）。
///
/// 「使用」它没有意义：`conversation_id` 会指向一条尚无服务端记录的会话，而且
/// `switch_to_conv` 切走前会把这条空行**回收**掉（见 `leave_current_for_switch`），
/// 等于把刚建的会话删掉、再切到一个不存在的目标上。
pub(super) fn selection_is_pending_blank(
    local_new_session: Option<&str>,
    sessions: &[SessionListRow],
    selected: usize,
) -> bool {
    let Some(id) = local_new_session else {
        return false;
    };
    sessions.get(selected).is_some_and(|r| r.id == id)
}

/// 「行 id 已就绪就立即做、`NewBlank` 还在写就先攒着」的判定（绑定 cid 与起名共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeferredAction<'a> {
    /// 行 id 已就绪：立即对这条行执行。
    Now(&'a str),
    /// 行 id 还没到（`NewBlank` 在途）：先缓存，等行 id 到手再执行。
    Defer,
    /// 没有待登记的会话行（未用 `/conv new`、或已绑定过）：什么都不做。
    Skip,
}

/// 见 [`DeferredAction`]。
pub(super) fn plan_deferred_action(
    local_new_session: Option<&str>,
    new_session_pending: bool,
) -> DeferredAction<'_> {
    match local_new_session {
        Some(id) => DeferredAction::Now(id),
        None if new_session_pending => DeferredAction::Defer,
        None => DeferredAction::Skip,
    }
}

/// `NewBlank` 结果回来后的动作（见 [`plan_new_blank_outcome`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NewBlankOutcome {
    /// 写入期间用户已切走、且没有待绑定的轮次：这行没人认领，回收它。
    Reclaim {
        local_id: String,
        /// active 的新落点（`None` 时写入层会拒绝删除 active 行）。
        next_active: Option<String>,
    },
    /// 认领该行，并把在途攒下的标题 / `conversation_id` 一并补上。
    Adopt {
        local_id: String,
        reused_blank: bool,
        title: Option<String>,
        bind_conversation_id: Option<String>,
    },
}

/// 判定 `NewBlank` 回来时该认领还是该回收。
///
/// 回收条件：**已经不在新会话上**（`conversation_id` 指向别的会话）**且没有正在等待绑定
/// 的轮次**。后者是关键——首轮结束拿到 cid、但行 id 还没到的窗口里 `conversation_id`
/// 同样是 `Some`，此时绝不能回收。
pub(super) fn plan_new_blank_outcome(
    applied: &SessionIndexApplied,
    has_conversation: bool,
    pending_bind: Option<&str>,
    pending_title: Option<&str>,
    next_active: Option<String>,
) -> NewBlankOutcome {
    if has_conversation && pending_bind.is_none() {
        return NewBlankOutcome::Reclaim {
            local_id: applied.local_id.clone(),
            next_active,
        };
    }
    NewBlankOutcome::Adopt {
        local_id: applied.local_id.clone(),
        reused_blank: applied.reused_blank,
        title: pending_title.map(str::to_string),
        bind_conversation_id: pending_bind.map(str::to_string),
    }
}

/// 删除把左栏删空时，该不该认领服务端补出来的那条空白行（纯判定）。
///
/// 服务端删空后会补一条默认空白行（对齐 Web `ensure_at_least_one`），它的行 id 只有
/// 服务端知道。不认领它，首轮结束后既不会 `BindServer` 也不会起名——两处都只认
/// `local_new_session` 指向的行——用户看到的就是「会话没绑定、标题一直是新会话」。
///
/// 两个不认领的情形：
/// - 当前还在别的会话上（`has_conversation`）：补出来的行不是这次对话的落点；
/// - `NewBlank` 在途（`new_blank_pending`）：它的回包会经 [`NewBlankOutcome::Adopt`]
///   认领同一行，这里再认领一次只会多打一行提示。
pub(super) fn plan_after_delete_blank(
    created_blank: Option<&str>,
    has_conversation: bool,
    new_blank_pending: bool,
) -> Option<&str> {
    created_blank.filter(|_| !has_conversation && !new_blank_pending)
}

/// 切工作区时该不该回收当前那条「`/conv new` 建、还没人认领」的空行（纯判定）。
///
/// 返回 `(要删的行 id, active 的新落点)`。两个条件缺一不可：
/// - **没被认领**：已经有 `conversation_id`（或有一轮在等行 id 绑定）就说明这行代表一个
///   真会话，删掉等于丢正文；
/// - **桶里还有别的行**：`serve::sessions::remove_blank_row` 拒绝删除 active 行，
///   `next_active` 缺失时它的结论是「宁可不删」——只剩这一行时删了会让桶变空，
///   服务端 `active_session_id` 也就没了落点。
///
/// `sessions` 是**本地快照**（切根之前抓的旧桶列表），不是服务端真相：它可能还没刷新成功、
/// 为空，也可能含一行已被别的端删掉的落点候选。两种情形都返回 `None`（放弃回收）——
/// 少一条回收的代价是残留一条空行，猜错落点则是把服务端 active 指到不存在的行，后者更糟。
pub(super) fn plan_workspace_switch_reclaim(
    local_new_session: Option<&str>,
    has_conversation: bool,
    pending_bind: Option<&str>,
    sessions: &[SessionListRow],
) -> Option<(String, String)> {
    let local_id = local_new_session?;
    if has_conversation || pending_bind.is_some() {
        return None;
    }
    let next_active = sessions
        .iter()
        .find(|r| r.id.as_str() != local_id)?
        .id
        .clone();
    Some((local_id.to_string(), next_active))
}

/// 索引写入失败时要报给用户的那行提示；`None` 表示**静默**。
///
/// 只有 `RemoveBlank` 静默，理由见 [`LaneApp::reclaim_blank_on_workspace_switch`]：回收是
/// 顺手动作，失败只留下一条可丢弃的空行，而它最常见的成因——行已被别的端删掉——本来就
/// 无需用户知晓；切工作区路径上这条提示更与当前操作无关（用户刚切了工作区，却收到一句
/// 讲回收失败的话）。残留行由 `NewBlank` 的复用规则兜底。
fn index_failure_notice(op: &SessionIndexOp) -> Option<&'static str> {
    match op {
        SessionIndexOp::NewBlank { .. } => Some("新建会话未写入会话列表"),
        SessionIndexOp::BindServer { .. } => Some("会话未绑定到列表行"),
        SessionIndexOp::RemoveBlank { .. } => None,
        // 改 active 是顺手动作（不留行时才要的补位）：失败只是 active 停在原地，
        // 下一次刷新会把真实值读回来，不值得打断用户。
        SessionIndexOp::SetActive { .. } => None,
        SessionIndexOp::SetTitle { .. } => Some("会话标题未写入会话列表"),
        SessionIndexOp::SetTitleByServer { .. } => Some("会话标题未写入会话列表"),
        SessionIndexOp::EnsureListed { .. } => Some("会话未能登记到会话列表"),
        SessionIndexOp::FlushExit { .. } => Some("退出前的会话落盘未完成"),
        SessionIndexOp::Delete { .. } => Some("删除会话未写入会话列表"),
    }
}

/// `/conv new` 与历史回放相关的 UI 侧状态。
///
/// 前五个字段只在「新建 → 起名 → 绑定 → 切走回收」这条线上用，集中成一个结构体，
/// 好让 `mod.rs` 只留一个字段（该文件有 920 行门禁）；`history_auto_replayed` 是
/// 启动时的一次性标记，放这里同样是为了不给 `mod.rs` 加字段。
#[derive(Debug, Default)]
pub(super) struct UiIndexState {
    /// `/conv new` 在服务端索引里新建（或复用）、尚未绑定 `conversation_id` 的本地会话行 id。
    pub(super) local_new_session: Option<String>,
    /// 切走后**留住**的未绑定会话行 id（首轮还没绑定 `conversation_id` 就被切走，issue #845）。
    ///
    /// 与 [`Self::local_new_session`] 的分工：那个指「当前视图正在用的新会话行」，这个指
    /// 「已经离开、但还没绑定」的那一条 —— 留住它，左栏才有一行能点回停泊槽里的会话
    /// （不留 = `RemoveBlank` 把行删掉，那条会话再也回不去）。**单槽**：有它时 `/conv new`
    /// 拒绝新建，绑定成功后清掉。
    pub(super) unbound_row: Option<String>,
    /// `NewBlank` 写入在途（结果未回）：挡住连按 `/conv new` 插出多行空会话。
    pub(super) new_session_pending: bool,
    /// 刷新回来后要按 id 选中的会话行（新建行落在服务端数组的哪一位不固定）。
    pub(super) pending_select_session: Option<String>,
    /// `NewBlank` 在途期间结束的那一轮拿到的 `conversation_id`：等行 id 到手再绑定。
    pub(super) pending_bind_conversation: Option<String>,
    /// `NewBlank` 在途期间发出的首条消息算出的标题：等行 id 到手再写。
    pub(super) pending_session_title: Option<String>,
    /// 没有待认领行时算出的首条消息标题：等首轮结束拿到 `conversation_id` 再按 cid 写回。
    ///
    /// 与 [`Self::pending_session_title`] 的分工：那个等**行 id**，这个等 **cid**。
    pub(super) pending_cid_title: Option<String>,
    /// 启动时的「回放上次会话」是否已尝试过（只做一次，避免每次刷新左栏都冲掉 transcript）。
    pub(super) history_auto_replayed: bool,
    /// `NewBlank` 写出去了、回包才到达，而用户中途切了工作区。
    ///
    /// 这条回包属于**旧桶**：行 id 只存在于上一个工作区的会话列表里。记账会让新桶
    /// 首轮结束时的 `BindServer` 落到「会话行已不存在」；而回收也打不到旧桶
    /// （接口只认 `workspaces/current`，此刻已指向新桶）。所以回包到达时只丢弃。
    pub(super) pending_new_blank_left_bucket: bool,
}

impl LaneApp<'_> {
    /// `/conv new`：清空当前会话，并把新会话登记进服务端索引（左栏立即能看到，Web 端同步可见）。
    pub(super) fn new_session(&mut self) {
        if self.st.running() {
            self.st
                .push_line(LineKind::System, "回合进行中：结束后再新建会话");
            return;
        }
        // 还有一条未绑定会话被留在左栏（切走过、首轮还没绑定）：`unbound_row` 只有一个槽，
        // 而服务端建空行时认「空白行」复用它（那一行看着就是空白行）——两条会话抢一个行 id。
        if self.index.unbound_row.is_some() {
            self.st.push_line(
                LineKind::System,
                "还有一条未绑定的会话留在左侧（先切回它，或等它绑定后再新建）",
            );
            return;
        }
        // 新建的会话还没有标题（渲染成 `(untitled)`），在过滤态下多半不可见 ——
        // 建完却「左栏看不见它」比丢掉过滤词更困惑，所以这里直接清掉过滤。
        self.st.clear_session_filter();
        match decide_new_session(
            self.index.new_session_pending,
            self.index.local_new_session.as_deref(),
            &self.st.sessions,
        ) {
            NewSessionDecision::IgnoreInFlight => {
                self.st
                    .push_line(LineKind::System, "上一次新建还在写入：稍候再试");
                return;
            }
            NewSessionDecision::ReuseBlank => {
                self.reset_for_new_chat();
                self.st
                    .push_line(LineKind::System, "已开始新会话（复用列表里的空白会话行）");
                self.refresh_sessions();
                return;
            }
            NewSessionDecision::InsertBlank => {}
        }
        self.reset_for_new_chat();
        // 待绑定行若已被别的端删掉（判定为 InsertBlank 的那条路径），别再拿着它：
        // 否则每轮 bind 都会对同一个不存在的 id 失败；上一轮攒下的待绑定 cid 也一并作废。
        self.index.local_new_session = None;
        self.index.pending_bind_conversation = None;
        self.index.pending_session_title = None;
        let op = SessionIndexOp::NewBlank {
            title: DEFAULT_SESSION_TITLE.to_string(),
        };
        if self.job_tx.send(WorkerJob::SessionIndex(op)).is_err() {
            self.st
                .push_line(LineKind::System, "新建会话失败：worker 已退出");
            return;
        }
        self.index.new_session_pending = true;
        self.st
            .push_line(LineKind::System, "已开始新会话（正在写入会话列表…）");
    }

    /// 新建 / 切换共用的「空对话」复位：清 `conversation_id`、清在途回放、清 transcript、聚焦输入框。
    fn reset_for_new_chat(&mut self) {
        // 旧会话的草稿先存回（`conversation_id` 马上要被清掉），再取「未绑定」那一份（通常是空）。
        self.swap_draft_in(None);
        self.st.conversation_id = None;
        // 权限意图跟着会话走：新建即清（同 Desktop 的 owner 规则，见 `switch_to_conv`）。
        self.overrides.permission_level = None;
        self.st.history_pending = None;
        // 新会话还没有任何实测：留着上一个会话的用量会让人以为新会话已经在吃上下文。
        self.st.clear_usage();
        self.st.reset_transcript();
        // 新会话是一份空 transcript：上一轮的断点无处可续（`/resume` 会拒绝）。
        self.drop_resume_point();
        self.st.focus = Focus::Input;
        // 新会话的生效档由服务端按「无会话意图 → 配置默认」重算：旧投影属于上一个会话，
        // 留着会让状态行与菜单停在上一个会话的档位上。
        self.forget_permission_view();
    }

    /// 首轮结束拿到 `conversation_id` 后，把它补进 `/conv new` 建的那一行。
    ///
    /// 行 id 还没到（`NewBlank` 在途）时先记下这一轮的 `conversation_id`，等行 id 到手
    /// 再补发绑定：与 Web 一致，`conversation_id` 必须落到「这一轮所属的会话行」上。
    /// 没有待绑定的行（未用 `/conv new`、或已绑定过）时转为「保证它出现在索引里」。
    pub(super) fn bind_new_session(&mut self, conversation_id: &str) {
        // `unbound_row` 是切走之后留在左栏的那条未绑定会话（issue #845）：它的首轮在停泊槽
        // 里跑完拿到的 cid 也得落到**这一行**上 —— 不认它就会走 `EnsureListed` 另插一行，
        // 留住的这一行则永远停在默认标题上（同一会话在左栏出现两条）。
        let local_id = self
            .index
            .local_new_session
            .clone()
            .or_else(|| self.index.unbound_row.clone());
        match plan_deferred_action(local_id.as_deref(), self.index.new_session_pending) {
            DeferredAction::Now(local_id) => {
                let op = SessionIndexOp::BindServer {
                    local_id: local_id.to_string(),
                    conversation_id: conversation_id.to_string(),
                };
                if self.job_tx.send(WorkerJob::SessionIndex(op)).is_err() {
                    self.st.push_line(
                        LineKind::System,
                        "会话绑定失败：worker 已退出（该会话未登记到列表）",
                    );
                }
            }
            DeferredAction::Defer => {
                self.index.pending_bind_conversation = Some(conversation_id.to_string());
            }
            // 没有待认领的行：这条会话可能根本不在索引里（新工作区空桶 / 从没
            // `/conv new` / 行被别的端删掉）—— 补一行，否则左栏永远空着（#618）。
            DeferredAction::Skip => self.ensure_session_listed(conversation_id),
        }
    }

    /// 首条用户消息发送时给新建行起名（对齐 Web：仅当标题仍是默认值时才改）。
    ///
    /// 与 Web 的 `is_first_user_turn && is_default_session_title(title)` 同义：只对
    /// `/conv new` 建的那一行、且它还没被起名时动手；标题目录里已有真名就跳过。
    /// 全空白消息不产生标题，保持默认值。
    pub(super) fn retitle_new_session_for_first_turn(&mut self, user_text: &str) {
        let title = title_from_user_prompt(user_text);
        if is_default_session_title(&title) {
            return;
        }
        let local_id = self.index.local_new_session.clone();
        match plan_deferred_action(local_id.as_deref(), self.index.new_session_pending) {
            // 行 id 还没到：先记下标题，等行 id 到手再写。
            DeferredAction::Defer => {
                self.index.pending_session_title = Some(title);
            }
            DeferredAction::Skip => {
                // 没有任何待认领的行（典型：重启后 `local_new_session` 已失效，左栏却留着
                // 上次那条空行）。先记下标题，等首轮结束拿到 cid 再按 cid 反查行写回。
                // 只在首轮记：之后 `conversation_id` 已非空，不该用后续消息覆盖首条标题。
                if self.st.conversation_id.is_none() && self.index.pending_cid_title.is_none() {
                    self.index.pending_cid_title = Some(title);
                }
            }
            DeferredAction::Now(local_id) => {
                // 列表里已有这行就按它的真实标题判断（别端起过名就跳过）；还没刷新到
                // 就当作默认标题——那正是 TUI 刚建、还没人起名的空白行。
                let already_named = self
                    .st
                    .sessions
                    .iter()
                    .find(|r| r.id.as_str() == local_id)
                    .is_some_and(|r| !is_default_session_title(&r.title));
                if already_named {
                    return;
                }
                let op = SessionIndexOp::SetTitle {
                    local_id: local_id.to_string(),
                    title,
                };
                let _ = self.job_tx.send(WorkerJob::SessionIndex(op));
            }
        }
    }

    /// 首轮结束拿到 `conversation_id` 后，按 cid 反查左栏行补写标题。
    ///
    /// 兜底 [`Self::retitle_new_session_for_first_turn`] 的 `Skip` 路径：那条路径只在
    /// `local_new_session` 有效时能起名，而它不跨进程存活（重启后左栏留着上次的空行、
    /// 用户直接发消息，标题就永远停在默认值）。这里改用行上的 `server_conversation_id`
    /// 反查，与「行有没有被认领」无关；写入侧仍只在标题是默认值时改。
    pub(super) fn retitle_by_conversation(&mut self, conversation_id: &str) {
        let Some(title) = self.index.pending_cid_title.take() else {
            return;
        };
        let op = SessionIndexOp::SetTitleByServer {
            conversation_id: conversation_id.to_string(),
            title,
        };
        let _ = self.job_tx.send(WorkerJob::SessionIndex(op));
    }

    /// 索引写入结果：成功即刷新列表，新行 / `>` 标记都从服务端回读，
    /// 不在本地拼一份可能与服务端不一致的列表。
    pub(super) fn on_session_index(
        &mut self,
        result: Result<SessionIndexApplied, String>,
        op: SessionIndexOp,
    ) {
        // 在途标记只属于 `NewBlank`；成败都要清，否则 `/conv new` 会被永久挡住。
        let left_bucket = if matches!(op, SessionIndexOp::NewBlank { .. }) {
            self.index.new_session_pending = false;
            std::mem::take(&mut self.index.pending_new_blank_left_bucket)
        } else {
            false
        };
        let applied = match result {
            Ok(applied) => applied,
            Err(e) => {
                // 建行失败：标题要还回去，否则这条会话永久停在默认标题上（见
                // `restore_listing_title`）。
                self.restore_listing_title(&op);
                // 回收是顺手动作：失败只留下一条可丢弃的空行，而它最常见的成因（行已被别的
                // 端删掉）本来就无需用户知晓；切工作区路径上这条提示更与当前操作无关——
                // 用户刚切了工作区，却收到一句讲回收失败的话。静默失败，残留行由 `NewBlank`
                // 的复用规则兜底。文案映射见 `index_failure_notice`。
                let Some(what) = index_failure_notice(&op) else {
                    return;
                };
                // 绑定失败最常见的原因是那条空行已被别的端删掉：丢弃待绑定记录，
                // 否则后续每轮都会重试同一个失败绑定，`/conv new` 还会一直走复用分支。
                if matches!(op, SessionIndexOp::BindServer { .. }) {
                    self.index.local_new_session = None;
                    // 留住那条未绑定会话的行已经不存在（别的端删了它）：留着记账会让左栏
                    // 一直指一条点不出东西的行。
                    self.index.unbound_row = None;
                }
                self.st.push_line(LineKind::System, &format!("{what}：{e}"));
                return;
            }
        };
        if left_bucket {
            // 这条新会话写在**切换前**的工作区里：行 id 只存在于那个桶。记账会让新桶
            // 首轮结束时的 `BindServer` 落到「会话行已不存在」（见字段注释），回收又
            // 打不到旧桶（接口只认 `workspaces/current`），所以只丢本地记账。
            self.st.push_line(
                LineKind::System,
                "上一条新会话属于切换前的工作区：本地记账已丢弃（那行仍留在原工作区的会话列表里，下次新建会复用它）",
            );
            self.refresh_sessions();
            return;
        }
        match op {
            SessionIndexOp::NewBlank { .. } => {
                let plan = plan_new_blank_outcome(
                    &applied,
                    self.st.conversation_id.is_some(),
                    self.index.pending_bind_conversation.as_deref(),
                    self.index.pending_session_title.as_deref(),
                    self.current_row_id(),
                );
                match plan {
                    // 写入期间用户已经切走（`conversation_id` 已指向别的会话）：这行没人
                    // 认领，立刻回收，别在侧栏留一条孤儿空会话；在途攒下的标题也一并作废。
                    NewBlankOutcome::Reclaim {
                        local_id,
                        next_active,
                    } => {
                        self.index.pending_session_title = None;
                        let op = SessionIndexOp::RemoveBlank {
                            local_id,
                            next_active,
                        };
                        let _ = self.job_tx.send(WorkerJob::SessionIndex(op));
                        return;
                    }
                    NewBlankOutcome::Adopt {
                        local_id,
                        reused_blank,
                        title,
                        bind_conversation_id,
                    } => {
                        self.index.local_new_session = Some(local_id.clone());
                        // 光标要落在新行上，但不按下标猜：索引顺序由服务端存储决定，
                        // 等刷新回来的列表里按 id 定位（见 `apply_pending_select`）。
                        self.index.pending_select_session = Some(local_id.clone());
                        // 在途攒下的东西已由 `plan_new_blank_outcome` 取出，这里清空免得重放。
                        self.index.pending_session_title = None;
                        self.index.pending_bind_conversation = None;
                        let text = if reused_blank {
                            "已复用列表里的空白会话作新会话（左侧会话栏）"
                        } else {
                            "已登记新会话（左侧会话栏）"
                        };
                        self.st.push_line(LineKind::System, text);
                        // 行 id 等到了：把在途那一轮攒下的标题 / `conversation_id` 都补上。
                        if let Some(title) = title {
                            let op = SessionIndexOp::SetTitle { local_id, title };
                            let _ = self.job_tx.send(WorkerJob::SessionIndex(op));
                        }
                        if let Some(cid) = bind_conversation_id {
                            self.bind_new_session(&cid);
                        }
                    }
                }
            }
            SessionIndexOp::BindServer { .. } => {
                self.index.local_new_session = None;
                // 留住的那条未绑定会话已经拿到 cid：它不再是「未绑定」，之后按 cid 走常规路径
                // （停泊槽的键也已由 `apply_to_parked` 换成 cid）。
                self.index.unbound_row = None;
                self.st
                    .push_line(LineKind::System, "已把本轮对话绑定到左侧会话行");
            }
            // 回收成功不必刷系统行：少一条空会话是预期结果，不是需要用户知晓的事件。
            SessionIndexOp::RemoveBlank { .. } => {}
            // 只改 active 的落点：左栏刷新后 `>` 标记自然跟着动，不必多打一行。
            SessionIndexOp::SetActive { .. } => {}
            // 起名同理：左栏刷新后自然显示新标题，不必额外打一行。
            SessionIndexOp::SetTitle { .. } => {}
            // 按 cid 补名也是静默的：标题在左栏刷新后自然出现。
            SessionIndexOp::SetTitleByServer { .. } => {}
            // 补行同理：左栏刷新后那一行自然出现。
            SessionIndexOp::EnsureListed { .. } => {}
            // 退出落盘发生在退出路径上，屏幕上已经没有可看的地方，静默即可。
            SessionIndexOp::FlushExit { .. } => {}
            // 删除：左栏刷新后那行自然消失，不必额外打一行（发起时已提示「正在删除…」）。
            // 例外是「删空」：服务端会补一条默认空白行，得认领它，否则没有人去绑定它。
            SessionIndexOp::Delete { local_id, .. } => {
                self.forget_deleted_unbound_row(&local_id);
                self.adopt_after_delete(&applied);
            }
        }
        self.refresh_sessions();
    }

    /// 左栏删掉的那一行正是「留住的那条未绑定会话」：记账与槽里那份内存一起作废。
    ///
    /// 不清就会卡住 `/conv new`（`unbound_row` 只有一个槽，看 [`UiIndexState::unbound_row`]），
    /// 而那一行已经不存在了。槽里那份也没有入口能再点回去，留着只是占内存。
    fn forget_deleted_unbound_row(&mut self, deleted_row: &str) {
        if self.index.unbound_row.as_deref() != Some(deleted_row) {
            return;
        }
        self.index.unbound_row = None;
        self.parked.retain(|key, _| key.is_some());
    }

    /// 切走当前会话：离开的是 `/conv new` 建的空行就回收（对齐 Web
    /// `reclaim_disposable_blank_session`），并把服务端 active 指向目标会话行。
    ///
    /// **例外**：那条未绑定会话「有东西可回去」时**不**回收 —— 见
    /// [`Self::unbound_session_worth_keeping`] 与 [`UiIndexState::unbound_row`]。
    ///
    /// `next_active` 是要切过去那一行的本地行 id：它既是 active 的新落点，也决定被删行能
    /// 不能删——找不到落点就不删，免得服务端 active 指向已删除的行（改 active 与删行是两
    /// 件独立的事：留住未绑定会话那一行时只做前者，见 [`Self::unbound_session_worth_keeping`]）。
    pub(super) fn leave_current_for_switch(&mut self, next_active: Option<String>) {
        self.index.pending_select_session = None;
        let Some(leaving) = self.index.local_new_session.take() else {
            return;
        };
        // 会话还没绑定 cid、但**有东西可回去**：这一行不能回收（issue #845）—— 回收掉，
        // 左栏就没有任何入口回到停在槽里的那份实时 transcript（只能等它绑定 id 后走历史
        // 回放）。留住行，并单独把服务端 active 指到目标行（`RemoveBlank` 做不到：它把
        // 「删行」与「改 active」捆在一起）。
        if self.unbound_session_worth_keeping() {
            self.index.unbound_row = Some(leaving);
            if let Some(next) = next_active {
                let op = SessionIndexOp::SetActive { local_id: next };
                let _ = self.job_tx.send(WorkerJob::SessionIndex(op));
            }
            return;
        }
        let op = SessionIndexOp::RemoveBlank {
            local_id: leaving,
            next_active,
        };
        // 回收是尽力而为：worker 已退出时静默放弃，不打断切换。
        let _ = self.job_tx.send(WorkerJob::SessionIndex(op));
    }

    /// 离开的这条未绑定会话是否值得留住它那一行（见 [`UiIndexState::unbound_row`]）。
    ///
    /// 判据是「有东西可回去」：回合还在跑，或 transcript 里已经有真的对话行 —— 光有系统
    /// 提示不算（`/conv new` 自己就会写两行）。只建了空行的那种仍旧走回收，否则左栏会留
    /// 一条谁也不再动的「0 消息」空会话，正是 Web `reclaim_disposable_blank_session` 要
    /// 回收掉的东西。
    pub(super) fn unbound_session_worth_keeping(&self) -> bool {
        self.st.running()
            || self
                .st
                .lines
                .iter()
                .any(|line| line.kind() != LineKind::System)
    }

    /// 左栏选中的是不是「切走时留住的那条未绑定会话行」（issue #845）。
    pub(super) fn selected_is_kept_unbound_row(&self) -> bool {
        let Some(kept) = self.index.unbound_row.as_deref() else {
            return false;
        };
        self.st
            .sessions
            .get(self.st.selected)
            .is_some_and(|row| row.id == kept)
    }

    /// 切回留住的那条未绑定会话（issue #845）：从停泊槽直接接回，**不**重发历史。
    ///
    /// 与 `switch_to_conv` 的分工：那条会话还没有 `conversation_id`，停泊键是 `None`，按
    /// cid 那一路走不通 —— 那正是原先「未绑定会话切走后不能主动切回」的成因。接回之后记账
    /// 回到 `local_new_session`（绑定 / 起名两处只认它），`unbound_row` 清空。
    pub(super) fn return_to_kept_unbound(&mut self) {
        let Some(row) = self.index.unbound_row.clone() else {
            return;
        };
        // 槽里没有它 = 内存里那份已经不在了（切过工作区 / 已被丢弃 / 其实早已绑定）。
        // 清掉记账，别让左栏那一行继续装作能切。
        if !self.parked.keys().any(Option::is_none) {
            self.index.unbound_row = None;
            self.st.push_line(
                LineKind::System,
                "那条未绑定会话已不在内存里（切过工作区或已绑定）：直接输入即可开新会话",
            );
            return;
        }
        self.leave_current_for_switch(Some(row.clone()));
        // 权限意图属于上一个会话：与 `switch_to_conv` 同口径，切走即清。
        self.overrides.permission_level = None;
        // 草稿按会话换：未绑定那一份就是 `None` 槽（与 `reset_for_new_chat` 同一把键）。
        self.swap_draft_in(None);
        self.park_current_session();
        self.st.focus = Focus::Input;
        self.index.unbound_row = None;
        self.index.local_new_session = Some(row);
        self.restore_parked_session(&None);
        self.forget_permission_view();
    }

    /// 切换工作区前的清理：best-effort 回收「`/conv new` 建、还没人认领」的空行。
    ///
    /// **必须在发切换请求之前调用。** 会话索引端点只认 `workspaces/current`
    /// （`paths::USER_DATA_WORKSPACE_SESSIONS`）：服务端确认切换之后 current 已是新桶，那时
    /// 再发 `RemoveBlank`，行 id 在旧桶里查不到，`remove_blank_row` 会静默跳过——一行不删，
    /// 还白白多一次「GET 新桶 → 原样 PUT 回去」，把与 Web / Desktop 并发写的覆盖窗口扩大到
    /// 每次切工作区。两个切换入口（`/workspace`、项目池）因此都把它排在 `WorkspaceSet` /
    /// `WsSwitchProject` 之前入队；worker 串行，先入队即先执行。
    ///
    /// 只把 `local_new_session` 置 `None`（更早的做法）等于放弃这行：没人认领也就没人删，
    /// 它会一直留在旧工作区的会话列表里 —— 切回去能看到一条「0 消息」的空会话，而且
    /// 谁也不会再去动它。删不掉的情形见 [`plan_workspace_switch_reclaim`]；那时仍靠
    /// `NewBlank` 的复用逻辑兜底（下次在同一个桶里新建会先复用这条空行，不会每切一次
    /// 就多一条）。
    pub(super) fn reclaim_blank_on_workspace_switch(&mut self) {
        let plan = plan_workspace_switch_reclaim(
            self.index.local_new_session.as_deref(),
            self.st.conversation_id.is_some(),
            self.index.pending_bind_conversation.as_deref(),
            &self.st.sessions,
        );
        // 记账先丢：回收是尽力而为，成不成都不能让旧桶的行 id 活过这次切换。
        self.index.local_new_session = None;
        // 留住的那条未绑定会话同理：行 id 只存在于旧桶，且回收（`RemoveBlank` 只认
        // `workspaces/current`）也打不到它 —— 记账跟着切走一起丢弃，别让它指向新桶里
        // 一条毫不相干的行（同 `pending_new_blank_left_bucket` 的处置）。
        self.index.unbound_row = None;
        let Some((local_id, next_active)) = plan else {
            return;
        };
        let op = SessionIndexOp::RemoveBlank {
            local_id,
            next_active: Some(next_active),
        };
        let _ = self.job_tx.send(WorkerJob::SessionIndex(op));
    }

    /// 某个 `conversation_id` 在会话索引里的本地行 id（切走回收与退出落盘都要查它）。
    pub(super) fn row_id_for_conversation(&self, conversation_id: &str) -> Option<String> {
        self.st
            .sessions
            .iter()
            .find(|r| conversation_id_for_resume(r) == Some(conversation_id))
            .map(|r| r.id.clone())
    }

    /// 当前会话对应的本地行 id（服务端 active 的新落点）。
    fn current_row_id(&self) -> Option<String> {
        let cid = self.st.conversation_id.as_deref()?;
        self.row_id_for_conversation(cid)
    }

    /// 刷新回来的列表里按 id 定位待选中行。
    ///
    /// 不在结果回调里直接设下标：`selected = 0` 既假设了新行在首位，又会在刷新到达
    /// 前的窗口里把光标留在别的会话上（此时按 Enter 会切走并丢掉待绑定行）。
    pub(super) fn apply_pending_select(&mut self) {
        let Some(id) = self.index.pending_select_session.clone() else {
            return;
        };
        if let Some(idx) = self.st.sessions.iter().position(|r| r.id == id) {
            self.st.selected = idx;
        }
        self.index.pending_select_session = None;
    }

    /// `Delete` 回包的处理：删空后服务端补出来的空白行要认领（判定见
    /// [`plan_after_delete_blank`]）。抽成独立方法是为了不给 `on_session_index`
    /// 再加一个分支——lizard 的 CCN>10 是全局硬门禁。
    fn adopt_after_delete(&mut self, applied: &SessionIndexApplied) {
        let adopted = plan_after_delete_blank(
            applied.created_blank_id.as_deref(),
            self.st.conversation_id.is_some(),
            self.index.new_session_pending,
        );
        if let Some(local_id) = adopted {
            self.adopt_created_blank(local_id);
        }
    }

    /// 认领「删空后服务端补出来的空白行」：它是接下来的对话唯一能落地的行。
    ///
    /// 与 `NewBlank` 的 Adopt 同义，只是行 id 来自 `Delete` 的回包。不认领它的表现是
    /// 首轮结束后这条会话既不绑定 `conversation_id`、也不换成消息摘要标题。
    fn adopt_created_blank(&mut self, local_id: &str) {
        self.index.local_new_session = Some(local_id.to_string());
        // 与 `NewBlank` 一样按 id 等刷新后定位，不按下标猜。
        self.index.pending_select_session = Some(local_id.to_string());
        self.st.push_line(
            LineKind::System,
            "左栏已删空：已补一条新会话行，接下来的对话会登记在它上面",
        );
    }
}

#[cfg(test)]
#[path = "session_index_tests.rs"]
mod tests;
