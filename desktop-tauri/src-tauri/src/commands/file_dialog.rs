//! 文件对话框与确认框：保存（文本 / 图片）、选目录、删除会话确认。
//!
//! 保存类命令的校验（文件名清洗、大小上限、base64 解码）全在这里 —— 它们是**唯一**的
//! 保存路径，新增保存类命令无从绕开（#688 的成因就是两条命令各写一遍）。
//!
//! 对话框回调都走一次性 channel 的 `let _ = tx.send(..)`：接收端若已放弃等待
//! （用户取消 / 窗口关闭），`send` 必然失败且没有恢复手段，忽略是预期行为。

use tauri_plugin_dialog::{DialogExt, FilePath, MessageDialogButtons, MessageDialogKind};

/// 保存类命令的落盘上限：文本与图片共用一个值。
///
/// 上限在**两条**命令之间共享，而不是各自写一个 —— #688 的成因之一就是文本那条没有上限。
const MAX_SAVE_BYTES: usize = 16 * 1024 * 1024;

fn check_save_size(bytes: usize) -> Result<(), String> {
    if bytes > MAX_SAVE_BYTES {
        return Err(format!(
            "save payload too large (limit {MAX_SAVE_BYTES} bytes)"
        ));
    }
    Ok(())
}

/// `FilePath` → 本地路径。
///
/// `origin` 只进报错文案：同一段转换在保存框与选目录框各有一份，用户看到的消息要能说清
/// 是哪个框出了问题。
fn file_path_to_path(file_path: FilePath, origin: &str) -> Result<std::path::PathBuf, String> {
    match file_path {
        FilePath::Path(path) => Ok(path),
        FilePath::Url(url) => url
            .to_file_path()
            .map_err(|_| format!("{origin} returned a non-file URL")),
    }
}

fn save_dialog_basename(name: &str) -> String {
    let Some(last) = name.rsplit(['/', '\\']).find(|s| !s.is_empty()) else {
        return String::new();
    };
    last.chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        .take(80)
        .collect()
}

/// 保存框预填名：清洗后什么都不剩时退回 `fallback`。
fn save_dialog_name(default_name: &str, fallback: &str) -> String {
    let name = save_dialog_basename(default_name);
    if name.is_empty() {
        fallback.to_string()
    } else {
        name
    }
}

/// 落盘放到阻塞线程池。
///
/// 两个保存命令都在 Tauri 的异步 executor 上跑，而一次 `std::fs::write` 最多要写
/// `MAX_SAVE_BYTES`（16 MiB）；磁盘慢时那几百毫秒里，同一 executor 上的其它
/// 命令（各窗口的 IPC）都得排队。处理方式与 `desktop_ctl` 的 ctl 命令一致。
async fn write_file_blocking(path: std::path::PathBuf, bytes: Vec<u8>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || std::fs::write(&path, bytes))
        .await
        .map_err(|e| format!("write task failed: {e}"))?
        .map_err(|e| format!("write file failed: {e}"))
}

/// 两条保存命令的共同骨架：大小预检 → 弹保存框 → 阻塞线程池落盘。`Ok(false)` = 用户取消。
///
/// 抽出骨架不只是去重：文件名清洗与大小上限现在**只存在这一条路径上**，新增保存类命令
/// 无从绕过。#688 的成因正是两条命令各写一遍 —— 较常用的文本那条因此漏了清洗与上限。
async fn save_via_dialog(
    app: tauri::AppHandle,
    suggested_name: &str,
    bytes: Vec<u8>,
) -> Result<bool, String> {
    check_save_size(bytes.len())?;
    let (tx, rx) = tokio::sync::oneshot::channel::<Option<FilePath>>();
    app.dialog()
        .file()
        .set_file_name(suggested_name)
        .save_file(move |picked| {
            let _ = tx.send(picked);
        });

    let picked = rx
        .await
        .map_err(|e| format!("save dialog channel failed: {e}"))?;
    let Some(file_path) = picked else {
        return Ok(false);
    };
    let path = file_path_to_path(file_path, "save dialog")?;
    write_file_blocking(path, bytes).await?;
    Ok(true)
}

#[tauri::command]
pub(crate) async fn save_text_file_via_dialog(
    app: tauri::AppHandle,
    default_name: String,
    content: String,
) -> Result<bool, String> {
    let name = save_dialog_name(&default_name, "crabmate.txt");
    save_via_dialog(app, &name, content.into_bytes()).await
}

#[tauri::command]
pub(crate) async fn save_bytes_file_via_dialog(
    app: tauri::AppHandle,
    default_name: String,
    content_base64: String,
) -> Result<bool, String> {
    let name = save_dialog_name(&default_name, "image.png");
    // 先解码再弹框：解码失败（含超限）不该让用户白选一次路径。
    let bytes = decode_save_payload(&content_base64)?;
    save_via_dialog(app, &name, bytes).await
}

fn decode_save_payload(content_base64: &str) -> Result<Vec<u8>, String> {
    // base64 长度预检：别为一个注定被拒的输入先分配两倍内存。
    if content_base64.len() > MAX_SAVE_BYTES.saturating_mul(2) {
        return Err("save payload too large".to_string());
    }
    let bytes = decode_save_base64(content_base64)?;
    check_save_size(bytes.len())?;
    Ok(bytes)
}

fn decode_save_base64(s: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .map_err(|e| format!("invalid base64: {e}"))
}

#[tauri::command]
pub(crate) async fn pick_workspace_folder_via_dialog(
    app: tauri::AppHandle,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel::<Option<FilePath>>();
    app.dialog().file().pick_folder(move |picked| {
        let _ = tx.send(picked);
    });

    let picked = rx
        .await
        .map_err(|e| format!("pick folder dialog channel failed: {e}"))?;

    Ok(match picked {
        None => None,
        Some(file_path) => Some(
            file_path_to_path(file_path, "pick folder")?
                .to_string_lossy()
                .into_owned(),
        ),
    })
}

#[tauri::command]
pub(crate) async fn confirm_delete_session_via_dialog(
    app: tauri::AppHandle,
    message: String,
) -> Result<bool, String> {
    let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
    app.dialog()
        .message(message)
        .title("确认删除会话")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "删除".to_string(),
            "取消".to_string(),
        ))
        .show(move |confirmed| {
            let _ = tx.send(confirmed);
        });
    rx.await
        .map_err(|e| format!("confirm dialog channel failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use url::Url;

    #[test]
    fn save_dialog_basename_strips_path() {
        assert_eq!(save_dialog_basename("a/b/c.png"), "c.png");
        assert_eq!(save_dialog_basename("../x.png"), "x.png");
        assert!(save_dialog_basename("///").is_empty());
    }

    #[test]
    fn save_dialog_basename_keeps_cjk() {
        assert_eq!(save_dialog_basename("笔记/说明.txt"), "说明.txt");
        assert_eq!(save_dialog_basename("你好"), "你好");
    }

    /// 清洗后什么都不剩才走兜底：有名字时不能被兜底名盖掉用户的导出文件名。
    #[test]
    fn save_names_fall_back_only_when_nothing_survives_sanitising() {
        assert_eq!(save_dialog_name("notes/会话.md", "x.txt"), "会话.md");
        assert_eq!(save_dialog_name("", "x.txt"), "x.txt");
        assert_eq!(save_dialog_name("///", "x.txt"), "x.txt");
        // 全是非法字符：清洗完是空串，与「没给名字」等价。
        assert_eq!(save_dialog_name("<>", "x.txt"), "x.txt");
    }

    /// 边界：恰好等于上限放行，多一个字节即拒。
    #[test]
    fn save_size_is_capped_inclusively_at_the_limit() {
        assert!(check_save_size(0).is_ok());
        assert!(check_save_size(MAX_SAVE_BYTES).is_ok());
        assert!(check_save_size(MAX_SAVE_BYTES + 1).is_err());
    }

    #[test]
    fn a_file_url_becomes_a_local_path_and_a_remote_url_does_not() {
        let local = FilePath::Url(Url::parse("file:///tmp/x.txt").expect("用例应是合法 URL"));
        assert_eq!(
            file_path_to_path(local, "save dialog").expect("file: 可转换"),
            std::path::Path::new("/tmp/x.txt")
        );

        let remote = FilePath::Url(Url::parse("https://example.com/x").expect("用例应是合法 URL"));
        let error = file_path_to_path(remote, "pick folder").expect_err("非 file: 应拒绝");
        // 文案要能说清是哪个框出的问题：两个框共用这段转换。
        assert!(error.contains("pick folder"), "{error}");
        assert!(error.contains("non-file URL"), "{error}");
    }
}
