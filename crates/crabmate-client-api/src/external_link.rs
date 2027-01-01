//! 外链 scheme 白名单：决定哪些 URL 可以交给系统处理器（#688）。
//!
//! 放在共享 crate 而不是各壳各写一份 —— 这条清单是**安全判定**，而 Desktop 壳的
//! `open_external_url` 命令与 Web UI 的点击拦截必须给出同一个答案。两份手写副本漂移的
//! 症状是「一边放行、一边拦住」，编译期没有任何信号。

/// 允许交给系统浏览器 / 邮件客户端 / 拨号器打开的 URL scheme。
///
/// 与 Tauri 的 `opener:allow-default-urls` 同一语义，但**不能**靠那条 capability 顶替：
/// 它约束的是 WebView 直接调插件 API，而壳自己的 `open_external_url` 命令去调 `opener()`
/// 时已经绕过了 ACL（见 `desktop-tauri/src-tauri/src/commands/external.rs` 的同名判定）。
///
/// 聊天区要渲染模型输出的 markdown：把 `file://` / `smb://` / `javascript:` 交给系统，
/// 等于让一次「渲染」变成一次「本地路径外发」。所以按**白名单**判，而不是排除法。
pub const EXTERNAL_LINK_SCHEMES: &[&str] = &["http", "https", "mailto", "tel"];

/// 绝对 URL 的 scheme（小写）；不是绝对 URL 时 `None`。
///
/// 不引 `url` crate：这里只关心「冒号前是不是合法 scheme」，规则固定为
/// `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`（RFC 3986 §3.1）。`mailto:a@b` 这类
/// 非层级 URL 也算，而 `/x:y`、`a/b:c`、`#c` 不是（相对路径 / 片段）。
pub fn external_link_scheme(url: &str) -> Option<String> {
    let (head, _) = url.split_once(':')?;
    if head.is_empty() || !head.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    if !head
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    Some(head.to_ascii_lowercase())
}

/// `url` 的 scheme 是否在 `allowed` 放行集里。
///
/// 「什么算 scheme、大小写怎么归一」只有一份（[`external_link_scheme`]），而**放行哪些**
/// 按壳分：Desktop 壳与 Web UI 用 [`EXTERNAL_LINK_SCHEMES`]（[`external_link_scheme_allowed`]），
/// TUI 只开 `http` / `https` —— 它把地址交给 `xdg-open` 一类本机程序，且远端会话会降级成
/// 剪贴板文本（见 `crates/crabmate-tui/src/tui_mode/links.rs`，issue #899）。
#[must_use]
pub fn external_link_scheme_in(url: &str, allowed: &[&str]) -> bool {
    external_link_scheme(url).is_some_and(|s| allowed.contains(&s.as_str()))
}

/// `url` 的 scheme 是否在 [`EXTERNAL_LINK_SCHEMES`] 里。
#[must_use]
pub fn external_link_scheme_allowed(url: &str) -> bool {
    external_link_scheme_in(url, EXTERNAL_LINK_SCHEMES)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只放行「能交给浏览器 / 邮件客户端 / 拨号器」的四种。
    ///
    /// 这是一条**安全**断言：`file:` 放进来就等于把本地路径交给系统处理器，`javascript:`
    /// 则是脚本执行面。两个壳（Desktop 命令 / Web 点击拦截）都走这里，所以改清单会先撞上它。
    #[test]
    fn only_handoff_schemes_are_allowed() {
        for allowed in [
            "http://127.0.0.1:8080/x",
            "HTTPS://example.com/page?q=1",
            "mailto:dev@example.com",
            "tel:+8613800000000",
        ] {
            assert!(external_link_scheme_allowed(allowed), "{allowed} 应放行");
        }
        for rejected in [
            "file:///etc/passwd",
            "smb://attacker/share",
            "javascript:alert(1)",
            "data:text/html,x",
            "vbscript:msgbox(1)",
            "/workspace/notes.md",
            "#section",
            "",
        ] {
            assert!(!external_link_scheme_allowed(rejected), "{rejected} 应拒绝");
        }
    }

    /// 更窄的放行集来自**同一份** scheme 解析（#899）：TUI 只开 `http` / `https`，
    /// 于是 `mailto:` / `tel:` 在两个集里答案不同，但「什么算 scheme、大小写怎么归一」是一致的。
    #[test]
    fn a_narrower_allow_set_only_changes_which_schemes_pass() {
        const WEB_ONLY: &[&str] = &["http", "https"];
        assert!(external_link_scheme_in("HTTPS://x", WEB_ONLY));
        assert!(external_link_scheme_in("http://127.0.0.1:8080", WEB_ONLY));
        assert!(!external_link_scheme_in("mailto:a@b", WEB_ONLY));
        assert!(!external_link_scheme_in("tel:+8613800000000", WEB_ONLY));
        assert!(external_link_scheme_allowed("mailto:a@b"));
        // 解析不受放行集影响：没有 scheme 的写法在两个集里都拒
        assert!(!external_link_scheme_in("example.com", WEB_ONLY));
        assert!(!external_link_scheme_in("/x:y", WEB_ONLY));
        assert!(!external_link_scheme_allowed("/x:y"));
    }

    /// 解析只认 RFC 3986 的 scheme 前缀：相对路径里的冒号与协议相对地址都不是 scheme。
    #[test]
    fn scheme_parsing_stops_at_relative_paths() {
        assert_eq!(external_link_scheme("HTTPS://x").as_deref(), Some("https"));
        assert_eq!(
            external_link_scheme("mailto:a@b").as_deref(),
            Some("mailto")
        );
        assert_eq!(external_link_scheme("a/b:c"), None);
        assert_eq!(external_link_scheme("//host:443/x"), None);
        assert_eq!(external_link_scheme("9live:x"), None);
        assert_eq!(external_link_scheme(":x"), None);
    }

    /// 空白与大小写：`HTTP` 与 `http` 是同一个 scheme，但带空格的「scheme」不是。
    #[test]
    fn scheme_parsing_is_case_insensitive_and_rejects_spaces() {
        assert_eq!(external_link_scheme("HtTp://x").as_deref(), Some("http"));
        assert_eq!(external_link_scheme("a b:c"), None);
    }
}
