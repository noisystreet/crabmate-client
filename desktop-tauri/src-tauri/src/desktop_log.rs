//! desktop 壳的进程内日志：`eprintln!` 之外再落一份文件（#689 P3）。
//!
//! 从 `.desktop` 启动时 stderr 通常没有去处，白屏 / 启动失败 / 后台 panic 时用户拿不到
//! 任何可粘贴给维护者的信息 —— 而 `docs/design/desktop_shell_debugging.md` 讲的正是
//! 「桌面壳难排障」。这里把同一行文本追加到
//! `$XDG_STATE_HOME/crabmate/desktop.log`（缺省 `~/.local/state/crabmate/desktop.log`，
//! `CM_DESKTOP_LOG_FILE` 可覆盖），**同时保留 `eprintln!`**：`scripts/probe-desktop-shell.sh`
//! 读的是 stderr，那是一条既有契约。
//!
//! 写不了日志（只读家目录、目录建不出来）时静默放弃 —— 日志失败不该让壳挂掉。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// 单文件上限：超过就轮转成 `desktop.log.1`（旧的被覆盖）。没有上限的日志会一直长。
const LOG_MAX_BYTES: u64 = 1024 * 1024;

/// 写串行化：多窗口 / 多个后台线程会并发追加同一个文件。
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// 日志文件路径：`CM_DESKTOP_LOG_FILE` → `$XDG_STATE_HOME` → `$HOME/.local/state`。
///
/// 用 crate 根的 `env_nonempty`（空串与 `"0"` 都当未设），与其它 `CM_DESKTOP_*` 开关同一口径
/// —— `CM_DESKTOP_LOG_FILE=0` 因此就是「关掉文件日志」。
fn log_path() -> Option<PathBuf> {
    if let Some(explicit) = crate::env_nonempty("CM_DESKTOP_LOG_FILE") {
        return Some(PathBuf::from(explicit));
    }
    let base = crate::env_nonempty("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| crate::env_nonempty("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("crabmate").join("desktop.log"))
}

/// 装 panic hook 并记一行启动日志。进程启动时调用一次。
///
/// hook 往文件里补一行（默认 hook 仍然打 stderr，探针的「panic」判定口径不变）。
pub(crate) fn init() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // `block = false`：panic 可能就发生在**正握着写锁**的那个线程里，`lock()` 会自锁死
        // （进程挂住、连默认 hook 的 stderr 都出不来），比崩掉更难查。
        record(
            "ERROR",
            &format!("[crabmate-desktop] panic: {info}"),
            false,
            false,
        );
        default_hook(info);
    }));
    if let Some(path) = log_path() {
        info(&format!("[crabmate-desktop] log file: {}", path.display()));
    }
}

/// 普通信息：`eprintln!` + 落盘。
pub(crate) fn info(msg: &str) {
    record("INFO", msg, true, true);
}

/// 错误：`eprintln!` + 落盘。
pub(crate) fn error(msg: &str) {
    record("ERROR", msg, true, true);
}

/// 一行日志的实际去处。
///
/// - `echo = true`：同时 `eprintln!`（既有 stderr 契约）；panic 那条由默认 hook 打，不重复；
/// - `block = false`：拿不到写锁就放弃这一行，**panic hook 必须用它**（见 `init` 的注释）。
fn record(level: &str, msg: &str, echo: bool, block: bool) {
    if echo {
        eprintln!("{msg}");
    }
    let Some(path) = log_path() else {
        return;
    };
    let stamp = format_utc(now_epoch_secs());
    // `PanicHookInfo` 的 Display 自带换行（`panicked at …:` + `\n` + 消息）：压成一行，
    // 否则续行没有时间戳、也不好 grep。
    let msg = msg.replace('\n', " ");
    let line = format!("{stamp} {level} {msg}");
    append_line(&path, &line, block);
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 追加一行（必要时先轮转）。任何一步失败都静默返回。
///
/// `block = false` 只 `try_lock`：拿不到写锁就放弃这一行（panic hook 的路径，见 `init`）。
fn append_line(path: &Path, line: &str, block: bool) {
    let Some(_guard) = write_lock(block) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    rotate_if_large(path);
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    let _ = writeln!(file, "{line}");
}

/// 取写锁：`block = true` 等（毒化按就绪处理），`false` 只试一次、拿不到就 `None`。
fn write_lock(block: bool) -> Option<MutexGuard<'static, ()>> {
    if block {
        Some(WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
    } else {
        WRITE_LOCK.try_lock().ok()
    }
}

/// 到 `LOG_MAX_BYTES` 就把当前文件改名成 `.1`，让下一行开新文件。
fn rotate_if_large(path: &Path) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() < LOG_MAX_BYTES {
        return;
    }
    let mut rotated = path.as_os_str().to_os_string();
    rotated.push(".1");
    // rename 覆盖旧的 `.1`（Unix 语义）；失败就继续往原文件追加，绝不因日志丢主流程。
    let _ = std::fs::rename(path, PathBuf::from(rotated));
}

/// epoch 秒 → `YYYY-MM-DDTHH:MM:SSZ`（UTC）。纯算术：不值得为一行时间戳引入日期库。
fn format_utc(epoch_secs: u64) -> String {
    let days = (epoch_secs / 86_400) as i64;
    let secs = epoch_secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

/// 1970-01-01 起的天数 → `(年, 月, 日)`（Howard Hinnant 的 `civil_from_days`）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_format_known_instants() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        // 闰日：2000-02-29
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn append_line_creates_parent_dir_and_appends() {
        let dir = std::env::temp_dir().join(format!("cm-desktop-log-{}", std::process::id()));
        let path = dir.join("nested").join("desktop.log");
        append_line(&path, "line one", true);
        append_line(&path, "line two", true);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(text.contains("line one"), "missing first line: {text:?}");
        assert!(text.contains("line two"), "missing second line: {text:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
