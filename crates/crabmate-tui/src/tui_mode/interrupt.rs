//! 非回合 job 被打断的**平账点**：每个 [`InterruptKey`] 该放掉哪个在途标记。
//!
//! 为什么单独成文件：`mod.rs` 与 `worker.rs` 都贴着 `fn-nloc-ratchet` 的 920 行门禁。
//!
//! 与 [`super::worker_cancel`] 的分工：那边只负责「被打断时**一定**发一条
//! `UiEvent::Interrupted`」，这边只负责「收到之后把等的人放掉」。两环节缺一就会回到
//! 「界面永远说正在加载」那种自锁 —— `ws_root_pending` 一旦泄漏，`r` 键与进入工作区
//! 视图的去重判断会一起被挡住，连重试的入口都没有。
//!
//! 只放标记，**不伪造结果**：成功 / 失败始终由 job 自己的回包写。这里最多让「等待中的
//! 占位」退回「可以重试」，绝不会把一次取消写成一次成功。

use super::LaneApp;
use super::worker::InterruptKey;

impl LaneApp<'_> {
    /// 一条被打断的 job：放掉它对应的在途标记。
    pub(super) fn on_interrupt(&mut self, key: InterruptKey) {
        match key {
            // 根目录列表：清 pending，并在「还没成功加载过」时落一条错误文案 ——
            // 否则侧栏仍停在「（加载中…）」，用户看不出「已经没人在拉了」。
            // 块而非单表达式：`ws_root_failed` 返回「是否需要提示」，这里不需要那个值
            // （错误文案已经落到侧栏），但**不能**让它成为 match 的值（`bool` 与其它分支
            // 的 `()` 不兼容）。
            InterruptKey::WsRoot { generation } => {
                // 代际不符 = 这次取消属于**切根之前**那次请求：它的在途标记早已被
                // `ws_reset_after_switch` 清掉，此刻挂着的是新请求的 —— 顺手清掉就会
                // 「新请求还在跑，界面却说已经没人在拉了」，并且让 `r` 被提前放行。
                if self.st.ws_root_is_current(generation) {
                    self.st.ws_root_failed("请求已中断");
                }
            }
            // 子目录：这里**一次清整批**，不是「一个 key 一个在途项」。worker 串行，
            // `JobCancel` 只打断当前那个；排队中的目录请求仍会执行并在回来时写缓存，
            // 所以整批清是安全的（详见 `ws_abort_dir_fetches`）。
            InterruptKey::WsDir => self.st.ws_abort_dir_fetches(),
            InterruptKey::History => {
                // 清掉在途回放 = 之后到达的那一页会被 `history::on_result` 直接丢弃。
                // 代价是失败路径那条「换回原会话草稿」不执行，用户留在目标会话 —— 中断
                // 只发生在 lane 收尾（detach / quit / cancel），那时这个结果是可接受的。
                // 若将来拿它做「切会话途中取消」，这里要补草稿回滚。
                self.st.history_pending = None;
                self.st.set_older_loading(false);
            }
            InterruptKey::WsProjects => {
                if let Some(pick) = self.st.ws_pick.as_mut() {
                    pick.loading = false;
                }
            }
            InterruptKey::WsSwitchProject => {
                self.st.ws_pick_switch_result(Err("切换已中断".to_string()));
            }
            InterruptKey::Permission => self.st.permission_pending = false,
            InterruptKey::SettingsSave => self.on_settings_save_interrupted(),
            // 其余 job 没有 UI 在途标记（结果只往 transcript 写一行），
            // `System("已中断：…")` 那行就是全部交代。仍然显式列出：新增 job 必须在这里表态。
            InterruptKey::Sessions
            | InterruptKey::ConvBranch
            | InterruptKey::Usage
            | InterruptKey::Export
            | InterruptKey::SessionIndex
            | InterruptKey::Status
            | InterruptKey::WorkspaceQuery
            | InterruptKey::WorkspaceSet
            | InterruptKey::LoadUserSettings
            | InterruptKey::Skills
            | InterruptKey::ConfigReload => {}
        }
    }
}

#[cfg(test)]
#[path = "interrupt_tests.rs"]
mod tests;
