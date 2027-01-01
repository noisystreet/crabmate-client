//! 权限等级切换：`/perm` 与状态行点击共用的**写入路径**（对齐 Desktop 底栏 chip）。
//!
//! Desktop 的 chip 点一下就 `POST /conversation/state` 落盘；TUI 早先只写本地 override，
//! 退出进程就没了。两条入口（命令 / 状态行）收敛到同一处，避免「命令落盘、菜单不落盘」
//! 这种同功能不同语义 —— 那比没做更坏，用户会以为已经落盘。
//!
//! 与 Desktop 一致的几条：
//! - 选项集来自服务端 `available`（[`super::serve_defaults::ServeDefaults::available_levels`]），
//!   不用本仓五档词表兜底；
//! - 只发 `permission_level` 一列：服务端是部分更新，顺带回传 `session_mode` / `agent_role`
//!   会把过期值写回去；
//! - 没有已持久化 `conversation_id` 时**不落盘**，只提示「随下一条消息生效」
//!   （服务端不做 upsert，Desktop 同样在这里止步）；
//! - 允许意图高于生效：客户端**不**把意图改写成被钳制的低值，否则下一条 `/chat` 会把
//!   低档写回会话。
//!
//! 故意**没有**做的：清除（`/perm off`）只清本地 override，不去动服务端持久值。Desktop
//! 的 chip 也没有「清除」这一档 —— 那等于要求服务端支持删除意图列，属于契约变更。

use crabmate_client_api::conversation_state::ConversationStateOutcome;
use crabmate_client_api::permission::perm_display_with;
use crabmate_client_api::{LevelWritePlan, confirms_intent, plan_level_write};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

use super::LaneApp;
use super::serve_defaults::{ServeDefaults, keep_known_view};
use super::worker::WorkerJob;
use crate::tui_mode::controls::clear_word;
use crate::tui_mode::state::LineKind;

impl LaneApp<'_> {
    /// 状态行 `perm` 段显示什么（已合成的文本；`None` = 意图与生效都拿不到）。
    ///
    /// 判定在共享层 [`perm_display_with`]（与 Desktop chip 同一份）。`bound` = 有没有已持久化
    /// `conversation_id` —— 这件事**必须**参与判断，因为同一句 `GET /permission` 在两种状态下
    /// 回答的是两个问题：有会话是「这个会话此刻是哪一档」，没有会话是「配置默认档 + 无会话
    /// 意图」。把后者摆到 `意图→生效` 的右侧，就把「这条意图随下一条消息生效」读成了「服务端
    /// 把我钳制到了某档」。
    ///
    /// 单独一个方法而不是在 `status_info` 里就地算：`status_info` 已贴着 `mod.rs` 的 920 行
    /// 门禁，把「有没有已绑定会话 / 意图是否在途」这条判断留在本模块也更好找。
    pub(super) fn perm_status_text(&self) -> Option<String> {
        perm_display_with(
            self.st.conversation_id.is_some(),
            self.overrides.permission_level.as_deref(),
            self.st
                .serve_defaults
                .as_ref()
                .and_then(|d| d.effective_level()),
            self.st.permission_pending,
        )
        .map(|d| d.plain())
    }

    /// `/perm [<level>]`：查询 / 设置 / 清除。
    ///
    /// 设置走 [`Self::apply_permission_level`]，与状态行点击是同一条路径。
    pub(super) fn submit_permission_slash(&mut self, arg: Option<String>) {
        match arg {
            Some(v) if clear_word(&v) => {
                self.overrides.permission_level = None;
                self.st
                    .push_line(LineKind::System, "permission level intent cleared");
            }
            Some(v) => self.apply_permission_level(&v),
            None => {
                let echo = match self.overrides.permission_level.as_deref() {
                    Some(p) if !p.trim().is_empty() => format!("permission level intent: {p}"),
                    _ => concat!(
                        "permission level: (no intent — using the conversation's persisted level; ",
                        "/perm <level> sets one, or click the status bar's perm segment)"
                    )
                    .to_string(),
                };
                self.st.push_line(LineKind::System, &echo);
            }
        }
    }

    /// 设一档：先写本地 override（下一条消息立刻带上），有已持久化会话再落盘。
    ///
    /// 两处都写的原因：override 让**当前这一轮**生效（不必等落盘回包），落盘让下次进同一
    /// 会话仍是这一档。顺序也与 Desktop `apply_level` 一致（先写信号，再 POST）。
    pub(super) fn apply_permission_level(&mut self, level: &str) {
        let level = level.trim();
        if level.is_empty() {
            self.st
                .push_line(LineKind::System, "permission level: (empty, ignored)");
            return;
        }
        // 守卫顺序在共享层（[`plan_level_write`]）：**先看回合**（回合中拒绝，且连意图都不写），
        // 再看有没有已持久化会话 —— 与 Desktop 底栏 chip / 设置页权限块同一份判定。
        //
        // 不做「先改意图、等回合结束再落盘」：那正是中间态的来源 —— 意图立刻变、生效投影
        // 要等写回包（而 worker 串行，写权限排在回合后面），状态行于是挂着
        // `意图→生效`，读起来像「服务端把我钳制了」，实际只是还没发出去。
        let plan = plan_level_write(self.st.running(), self.st.conversation_id.is_some());
        if plan == LevelWritePlan::RefusedTurnRunning {
            self.st.push_line(
                LineKind::System,
                concat!(
                    "permission level: a turn is running — switch after it finishes ",
                    "(this turn keeps the level it started with)"
                ),
            );
            return;
        }
        self.overrides.permission_level = Some(level.to_string());
        // 不校验词表：可选集由服务端 `available` 决定，本地写死会在服务端新增档位时误拒；
        // 未知值由服务端按无效请求拒绝，报错比本地拦截更准确（`/perm` 原本就是这个口径）。
        self.st.push_line(
            LineKind::System,
            &format!("permission level intent: {level}"),
        );
        if plan == LevelWritePlan::IntentOnly {
            // 没有已持久化会话：服务端不做 upsert，意图随下一条消息生效。
            self.st.push_line(
                LineKind::System,
                "permission level: no persisted conversation yet — the intent applies with the next message",
            );
            return;
        }
        let Some(cid) = self.st.conversation_id.clone() else {
            return; // `PersistNow` 已保证有已持久化会话
        };
        self.st.permission_pending = true;
        self.st.permission_generation = self.st.permission_generation.wrapping_add(1);
        let generation = self.st.permission_generation;
        let _ = self.job_tx.send(WorkerJob::WritePermission {
            conversation_id: cid,
            level: level.to_string(),
            generation,
        });
    }

    /// 落盘回包：成功就用响应自带的投影刷新生效档，其余如实提示（不静默吞掉）。
    pub(super) fn on_permission_written(
        &mut self,
        level: &str,
        outcome: Result<ConversationStateOutcome, String>,
        generation: u64,
    ) {
        // 连选两档：只认最后一次（慢回包不能把界面刷回旧档）。
        if generation != self.st.permission_generation {
            return;
        }
        // 「这份回包算不算确认」在共享层（[`confirms_intent`]）：只有 `Ok` 算 —— 那时用回包
        // 自带的写后投影刷新生效档并清掉 `pending`。其余（会话不在 / 老 serve / 写失败 /
        // 传输错误）都**不算**：那份「生效档」已不代表此刻生效，折掉它 —— 否则状态行会一直
        // 挂着 `意图→旧档`，读起来像「服务端把我钳制了」；`pending` **不**清：这条意图确实
        // 还没被确认，状态行继续显示 `~<意图>`。
        let confirmed = outcome.as_ref().is_ok_and(confirms_intent);
        if confirmed {
            self.st.permission_pending = false;
        } else if let Some(d) = self.st.serve_defaults.as_mut() {
            d.permission_view = None;
        }
        match outcome {
            Ok(ConversationStateOutcome::Ok(view)) => {
                // 用写后的投影，不再打 `/permission`（Desktop chip 同口径）。
                if let Some(defaults) = self.st.serve_defaults.as_mut() {
                    defaults.permission_view = Some(view.permission);
                }
                self.st.push_line(
                    LineKind::System,
                    &format!("permission level saved: {level}"),
                );
            }
            Ok(ConversationStateOutcome::NotFound) => {
                // 会话不存在 / 已被 TTL 淘汰：**不**重试（重试永远同一个结果），
                // 意图仍随下一条消息发送，那时服务端会建新会话。
                self.st.push_line(
                    LineKind::System,
                    "permission level: conversation not found on serve — the intent applies with the next message",
                );
            }
            Ok(ConversationStateOutcome::Unsupported) => {
                // 老 serve 没有这条路由：与 `/permission` 的裸 404 是同一件事（能力缺失）。
                self.st.push_line(
                    LineKind::System,
                    "permission level: this serve has no /conversation/state — the intent applies with the next message",
                );
            }
            Ok(ConversationStateOutcome::Failed { status, code }) => {
                let detail = code.unwrap_or_else(|| format!("HTTP {status}"));
                self.st.push_line(
                    LineKind::System,
                    &format!("permission level write failed: {detail}"),
                );
            }
            Err(e) => {
                self.st.push_line(
                    LineKind::System,
                    &format!("permission level write failed: {e}"),
                );
            }
        }
    }
}

// 读失败后的恢复路径（另置文件：本文件贴着 `fn-nloc-ratchet` 的 920 行上限）。
#[cfg(test)]
#[path = "permission_intent_read_tests.rs"]
mod read_failure_tests;

#[cfg(test)]
#[path = "permission_pending_tests.rs"]
mod pending_tests;

/// 状态行 `perm` 段点开的档位菜单（模态：开着时键盘只在菜单内消费）。
///
/// 选项集来自服务端 `available`，不在本地补全 —— 菜单若要「列五档」，用户会去点一个
/// 服务端本就拒绝的档（角色上限 / 会话模式钳制），报错比不显示更困惑。
#[derive(Debug)]
pub(super) struct PermissionMenu {
    /// 自低到高（服务端顺序）。
    pub(super) options: Vec<String>,
    /// 光标（0-based）。打开时落在当前生效档上；当前档不在 `available` 里（被钳到更低
    /// 一档之外的情形）就落第一项。
    pub(super) selected: usize,
    /// `perm` 段在屏幕上的矩形（打开那一刻的）。
    ///
    /// 菜单贴着它向上展开，**不居中** —— 与 Desktop 底栏 chip 把菜单锚在 chip 上是同一个
    /// 位置关系，用户的视线不用从状态行挪到屏幕中央再挪回来。存下来而不是每帧重算：
    /// 状态栏排版要 `StatusInfo`，而渲染与命中都在这一层之上；打开后状态行内容变化（比如
    /// 一次 `/status` 刷新）也不该让已开的菜单跳位置。
    pub(super) anchor: Rect,
}

impl PermissionMenu {
    /// 当前光标指向的档。
    #[must_use]
    pub(super) fn current(&self) -> Option<&str> {
        self.options.get(self.selected).map(String::as_str)
    }

    /// 移动光标（`delta` 为 ±1）；到头不环绕 —— 五项的一来一回比绕圈更好预期。
    pub(super) fn move_by(&mut self, up: bool) {
        if up {
            self.selected = self.selected.saturating_sub(1);
        } else if self.selected + 1 < self.options.len() {
            self.selected += 1;
        }
    }
}

impl LaneApp<'_> {
    /// 丢掉按旧会话算出来的权限投影，并按当前会话重拉。
    ///
    /// 切会话 / 新建会话时用：投影里的生效档与 `available` 都属于**上一个**会话。留着它的
    /// 直接后果是菜单光标落在上一会话那档上（菜单按 `effective_level` 定初始项），回车一下
    /// 就把「为 A 选的档」写进了 B；状态行也会显示一个与 B 无关的档位。
    ///
    /// 先清再拉，而不是等新投影回来才换：清掉之后该段暂时不显示（说「不知道」，比说错一个
    /// 档位好），回包一到就恢复。
    pub(super) fn forget_permission_view(&mut self) {
        // 代数一起推进：切走前发出的 `POST /conversation/state` 回包可能还没回来，它带的是
        // **上一个**会话的写后投影；不推进就会被 `on_permission_written` 的代数校验放行，
        // 把刚清掉的 view 用旧会话的值填回来（菜单光标、状态行都会跟着错）。
        self.st.permission_generation = self.st.permission_generation.wrapping_add(1);
        // 已开的菜单同理：选项集是上一个会话的 `available`，留着让 Enter 一下就把那档写进新
        // 会话。（正常路径切不了会话 —— 模态菜单会吞掉按键 —— 但鼠标点左栏同样不该留下它。）
        self.st.permission_menu = None;
        self.st.permission_pending = false;
        if let Some(defaults) = self.st.serve_defaults.as_mut() {
            defaults.permission_view = None;
        }
        self.refresh_status();
    }

    /// 回合结束拿到 `conversation_id` 时收下它；**换了（或首次绑上）就重拉一次权限投影**。
    ///
    /// 为什么必须重拉：没有会话时 `/permission` 是裸请求，回的是「配置默认档 + 无会话意图」；
    /// 有了 id 才是「这个会话此刻哪一档」（会话意图 + min 链）。不重拉，状态行会一直拿裸投影
    /// 的默认档当这个会话的生效档 —— 共享层 `perm_display_with` 的 `bound` 正是靠「有没有
    /// id」区分这两件事的。
    /// 普通回合 id 不变，因此不额外打这两个请求。
    pub(super) fn adopt_turn_conversation(&mut self, conversation_id: &str) {
        let changed = self.st.conversation_id.as_deref() != Some(conversation_id);
        self.st.conversation_id = Some(conversation_id.to_string());
        // **投影缺失也重拉**：`/permission` 的一次失败（404 / 超时 / 空 level）会把投影归成
        // `None`，而原先只在 id 变化时才发刷新 —— 同一个会话就再也补不回来，安全读数永久
        // 缺席（首轮 Ctrl+C 后 `perm` 行消失即此）。代价：对没有该路由的老 serve，每回合结束
        // 多打一对 `/status` + `/permission`；换来的是路由一旦可用就自动补上。
        if changed || self.permission_view_unknown() {
            self.refresh_status();
        }
    }

    /// 状态行要的那份权限投影现在还没有（还没拉到 / 上次读失败 / 这个 serve 没有该路由）。
    fn permission_view_unknown(&self) -> bool {
        self.st
            .serve_defaults
            .as_ref()
            .is_none_or(|d| d.permission_view.is_none())
    }

    /// `UiEvent::Status` 落地：只在**仍是同一个会话**时接受。
    ///
    /// 这次请求带着发起时的 `conversation_id` 走（`WorkerJob::RefreshStatus`），而 `/permission`
    /// 的生效档与 `available` 都是按会话算的；回包到达时用户可能已经切走或 `/conv new`，
    /// 收下就等于把上一个会话的档位写进当前状态行。丢弃而不是先收再清：切换 / 新建路径
    /// 已经带新 id 重发过刷新（见 [`Self::forget_permission_view`]）。
    pub(super) fn on_serve_status(
        &mut self,
        conversation_id: Option<String>,
        result: Result<ServeDefaults, String>,
    ) {
        if conversation_id.as_deref() != self.st.conversation_id.as_deref() {
            return;
        }
        match result {
            // **这次没读到就保住上一次读到的**：`/permission` 的 404 / 失败 / 空 level 都被
            // `worker_jobs::fetch_permission_view` 归成 `None`，而这里赋值是整体替换 —— 不保旧值，
            // 一次瞬时失败就会把屏幕上唯一的安全读数抹掉（首轮 Ctrl+C 拿到 cid 后的那次按会话
            // 刷新正是如此），且 `refresh_status` 平时不再发，抹掉就回不来了。
            //
            // 跨会话失效**不走这里**：切会话 / `/conv new` 走 `forget_permission_view`，它显式
            // 把 view 置 `None` 再重拉，那时没有旧值可保。
            Ok(defaults) => {
                // 拿到**同会话的权威读数**就等于意图已被确认（无论它等于意图，还是被
                // ceiling / role 钳制到某一档 —— 那时该显示 `意图→生效`，箭头才有意义）。
                // 不清的话，一次写失败留下的 pending 会让状态行永远停在 `~intent`。
                // 读失败（`permission_view` 为 `None`，下面会保住旧值）不算确认，不清。
                if defaults.permission_view.is_some() {
                    self.st.permission_pending = false;
                }
                let kept = keep_known_view(self.st.serve_defaults.as_ref(), defaults);
                self.st.serve_defaults = Some(kept);
            }
            Err(e) => self
                .st
                .push_line(LineKind::System, &format!("拉取 serve 状态失败：{e}")),
        }
    }

    /// 打开档位菜单，锚在 `anchor`（状态行 `perm` 段的矩形）。
    ///
    /// 没有投影就不开：`available` 是服务端算的，本地拿五档词表顶替会列出「不让选的档」。
    /// 这条提示同时也是「为什么点了没反应」的答案。
    ///
    /// 回合进行中同样不开（与 [`Self::apply_permission_level`] 同一条守卫）：开一个选不动的
    /// 菜单比直接说原因更困惑，而菜单本身就是**写入**入口，没有只看不写的用法。
    pub(super) fn open_permission_menu(&mut self, anchor: Rect) {
        if self.st.running() {
            self.st.push_line(
                LineKind::System,
                concat!(
                    "permission level: a turn is running — switch after it finishes ",
                    "(this turn keeps the level it started with)"
                ),
            );
            return;
        }
        let Some(defaults) = self.st.serve_defaults.as_ref() else {
            self.st.push_line(
                LineKind::System,
                "permission level: serve status not loaded yet — try again in a moment",
            );
            return;
        };
        let options = defaults.available_levels().to_vec();
        if options.is_empty() {
            self.st.push_line(
                LineKind::System,
                "permission level: this serve reports no available levels (needs GET /permission)",
            );
            return;
        }
        let selected = defaults
            .effective_level()
            .and_then(|current| options.iter().position(|o| o == current))
            .unwrap_or(0);
        self.st.permission_menu = Some(PermissionMenu {
            options,
            selected,
            anchor,
        });
    }

    /// 菜单键：↑/↓ 移动、Enter 确认、Esc 取消。
    ///
    /// 返回 `false` 表示菜单没开（调用方继续后面的分发）。开着时**其它键一律吞掉**：
    /// 模态浮层期间让字符落进输入框，等于「看着菜单在打命令」。
    pub(super) fn on_permission_menu_key(&mut self, key: &KeyEvent) -> bool {
        let Some(menu) = self.st.permission_menu.as_mut() else {
            return false;
        };
        match key.code {
            KeyCode::Up => menu.move_by(true),
            KeyCode::Down => menu.move_by(false),
            KeyCode::Enter => {
                let level = menu.current().map(str::to_string);
                self.st.permission_menu = None;
                if let Some(level) = level {
                    self.apply_permission_level(&level);
                }
            }
            KeyCode::Esc => self.st.permission_menu = None,
            _ => {}
        }
        true
    }

    /// 菜单打开时的点击：点在某一项上就确认，点菜单外关闭（与 Desktop 点遮罩关闭同义）。
    ///
    /// 返回 `true` 表示这次点击已被菜单消费 —— 否则同一次点击会继续落到下面的
    /// 「点侧栏 / 点聊天列」分支，表现为点一下菜单却切换了会话。
    pub(super) fn on_permission_menu_click(&mut self, column: u16, row: u16) -> bool {
        let Some(menu) = self.st.permission_menu.as_ref() else {
            return false;
        };
        let (width, height) = self.last_size;
        let rect = super::render::overlay::permission_menu_rect(
            Rect::new(0, 0, width, height),
            menu.anchor,
            menu.options.len(),
            menu.options
                .iter()
                .map(|o| o.chars().count())
                .max()
                .unwrap_or(0),
        );
        if !super::layout::contains(rect, column, row) {
            self.st.permission_menu = None;
            return true;
        }
        // 首行是边框：`row - rect.y - 1` 即选项下标。
        let idx = usize::from(row.saturating_sub(rect.y).saturating_sub(1));
        let level = self
            .st
            .permission_menu
            .as_ref()
            .and_then(|m| m.options.get(idx).cloned());
        let Some(level) = level else {
            // 框内但不在任何选项行上（标题行 / 下边框）：吞掉这次点击，菜单留着。
            // 按「点框外」关掉是不对的 —— 用户点的明明是框内，看到的是「点了却什么都没发生」，
            // 比菜单保持打开更难理解。
            return true;
        };
        self.st.permission_menu = None;
        self.apply_permission_level(&level);
        true
    }
}

#[cfg(test)]
mod menu_tests {
    use super::PermissionMenu;
    use ratatui::layout::Rect;

    /// 锚点随便给一个：这些用例只测光标，不测位置。
    fn anchor() -> Rect {
        Rect::new(0, 0, 4, 1)
    }

    fn menu() -> PermissionMenu {
        PermissionMenu {
            options: vec!["chat".into(), "read".into()],
            selected: 0,
            anchor: anchor(),
        }
    }

    #[test]
    fn cursor_stops_at_both_ends() {
        let mut m = menu();
        m.move_by(true);
        assert_eq!(m.selected, 0, "顶部不环绕");
        m.move_by(false);
        m.move_by(false);
        assert_eq!(m.selected, 1, "底部不越界");
        assert_eq!(m.current(), Some("read"));
    }

    #[test]
    fn empty_menu_has_no_current() {
        // `open_permission_menu` 会拒绝空选项集，这里只保证取值不 panic。
        let m = PermissionMenu {
            options: Vec::new(),
            selected: 0,
            anchor: anchor(),
        };
        assert_eq!(m.current(), None);
    }
}

#[cfg(test)]
mod session_guard_tests {
    use std::sync::mpsc;

    use super::super::LaneApp;
    use super::super::serve_defaults::ServeDefaults;
    use super::super::test_support::{test_app, test_client, test_prefs};
    use super::super::worker::WorkerJob;
    use super::PermissionMenu;

    /// 造一份只带权限投影的 `ServeDefaults`（同 `mouse.rs` 的测试辅助：走 JSON 反序列化，
    /// 不把契约里的枚举/六轴变体名在本仓再抄一遍）。
    fn defaults_with_permission(level: &str) -> ServeDefaults {
        let json = format!(
            r#"{{"level":"{level}","level_source":"persisted","ceiling":"unrestricted",
                 "ceiling_source":"derived_loopback",
                 "available":["chat","read","workspace","approved","unrestricted"],
                 "clamped_by":[],
                 "caps":{{"tool_visibility":"full","external_tools":"allowed",
                          "path_scope":"any","command_scope":"any","net_scope":"any",
                          "approval":"audit_only"}}}}"#
        );
        ServeDefaults {
            permission_view: Some(serde_json::from_str(&json).expect("permission view")),
            ..Default::default()
        }
    }

    fn app<'a>(
        client: &'a super::super::super::serve::ServeClient,
        prefs: &'a mut crate::SessionPrefs,
        job_tx: mpsc::Sender<WorkerJob>,
    ) -> LaneApp<'a> {
        let (ui_tx, ui_rx) = mpsc::channel();
        test_app(client, prefs, ui_rx, ui_tx, job_tx)
    }

    /// 切会话后，上一个会话的写权限回包才到：代数已推进 → 不落盘、不提示、不覆盖新投影。
    #[test]
    fn switching_sessions_drops_an_in_flight_permission_write() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (job_tx, _job_rx) = mpsc::channel();
        let mut app = app(&client, &mut prefs, job_tx);

        app.st.conversation_id = Some("A".to_string());
        app.st.serve_defaults = Some(defaults_with_permission("approved"));
        app.apply_permission_level("unrestricted");
        let stale = app.st.permission_generation;

        // 切会话 / `/conv new` 走的就是这一句（见 `switch_to_conv` / `reset_for_new_chat`）。
        app.forget_permission_view();
        assert_ne!(
            app.st.permission_generation, stale,
            "切换必须推进代数，否则旧回包会被当成合法的"
        );

        let lines = app.st.lines.len();
        app.on_permission_written("unrestricted", Err("boom".into()), stale);
        assert_eq!(
            app.st.lines.len(),
            lines,
            "过期回包不该写提示（它属于上一个会话）"
        );
        assert!(
            app.st
                .serve_defaults
                .as_ref()
                .expect("defaults")
                .permission_view
                .is_none(),
            "切换清掉的投影不能被旧会话的回包填回来"
        );
    }

    /// 回合进行中：换档被拒，且**不动**本地 override —— 对齐 `/workspace <路径>` 换根的
    /// 同一条守卫（飞行中的工具不该在一轮内看到两个档位）。
    ///
    /// 回归用例：曾经允许回合中换档。意图立刻写进 override，而落盘请求要排在 worker 队列里
    /// （回合独占 worker，见 `worker::spawn_worker_inner`），于是状态行整个回合都挂着
    /// `unrestricted→approved` —— 读起来像「服务端把我钳制到了 approved」，实际只是请求
    /// 还没出站。
    #[test]
    fn a_running_turn_rejects_a_level_switch() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (job_tx, job_rx) = mpsc::channel();
        let mut app = app(&client, &mut prefs, job_tx);

        app.st.conversation_id = Some("A".to_string());
        app.st.serve_defaults = Some(defaults_with_permission("approved"));
        app.st.begin_turn();

        let before = app.st.lines.len();
        app.apply_permission_level("unrestricted");

        assert!(
            app.overrides.permission_level.is_none(),
            "回合中不得改意图：它会随下一轮 /chat 一起发出去"
        );
        assert!(job_rx.try_recv().is_err(), "回合中不得发写权限请求");
        assert_eq!(app.st.lines.len(), before + 1, "被拒必须给出原因");
    }

    /// 守卫不能误伤正常路径：没在跑回合时照旧写 override 并发落盘（Desktop chip 同语义）。
    #[test]
    fn an_idle_view_still_applies_a_level_switch() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (job_tx, job_rx) = mpsc::channel();
        let mut app = app(&client, &mut prefs, job_tx);

        app.st.conversation_id = Some("A".to_string());
        app.st.serve_defaults = Some(defaults_with_permission("approved"));

        app.apply_permission_level("unrestricted");

        assert_eq!(
            app.overrides.permission_level.as_deref(),
            Some("unrestricted")
        );
        assert!(
            matches!(
                job_rx.try_recv(),
                Ok(WorkerJob::WritePermission { level, .. }) if level == "unrestricted"
            ),
            "空闲时必须发出落盘请求"
        );
    }

    /// 回合进行中点 `perm` 段：不打开菜单（它是纯写入入口，选不动的菜单只会更困惑），
    /// 直接说明原因。
    #[test]
    fn a_running_turn_does_not_open_the_permission_menu() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (job_tx, _job_rx) = mpsc::channel();
        let mut app = app(&client, &mut prefs, job_tx);

        app.st.serve_defaults = Some(defaults_with_permission("approved"));
        app.st.begin_turn();

        let before = app.st.lines.len();
        app.open_permission_menu(ratatui::layout::Rect::new(0, 0, 4, 1));

        assert!(app.st.permission_menu.is_none(), "回合中不开菜单");
        assert_eq!(app.st.lines.len(), before + 1, "点了要有回音");
    }

    /// 切换时还开着的档位菜单一并关掉：它的选项集属于上一个会话。
    #[test]
    fn switching_sessions_closes_the_menu() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (job_tx, _job_rx) = mpsc::channel();
        let mut app = app(&client, &mut prefs, job_tx);

        app.st.conversation_id = Some("A".to_string());
        app.st.permission_menu = Some(PermissionMenu {
            options: vec!["chat".into(), "read".into()],
            selected: 0,
            anchor: ratatui::layout::Rect::new(0, 0, 4, 1),
        });

        app.forget_permission_view();
        assert!(app.st.permission_menu.is_none(), "换会话后菜单不该留着");
    }

    /// 回包带着**别的**会话的 id：整份投影丢弃（`/permission` 按会话算）。
    #[test]
    fn stale_status_reply_is_dropped() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (job_tx, _job_rx) = mpsc::channel();
        let mut app = app(&client, &mut prefs, job_tx);

        app.st.conversation_id = Some("B".to_string());
        let lines = app.st.lines.len();
        app.on_serve_status(
            Some("A".to_string()),
            Ok(defaults_with_permission("unrestricted")),
        );
        assert!(app.st.serve_defaults.is_none(), "A 的投影不能落到 B 上");

        // 失败提示同样只在「它还是当前会话」时才该出现。
        app.on_serve_status(Some("A".to_string()), Err("boom".into()));
        assert_eq!(app.st.lines.len(), lines, "过期回包连错误都不提示");
    }

    /// 会话对得上（包括「都还没有会话」）：照常落地。
    #[test]
    fn matching_status_reply_lands() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (job_tx, _job_rx) = mpsc::channel();
        let mut app = app(&client, &mut prefs, job_tx);

        // 新会话：请求与当前都没有 cid，裸投影照收（`available` 就靠它，菜单要用）。
        app.on_serve_status(None, Ok(defaults_with_permission("approved")));
        assert!(app.st.serve_defaults.is_some());

        app.st.conversation_id = Some("B".to_string());
        app.on_serve_status(Some("B".to_string()), Ok(defaults_with_permission("read")));
        assert_eq!(
            app.st
                .serve_defaults
                .as_ref()
                .expect("defaults")
                .effective_level(),
            Some("read")
        );
    }

    /// 首次绑上（或换了）会话要带新 id 重拉一次；同一个 id 不重复打请求。
    #[test]
    fn adopting_a_turn_conversation_refreshes_the_projection_once() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (job_tx, job_rx) = mpsc::channel();
        let mut app = app(&client, &mut prefs, job_tx);

        app.adopt_turn_conversation("c1");
        assert_eq!(app.st.conversation_id.as_deref(), Some("c1"));
        match job_rx.try_recv().expect("首次绑定要重拉投影") {
            WorkerJob::RefreshStatus { conversation_id } => {
                assert_eq!(conversation_id.as_deref(), Some("c1"));
            }
            _ => panic!("期望 RefreshStatus"),
        }

        // 投影落地之后，同一个 id 再收尾一次：不再重复打请求。
        // （首次 adopt 之后投影还是空的，那一次 `adopt_turn_conversation` 的重拉条件是
        // 「id 变了 **或** 投影缺失」—— 见 `read_failure_tests`，两者不能混为一谈。）
        app.on_serve_status(Some("c1".to_string()), Ok(defaults_with_permission("read")));
        app.adopt_turn_conversation("c1");
        assert!(
            job_rx.try_recv().is_err(),
            "同一个会话且投影已在 → 不该再打一次"
        );
    }
}

#[cfg(test)]
mod click_tests {
    use std::sync::mpsc;

    use ratatui::layout::Rect;

    use super::super::LaneApp;
    use super::super::test_support::{test_app, test_client, test_prefs};
    use super::PermissionMenu;

    /// 在 80×24 屏幕上开一个锚在右下角、3 个选项的菜单，并把渲染用的矩形交给断言。
    ///
    /// 矩形由 `permission_menu_rect`（绘制与命中**共用**的那一个）算出，测试不另算一份。
    fn with_menu(f: impl FnOnce(&mut LaneApp<'_>, Rect)) {
        let client = test_client();
        let mut prefs = test_prefs();
        let (tx, rx) = mpsc::channel();
        let (job_tx, _job_rx) = mpsc::channel();
        let mut app = test_app(&client, &mut prefs, rx, tx, job_tx);
        app.last_size = (80, 24);
        let anchor = Rect::new(50, 22, 28, 1);
        app.st.permission_menu = Some(PermissionMenu {
            options: vec!["chat".into(), "read".into(), "approved".into()],
            selected: 0,
            anchor,
        });
        let rect = crate::tui_mode::render::overlay::permission_menu_rect(
            Rect::new(0, 0, 80, 24),
            anchor,
            3,
            8,
        );
        f(&mut app, rect);
    }

    /// 点下边框：不确认、也**不**关闭。框内的点击被当成「点外面」关掉，用户看到的是
    /// 「点了却什么都没发生」。
    #[test]
    fn clicking_the_border_keeps_the_menu_open() {
        with_menu(|app, rect| {
            let bottom = rect.y + rect.height - 1;
            assert!(
                app.on_permission_menu_click(rect.x + 1, bottom),
                "框内点击要被菜单消费"
            );
            assert!(app.st.permission_menu.is_some(), "菜单应保持打开");
            assert!(
                app.overrides.permission_level.is_none(),
                "边框不是选项，不该写入任何档位"
            );
        });
    }

    /// 点第一项：确认并关闭。
    #[test]
    fn clicking_an_item_confirms_it() {
        with_menu(|app, rect| {
            assert!(app.on_permission_menu_click(rect.x + 1, rect.y + 1));
            assert!(app.st.permission_menu.is_none(), "确认后关闭");
            assert_eq!(app.overrides.permission_level.as_deref(), Some("chat"));
        });
    }

    /// 点框外：关闭且不写入。
    #[test]
    fn clicking_outside_closes_without_picking() {
        with_menu(|app, rect| {
            assert!(app.on_permission_menu_click(0, rect.y.saturating_sub(2)));
            assert!(app.st.permission_menu.is_none(), "点框外关闭");
            assert!(app.overrides.permission_level.is_none());
        });
    }
}
