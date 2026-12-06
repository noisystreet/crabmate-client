//! 前端 SSE / AG-UI 控制面类型定义（载荷形状与回调分组类型）。
//!
//! 类型本体已下沉至共享层 [`crabmate_client_api::sse_dispatch`]；此处转发以保持
//! `crate::sse_dispatch::*` 既有引用路径。
//!
//! **这是一层有意的门面，不要当成空壳删掉。** 它不只是省一次跳转：前端 20+ 个文件
//! （`app_signals/approval.rs`、`shell/ctx.rs`、`composer_stream/**`、`message_format/**`…）
//! 共 46 处引用都写作 `crate::sse_dispatch::X`。删掉它等于让每个调用点直接钉在
//! `crabmate_client_api::sse_dispatch` 的模块路径上 —— 共享层一旦调整（改名 / 拆分 / 换实现），
//! 46 个文件要跟着动。门面把「前端依赖哪种形状」这件事收在一处。
//!
//! 当前仅 AG-UI（v2）协议；`V2Parser` 将事件分发到 `SseControlSink` 回调。

pub use crabmate_client_api::sse_dispatch::*;
