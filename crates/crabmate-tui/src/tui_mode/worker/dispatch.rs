//! job 分派表：`WorkerJob` → 具体执行器，以及每个 job 的**中断终局键**。
//!
//! 从 `worker.rs` 拆出：那边顶着 `fn-nloc-ratchet` 的 920 行上限，而这张表随 job 数量
//! 线性增长。
//!
//! **回合走自己的通道**：[`StreamCancel`] 的两段语义（第 1 次取消要
//! `POST /chat/stream/{job}/cancel`、第 2 次强退）不能被 job 级令牌替代，否则 serve 侧
//! 那一轮会白跑到底。其余 job 一律套 [`run_cancellable`] —— 新增 job 时在这里补一行即可
//! 获得可中断性，而且**必须**给出它的 [`InterruptKey`]，否则编译不过（issue #348 那一类
//! 「取消之后界面永远在等」的缺陷靠这条收口）。

use tokio::runtime::Runtime;

use crate::serve::ServeClient;

use super::cancel::run_cancellable;
use super::{JobCancel, LaneTx, WorkerJob, run_turn_job};
use crate::tui_mode::worker_jobs::{
    job_config_reload, job_conv_branch, job_conversation_history, job_export_conversation,
    job_load_user_settings, job_refresh_sessions, job_refresh_status, job_refresh_usage,
    job_refresh_workspace_root, job_save_llm, job_save_mcp, job_save_prefs, job_save_store,
    job_session_index, job_skills, job_workspace_changelog, job_workspace_dir, job_workspace_mv,
    job_workspace_query, job_workspace_set, job_write_permission, job_ws_projects,
    job_ws_switch_project,
};

/// 一条非回合 job 的**终局键**：它被打断时，UI 该平掉哪一个在途标记。
///
/// 每个 [`WorkerJob`] 变体一个（保存类四组共用 [`Self::SettingsSave`]），由
/// [`run_cancellable`] 必填传入 —— 于是「新增 job 忘了给中断事件」是编译错误，而不是
/// 又一次「屏幕上永远在加载」。
///
/// 没有在途标记的 job 也各占一个变体：它们在 `tui_mode::interrupt` 里的分支是 no-op，
/// 但**仍然显式列出** —— 那张 match 是穷尽的，新增 job 必须在这张表里出现。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InterruptKey {
    /// 会话列表（并顺带刷新工作区路径）。
    Sessions,
    /// 历史分页 / 会话回放。
    History,
    /// `/conv retry|edit` 的截断请求。
    ConvBranch,
    /// 回合末用量快照。
    Usage,
    /// `/conv export`。
    Export,
    /// 会话索引写入（新建 / 绑定 / 删除）。
    SessionIndex,
    /// 工作区根目录列表 —— 泄漏这条就是「侧栏永远显示加载中」。
    ///
    /// 携带发起时的代际：取消也可能落在**旧代**请求上（切根之前发出的那次），
    /// 平账前必须比对 —— 否则会把新请求的在途标记提前清掉。
    WsRoot { generation: u64 },
    /// 已展开子目录的列表。
    WsDir,
    /// `/status` + `/permission`。
    Status,
    /// 项目池列表。
    WsProjects,
    /// 项目池切换。
    WsSwitchProject,
    /// `/workspace`（空参）查询。
    WorkspaceQuery,
    /// `/workspace <路径>` 设置。
    WorkspaceSet,
    /// 启动时 user-data 设置快照。
    LoadUserSettings,
    /// 设置面板四组保存（`Saved*` 回包不会再来）。
    SettingsSave,
    /// skill 目录。
    Skills,
    /// `POST /config/reload`。
    ConfigReload,
    /// 权限等级落盘。
    Permission,
}

/// `/workspace` 查询与 `/mv`：两条一次性请求，共用一把中断键（都被「切工作区」作废）。
///
/// 单独成函数是为了 `dispatch` 的 nloc 留在 200 以内（它有门禁）——不是风格偏好。
fn dispatch_workspace_once(
    rt: &Runtime,
    cancel: &JobCancel,
    client: &ServeClient,
    out: &LaneTx,
    job: WorkerJob,
) {
    match job {
        WorkerJob::WorkspaceQuery => run_cancellable(
            rt,
            cancel,
            "查询工作区",
            InterruptKey::WorkspaceQuery,
            job_workspace_query(client, out),
            out,
        ),
        WorkerJob::WorkspaceChangelog { conversation_id } => run_cancellable(
            rt,
            cancel,
            "读取变更集",
            InterruptKey::WorkspaceQuery,
            job_workspace_changelog(client, conversation_id.as_deref(), out),
            out,
        ),
        WorkerJob::WorkspaceMv {
            from,
            to,
            conversation_id,
        } => {
            let fut = job_workspace_mv(client, &from, &to, conversation_id.as_deref(), out);
            run_cancellable(
                rt,
                cancel,
                "重命名文件",
                InterruptKey::WorkspaceQuery,
                fut,
                out,
            )
        }
        _ => {}
    }
}

/// 一个 job 的执行入口。
pub(super) fn dispatch(
    rt: &Runtime,
    client: &ServeClient,
    out: &LaneTx,
    cancel: &JobCancel,
    job: WorkerJob,
) {
    match job {
        // 工作区那两条一次性请求（`/workspace` 查询、`/mv`）的臂太长，单独成函数：
        // 留在 `match` 里会把本函数顶过 nloc 200 的门禁。
        job @ (WorkerJob::WorkspaceQuery
        | WorkerJob::WorkspaceMv { .. }
        | WorkerJob::WorkspaceChangelog { .. }) => {
            dispatch_workspace_once(rt, cancel, client, out, job);
        }
        WorkerJob::Turn(job) => run_turn_job(rt, client, *job, out),
        WorkerJob::RefreshSessions => run_cancellable(
            rt,
            cancel,
            "刷新会话列表",
            InterruptKey::Sessions,
            job_refresh_sessions(client, out),
            out,
        ),
        WorkerJob::ConversationHistory {
            conversation_id,
            before_index,
        } => run_cancellable(
            rt,
            cancel,
            "拉取会话历史",
            InterruptKey::History,
            job_conversation_history(client, &conversation_id, before_index, out),
            out,
        ),
        WorkerJob::ConvBranch { conversation_id } => run_cancellable(
            rt,
            cancel,
            "回到上一轮",
            InterruptKey::ConvBranch,
            job_conv_branch(client, &conversation_id, out),
            out,
        ),
        WorkerJob::RefreshUsage { conversation_id } => run_cancellable(
            rt,
            cancel,
            "刷新上下文用量",
            InterruptKey::Usage,
            job_refresh_usage(client, &conversation_id, out),
            out,
        ),
        WorkerJob::ExportConversation {
            conversation_id,
            format,
            out_path,
        } => run_cancellable(
            rt,
            cancel,
            "导出会话",
            InterruptKey::Export,
            job_export_conversation(client, &conversation_id, format, out_path, out),
            out,
        ),
        WorkerJob::SessionIndex(op) => run_cancellable(
            rt,
            cancel,
            "写会话索引",
            InterruptKey::SessionIndex,
            job_session_index(client, op, out),
            out,
        ),
        WorkerJob::RefreshWorkspace { keep, generation } => run_cancellable(
            rt,
            cancel,
            "刷新工作区目录",
            InterruptKey::WsRoot { generation },
            job_refresh_workspace_root(client, out, keep, generation),
            out,
        ),
        WorkerJob::WorkspaceDir { rel, generation } => run_cancellable(
            rt,
            cancel,
            "拉取子目录",
            InterruptKey::WsDir,
            job_workspace_dir(client, &rel, generation, out),
            out,
        ),
        WorkerJob::RefreshStatus { conversation_id } => run_cancellable(
            rt,
            cancel,
            "刷新 serve 状态",
            InterruptKey::Status,
            job_refresh_status(client, conversation_id.as_deref(), out),
            out,
        ),
        WorkerJob::WsProjects => run_cancellable(
            rt,
            cancel,
            "拉取项目池",
            InterruptKey::WsProjects,
            job_ws_projects(client, out),
            out,
        ),
        WorkerJob::WsSwitchProject(name) => run_cancellable(
            rt,
            cancel,
            "切换项目",
            InterruptKey::WsSwitchProject,
            job_ws_switch_project(client, &name, out),
            out,
        ),
        WorkerJob::WorkspaceSet(path) => run_cancellable(
            rt,
            cancel,
            "设置工作区",
            InterruptKey::WorkspaceSet,
            job_workspace_set(client, &path, out),
            out,
        ),
        WorkerJob::LoadUserSettings => run_cancellable(
            rt,
            cancel,
            "拉取用户设置",
            InterruptKey::LoadUserSettings,
            job_load_user_settings(client, out),
            out,
        ),
        WorkerJob::SaveLlm(save) => run_cancellable(
            rt,
            cancel,
            "保存模型设置",
            InterruptKey::SettingsSave,
            job_save_llm(client, save, out),
            out,
        ),
        WorkerJob::SavePrefs(save) => run_cancellable(
            rt,
            cancel,
            "保存偏好设置",
            InterruptKey::SettingsSave,
            job_save_prefs(client, save, out),
            out,
        ),
        WorkerJob::SaveStore(sqlite) => run_cancellable(
            rt,
            cancel,
            "切换会话存储",
            InterruptKey::SettingsSave,
            job_save_store(client, sqlite, out),
            out,
        ),
        WorkerJob::SaveMcp(save) => run_cancellable(
            rt,
            cancel,
            "保存 MCP 设置",
            InterruptKey::SettingsSave,
            job_save_mcp(client, save, out),
            out,
        ),
        WorkerJob::Skills => run_cancellable(
            rt,
            cancel,
            "拉取 skill 目录",
            InterruptKey::Skills,
            job_skills(client, out),
            out,
        ),
        WorkerJob::ConfigReload => run_cancellable(
            rt,
            cancel,
            "重载 serve 配置",
            InterruptKey::ConfigReload,
            job_config_reload(client, out),
            out,
        ),
        WorkerJob::WritePermission {
            conversation_id,
            level,
            generation,
        } => run_cancellable(
            rt,
            cancel,
            "写权限等级",
            InterruptKey::Permission,
            job_write_permission(client, &conversation_id, &level, generation, out),
            out,
        ),
    }
}
