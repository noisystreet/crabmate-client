//! 会话（session）域（`#643` 新建）：会话的生命周期与列表管理 —— 创建 / 绑定、搜索、排序、
//! 导出、跨端同步、字体偏好、工作区分组。
//!
//! **为什么单独成域，而不是并进 `chat/` 或 `workspace/`**：这批模块服务**两个视图** ——
//! `export` 依赖 `message_format` / `visible_messages`（渲染与导出），
//! `workspace_partition` / `workspace_bind` 服务工作区侧，`sync` / `typography_prefs`
//! 则零 crate 内部耦合。9 个文件里 6 个依赖 crate 根的 [`crate::chat_session_state`]
//! （会话信号本体），而**没有一个**依赖 `app::chat::*` —— 它们不属于 chat 域。
//!
//! 目录：
//! - `ops.rs`：会话操作（新建 / 切换 / 删除 / 标题），纯规则走 `crate::domain`；
//! - `workspace_bind.rs` / `workspace_partition.rs`：会话与工作区的绑定、按工作区分组；
//! - `search.rs`：会话搜索；`sort.rs`：排序；`modal_row.rs`：会话列表行；
//! - `export.rs`：会话导出（依赖 `message_format` / `visible_messages`）；
//! - `sync.rs`：跨端偏好同步；`typography_prefs.rs`：会话字体偏好。
//!
//! 迁移方式：从 crate 根 `session_*` 整批搬入、去掉 `session_` 前缀，**只改路径不改逻辑**。
//! 调用点一律经 `crate::session_<x>::` 全路径引用，故只做前缀改写
//! （`crate::session_x::` → `crate::app::session::x::`，89 处 / 55 个文件）。
//! 这 9 个文件内**没有** `pub(super)` / `pub(in …)`，可见性未因搬家收窄。
//!
//! **命名注意**：`app` 根级的 `session_list_modal`（会话列表弹窗视图）与
//! `session_mode_defaults`（模式默认值）**不在本域**；`crate::chat_session_state`
//! 也仍在 crate 根（被本域与 `app/chat` 共用）。
//!
//! 体积预算见 `scripts/layout_budget.txt` 的 `frontend/src/app/session` 条目。

pub(crate) mod export;
pub(crate) mod modal_row;
pub(crate) mod ops;
pub(crate) mod search;
pub(crate) mod sort;
pub(crate) mod sync;
pub(crate) mod typography_prefs;
pub(crate) mod workspace_bind;
pub(crate) mod workspace_partition;
