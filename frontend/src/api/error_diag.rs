//! 失败文案尾部的「排查尾巴」：发生时刻 / HTTP status / 会话 id。
//!
//! 为什么要有：这类错误用户能贴给维护者的只有气泡里那段文字。2026-12-19 的
//! `CONVERSATION_CONFLICT` 排查里，serve 日志没有 request_id（只有 WARN/ERROR 与
//! 自身时间戳），唯一能把界面文案与日志对上的就是**发生时刻**；「去查哪个会话」
//! 离不开 **conversation id**；**HTTP status** 区分「409 直接被拒」与「流里 SSE
//! error」——两条完全不同的代码路径。三样都拼在文案尾部，省得下次再靠复述与猜。
//!
//! 只补缺：HTTP 路径在 [`super::chat_stream`] 已拼过一次，经 `on_error` 闭包
//! 再走一次时同名字段不得重复。

/// 给 `msg` 追加缺失的排查字段：` [http=409] [conv=conv_…] [at=2026-12-19T13:49:45Z]`。
///
/// 每个字段只在「值非空」且「文案里还没有 `[key=`」时追加 —— 调用点在两层
/// （api 层与 `on_error` 闭包），重复调用必须幂等。
pub(crate) fn append_error_diag(
    msg: &mut String,
    http_status: Option<u16>,
    conversation_id: Option<&str>,
    at_utc: &str,
) {
    if let Some(s) = http_status.filter(|_| !msg.contains("[http=")) {
        msg.push_str(&format!(" [http={s}]"));
    }
    let conv = conversation_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|_| !msg.contains("[conv="));
    if let Some(c) = conv {
        msg.push_str(&format!(" [conv={c}]"));
    }
    let at = at_utc.trim();
    if !at.is_empty() && !msg.contains("[at=") {
        msg.push_str(&format!(" [at={at}]"));
    }
}

/// 当前 UTC 时刻的秒级 ISO 串：`2026-12-19T13:49:45Z`（毫秒对不上日志，截掉）。
///
/// 仅在 wasm 运行时可达（`js_sys::Date`），主机侧单测走 [`append_error_diag`] 的
/// 实参注入，不碰这里。
pub(crate) fn now_utc_second_iso() -> String {
    // to_iso_string() → "2026-12-19T13:49:45.123Z"（UTC，带毫秒）。
    let iso = js_sys::Date::new_0().to_iso_string();
    let s = iso.as_string().unwrap_or_default();
    let secs = s.get(..19).map(str::to_string).unwrap_or(s);
    format!("{secs}Z")
}

/// `on_error` 闭包用的便捷入口：SSE 流内 `error` 事件（HTTP 200）没有 status，
/// 只补 `[conv=…] [at=…]`（HTTP 路径的 `[http=…]` 已在 api 层拼过）。
pub(crate) fn append_ui_error_diag(msg: &mut String, conversation_id: Option<&str>) {
    append_error_diag(msg, None, conversation_id, &now_utc_second_iso());
}

#[cfg(test)]
mod tests {
    use super::append_error_diag;

    const RAW: &str =
        "会话已被其他请求更新，请重试本次提问 (CONVERSATION_CONFLICT) [request_id=cm-1]";

    #[test]
    fn appends_status_conv_and_time() {
        let mut m = RAW.to_string();
        append_error_diag(&mut m, Some(409), Some("conv_1797"), "2026-12-19T13:49:45Z");
        assert_eq!(
            m,
            format!("{RAW} [http=409] [conv=conv_1797] [at=2026-12-19T13:49:45Z]")
        );
    }

    #[test]
    fn second_pass_is_idempotent() {
        let mut m = RAW.to_string();
        append_error_diag(&mut m, Some(409), Some("conv_1797"), "2026-12-19T13:49:45Z");
        let first = m.clone();
        // `on_error` 闭包会再走一次（HTTP 路径的 status 已在 api 层拼过）。
        append_error_diag(&mut m, None, Some("conv_1797"), "2026-12-19T13:49:46Z");
        assert_eq!(m, first, "已存在的字段不得重复，也不得被后来的值改写");
    }

    #[test]
    fn omits_absent_values() {
        let mut m = String::from("boom");
        append_error_diag(&mut m, None, None, "   ");
        assert_eq!(m, "boom");
        let mut m = String::from("boom");
        append_error_diag(&mut m, None, Some("  "), "2026-12-19T13:49:45Z");
        assert_eq!(m, "boom [at=2026-12-19T13:49:45Z]");
    }
}
