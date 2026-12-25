#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod desktop_connections;
mod desktop_ctl;
mod desktop_lifecycle;
mod desktop_log;
mod desktop_main_window;
mod os_theme;
mod startup;

// #689：IPC 命令搬进 `commands/`（`file_dialog` / `window` / `external`）、启动编排搬进
// `startup`，这个文件只剩入口。跨模块仍按 `crate::<名字>` 取用下面两个
// （`desktop_log` 的 `env_nonempty`、`desktop_lifecycle` 的 `request_desktop_quit`），
// 所以在这里 re-export 保持路径不变。
pub(crate) use startup::{env_nonempty, request_desktop_quit};

fn main() {
    startup::run();
}
