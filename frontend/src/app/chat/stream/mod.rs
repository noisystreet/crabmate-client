//! 流式与中止：`/chat/stream` 的门闩、用户中止、后台可见性续传、前台流动作。
//!
//! 自 `chat/` 顶层搬入（#666），只搬位置不改逻辑；模块名去掉了 `stream_` / `foreground_stream_`
//! 前缀，目录本身已经表达了分组。
//!
//! - [`follow_up_gates`]：主发送与「截断再生 / 失败重试」共用的显式门闩；
//! - [`user_abort`]：用户中止与 `POST …/cancel` 的收口；
//! - [`visibility_resume`]：页面回到前台后按 `job_id` 续传；
//! - [`foreground_action`]：前台流动作（原 `foreground_stream_action`）。
//!
//! 全部由 `composer` / `composer_stream` / `composer_wires` 消费，故用 `pub(super) mod` 只到 chat 层。

pub(super) mod follow_up_gates;
pub(super) mod foreground_action;
pub(super) mod user_abort;
pub(super) mod visibility_resume;
