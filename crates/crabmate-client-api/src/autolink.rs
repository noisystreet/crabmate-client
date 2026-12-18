//! 正文里的裸 `http(s)://` 地址扫描（纯逻辑，无 IO / DOM）。
//!
//! 两端口径同源（#737 ①）：Desktop 的 pulldown 事件改写 / 流式行内渲染，与 TUI 的
//! md 行内字符流，都从这里取「第一条地址的字节区间」。改这里 = 同时改两端。
//!
//! # 口径（合并前两端各写一份，`#737` 的 P0 对照表给出差异清单）
//!
//! - **链前边界**：前一字符必须是「非 ASCII 字母数字且非 `_`」——`xhttps://x` 不算地址
//!   （Desktop 原有规则；TUI 原先无此门，会从 `https` 处命中）。
//! - **host 首字符**：ASCII 字母数字 / `[`（IPv6 字面量）/ 非 ASCII 非停用符；只有
//!   scheme 没有正文（`https://` 后面直接断开）不算地址。
//! - **地址体**：黑名单（停用符见 [`is_url_stop`]，含全角标点）；尾部再把句子的标点
//!   剥掉——`.` `,` `:` `;` `!` `?` 恒剥，`]` / `}` 只在**不配平**时剥。
//! - **括号按深度配平**：`…/Rust_(lang)` 的 `)` 属于地址，`(见 https://x.com)` 的那个
//!   不属于；配平为 0 时遇到 `)` 即地址结束（Desktop 原先只按计数剥尾部）。
//!
//! TUI 侧原先「`]` 尾部无条件剥 + `'` 收进地址 + 地址体放行 `{` `}`」的几处，按上表
//! 统一后行为有变化：`…/a[1]` 与 `…/{id}` 现在是完整地址，`foo('https://x')` 的地址
//! 不再把引号带进去。

const HTTP: &str = "http://";
const HTTPS: &str = "https://";

/// `s[from..]` 里第一条 http(s) 地址的字节区间 `(start, end)`（左闭右开）。
///
/// 没有地址时返回 `None`。`from` 不在字符边界上时按字符边界向后找。
#[must_use]
pub fn next_http_url(s: &str, from: usize) -> Option<(usize, usize)> {
    let mut from = from;
    while from < s.len() {
        // 调用方给的是字节位置，可能落在多字节字符中间（`&s[from..]` 会 panic）：
        // 往后挪到下一个字符边界再找，与文档承诺一致。
        if !s.is_char_boundary(from) {
            from += 1;
            continue;
        }
        let start = from + find_scheme_rel(&s[from..])?;
        if url_start_ok(s, start)
            && let Some(end) = url_end(s, start)
        {
            return Some((start, end));
        }
        from = start.saturating_add(1);
    }
    None
}

/// `s[i..]` 以一条 http(s) 地址**开头**时返回它的字节终点（不含）。
///
/// 与 [`next_http_url`] 的区别是 `start == i` 的硬约束：流式行内渲染是逐字符前进的，
/// 它问的是「**这个位置**是不是地址的开头」，不是「后面哪里有一条」。
#[must_use]
pub fn http_url_end_at(s: &str, i: usize) -> Option<usize> {
    let (start, end) = next_http_url(s, i)?;
    (start == i).then_some(end)
}

/// `s[start..]` 以 `http(s)://` 开头时返回 scheme 的长度（`https` 先判：否则 `http`
/// 会抢先命中）。
///
/// 单独导出：调用方还要判「scheme 之后至少有一个字符」（`https://` 自身不是地址）。
#[must_use]
pub fn scheme_len_at(s: &str, start: usize) -> Option<usize> {
    let rest = s.get(start..)?;
    if starts_with_ignore_ascii(rest, HTTPS) {
        Some(HTTPS.len())
    } else if starts_with_ignore_ascii(rest, HTTP) {
        Some(HTTP.len())
    } else {
        None
    }
}

fn find_scheme_rel(s: &str) -> Option<usize> {
    let mut i = 0usize;
    while i < s.len() {
        if scheme_len_at(s, i).is_some() {
            return Some(i);
        }
        i += s[i..].chars().next()?.len_utf8();
    }
    None
}

/// 链前边界：前一个字符不能是字母数字或 `_`（`xhttps://…`、`foo_https://…` 不算地址）。
fn url_start_ok(s: &str, start: usize) -> bool {
    s[..start]
        .chars()
        .next_back()
        .is_none_or(|prev| !prev.is_ascii_alphanumeric() && prev != '_')
}

fn starts_with_ignore_ascii(s: &str, prefix: &str) -> bool {
    let sb = s.as_bytes();
    let pb = prefix.as_bytes();
    sb.len() >= pb.len() && sb[..pb.len()].eq_ignore_ascii_case(pb)
}

/// scheme 之后的地址体，返回含尾随标点在内的字节终点。
fn url_end(s: &str, start: usize) -> Option<usize> {
    let scheme_len = scheme_len_at(s, start)?;
    let body_start = start + scheme_len;
    let first = s.get(body_start..)?.chars().next()?;
    if !host_start_ok(first) {
        return None;
    }
    let end = trim_trailing(s, body_start, scan_body(s, body_start));
    (end > body_start).then_some(end)
}

/// host 首字符：ASCII 字母数字 / `[`（IPv6）/ 非 ASCII 的非停用符。
fn host_start_ok(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '[' || (!c.is_ascii() && !is_url_stop(c))
}

/// 从 `body_start` 扫到地址结束（含结束时停下的那个字节之前的一切）。
///
/// 括号按深度走：`(` 加深，深度为 0 时遇到 `)` 即地址到此为止——`(见 https://x.com)`
/// 的 `)` 是句子的，而 `…/Rust_(lang)` 的 `)` 是地址的。
fn scan_body(s: &str, body_start: usize) -> usize {
    let mut depth = 0i32;
    let mut end = body_start;
    for (off, ch) in s[body_start..].char_indices() {
        if is_url_stop(ch) {
            break;
        }
        match ch {
            '(' => depth += 1,
            ')' if depth == 0 => break,
            ')' => depth -= 1,
            _ => {}
        }
        end = body_start + off + ch.len_utf8();
    }
    end
}

/// 地址的终止字符：空白、控制字符，以及会切断地址的引号 / 尖括号 / 全角标点。
///
/// 全角标点必须单列：`见 https://x.com，然后` 里那个逗号不属于地址，而
/// `char::is_ascii_punctuation` 不认识它。`'` 也算停用符——否则 `foo('https://x')`
/// 会把右引号收进地址。
fn is_url_stop(ch: char) -> bool {
    ch.is_whitespace()
        || ch.is_control()
        || matches!(ch, '<' | '>' | '"' | '\'' | '`' | '\\' | '|' | '^')
        || matches!(
            ch,
            '，' | '。'
                | '、'
                | '；'
                | '：'
                | '！'
                | '？'
                | '（'
                | '）'
                | '【'
                | '】'
                | '「'
                | '」'
                | '『'
                | '』'
                | '《'
                | '》'
                | '〈'
                | '〉'
                | '…'
                | '—'
                | '～'
                | '·'
        )
}

/// 剥掉地址尾部的句子标点：`见 https://x.com.` 里的句号是句子的，不是地址的。
///
/// `]` / `}` 只在**不配平**时剥：`…/a[1]` 的两个都属于地址，`…/a]` 那个不是。
fn trim_trailing(s: &str, body_start: usize, mut end: usize) -> usize {
    while let Some(ch) = s.get(body_start..end).and_then(|t| t.chars().next_back()) {
        let drop = match ch {
            '.' | ',' | ':' | ';' | '!' | '?' => true,
            ']' => unmatched_close(s, body_start, end, '[', ']'),
            '}' => unmatched_close(s, body_start, end, '{', '}'),
            _ => false,
        };
        if !drop {
            break;
        }
        end -= ch.len_utf8();
    }
    end
}

fn unmatched_close(s: &str, start: usize, end: usize, open: char, close: char) -> bool {
    let slice = &s[start..end];
    let n_open = slice.chars().filter(|&ch| ch == open).count();
    let n_close = slice.chars().filter(|&ch| ch == close).count();
    n_close > n_open
}

#[cfg(test)]
mod tests {
    use super::{http_url_end_at, next_http_url, scheme_len_at};

    fn url_of(s: &str) -> Option<&str> {
        let (a, b) = next_http_url(s, 0)?;
        Some(&s[a..b])
    }

    #[test]
    fn finds_https_in_prose() {
        assert_eq!(
            url_of("见 https://example.com/path 尾"),
            Some("https://example.com/path")
        );
    }

    #[test]
    fn strips_trailing_period() {
        assert_eq!(url_of("https://example.com."), Some("https://example.com"));
    }

    #[test]
    fn strips_unmatched_paren() {
        assert_eq!(url_of("(https://example.com)"), Some("https://example.com"));
    }

    #[test]
    fn keeps_balanced_paren_in_path() {
        let s = "https://en.wikipedia.org/wiki/Foo_(bar)";
        assert_eq!(url_of(s), Some(s));
    }

    #[test]
    fn rejects_javascript_scheme() {
        assert!(next_http_url("javascript:alert(1)", 0).is_none());
    }

    #[test]
    fn rejects_glued_to_identifier() {
        assert!(next_http_url("xhttps://example.com", 0).is_none());
    }

    #[test]
    fn prefix_at_index() {
        let s = "见 https://example.com";
        let i = s.find("https").expect("scheme");
        assert_eq!(http_url_end_at(s, i), Some(s.len()));
        assert!(http_url_end_at(s, 0).is_none());
    }

    #[test]
    fn scheme_is_case_insensitive() {
        let s = "HTTPS://EXAMPLE.COM/Path";
        assert_eq!(url_of(s), Some(s));
    }

    #[test]
    fn scheme_length_counts_the_longer_one_first() {
        assert_eq!(scheme_len_at("https://x", 0), Some(8));
        assert_eq!(scheme_len_at("http://x", 0), Some(7));
        assert_eq!(scheme_len_at("htp://x", 0), None);
        assert_eq!(scheme_len_at("https://x", 1), None);
    }

    #[test]
    fn keeps_cjk_path() {
        let s = "https://example.com/文档";
        assert_eq!(url_of(s), Some(s));
    }

    #[test]
    fn cjk_period_is_not_part_of_url() {
        assert_eq!(
            url_of("https://example.com/文档。"),
            Some("https://example.com/文档")
        );
    }

    #[test]
    fn ipv6_literal() {
        let s = "http://[::1]/health";
        assert_eq!(url_of(s), Some(s));
    }

    /// 全角停用符的全集（Desktop 原先只认收尾的六七个，`…` `—` `（` 会吃进地址）。
    #[test]
    fn full_width_punctuation_cuts_the_url() {
        for (text, want) in [
            ("https://x.com/文档…", "https://x.com/文档"),
            ("https://x.com/a—b", "https://x.com/a"),
            ("https://x.com/a（注）", "https://x.com/a"),
            ("见 https://x.com，然后呢", "https://x.com"),
        ] {
            assert_eq!(url_of(text), Some(want), "输入：{text}");
        }
    }

    /// 配平为 0 时遇到 `)` 即结束（Desktop 原先按计数只剥尾部，中间那个 `)` 会留在地址里）。
    #[test]
    fn unmatchable_close_paren_ends_scan_mid_url() {
        assert_eq!(url_of("https://x.com/a)b"), Some("https://x.com/a"));
    }

    /// `[1]` 这样的引用标记属于地址；单个未配平的 `]` 才剥。
    #[test]
    fn square_brackets_follow_the_balance_rule() {
        assert_eq!(url_of("https://x.com/a[1]"), Some("https://x.com/a[1]"));
        assert_eq!(url_of("见 https://x.com/a]"), Some("https://x.com/a"));
    }

    /// 花括号由地址体放行，尾部按配平剥（TUI 原先无条件剥尾部 `}`，会把 `{id}` 剁掉）。
    #[test]
    fn curly_braces_follow_the_balance_rule() {
        assert_eq!(url_of("https://x.com/{id}"), Some("https://x.com/{id}"));
        assert_eq!(url_of("https://x.com/a}"), Some("https://x.com/a"));
    }

    /// 引号是停用符：`foo('https://x')` 的地址不带右引号（TUI 原先会把 `'` 收进地址）。
    #[test]
    fn a_quote_never_enters_the_url() {
        assert_eq!(url_of("foo('https://x.com')"), Some("https://x.com"));
    }

    /// 只有 scheme、没有正文：`https://` 后面直接断开，按普通文本处理。
    #[test]
    fn bare_scheme_without_a_body_is_not_a_url() {
        assert!(next_http_url("格式是 https:// 开头", 0).is_none());
        assert!(next_http_url("https://", 0).is_none());
        assert!(next_http_url("https://。", 0).is_none());
    }

    /// `from` 落在多字节字符中间：按字符边界向后找，不许 panic。
    #[test]
    fn a_mid_character_from_lands_on_the_next_boundary() {
        let s = "见 https://x.com";
        assert_eq!(next_http_url(s, 1), next_http_url(s, 0));
        assert_eq!(http_url_end_at(s, 1), None, "起点不在地址开头");
    }

    /// `from` 落在第一条地址之后时，从那里找下一条（TUI 的 push_plain 逐条推进）。
    #[test]
    fn scans_past_the_first_url() {
        let s = "一 https://a.com 二 https://b.com 三";
        let (_, end) = next_http_url(s, 0).expect("first");
        let (a, b) = next_http_url(s, end).expect("second");
        assert_eq!(&s[a..b], "https://b.com");
    }
}
