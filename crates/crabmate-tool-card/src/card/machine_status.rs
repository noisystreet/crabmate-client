//! 详情正文里的**机器状态行**剥离（原 `frontend/src/message_loading.rs`，#733 下沉）。
//!
//! 这些行是**数据层标记**（收口时写进 `reasoning_text` 的 `status: …`），不是工具输出：
//! 行首状态符与状态标签已经表达了同一件事，展开区再显示一行未本地化的英文，会让中文
//! 卡片中英混杂。判定与端无关（纯文本行过滤），所以与详情文本同处共享层——两端调
//! 同一个出口，不必各自记得剥一次。
//!
//! 三行的去留不同：
//! - `status: running`：只在**非** loading 态剥 —— loading 时它还是真的；非 loading 时
//!   它是「没走到收口」的残留（崩溃 / 旧版本写入的会话）。
//! - `status: stopped (user)` / `status: interrupted (stale)`：收口写的终态标记，恒剥。

/// 去掉渲染层不该出现的机器状态行；没有命中时原样返回（不重新拼行）。
#[must_use]
pub(super) fn strip_machine_status_lines(detail: &str, loading: bool) -> String {
    let has_machine_line = detail.contains("status: running")
        || detail.contains("status: stopped (user)")
        || detail.contains("status: interrupted (stale)");
    if !has_machine_line {
        return detail.to_string();
    }
    detail
        .lines()
        .filter(|line| {
            let t = line.trim();
            let running = t == "status: running";
            let terminal = t == "status: stopped (user)" || t == "status: interrupted (stale)";
            !((running && !loading) || terminal)
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_string()
}
