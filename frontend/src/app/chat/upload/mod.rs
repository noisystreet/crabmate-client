//! 上传计划与来源：聊天附件 / 工作区拖入文件的上传编排。
//!
//! 自 `chat/` 顶层搬入（#666），只搬位置不改逻辑；`upload_*` 前缀去掉，
//! `user_upload_images` 更名为 [`user_images`]。
//!
//! - [`plan`]：上传计划（张数 / 体积上限、`CHAT_IMAGE_MAX_COUNT` 等常量，`i18n` 也引用）；
//! - [`src`]：上传来源；
//! - [`user_images`]：用户气泡里的已上传图片渲染（原 `user_upload_images`）。

pub(crate) mod plan;
pub(crate) mod src;
pub(super) mod user_images;
