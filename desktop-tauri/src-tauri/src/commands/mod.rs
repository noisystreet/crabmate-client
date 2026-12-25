//! 壳侧 IPC 命令（`#[tauri::command]`）按主题分模块。
//!
//! #689：命令原先与启动编排一起平铺在 `main.rs`（10 个命令 + builder 组装）。
//! 现在 `main.rs` 只留入口、启动在 `startup`，命令按 `file_dialog` / `window` /
//! `external` 分在这里。命令名与前端调用点的比对由 `scripts/check-tauri-ipc.sh` 守。

pub(crate) mod external;
pub(crate) mod file_dialog;
pub(crate) mod window;
