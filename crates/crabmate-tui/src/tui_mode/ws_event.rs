//! 工作区拉取结果的分派：目录列表与文件内容，从 `mod.rs` 拆出。
//!
//! 两者必须过**同一道** `ws_generation` 门控（中途切过工作区 = 这条结果属于旧工作区，丢弃），
//! 写在一处比在两个 match 臂里各写一遍更不容易漏掉一半；`mod.rs` 也贴着 920 行门禁。

use super::LaneApp;
use super::state::{Focus, LineKind};
use super::worker::{UiEvent, WorkerJob};
use crate::serve::WorkspaceDirData;

impl LaneApp<'_> {
    /// 目录 / 文件回包的分派（其它事件不该走到这里）。
    ///
    /// 代数不符时**静默丢弃**：用户已经切到别的工作区了，把 A 的内容写进 B 才是真正的错误，
    /// 而「你切走了所以旧结果丢了」这句话每切一次就刷一遍反而是噪音。
    pub(super) fn on_ws_event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::WorkspaceDir {
                rel,
                generation,
                result,
            } => {
                if generation != self.st.ws_generation {
                    return;
                }
                match result {
                    Ok(data) => self.st.ws_dir_ok(&rel, data),
                    Err(e) => {
                        if self.st.ws_dir_failed(&rel) {
                            self.st.push_line(
                                LineKind::System,
                                &format!("展开 {rel} 失败：{e}（← 可重试）"),
                            );
                        }
                    }
                }
            }
            // 文件内容多一道判据（视图内部还会按 `rel` 再认一次：读取在途时可能已经换了文件）。
            UiEvent::WorkspaceFile {
                rel,
                generation,
                result,
            } if generation == self.st.ws_generation => self.on_workspace_file(&rel, result),
            _ => {}
        }
    }

    /// 拉取根目录列表；`keep` 为 true 时保留已展开目录与光标（用户手动 `r` 刷新）。
    ///
    /// 发起时把当前的 `ws_generation` 一起交给 worker：根结果也可能晚到（切根前发出的
    /// 那次），回来时由 [`Self::on_workspace_root`] 的门控丢掉过期的。
    pub(super) fn refresh_workspace(&mut self, keep: bool) {
        let generation = self.st.ws_generation;
        if self
            .job_tx
            .send(WorkerJob::RefreshWorkspace { keep, generation })
            .is_err()
        {
            // worker 已退出：回滚在途标记，否则后续 `r` 会被去重逻辑永久吞掉。
            // 期限也要一起撤：留着它会在 45 s 后再报一次「超时没回包」，而真正的原因
            //（worker 没了）上一行已经说过了。
            self.st.ws_root_pending = false;
            self.st.ws_root_deadline = None;
            self.st
                .push_line(LineKind::System, "刷新工作区失败：worker 已退出");
        }
    }

    /// 根目录列表结果：`keep` 时保留展开态并重拉子目录，否则整体重置。
    ///
    /// 代数不符 = 这条结果属于**切根之前**那次请求：丢弃，而且**不清在途标记** ——
    /// 那个标记现在归新请求，清理动作由新请求自己的结果（成功 / 失败 / 中断）平账。
    pub(super) fn on_workspace_root(
        &mut self,
        result: Result<WorkspaceDirData, String>,
        keep: bool,
        generation: u64,
    ) {
        if !self.st.ws_root_is_current(generation) {
            return;
        }
        match result {
            Ok(data) => {
                let refetch = if keep {
                    self.st.ws_root_replace_keep(data)
                } else {
                    self.st.ws_root_replace(data);
                    Vec::new()
                };
                // 保留展开态时子缓存已作废，逐个重拉（worker 串行，父目录先到）。
                for rel in refetch {
                    self.fetch_ws_dir(rel);
                }
            }
            Err(e) => {
                // 手动刷新失败时树还在，`ws_root_failed` 不会置侧栏错误；必须显式提示，
                // 否则用户只看到「正在刷新…」后毫无反馈。
                let fresh = self.st.ws_root_failed(&e);
                if (fresh && self.st.focus == Focus::Workspace) || keep {
                    self.st
                        .push_line(LineKind::System, &format!("拉取工作区失败：{e}"));
                }
            }
        }
    }
}
