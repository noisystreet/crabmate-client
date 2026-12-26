//! 读请求（只读 GET）的发射路径：直接丢给主程序的 tokio runtime，不经 worker 队列。
//!
//! 抽成独立模块有两个理由：一是把「哪些请求必须排队」和「哪些可以并发」分开写清楚，
//! 二是压住 `mod.rs` 的行数（fn-nloc 门禁 ≤920）。
//!
//! 覆盖三条只读路径：展开子目录（`fetch_ws_dir`）、打开文件（`fetch_ws_file`）、
//! **刷新工作区根**（`refresh_ws_root`）。最后一条原先漏在 worker 队列里，于是回合进行中
//! 按 `r` 毫无反应 —— 与目录 / 文件是同一类退化，只是触发频率更低（#658）。

use super::LaneApp;
use super::state::LineKind;
use super::worker::{LaneTx, UiEvent, WorkerJob};
use crate::serve::{fetch_workspace_dir, fetch_workspace_file, write_workspace_file};

impl LaneApp<'_> {
    /// 拉取子目录列表。
    ///
    /// 有 tokio runtime 时直接 `spawn`（生产路径）：目录展开是纯读，没有串行需求，排进
    /// worker 只会让它在长任务后面干等 —— 回合的 SSE 能跑几分钟，期间队里的读请求一条都
    /// 发不出去，右栏就一直停在 `⋯`。
    ///
    /// 没有 runtime 时（单测）退回 worker 队列：那里没有并发回合，串行不会有可观察差异。
    ///
    /// 两条路径都带上发起时的 `ws_generation`：并发之后回包顺序与发起顺序无关，中途切走
    /// 工作区的那条结果必须被丢弃，否则会把旧工作区的目录写进新工作区的缓存。
    pub(super) fn fetch_ws_dir(&mut self, rel: String) -> bool {
        let generation = self.st.ws_generation;
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            // `into_owned`：spawn 出来的任务要求 `'static`，借来的那份活不到那时
            // （`ServeClient` 只含 `reqwest::Client` + 配置，克隆很轻）。
            let client = self.client.clone().into_owned();
            let out = LaneTx::new(self.id, self.tx.clone());
            handle.spawn(async move {
                let result = fetch_workspace_dir(&client, Some(&rel))
                    .await
                    .map_err(|e| e.to_string());
                let _ = out.send(UiEvent::WorkspaceDir {
                    rel,
                    generation,
                    result,
                });
            });
            return true;
        }
        if self
            .job_tx
            .send(WorkerJob::WorkspaceDir {
                rel: rel.clone(),
                generation,
            })
            .is_err()
        {
            self.st
                .push_line(LineKind::System, "拉取目录失败：worker 已退出");
            self.st.ws_dir_failed(&rel);
            return false;
        }
        true
    }

    /// 拉取文件内容（只读 GET，与目录展开同一条直发路径）。
    ///
    /// 返回 `false` = 没能发起：当前不在 tokio runtime 里（只有单测会出现，生产路径
    /// `run_tui` 恒在 runtime 内）。此时视图状态保持调用方设的 `loading`，测试可以据此
    /// 断言「发起了、还没回包」，而不是看到一个假成功。
    ///
    /// 回包带发起时的 `generation`：中途切了工作区就把旧内容丢掉（与目录缓存同一口径，
    /// 否则会把 A 工作区的文件画在 B 的标题下）。
    pub(super) fn fetch_ws_file(&mut self, rel: String) -> bool {
        let generation = self.st.ws_generation;
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return false;
        };
        let client = self.client.clone().into_owned();
        let out = LaneTx::new(self.id, self.tx.clone());
        handle.spawn(async move {
            let result = fetch_workspace_file(&client, &rel)
                .await
                .map_err(|e| e.to_string());
            let _ = out.send(UiEvent::WorkspaceFile {
                rel,
                generation,
                result,
            });
        });
        true
    }

    /// 保存 `/editor` 编辑中的文件（`POST /workspace/file`，`update_only = true`）。
    ///
    /// 也走直发：保存是一次独立的写，排进 worker 只会在回合的 SSE 后面干等，而用户按下
    /// `:w` 之后屏幕上什么都没有会更慌。`quit_after` = `:wq` 的「存完就退出编辑态」。
    ///
    /// 返回 `false` = 没能发起（没有文件 / 不在 runtime 里）：调用方把它当「保存失败」显示。
    pub(super) fn save_editor_file(&mut self, quit_after: bool) -> bool {
        let Some(rel) = self.st.editor.rel.clone() else {
            return false;
        };
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return false;
        };
        let content = self.st.editor.edit.text();
        self.st.editor.edit.begin_save(content.clone());
        let client = self.client.clone().into_owned();
        let out = LaneTx::new(self.id, self.tx.clone());
        handle.spawn(async move {
            let result = write_workspace_file(&client, &rel, &content)
                .await
                .map_err(|e| e.to_string());
            let _ = out.send(UiEvent::EditorSaved {
                rel,
                result,
                quit_after,
            });
        });
        self.st.editor.edit.note = Some("保存中…".to_string());
        true
    }

    /// 拉取工作区**根**目录列表（`GET /workspace`），与目录展开 / 文件查看同一条直发路径。
    ///
    /// `keep` = 保留已展开目录与光标（用户手动 `r` 刷新）；`false` = 整体重置。
    ///
    /// 为什么也走直发：根刷新是一次纯读 GET，排进 worker 就排在回合的 SSE 后面 —— 那条流
    /// 能跑几分钟，期间按 `r` / 变更后自动刷新全都毫无反应（#658）。原先只有目录与文件
    /// 挪出了队列，根刷新漏在外面。
    ///
    /// 返回 `false` = 没能发起（worker 已退出，或不在 runtime 里且通道断了）。
    /// 无 runtime 时（单测）退回 worker 队列：那里没有并发回合，串行不会有可观察差异，
    /// 而 `ws_liveness_tests` 正是靠这条路径的 job 通道断言「发了一次」。
    ///
    /// 回包带发起时的 `generation`：并发之后顺序不定，切过工作区就把这份结果丢掉。
    pub(super) fn refresh_ws_root(&mut self, keep: bool) -> bool {
        let generation = self.st.ws_generation;
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let client = self.client.clone().into_owned();
            let out = LaneTx::new(self.id, self.tx.clone());
            handle.spawn(async move {
                let result = fetch_workspace_dir(&client, None)
                    .await
                    .map_err(|e| e.to_string());
                let _ = out.send(UiEvent::Workspace {
                    result,
                    keep,
                    generation,
                });
            });
            return true;
        }
        if self
            .job_tx
            .send(WorkerJob::RefreshWorkspace { keep, generation })
            .is_err()
        {
            // worker 已退出：走 `ws_root_failed` 而不是手写 `pending = false` ——
            // 手写那版会留下一个**没人拉、也没人说为什么**的侧栏（`（未加载 · r 重试）`），
            // 用户读到的是「没发生过」。
            self.st.ws_root_failed("worker 已退出");
            self.st
                .push_line(LineKind::System, "刷新工作区失败：worker 已退出");
            return false;
        }
        true
    }
}
