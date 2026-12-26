//! **行内展开**的状态面（issue #849 第二半）：开合表的读写 + 那一行的详情文本。
//!
//! 与 `/detail` 浮层的分工：小的输出（`crabmate_client_api::expand::inline_ok`）贴在那一行
//! 下面，大的仍走浮层。开合表是 `crabmate_client_api::expand::ExpandOpen`（key = 行的 uid），
//! 判「多大算大」也在那边 —— 两端同一份阈值，这里不各写一个数。
//!
//! 放在 `state` 里而不是 `detail.rs`：开合动作要 `LogLine::touch()` 把那一行的 `rev` 顶一格
//! （body 行级缓存靠 `rev` 失效），而 `touch` 是 `state` 内部的 `pub(super)`。

use super::{LineKind, LogLine, UiState};

impl UiState {
    /// 这一行现在**行内展开**着吗：得是工具行、uid 在开合表里、且确实有详情。
    ///
    /// 渲染侧（`render::line_rows` / `body_cache`）每帧对每一行问一次，所以刻意做成一次
    /// `HashSet` 查询 + 一次 `BTreeMap` 查询（无分配、零克隆）。
    pub(crate) fn inline_detail(&self, log: &LogLine) -> Option<&str> {
        if log.kind() != LineKind::Tool {
            return None;
        }
        let uid = log.uid();
        if !self.inline_open.is_open(&uid) {
            return None;
        }
        self.tool_details.get(&uid).map(|d| d.text.as_str())
    }

    /// 翻这一行的行内展开；返回切换之后是否开着（`false` = 刚收起 / 这一行开不了）。
    ///
    /// 翻完把那一行的 `rev` 顶一格：`body_cache` 按 `rev` 判「这一行要不要重排」，
    /// 不顶就得等到下一次内容变化才看得到开合。
    pub(crate) fn toggle_inline_detail(&mut self, idx: usize) -> bool {
        let Some(log) = self.lines.get(idx) else {
            return false;
        };
        if log.kind() != LineKind::Tool {
            return false;
        }
        let uid = log.uid();
        if !self.tool_details.contains_key(&uid) {
            return false;
        }
        let open = self.inline_open.toggle(uid);
        if let Some(log) = self.lines.get_mut(idx) {
            log.touch();
        }
        open
    }
}
