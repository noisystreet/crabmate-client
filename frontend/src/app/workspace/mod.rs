//! 工作区域（`#597` 域目录迁移的第二个域；`#643` 补齐 crate 根级的逻辑面）。
//!
//! 目录约定，按子域分——
//!
//! **视图 / 接线面**（`#609` 搬入）：
//! - `panel.rs`：侧栏工作区面板（树、刷新、插入路径到合成器）；
//! - `panel_state.rs`：面板信号（`WorkspacePanelSignals`，被 `app_signals` 与 crate 根的
//!   `session_workspace_bind` 共用，故作 `pub(crate)`）；
//! - `root_actions.rs`：工作区根路径的挑选 / 切换 / 顶栏只读标题；
//! - `project_modal*`：项目池弹窗（视图 / 主体 / 子部件，按行数余量拆出的三片）；
//! - `browser_pick_modal.rs`：浏览器式目录挑选弹窗；
//! - `clone_modal/`：克隆 / 新建工作区的弹窗（含 `parts`）。
//!
//! **逻辑 / IO 面**（`#643` 从 crate 根 `workspace_*` 搬入、去掉 `workspace_` 前缀）：
//! - `tree.rs`：目录树模型与遍历；`tree_press.rs`：树上的按键 / 点击分派；
//! - `context_menu.rs`：右键菜单条目与动作；`fs_ops.rs`：文件系统操作（新建 / 删除 / 下载 / 压缩）；
//! - `shell.rs`：工作区 shell 命令；`file_drop.rs` / `file_drop_io.rs`：拖拽落盘的计划与执行。
//!
//! 分工：视图面只渲染并**单向**依赖逻辑面，逻辑面持有状态与副作用。
//!
//! **命名注意**：`workspace_*` 这个前缀在 `api::http_workspace_*` 与 `i18n::workspace_*` 里仍然存在，
//! 但它们不属于本域（一个是 HTTP 层，一个是文案表）。另外 `workspace_panel` / `to_workspace_panel()` /
//! `reload_workspace_panel()` 是**字段与方法名**，与模块路径无关，不要一起改。
//!
//! 迁移方式：**只改路径不改逻辑**。
//! - `#609` 从 `app/` 根级整批搬入时，`app/mod.rs` 的 8 条 `mod` 收敛成一条
//!   `pub(crate) mod workspace;`；
//! - `#643` 再搬入 7 个 crate 根级文件时，调用点一律经 `crate::workspace_<x>::` 全路径引用，
//!   故只做前缀改写（`crate::workspace_x::` → `crate::app::workspace::x::`）。这 7 个文件内
//!   **没有** `pub(super)` / `pub(in …)`，可见性未因搬家收窄。
//!
//! 体积预算见 `scripts/layout_budget.txt` 的 `frontend/src/app/workspace` 条目。

pub(crate) mod browser_pick_modal;
pub(crate) mod clone_modal;
pub(crate) mod context_menu;
pub(crate) mod file_drop;
pub(crate) mod file_drop_io;
pub(crate) mod fs_ops;
pub(crate) mod panel;
pub(crate) mod panel_state;
pub(crate) mod project_modal;
pub(crate) mod project_modal_body;
pub(crate) mod project_modal_parts;
pub(crate) mod root_actions;
pub(crate) mod shell;
pub(crate) mod tree;
pub(crate) mod tree_press;
