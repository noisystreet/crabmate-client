//! IDE 域（`#597` 域目录迁移的第四个域；`#643` 补齐 crate 根级的逻辑面）：编辑器列、标签栏、
//! 查找条、顶栏菜单、IDE 设置页。
//!
//! 目录约定：
//! - **视图面**（本层平铺，`#611` 搬入）：`editor_body` / `editor_pane` / `tabs_bar` /
//!   `find_bar` / `layout_switch` / `new_file_modal` / `confirm_dialog` / `session`；
//! - **逻辑 / 句柄 / IO 面**（本层平铺，`#643` 从 crate 根 `ide_*` 搬入、去掉 `ide_` 前缀）：
//!   `codemirror`（CodeMirror 桥与脚本注入）/ `tabs`（标签数据与句柄）/ `confirm`（确认信号与解析）/
//!   `save`（保存与新建文件）/ `disk_sync`（磁盘回写）/ `find`（查找定位）/ `editor_prefs`（字体等偏好）/
//!   `syntax_highlight`（路径 → 语言）。分工：视图面只渲染并**单向**依赖逻辑面，逻辑面持有状态与副作用；
//! - `menu_bar/`：IDE 顶栏菜单（文件 / 编辑 / 视图三组 + 菜单 id 与 props）；
//! - `settings_page/`：IDE 设置页（分区视图 / 草稿 / 三个 section 块）。
//!
//! 迁移方式：**只改路径不改逻辑**。
//! - `#611` 从 `app/` 根级整批搬入时两条跨层改动：原 `super::<app 级模块>` → `crate::app::…`
//!   （`ide/session.rs` 里的 `workspace::panel_state` 一处）；`app/mod.rs` 里
//!   `use ide_layout_switch::…` → `use ide::layout_switch::…`（裸 `use`，不匹配路径模式）。
//! - `#643` 再搬入 8 个 crate 根级文件时，调用点一律经 `crate::ide_<x>::` 全路径引用，故只做前缀改写
//!   （`crate::ide_x::` → `crate::app::ide::x::`）。这 8 个文件内**没有** `pub(super)` / `pub(in …)`，
//!   可见性未因搬家收窄；`mod` 声明在此改为 `pub(crate)` 以维持原来的 crate 级可见。
//!
//! `pub(super)` 全部位于 `menu_bar/` 与 `settings_page/` 的**子文件**里，两个目录整体搬家后父模块未变，
//! 因此语义不变、未做改动（与 PR-4 的 `nav_rail_*` / `clone_modal` 同一情形）。

pub(crate) mod codemirror;
pub(crate) mod confirm;
pub(crate) mod confirm_dialog;
pub(crate) mod disk_sync;
pub(crate) mod editor_body;
pub(crate) mod editor_pane;
pub(crate) mod editor_prefs;
pub(crate) mod find;
pub(crate) mod find_bar;
pub(crate) mod layout_switch;
pub(crate) mod menu_bar;
pub(crate) mod new_file_modal;
pub(crate) mod save;
pub(crate) mod session;
pub(crate) mod settings_page;
pub(crate) mod syntax_highlight;
pub(crate) mod tabs;
pub(crate) mod tabs_bar;
