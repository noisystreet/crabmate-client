//! `wire_*` 接线：聊天主列的副作用注册与会话生命周期阶段。
//!
//! 自 `chat/` 顶层搬入（#666），只搬位置不改逻辑；模块名去掉了 `wire_` 前缀
//! （目录名即前缀）。
//!
//! - [`chat_domain`]：聊天主列内部的副作用注册顺序（原 `wire_chat_domain`）；
//! - [`chat_session_lifecycle`]：首启会话 → Web UI 配置 → 水合 → 持久化（原 `wire_chat_session_lifecycle`）。
//!
//! 两者都被 `app::shell::wire_phases` 跨域直接调用，保持 `pub(crate)`。

pub(crate) mod chat_domain;
pub(crate) mod chat_session_lifecycle;
