//! 会话水合组：`GET /conversation/messages` 的分页拉取、时间线 merge、prompt token 回填。
//!
//! 自 `chat/` 顶层搬入（#665），`*_hydrate` / `conversation_*` 前缀在 #667 去掉（目录已叫 hydrate）。
//!
//! - [`session`]：会话切换 / 启动时的水合主流程（`wire_session_hydration`）。它用 `#[path]` 挂载的
//!   [`layout_glue`] / [`merge_tail_page_order_tests`] / [`conversation_server_id_for_hydrate_tests`]
//!   与它同目录，`#[path]` 指向新文件名；
//! - [`conversation`] / [`conversation_timeline`]：单次拉取与时间线合并；
//! - [`messages_page`] / [`prompt_tokens_apply`]：分页参数与 prompt token 回填（`api` 层直接用这两个）；
//! - [`workspace_image`]：历史消息里的工作区图片换 blob。
//!
//! 可见性沿用搬入前的边界：`conversation*` / `messages_page` / `prompt_tokens_apply` 保持 `pub(crate)`
//! （`api` / `shell` 跨域直接用），`session` 与 `workspace_image` 只需到 chat 层（含 `transcript/`
//! 子模块），故用 `pub(super) mod`。
//!
pub(crate) mod conversation;
pub(crate) mod conversation_timeline;
pub(crate) mod messages_page;
pub(crate) mod prompt_tokens_apply;
pub(super) mod session;
pub(super) mod workspace_image;
