//! worker 上跑的**非回合**任务：会话 / 工作区 / 状态 / 设置的 HTTP 拉取与写入。
//!
//! 从 `worker.rs` 拆出来有两个原因：
//!
//! 1. `fn-nloc-ratchet` 的单文件 920 行上限 —— job 级取消（issue #348）前 `worker.rs`
//!    已 852 行，改动必然超；
//! 2. job 级取消把「执行 + `select!` 上取消」收敛到 [`super::worker::run_cancellable`]
//!    之后，这里就只剩「一串请求 → 一个 [`UiEvent`]」的搬砖函数。
//!
//! 因此本文件的函数**一律是 `async fn` 且不碰 runtime**：`block_on` 只出现在调用方
//! `worker::spawn_worker` 那一层。一个 job 内部若被中断，**已发出的**事件保留、
//! 后面的不再发 —— 与「某一步请求失败」的现状同构，UI 侧本来就要容忍半截结果。
//!
//! ## `let _ = tx.send(..)` 的约定
//!
//! 本文件（以及 `session_index` / `read_jobs` 等 worker 侧）向事件循环发 `UiEvent` /
//! `WorkerJob` 一律写 `let _ = tx.send(..)`：`SendError` 只意味着接收端（事件循环）已经结束，
//! 也就是整个进程正在退出 —— 此时把错误往上传，只会让每个任务的收尾路径多一条没人会读的
//! 错误分支。需要感知「send 失败」的地方用返回值判定，不写 `let _ =`。

use crabmate_client_api::chat_branch::{BranchFailure, user_ordinal_of_last_turn};
use crabmate_client_api::chat_export::{ExportFormat, export_messages};
use crabmate_client_api::paths;
use crabmate_client_api::permission::PermissionView;
use crabmate_client_api::user_data_write::{RetryAction, UserDataWriteOutcome, next_retry};

use super::serve_defaults::ServeDefaults;
use super::settings::{
    LlmSave, McpSave, PersistedSettings, PrefsSave, merge_llm_save, merge_mcp_save,
    merge_prefs_save,
};
use super::slash_menu::SkillsPayload;
use super::worker::{LaneTx, UiEvent};
use crate::conv_export::{self, ExportDone};
use crate::serve::{
    ServeClient, SessionIndexOp, TermError, apply_web_session_op, fetch_all_pages,
    fetch_conversation_messages, fetch_llm_overrides, fetch_mcp_servers, fetch_user_data_prefs,
    fetch_web_sessions, fetch_workspace, fetch_workspace_dir, fetch_workspace_projects,
    post_chat_branch, put_llm_overrides, put_mcp_servers, put_user_data_prefs_conditional,
    set_session_conversation_store, set_workspace_auto_reset, switch_workspace_project,
    write_permission_level,
};

/// 写会话索引（`GET` 最新 → 改 → 全量 `PUT`）：新建空白行或把 `conversation_id` 绑到指定行。
///
/// 这是本文件里唯一会**写** serve 状态的 job（除设置那三条）：`apply_web_session_op` 是
/// 「读全量索引 → 改 → 写全量」，中途被取消会留下未落地的改动（不写坏数据，只是这次
/// 操作没发生）。取消优先于「让它跑完」的理由见 issue #348：lane 已经摘了，再写一次
/// 全量索引只会和刚 attach 进来的新 lane 撞车。
pub(super) async fn job_session_index(client: &ServeClient, op: SessionIndexOp, out: &LaneTx) {
    let result = apply_web_session_op(client, &op)
        .await
        .map_err(|e| e.to_string());
    let _ = out.send(UiEvent::SessionIndex { result, op });
}

/// `POST /chat/branch`（issue #422）：把会话截到「最后一轮之前」，供 `/conv retry|edit` 重跑。
///
/// 序号与 revision **都现算**：`fetch_all_pages` → 数普通用户消息 → 用这一份回包里的
/// revision。这就是 Desktop 的 PATH A′（未知 revision 时先补拉），只是这里一次往返做完 ——
/// 客户端不维护 revision，也就没有「拿着旧 revision 撞 409」这条路径。
///
/// 归档会话算不准序号 → 直接失败（见 `user_ordinal_of_last_turn`）：宁可拒绝，也不能把
/// 会话截到别处。
pub(super) async fn job_conv_branch(client: &ServeClient, conversation_id: &str, out: &LaneTx) {
    let result = branch_to_last_turn(client, conversation_id).await;
    let _ = out.send(UiEvent::TurnBranched(result));
}

async fn branch_to_last_turn(
    client: &ServeClient,
    conversation_id: &str,
) -> Result<u64, BranchFailure> {
    let pages = fetch_all_pages(client, conversation_id)
        .await
        .map_err(|e| BranchFailure::Other(e.to_string()))?;
    let ordinal = user_ordinal_of_last_turn(&pages)
        .map_err(|e| BranchFailure::Other(e.message().to_string()))?;
    let revision = pages
        .first()
        .map(|p| p.revision)
        .ok_or_else(|| BranchFailure::Other("回放没有返回 revision，无法安全截断".to_string()))?;
    post_chat_branch(client, conversation_id, ordinal, revision).await
}

/// 会话列表 + 工作区路径刷新（静默；发送失败忽略，worker 随 UI 退出而停）。
///
/// 两次请求串行：`REQUEST_TIMEOUT` 是 30 s/请求，全部跑完最坏 60 s —— 这也是 job 级
/// 取消最值得覆盖的一条（detach 一条正在刷新的 lane 不必等两轮超时）。
pub(super) async fn job_refresh_sessions(client: &ServeClient, out: &LaneTx) {
    let result = fetch_web_sessions(client).await.map_err(|e| e.to_string());
    let _ = out.send(UiEvent::Sessions(result));
    let path = fetch_workspace(client).await.ok().and_then(|w| {
        let p = w.path.trim();
        (!p.is_empty()).then(|| p.to_string())
    });
    let _ = out.send(UiEvent::WorkspacePath(path));
}

/// 拉一页会话历史（只读回放）。失败如实回传，提示文案由 UI 决定。
pub(super) async fn job_conversation_history(
    client: &ServeClient,
    conversation_id: &str,
    before_index: Option<u32>,
    out: &LaneTx,
) {
    let fetched = fetch_conversation_messages(client, conversation_id, before_index).await;
    // 水合响应自带当前上下文快照：新会话 / 切换会话即可显示初始用量（与 Desktop 同口径），
    // 不必等回合末的 `RUN_FINISHED`。
    let snapshot = fetched
        .as_ref()
        .ok()
        .and_then(|r| r.tiktoken_prompt_tokens.clone());
    let result = fetched.map_err(|e| e.to_string());
    let _ = out.send(UiEvent::ConversationHistory {
        conversation_id: conversation_id.to_string(),
        result,
        snapshot,
        before_index,
    });
}

/// 回合末补用量快照：只留 `tiktoken_prompt_tokens`，消息正文丢弃。
///
/// 失败静默：状态行的用量段不是关键路径，拉不到就维持现状（占位 `—`），
/// 不必往 transcript 里写一条与用户操作无关的报错。
pub(super) async fn job_refresh_usage(client: &ServeClient, conversation_id: &str, out: &LaneTx) {
    let snapshot = fetch_conversation_messages(client, conversation_id, None)
        .await
        .ok()
        .and_then(|r| r.tiktoken_prompt_tokens);
    let _ = out.send(UiEvent::UsageHydrated {
        conversation_id: conversation_id.to_string(),
        snapshot,
    });
}

/// 导出整段会话（`/conv export`）：翻完所有页 → 渲染正文 → [`UiEvent::Exported`]。
///
/// 渲染是纯 CPU，留在 worker；写盘交给 UI 线程 —— 只有那边能判断这份回包是否仍属于
/// 当前绑定（拉取期间用户可能已经切走，见 `tui_mode::export::on_result`）。
pub(super) async fn job_export_conversation(
    client: &ServeClient,
    conversation_id: &str,
    format: ExportFormat,
    out_path: Option<String>,
    tx: &LaneTx,
) {
    let fetched = fetch_all_pages(client, conversation_id).await;
    let (result, pages, messages) = match fetched {
        Ok(fetched) => {
            let messages = export_messages(&fetched);
            (
                conv_export::render_artifacts(format, &messages),
                u32::try_from(fetched.len()).unwrap_or(u32::MAX),
                messages.len(),
            )
        }
        Err(e) => (Err(e.to_string()), 0, 0),
    };
    let _ = tx.send(UiEvent::Exported(Box::new(ExportDone {
        conversation_id: conversation_id.to_string(),
        out: out_path,
        pages,
        messages,
        result,
    })));
}

/// 工作区根目录列表（工作区路径 + 目录树数据）。
///
/// `generation` 原样带回：UI 侧据此丢掉「切根之前发出、切根之后才到」的那份结果。
pub(super) async fn job_refresh_workspace_root(
    client: &ServeClient,
    out: &LaneTx,
    keep: bool,
    generation: u64,
) {
    let result = fetch_workspace_dir(client, None)
        .await
        .map_err(|e| e.to_string());
    let _ = out.send(UiEvent::Workspace {
        result,
        keep,
        generation,
    });
}

/// 展开目录的子列表。
pub(super) async fn job_workspace_dir(
    client: &ServeClient,
    rel: &str,
    generation: u64,
    out: &LaneTx,
) {
    let result = fetch_workspace_dir(client, Some(rel))
        .await
        .map_err(|e| e.to_string());
    let _ = out.send(UiEvent::WorkspaceDir {
        rel: rel.to_string(),
        generation,
        result,
    });
}

/// serve 默认偏好（`/status?view=shell`）+ 当前生效权限投影（`/permission`）。
///
/// 两个端点合进同一个任务：状态行要的是**同一时刻**的 serve 侧事实，分两次任务到达顺序随机，
/// 会短暂拼出"旧 model + 新等级"这种没发生过的组合。
pub(super) async fn job_refresh_status(
    client: &ServeClient,
    conversation_id: Option<&str>,
    out: &LaneTx,
) {
    // 三个 GET 互不依赖，串行 `await` 会把三段延迟直接相加，远端 serve 上就是「状态行要等
    // 三个 RTT」。合进一次 `join!` 后仍然是**一次** `UiEvent::Status` —— 下面那条「不能在半
    // 成品状态上闪一下」的约束说的是别分两次 emit，不是要求串行请求。
    let (mut result, view, git) = tokio::join!(
        fetch_serve_defaults(client),
        fetch_permission_view(client, conversation_id),
        fetch_workspace_git(client),
    );
    if let Ok(defaults) = result.as_mut() {
        defaults.permission_view = view;
        if let Some((branch, dirty)) = git {
            defaults.git_branch = Some(branch);
            defaults.git_dirty = dirty;
        }
    }
    let _ = out.send(UiEvent::Status {
        conversation_id: conversation_id.map(str::to_string),
        result,
    });
}

async fn fetch_serve_defaults(client: &ServeClient) -> Result<ServeDefaults, String> {
    let v: serde_json::Value = client
        .get_json(paths::STATUS_SHELL)
        .await
        .map_err(|e| e.to_string())?;
    Ok(ServeDefaults::from_status(&v))
}

/// `GET /permission` 的完整投影：**404（老 serve）与任何失败都返回 `None`**。
///
/// 状态行少一段，而不是显示一个猜来的档位——等级是策略事实，猜错的方向可能是危险的
/// （把 `chat` 显示成 `unrestricted` 才最糟）。需要细节时看 Desktop 设置页或 `/status`
/// 里的 `permission_level_default` / `permission_level_max`。
///
/// 存**整个** view（不再只取 `level`）：切换菜单的选项集就是 `available`，与 Desktop chip
/// 吃同一份投影，避免「菜单列五档、服务端只让选三档」这种自造的分歧。
///
/// **带 `conversation_id`**：这是按会话算的投影（会话列里的意图 + min 链）。裸请求回的是
/// 「配置默认档 + 无会话意图」，与状态行要回答的「此刻这个会话是哪一档」是两个问题 ——
/// 混用会让状态行在刷新后跳回默认档，看起来像刚选的档自己丢掉了。
async fn fetch_permission_view(
    client: &ServeClient,
    conversation_id: Option<&str>,
) -> Option<PermissionView> {
    let view = client
        .get_json_optional::<PermissionView>(&paths::permission(None, conversation_id))
        .await
        .ok()
        .flatten()?;
    (!view.level.trim().is_empty()).then_some(view)
}

/// `GET /workspace/git` 的两片：分支标签 + 脏计数标记，供「仓库名后括注」使用
/// （`client(main ●3)`）。分支标签走共享纯逻辑（`head_label`，与 Desktop 顶栏同源），
/// 三态短词走 TUI 自己的中文词表。
///
/// **404（老 serve 没这条路由）与任何失败都返回 `None`**：那时工作区名后不括注 ——
/// 括注一个猜来的分支比不括注更误导。
async fn fetch_workspace_git(client: &ServeClient) -> Option<(String, Option<String>)> {
    use crabmate::cm_api_contract::workspace::{WorkspaceGitState, WorkspaceGitStatusResponse};

    let resp = client
        .get_json_optional::<WorkspaceGitStatusResponse>(&paths::workspace_git(false))
        .await
        .ok()
        .flatten()?;
    let branch = match resp.state {
        WorkspaceGitState::Ok => crabmate_client_api::head_label(resp.head.as_ref()?),
        // 三态用短词：括号里放不下整句（`client(非 git 仓库)` 读着也别扭）。
        WorkspaceGitState::NotARepo => "非 git".to_string(),
        WorkspaceGitState::GitUnavailable => "git 不可用".to_string(),
        WorkspaceGitState::Failed => "git 读取失败".to_string(),
    };
    Some((branch, crabmate_client_api::dirty_marker(&resp)))
}

/// 权限等级意图落盘（`POST /conversation/state`）。
///
/// 只发 `permission_level` 一列：服务端是部分更新，顺带回传 `session_mode` / `agent_role`
/// 会把过期值写回去（Desktop `apply_level` 同一条约束）。
///
/// 结局**不在这一层判定**：拿到响应就交给共享层
/// `classify_conversation_state_response` —— 这条路由的 404 有「老 serve 没路由」与
/// 「会话不存在」两种含义，两处各写一份判别就是新的漂移点。
pub(super) async fn job_write_permission(
    client: &ServeClient,
    conversation_id: &str,
    level: &str,
    generation: u64,
    out: &LaneTx,
) {
    let outcome = write_permission_level(client, conversation_id, level)
        .await
        .map_err(|e| e.to_string());
    let _ = out.send(UiEvent::PermissionWritten {
        level: level.to_string(),
        outcome,
        generation,
    });
}

/// skill 目录（`GET /skills`）：只给 `/` 补全菜单的 skill 候选，失败如实回传。
pub(super) async fn job_skills(client: &ServeClient, out: &LaneTx) {
    let result = client
        .get_json::<SkillsPayload>(paths::SKILLS)
        .await
        .map_err(|e| e.to_string());
    let _ = out.send(UiEvent::Skills(result));
}

/// `POST /config/reload`：让 serve 重读磁盘配置（`/config reload`）。
///
/// 空 JSON 体：服务端把「重载」表达成一次无参 POST，客户端不猜任何字段。
/// 成功信息是**空响应体**（前端 `post_config_reload` 同口径），所以这里只看 `Err`，
/// 不解析 body —— 拿 body 猜成败会让「换了一版 serve 的返回格式」变成假失败。
pub(super) async fn job_config_reload(client: &ServeClient, out: &LaneTx) {
    let result = client
        .post_json(paths::CONFIG_RELOAD, &serde_json::json!({}))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string());
    let _ = out.send(UiEvent::ConfigReloaded(result));
}

/// 项目池列表（`GET /workspace/projects`）。
pub(super) async fn job_ws_projects(client: &ServeClient, out: &LaneTx) {
    let result = fetch_workspace_projects(client)
        .await
        .map_err(|e| e.to_string());
    let _ = out.send(UiEvent::WsProjects(result));
}

/// 切换项目池内项目（`POST /workspace/projects`）。
pub(super) async fn job_ws_switch_project(client: &ServeClient, name: &str, out: &LaneTx) {
    let result = switch_workspace_project(client, name)
        .await
        .map_err(|e| e.to_string());
    let _ = out.send(UiEvent::WsProjectSwitch(result));
}

/// `/workspace`（空参）：读 serve 当前工作区根（`GET /workspace`）。
///
/// `fetch_workspace` 不像 `fetch_workspace_dir` 那样检查体内 `error`（2xx 也可能带
/// 语义错误），这里补上：否则用户会看到「当前工作区：」空一行而不是失败原因。
pub(super) async fn job_workspace_query(client: &ServeClient, out: &LaneTx) {
    let result = match fetch_workspace(client).await {
        Ok(w) => match w.error.as_deref().map(str::trim) {
            Some(e) if !e.is_empty() => Err(e.to_string()),
            _ => Ok(w.path),
        },
        Err(e) => Err(e.to_string()),
    };
    let _ = out.send(UiEvent::WorkspaceQuery(result));
}

/// `/mv <from> <to>`：工作区内重命名 / 移动常规文件（`POST /workspace/file/move`）。
///
/// `overwrite` 固定 `false`：TUI 里没有二次确认壳，静默覆盖别人的文件比「这次没成」更糟 ——
/// 目标已存在时 serve 回 409，它的 `error` 原文由 `on_workspace_mv` 印出来。
/// 带上 `conversation_id`：与 Web 右键重命名同口径，改动记进本会话的变更集。
pub(super) async fn job_workspace_mv(
    client: &ServeClient,
    from: &str,
    to: &str,
    conversation_id: Option<&str>,
    out: &LaneTx,
) {
    let result = match crate::serve::move_workspace_file(client, from, to, conversation_id).await {
        Ok(()) => Ok(format!("已重命名：{from} → {to}")),
        Err(e) => Err(e.to_string()),
    };
    let _ = out.send(UiEvent::WorkspaceMv(result));
}

/// `/changelog`：本会话改过哪些文件（`GET /workspace/changelog` → 共享解析 → 一行一条）。
///
/// 解析走 `crabmate_client_api::changelist`（与 Web 的变更集弹窗同一份，issue #845 项 3）：
/// 形状是**过渡期文本**，规则只有一处。
pub(super) async fn job_workspace_changelog(
    client: &ServeClient,
    conversation_id: Option<&str>,
    out: &LaneTx,
) {
    // 有没有 `conversation_id` 决定这份变更集的范围（会话 / 整个工作区），表头要跟着说对：
    // 未绑定会话时 serve 回的是整个工作区的改动，写成「本会话」就是在骗人。
    let scoped = conversation_id
        .map(str::trim)
        .is_some_and(|c| !c.is_empty());
    let result = match crate::serve::fetch_workspace_changelog(client, conversation_id).await {
        Ok(markdown) => Ok(changelog_lines(&markdown, scoped)),
        Err(e) => Err(e.to_string()),
    };
    let _ = out.send(UiEvent::WorkspaceChangelog(result));
}

/// 变更集正文 → transcript 行。空正文 / 解析不出条目都给一句「没有改动」而不是空表。
fn changelog_lines(markdown: &str, scoped: bool) -> Vec<String> {
    use crabmate_client_api::changelist::{ChangelistFileKind, parse_changelist_markdown};
    let files = parse_changelist_markdown(markdown);
    if files.is_empty() {
        return vec!["当前没有变更集（这个会话还没改过文件，或 serve 还没给出正文）".to_string()];
    }
    let scope = if scoped { "本会话" } else { "工作区" };
    let mut lines = vec![format!("{scope}改动 {} 个文件：", files.len())];
    for f in files {
        let tag = match f.kind {
            ChangelistFileKind::Added => "新建",
            ChangelistFileKind::Deleted => "已删除",
            ChangelistFileKind::Modified => "修改",
            // 清单里有、差异块被截断：**不猜**是修改（与共享层 `Unmarked` 同义）。
            ChangelistFileKind::Unmarked => "未知",
        };
        lines.push(format!("  {tag} {}", f.path));
    }
    lines
}

/// `/workspace <路径>`：按路径设置 serve 工作区根（`POST /workspace`，409 时自动先复位）。
///
/// 与项目池那条（`POST /workspace/projects`）是同一个后端状态的两种入口：项目池只能选
/// 池内已有项目，这里把路径原样发出去（客户端不做白名单，能否落地由 serve 决定；
/// 空串＝恢复 serve 默认）。
///
/// 一实例一工作区，所以 409 不是一堵墙：[`set_workspace_auto_reset`] 先发空路径复位再设，
/// 代价（中间一刻实例回到 serve 默认根）与失败形态由返回值带给 UI 说明。
pub(super) async fn job_workspace_set(client: &ServeClient, path: &str, out: &LaneTx) {
    let result = set_workspace_auto_reset(client, path).await;
    let _ = out.send(UiEvent::WorkspaceSet(result));
}

/// 启动时拉取 user-data 设置快照（`GET /user-data/prefs` + `GET /user-data/llm-overrides`）
/// 并合成持久层；任一失败整体报错（面板/合成回退 override 与 serve 默认）。
pub(super) async fn job_load_user_settings(client: &ServeClient, out: &LaneTx) {
    let result: Result<PersistedSettings, String> = async {
        let prefs = fetch_user_data_prefs(client)
            .await
            .map_err(|e| e.to_string())?;
        let llm = fetch_llm_overrides(client)
            .await
            .map_err(|e| e.to_string())?;
        // MCP 是可选端点：失败只让那一栏显示「未提供」，不拖垮 prefs/llm 的加载。
        // 但要分清「404 = 这个 serve 没有该端点」与「这次没拉到」—— 后者由面板重开时
        // 重拉（`open_settings` 认 `mcp_fetch_failed`）。压成同一个 `None` 就再也没有
        // 第二次机会了，而提示还会指错方向（「版本过旧」）。
        let (mcp, mcp_fetch_failed) = match fetch_mcp_servers(client).await {
            Ok(v) => (v, false),
            Err(e) => {
                eprintln!("[crabmate-tui] GET /user-data/mcp-servers failed: {e}");
                (None, true)
            }
        };
        let mut persisted = PersistedSettings::from_snapshot(&prefs, &llm, mcp.as_ref());
        persisted.mcp_fetch_failed = mcp_fetch_failed;
        Ok(persisted)
    }
    .await;
    let _ = out.send(UiEvent::UserData(result));
}

/// 保存 llm-overrides：先 GET 现值，只改 `client_llm.{model,api_base,temperature,
/// llm_thinking_mode,llm_context_tokens}` 再全量 PUT
/// （合并保真，不覆盖 `executor_llm/saved_models/execution_mode`）。
pub(super) async fn job_save_llm(client: &ServeClient, save: LlmSave, out: &LaneTx) {
    let result: Result<LlmSave, String> = async {
        let dto = fetch_llm_overrides(client)
            .await
            .map_err(|e| e.to_string())?;
        put_llm_overrides(client, &merge_llm_save(dto, &save))
            .await
            .map_err(|e| e.to_string())?;
        Ok(save)
    }
    .await;
    let _ = out.send(UiEvent::SavedLlm(result));
}

/// 保存 prefs：先 GET 现值（**连同它的 `revision`**），只改
/// `cm_role/session_mode/disable_readonly_tool_ttl_cache/theme`，再带 `If-Match` 全量 PUT
/// （合并保真，不覆盖 `locale/布局/IDE` 等字段）。
///
/// `409 USER_DATA_CONFLICT` 表示「这次 GET 与 PUT 之间别的窗口写过」（`#851`）：
/// **重读 → 用同一份 [`PrefsSave`] 重合并 → 重试**。能这么重试的前提是「本地改了什么」是
/// 确定的（就是 `PrefsSave` 里那几个键），重合并才不会吞掉别人的字段；反过来若把整份 DTO
/// 当本地改动，重试只是把一次 409 换成一次静默覆盖。次数用尽（`next_retry` 收手）就把
/// 冲突如实报给用户。
pub(super) async fn job_save_prefs(client: &ServeClient, save: PrefsSave, out: &LaneTx) {
    let result: Result<PrefsSave, String> = async {
        let mut attempts = 0u8;
        loop {
            let dto = fetch_user_data_prefs(client)
                .await
                .map_err(|e| e.to_string())?;
            // `If-Match` 必须与这次 GET 同源；`None` = 老 serve 没有 `revision` → 无条件写。
            let if_match = dto.revision;
            let body = merge_prefs_save(dto, &save);
            match put_user_data_prefs_conditional(client, &body, if_match)
                .await
                .map_err(|e| e.to_string())?
            {
                UserDataWriteOutcome::Ok { .. } => return Ok(save.clone()),
                UserDataWriteOutcome::Conflict => match next_retry(attempts) {
                    RetryAction::Retry { after_ms } => {
                        attempts = attempts.saturating_add(1);
                        tokio::time::sleep(std::time::Duration::from_millis(u64::from(after_ms)))
                            .await;
                    }
                    RetryAction::GiveUp => {
                        return Err(
                            "prefs 被其他窗口反复改写（冲突重试已用尽），请稍后重试".to_string()
                        );
                    }
                },
                UserDataWriteOutcome::Failed { status, code } => {
                    return Err(match code {
                        Some(c) => format!("保存 prefs 失败：HTTP {status}（{c}）"),
                        None => format!("保存 prefs 失败：HTTP {status}"),
                    });
                }
            }
        }
    }
    .await;
    let _ = out.send(UiEvent::SavedPrefs(result));
}

/// 切换会话存储（`POST /config/session/conversation-store`）。
///
/// 不做「先 GET 再合并」：这个端点是一次动作而不是全量 DTO，没有别的键会被覆盖。
pub(super) async fn job_save_store(client: &ServeClient, sqlite: bool, out: &LaneTx) {
    let result = set_session_conversation_store(client, sqlite)
        .await
        .map(|()| sqlite)
        .map_err(|e| save_error_text(&e));
    let _ = out.send(UiEvent::SavedStore(result));
}

/// 保存 MCP 标量：先 GET 现值，只改 `global_enabled` / `tool_timeout_secs` 再全量 PUT
/// （服务器条目与 `schema_version` 原样带回，见 [`merge_mcp_save`]）。
pub(super) async fn job_save_mcp(client: &ServeClient, save: McpSave, out: &LaneTx) {
    let result: Result<McpSave, String> = async {
        let dto = fetch_mcp_servers(client)
            .await
            .map_err(|e| save_error_text(&e))?
            .ok_or_else(|| "该 serve 没有 /user-data/mcp-servers（版本过旧）".to_string())?;
        put_mcp_servers(client, &merge_mcp_save(dto, &save))
            .await
            .map_err(|e| save_error_text(&e))?;
        Ok(save)
    }
    .await;
    let _ = out.send(UiEvent::SavedMcp(result));
}

/// 保存失败 → 给用户看的文案：**区分「serve 已经表态」与「这次没拿到」**。
///
/// `TermError::Message` 在这条路径上几乎都是 serve 的 JSON 错误体（`code: message`）：
/// 同一个请求体再发一次结果不会变，所以不能像网络错误那样写「可按 S 重试」。
/// 反过来 5xx / 网关 HTML / 传输错误值得重试，也要把话说出来。
fn save_error_text(e: &TermError) -> String {
    match e {
        // serve 明确拒绝：文案里已经带了原因，原样给人读，不再套一层。
        TermError::Message(m) => m.clone(),
        TermError::Http { status, .. } if (400..500u16).contains(status) => {
            format!("{e}（serve 拒绝：改值后再试）")
        }
        _ => format!("{e}（网络/传输失败，可按 S 重试）"),
    }
}

#[cfg(test)]
mod tests {
    use super::save_error_text;
    use crate::serve::TermError;

    /// 业务拒绝（带错误码）原样呈现，且不承诺重试 —— 重试同一个值永远不会成功。
    #[test]
    fn server_rejection_is_passed_through_without_a_retry_hint() {
        let e = TermError::Message("MCP_TIMEOUT_INVALID: 超时需 1..=3600 秒".to_string());
        let text = save_error_text(&e);
        assert_eq!(text, "MCP_TIMEOUT_INVALID: 超时需 1..=3600 秒");
        assert!(!text.contains("重试"), "业务拒绝不该承诺重试：{text}");
    }

    /// 5xx / 非 JSON 错误体：这类重试可能成功，提示要说出来。
    #[test]
    fn transport_failures_say_retry_is_fine() {
        let e = TermError::Http {
            status: 502,
            body: "<html>bad gateway</html>".to_string(),
        };
        assert!(save_error_text(&e).contains("可按 S 重试"));
    }

    /// 4xx 但响应体不成形（网关 / 反向代理）同样算 serve 拒绝。
    #[test]
    fn bare_4xx_counts_as_a_rejection() {
        let e = TermError::Http {
            status: 409,
            body: String::new(),
        };
        assert!(save_error_text(&e).contains("serve 拒绝"));
    }
}

#[cfg(test)]
mod changelog_lines_tests {
    use super::changelog_lines;

    /// 变更集正文 → transcript 行：一条头 + 每条一行「标签 + 路径」。
    #[test]
    fn renders_the_shared_parse_result() {
        let md = "### 已触碰路径（按首次写入顺序）\n- src/a.rs\n- src/b.rs\n\n#### `src/a.rs`\n```diff\n-x\n+y\n```\n\n#### `src/b.rs` （新建）\n```diff\n+z\n```\n";
        let lines = changelog_lines(md, true);
        assert_eq!(lines[0], "本会话改动 2 个文件：");
        assert_eq!(lines[1], "  修改 src/a.rs");
        assert_eq!(lines[2], "  新建 src/b.rs");
    }

    /// 没有绑定会话时 serve 给的是**整个工作区**的变更集：表头不能说成「本会话」。
    #[test]
    fn unscoped_header_says_workspace() {
        let md =
            "### 已触碰路径（按首次写入顺序）\n- src/a.rs\n\n#### `src/a.rs`\n```diff\n+x\n```\n";
        let lines = changelog_lines(md, false);
        assert_eq!(lines[0], "工作区改动 1 个文件：");
    }

    /// 空正文 / 解析不出条目：给一句「没有变更集」，不是空表（空表看起来像命令没反应）。
    #[test]
    fn empty_body_says_so() {
        for body in ["", "……"] {
            let lines = changelog_lines(body, true);
            assert_eq!(lines.len(), 1, "空正文 / 解析不出条目都只给一句：{body:?}");
            assert!(lines[0].contains("没有变更集"), "{}", lines[0]);
        }
    }
}
