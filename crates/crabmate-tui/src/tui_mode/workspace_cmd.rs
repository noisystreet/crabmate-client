//! 切换工作区的三条入口（`/workspace` 命令 / 项目池 `p` / 鼠标点击）与统一收尾。
//!
//! 从 `mod.rs` 拆出：`mod.rs` 顶着 920 行门禁，而且这几段逻辑本来就该放一处看——
//! 三条入口的差别只在「怎么发请求」，成功后都要走同一个
//! `reset_workspace_after_switch`（旧项目的目录结构与光标必须丢弃）。
//!
//! 时序约定：两条会真正切根的入口（`/workspace`、项目池）都在**发切换请求之前**先做空白行
//! 回收 —— 会话索引端点只认 `workspaces/current`，切完再回收，请求就落到新桶上了。

use crabmate_client_api::WorkspaceSetErrorKind;

use super::LaneApp;
use super::state::LineKind;
use super::worker::WorkerJob;
use crate::serve::{WorkspaceSwitch, WorkspaceSwitchError};
use crate::workspace_path::{self, is_default_word};

/// 切换成功的系统行：serve 用空路径表示「恢复默认根」，那时没有路径可打。
fn workspace_set_line(path: &str) -> String {
    if path.trim().is_empty() {
        "已切换工作区：serve 默认根".to_string()
    } else {
        format!("已切换到工作区：{path}")
    }
}

/// 409 `WORKSPACE_ALREADY_SET` 的系统行：实例已绑别处，**换不了**。
///
/// 自动复位（[`crate::serve::set_workspace_auto_reset`]）之后这条只在「复位本身也被挡回」时
/// 才够得着 —— 正常路径上 409 会被两步法吃掉。留着它是因为那时再试一百次也还是 409：
/// 出路只有「另起 lane」或「另起 serve 实例」。`server_message` 原样带上（里面有当前绑定
/// 路径），但不从里面抠路径做判断。
fn workspace_already_set_line(server_message: &str) -> String {
    format!(
        "该实例已绑定其它工作区（一实例一工作区）：{server_message}；\
         换工作区请另起 lane 或另起 serve 实例"
    )
}

/// `/workspace <路径>` 请求结果的处理决定。
///
/// 抽成纯函数是为了能测 —— 尤其「什么时候才允许重置目录树」。
/// 普通失败时真相有两种（serve 拒绝了 / serve 改了但响应丢了，客户端无从判断），这种不明
/// 状态**不**重置树：重置会让界面显示一个既不是旧根、也没被确认的新根。
/// 「复位已生效、新路径没落地」是唯一一种根**确定变了**的失败（`FailedAfterReset`）。
#[derive(Debug, PartialEq, Eq)]
enum WsSetOutcome {
    /// 服务端确认切换：附带回显文案。
    Switched(String),
    /// 切换失败、但**复位已生效**：根确实变了（现在是 serve 默认根），同样要重置树。
    FailedAfterReset(String),
    /// 请求失败且根没动：附带回显文案，**不**重置目录树。
    Failed(String),
}

fn workspace_set_outcome(result: Result<WorkspaceSwitch, WorkspaceSwitchError>) -> WsSetOutcome {
    match result {
        Ok(sw) => WsSetOutcome::Switched(workspace_switch_line(&sw)),
        // 复位成功、新设失败：原绑定已经丢了，界面必须跟着换成默认根那棵树。
        Err(e) if e.reset => WsSetOutcome::FailedAfterReset(format!(
            "已复位为 serve 默认根，但新路径未生效：{}；请重试或另起实例",
            e.cause.message
        )),
        // 第一步就被 409 挡回（空路径在 server 侧永远放行，这一支只防它改语义）。
        Err(e) if e.cause.kind == WorkspaceSetErrorKind::AlreadySet => {
            WsSetOutcome::Failed(workspace_already_set_line(&e.cause.message))
        }
        Err(e) => WsSetOutcome::Failed(format!("切换工作区失败：{}", e.cause.message)),
    }
}

/// 成功回显：自动复位过就多说一句 —— 复位与新设之间实例回到 serve 默认根，
/// 同实例上别的 client 看得见那一刻，别让人以为是无缝的。
fn workspace_switch_line(sw: &WorkspaceSwitch) -> String {
    let line = workspace_set_line(&sw.path);
    if sw.reset {
        format!("{line}（实例原绑定其它工作区，已先自动复位）")
    } else {
        line
    }
}

/// `/mv` 的参数解析：空白分隔的**两段**相对路径。少一段 / 多一段都返回 `None`（交给用法提示）。
///
/// 不猜「哪段是路径」：带空格的路径在 TUI 里没有引号语法，硬拆只会把 `/mv a b c` 变成
/// 一次用户没要求的移动。
fn parse_mv_args(arg: Option<&str>) -> Option<(String, String)> {
    let mut parts = arg?.split_whitespace();
    let from = parts.next()?;
    let to = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    Some((from.to_string(), to.to_string()))
}

/// 查询结果的系统行：未设置根时 serve 回空路径（不能只打一个冒号）。
fn workspace_query_line(result: &Result<String, String>) -> String {
    match result {
        Ok(path) if path.trim().is_empty() => "当前工作区：（未设置）".to_string(),
        Ok(path) => format!("当前工作区：{path}"),
        Err(e) => format!("查询工作区失败：{e}"),
    }
}

/// `/workspace <路径>` 提交前的处理结果。
#[derive(Debug, PartialEq, Eq)]
enum WsSetInput {
    /// 发出去的载荷（空串＝恢复 serve 默认根）与就地回显文案。
    Submit { shown: String, payload: String },
    /// 端内拦下：只打一行失败，**不发请求**。
    Rejected(String),
}

/// 把 `/workspace` 的参数变成要 POST 的载荷。
///
/// `resolve` 由调用方注入（生产用 [`workspace_path::resolve`]），这样「展不开就拦下」这条
/// 规则能脱离环境变量单测 —— 终端里的 `$HOME` 不该参与断言。
fn ws_set_input(raw: &str, resolve: impl FnOnce(&str) -> Result<String, String>) -> WsSetInput {
    if is_default_word(raw) {
        return WsSetInput::Submit {
            shown: "正在恢复工作区为 serve 默认根…".to_string(),
            payload: String::new(),
        };
    }
    match resolve(raw) {
        // 空白载荷在 serve 语义里等于「空路径＝默认根」，与用户想要的切换相反，先拦。
        // `parse_control` 已把空参归一成 `None`（走查询分支），所以这条只防手工构造的 `Some("  ")`。
        Ok(p) if p.trim().is_empty() => WsSetInput::Rejected(
            "切换工作区失败：路径为空（恢复 serve 默认根请用 /workspace off）".to_string(),
        ),
        Ok(p) => {
            // 回显展开后的绝对路径：serve 记的就是它，用户也能立刻看出 `~` 落到了哪。
            // 必须点明「本机」：远端部署时这个前缀是**客户端**猜的，不一定是 serve 的家目录。
            let shown = if p == raw.trim() {
                format!("正在切换到工作区：{p}")
            } else {
                format!("正在切换到工作区：{p}（按本机 HOME 展开 {}）", raw.trim())
            };
            WsSetInput::Submit { shown, payload: p }
        }
        Err(e) => WsSetInput::Rejected(format!("切换工作区失败：{e}")),
    }
}

impl LaneApp<'_> {
    /// `/workspace`（别名 `/cd`）：空参查当前根，带参按路径切换。
    ///
    /// 与项目池的差别只在**入口怎么选**：项目池走 `…/projects`，只能挑 serve 池内已有
    /// 项目；这里把路径 POST 给 `/workspace`，客户端不做任何白名单校验（本 crate 里
    /// 没有任何 allowed-roots 概念），所以池外路径**能不能**落地由 serve 侧策略决定——
    /// 拒绝会以 `ok:false` + `error` 回来，照原样打给用户。
    ///
    /// 端内只做两件能确定判断的事（见 [`crate::workspace_path`]）：把 `~` / `~/…` 展开成
    /// 绝对路径；`~user` 或取不到家目录时就地拦下、**不发请求** —— 否则 serve 收到的
    /// 只是一个字面量 `~`，它报的错与用户的真实问题无关。
    ///
    /// 回合进行中直接拒绝（同 `switch_to_conv`）：工具正跑着时换根，「这一轮用哪个根」
    /// 没有确定答案，交给 serve 去猜不如客户端先说清楚。
    pub(super) fn workspace_command(&mut self, arg: Option<String>) {
        self.workspace_command_with(arg, workspace_path::resolve);
    }

    /// [`Self::workspace_command`] 的可测内核：`resolve` 由参数注入。
    ///
    /// 分开的理由只有一个：`ws_set_input` 的返回值能证明「算出来了什么」，但「被拦下时
    /// 一个请求都没发」只有 `job_tx` 能证明，而生产路径用的是读环境变量的
    /// [`workspace_path::resolve`]，测试无从注入。
    fn workspace_command_with(
        &mut self,
        arg: Option<String>,
        resolve: impl FnOnce(&str) -> Result<String, String>,
    ) {
        if self.st.running() {
            self.st
                .push_line(LineKind::System, "回合进行中：结束后再切换工作区");
            return;
        }
        let Some(path) = arg else {
            if self.job_tx.send(WorkerJob::WorkspaceQuery).is_err() {
                self.st
                    .push_line(LineKind::System, "查询工作区失败：worker 已退出");
            }
            return;
        };
        match ws_set_input(&path, resolve) {
            WsSetInput::Rejected(line) => self.st.push_line(LineKind::System, &line),
            WsSetInput::Submit { shown, payload } => {
                self.st.push_line(LineKind::System, &shown);
                // 先回收再切：索引端点只认 `workspaces/current`，切完再发就打到新桶了。
                // worker 串行处理 job，先入队即先执行。
                self.reclaim_blank_on_workspace_switch();
                if self.job_tx.send(WorkerJob::WorkspaceSet(payload)).is_err() {
                    self.st
                        .push_line(LineKind::System, "切换工作区失败：worker 已退出");
                }
            }
        }
    }

    /// `GET /workspace` 结果：只报当前根（右栏标题与目录树由随后的根列表刷新负责）。
    pub(super) fn on_workspace_query(&mut self, result: Result<String, String>) {
        let line = workspace_query_line(&result);
        self.st.push_line(LineKind::System, &line);
    }

    /// `/changelog`：本会话改过哪些文件（`GET /workspace/changelog`，只读）。
    ///
    /// 带当前会话：serve 按 `conversation_id` 过滤成「这个会话的改动」；没有会话就是整个工作区。
    pub(super) fn changelog_command(&mut self) {
        let conversation_id = self.st.conversation_id.clone();
        let job = WorkerJob::WorkspaceChangelog { conversation_id };
        if self.job_tx.send(job).is_err() {
            self.st
                .push_line(LineKind::System, "读取变更集失败：worker 已退出");
        }
    }

    /// `/changelog` 的回包：已渲染好的行逐条写进 transcript；失败印 serve 的原文。
    pub(super) fn on_workspace_changelog(&mut self, result: Result<Vec<String>, String>) {
        match result {
            Ok(lines) => {
                for line in lines {
                    self.st.push_line(LineKind::System, &line);
                }
            }
            Err(e) => self
                .st
                .push_line(LineKind::System, &format!("读取变更集失败：{e}")),
        }
    }

    /// `/mv <from> <to>`：把工作区内的文件重命名 / 移动（`POST /workspace/file/move`）。
    ///
    /// 参数只有两段、不认带空格的路径：多半会敲成两段以上，那时给用法提示比猜哪段是路径好。
    /// 请求带当前会话的 `conversation_id` —— 与 Web 右键重命名同口径，改动记进本会话变更集。
    pub(super) fn mv_command(&mut self, arg: Option<String>) {
        let Some((from, to)) = parse_mv_args(arg.as_deref()) else {
            self.st.push_line(
                LineKind::System,
                "用法：/mv <from> <to>（工作区内的相对路径，不支持带空格的路径；目标已存在时不覆盖）",
            );
            return;
        };
        // 源 = 目标：一个字节都不会变，别白发请求（serve 那边是「文件已存在」那条路，
        // 报出来的话还会让人以为是被别的文件挡住了）。
        if from == to {
            self.st.push_line(
                LineKind::System,
                &format!("源与目标相同：{from}（什么都没做）"),
            );
            return;
        }
        let conversation_id = self.st.conversation_id.clone();
        let job = WorkerJob::WorkspaceMv {
            from,
            to,
            conversation_id,
        };
        if self.job_tx.send(job).is_err() {
            self.st
                .push_line(LineKind::System, "重命名失败：worker 已退出");
        }
    }

    /// `/mv` 的回包：成了一句「已重命名」，没成把 serve 的原文写出来。
    ///
    /// 409（目标已存在）走的就是这一支：TUI 不做二次确认，把 serve 的话原样摆给用户 ——
    /// 「不自作主张覆盖」比「静默覆盖 + 一句已重命名」安全。
    pub(super) fn on_workspace_mv(&mut self, result: Result<String, String>) {
        let line = match result {
            Ok(ok) => ok,
            Err(e) => format!("重命名失败：{e}"),
        };
        self.st.push_line(LineKind::System, &line);
    }

    /// `POST /workspace` 结果：成功后与项目池切换走同一收尾。
    pub(super) fn on_workspace_set(
        &mut self,
        result: Result<WorkspaceSwitch, WorkspaceSwitchError>,
    ) {
        match workspace_set_outcome(result) {
            // 只有服务端确认成功才重置树：失败时真实根未知（可能已生效也可能没），
            // 此时重置会让界面显示一个既非旧根、也未经确认的树。
            WsSetOutcome::Switched(line) => {
                self.st.push_line(LineKind::System, &line);
                self.reset_workspace_after_switch();
            }
            // 例外：复位已确认、新路径没落地。原绑定已经丢了，旧树必然过期，
            // 与成功一样要重拉（保留旧树 = 右栏画着上一个项目，而 serve 已回到默认根）。
            WsSetOutcome::FailedAfterReset(line) => {
                self.st.push_line(LineKind::System, &line);
                self.reset_workspace_after_switch();
            }
            WsSetOutcome::Failed(line) => self.st.push_line(LineKind::System, &line),
        }
    }

    /// 项目池切换结果：成功打印路径、关闭选择视图并刷新根列表；失败留在视图提示。
    pub(super) fn on_ws_project_switch(&mut self, result: Result<String, String>) {
        if let Ok(path) = &result {
            self.st
                .push_line(LineKind::System, &format!("已切换到工作区：{path}"));
        }
        self.st.ws_pick_switch_result(result);
        if self.st.ws_pick.is_none() {
            self.reset_workspace_after_switch();
        }
    }

    /// 切到新工作区后：重置树与展开态（不能保留上一个项目的目录结构）并重拉根列表；
    /// 右栏标题的工作区名（`workspace_path`）随根列表回来时更新（见 `ws_root_replace`）。
    ///
    /// 左栏会话列表同样是**按工作区分桶**的（`…/workspaces/current/sessions`），也要重拉：
    /// 否则右栏标题与目录树已换到新项目，左栏还列着上一个项目的会话，而且要等到下一轮结束
    /// （`on_turn_done` 的例行刷新）才会更新。当前 `conversation_id` 保持不动（serve 契约：
    /// 切换工作区不打断正在进行的对话），只是列表换成新桶。
    ///
    /// 旧桶的会话索引记账（`/conv new` 行 id、待绑定 cid / 标题、待选中行）也必须丢弃：
    /// 那些行 id 只存在于上一个桶，留着会让新桶首轮结束时的 `BindServer` 落到
    /// 「会话行已不存在」并让新会话登记不上。
    fn reset_workspace_after_switch(&mut self) {
        // 空白行的回收**不在这里**：会话索引端点只认 `workspaces/current`，等服务端确认
        // 切换之后再发 `RemoveBlank`，请求就落到新桶上（行 id 在旧桶，删不掉）。回收因此
        // 由两条切换入口在**发切换请求之前**发起，见 `reclaim_blank_on_workspace_switch`。
        // 这里只剩记账清理。
        self.index.local_new_session = None;
        self.index.pending_select_session = None;
        self.index.pending_bind_conversation = None;
        self.index.pending_session_title = None;
        // 新建写入还在途（行 id 未知）：回包属于旧桶，不能在新桶里记账。
        if self.index.new_session_pending {
            self.index.pending_new_blank_left_bucket = true;
        }
        self.index.new_session_pending = false;
        // skill 目录是按工作区（`.crabmate/skills`）解析的：换根后旧候选不该继续出现在菜单里。
        self.st.clear_skills();
        // 旧根的树、展开态、子目录缓存与在途请求一起作废（`ws_generation` 自增，晚到的
        // 旧结果会被丢弃）。少了这一步，新根回来之前右栏画的是**上一个项目**的目录，
        // 而那段窗口里点开的也都是旧根的文件 —— 读起来就是「切换没生效」。
        self.st.ws_reset_after_switch();
        self.st.ws_begin_root_fetch();
        self.refresh_workspace(false);
        self.refresh_sessions();
    }

    pub(super) fn fetch_ws_projects(&mut self) {
        if self.job_tx.send(WorkerJob::WsProjects).is_err() {
            self.st
                .push_line(LineKind::System, "拉取项目池失败：worker 已退出");
        }
    }

    pub(super) fn switch_ws_project(&mut self, name: String) {
        // 与 `/workspace <路径>` 同一条守卫：回合中换根，飞行中的工具没有确定的根可依。
        // 调用方已把选择视图置 busy；这里借结果回调就地解锁并显示原因，否则 Enter 会
        // 被 busy 永久挡住且用户看不到任何反馈。
        if self.st.running() {
            self.st
                .ws_pick_switch_result(Err("回合进行中：结束后再切换工作区".to_string()));
            return;
        }
        // 同 `/workspace`：回收要在切根之前发，否则落到新桶上删不掉。
        self.reclaim_blank_on_workspace_switch();
        if self.job_tx.send(WorkerJob::WsSwitchProject(name)).is_err() {
            self.st
                .push_line(LineKind::System, "切换项目失败：worker 已退出");
        }
    }
}

#[cfg(test)]
#[path = "workspace_cmd_tests.rs"]
mod tests;
