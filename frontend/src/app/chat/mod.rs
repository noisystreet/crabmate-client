//! 聊天主路径：主列视图、输入与流式、`wire_*` 接线（滚动、查找、时间线）。
//!
//! 属于 `frontend/src/app/chat/` 域（域划分与目录预算见 `AGENTS.md` 的 Coding Rules 与 `scripts/layout_budget.txt`）；[`ChatSessionSignals`](crate::chat_session_state::ChatSessionSignals) 仍在 crate 根以便与会话模态等共用。
//!
//! 顶层只剩「主列 + 消息行」本身（`column*` / `handles` / `message_*` / `user_message_edit` /
//! `session_storage` / `actions`）与 `wire_*` 之外的编排；按用途分组的目录：
//! `composer/`（输入区 + 流式回调 `stream/` 与接线 `wires/`，见 #669）、
//! `transcript/`（transcript 渲染）、`hydrate/`（会话水合）、`find/` `scroll/` `stream/`（查找 / 滚动 / 流控）、
//! `image/`（图片落盘与灯箱）、`upload/`（上传计划与来源）、`wire/`（接线）、`turn_lifecycle/`。
//!
//! **`ChatSessionSignals` 故意留在 crate 根**（`crate::chat_session_state`）：它被 9 个域
//! 共 87 处引用（chat / shell / session / workspace / app_signals / settings / ide / sidebar_nav），
//! 搬进本域会让几乎所有域反向依赖 `app::chat` —— 那是「上帝模块」，不是清晰边界（#643 的取舍）。

pub(crate) mod actions;
mod column;
mod column_keyboard;
mod composer;
mod find;
mod handles;
pub(crate) mod hydrate;
mod image;
mod message_row_actions;
mod message_turn_menu;
mod scroll;
mod session_storage;
mod stream;
mod transcript;
pub(crate) mod turn_lifecycle;
pub(crate) mod upload;
mod user_message_edit;
pub(crate) mod wire;
pub use handles::{ChatColumnShell, ComposerStreamShell};

pub(crate) use handles::ChatComposerWires;

pub(crate) use column::chat_column_view;
pub(crate) use composer::help_panel::help_panel_view;
pub(crate) use find::bar::ChatFindBar;
pub(crate) use hydrate::session::bump_session_hydrate_nonce;
