//! 会话水合组：`GET /conversation/messages` 的分页拉取、时间线 merge、prompt token 回填。
//!
//! 自 `chat/` 顶层搬入（#665），**只搬位置不改逻辑**；模块名保留 `*_hydrate` 后缀
//! （去前缀与 #660 一样，留给后续独立 PR，避免改名噪声混进搬家 diff）。
//!
//! - [`session_hydrate`]：会话切换 / 启动时的水合主流程（`wire_session_hydration`）。它用
//!   `#[path]` 挂载的 `session_hydrate_layout` / `session_hydrate_merge_tests` /
//!   `session_hydrate_conversation_id_tests` 随目录一起搬，相对路径不变，因此 `#[path]` 照旧；
//! - [`conversation_hydrate`] / [`conversation_hydrate_timeline`]：单次拉取与时间线合并；
//! - [`conversation_messages_page`] / [`conversation_prompt_tokens_apply`]：分页参数与
//!   prompt token 回填（`api` 层直接用这两个）；
//! - [`workspace_image_hydrate`]：历史消息里的工作区图片换 blob。
//!
//! 可见性沿用搬入前的边界：`conversation_*` 保持 `pub(crate)`（`api` / `shell` 跨域直接用），
//! `session_hydrate` 与 `workspace_image_hydrate` 只需到 chat 层（含 `transcript/` 子模块），
//! 故用 `pub(super) mod`。

pub(crate) mod conversation_hydrate;
pub(crate) mod conversation_hydrate_timeline;
pub(crate) mod conversation_messages_page;
pub(crate) mod conversation_prompt_tokens_apply;
pub(super) mod session_hydrate;
pub(super) mod workspace_image_hydrate;
