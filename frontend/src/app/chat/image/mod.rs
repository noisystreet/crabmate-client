//! 聊天图片：blob 落盘、文件名净化、灯箱。
//!
//! 自 `chat/` 顶层搬入（#666），只搬位置不改逻辑；模块名去掉了 `chat_image_` 前缀。
//!
//! - [`blob_io`]：灯箱 blob 的复制 / 另存；
//! - [`filename`]：下载文件名的净化与推导；
//! - [`lightbox`]：图片灯箱（`FocusableModalPanel` 壳外的唯一命令式模态根，见 `check-modal-shell.sh`）。
//!
//! `lightbox` 与 `filename` 被 `composer` 组消费，`blob_io` 也被 `hydrate` 的图片换 blob 路径用到，
//! 故统一 `pub(super) mod`（chat 层可见）。

pub(super) mod blob_io;
pub(super) mod filename;
pub(super) mod lightbox;
