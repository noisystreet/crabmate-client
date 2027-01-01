//! 设置输入的**保存期校验边界**（纯判定，无文案、无 IO）。
//!
//! 两端原本各写一份：TUI `tui_mode/settings.rs` 的 `is_valid_*`、Desktop
//! `app/settings/commit.rs` 的 `validate_*`，以及 `app/settings/sections.rs` 里内联的
//! api base 前缀判断 —— 边界靠注释「对齐 Desktop」维持，而 api base 那一条**已经分叉**
//! （TUI 大小写不敏感、Desktop 大小写敏感）。这里只收「边界 + 分类」：文案（i18n /
//! 终端中文）与「什么时候校验、要不要弹错」留端。

use crate::url::normalize_api_base;

/// 上下文窗口长度的上限（token 数）。超过就不接受保存。
pub const CONTEXT_TOKENS_MAX: u64 = 10_000_000;

/// 温度下限（含）。
pub const TEMPERATURE_MIN: f64 = 0.0;

/// 温度上限（含）。
pub const TEMPERATURE_MAX: f64 = 2.0;

/// 一个数字输入框的判定结论 —— 端内按它挑文案，共享层不出句子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberField {
    /// `trim` 后为空 = 未设置，两端都当合法。
    Empty,
    /// 合法值。
    Valid,
    /// 解析不出数字。
    Unparsable,
    /// 是数字但不在允许区间内（`inf` / `nan` 也归这一档，与 Desktop 原先「越界」那条
    /// 文案一致 —— 归到 `Unparsable` 会让 `inf` 的提示从「超出范围」变成「不是数字」）。
    OutOfRange,
}

/// 温度：`0.0..=2.0` 且 `is_finite`。
#[must_use]
pub fn temperature_input(raw: &str) -> NumberField {
    let t = raw.trim();
    if t.is_empty() {
        return NumberField::Empty;
    }
    match t.parse::<f64>() {
        Ok(n) if n.is_finite() && (TEMPERATURE_MIN..=TEMPERATURE_MAX).contains(&n) => {
            NumberField::Valid
        }
        Ok(_) => NumberField::OutOfRange,
        Err(_) => NumberField::Unparsable,
    }
}

/// 上下文窗口长度：`u64` 且 `<= [`CONTEXT_TOKENS_MAX`]`（`0` 可存，只是不随轮发送）。
#[must_use]
pub fn context_tokens_input(raw: &str) -> NumberField {
    let t = raw.trim();
    if t.is_empty() {
        return NumberField::Empty;
    }
    match t.parse::<u64>() {
        Ok(n) if n <= CONTEXT_TOKENS_MAX => NumberField::Valid,
        Ok(_) => NumberField::OutOfRange,
        Err(_) => NumberField::Unparsable,
    }
}

/// API 基址：空 = 未设置（合法）；否则必须被 [`normalize_api_base`] 认作绝对 `http(s)` 基址。
///
/// 判据取**同一份规范化**（大小写敏感、去尾斜杠）而不是另抄一条前缀比较 —— 否则会出现
/// 「保存时放行、出站时 normalize 返回空串」这种静默丢弃（TUI 原先放行 `HTTPS://x`，
/// 正是这一条）。
#[must_use]
pub fn api_base_is_valid(raw: &str) -> bool {
    let t = raw.trim();
    t.is_empty() || !normalize_api_base(t).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperature_accepts_the_closed_range() {
        assert_eq!(temperature_input("0.5"), NumberField::Valid);
        assert_eq!(
            temperature_input(" 0.7 "),
            NumberField::Valid,
            "trim 后解析"
        );
        assert_eq!(temperature_input("0"), NumberField::Valid, "左闭");
        assert_eq!(temperature_input("2.0"), NumberField::Valid, "右闭");
    }

    #[test]
    fn temperature_empty_means_unset() {
        assert_eq!(temperature_input(""), NumberField::Empty);
        assert_eq!(temperature_input("   "), NumberField::Empty);
    }

    #[test]
    fn temperature_out_of_range_vs_unparsable() {
        assert_eq!(temperature_input("2.1"), NumberField::OutOfRange);
        assert_eq!(temperature_input("-0.1"), NumberField::OutOfRange);
        // 非有限数落「越界」而不是「不是数字」：两端的文案分档由此不变。
        assert_eq!(temperature_input("inf"), NumberField::OutOfRange);
        assert_eq!(temperature_input("nan"), NumberField::OutOfRange);
        assert_eq!(temperature_input("abc"), NumberField::Unparsable);
    }

    #[test]
    fn context_tokens_bound_is_inclusive_and_shared() {
        assert_eq!(context_tokens_input(""), NumberField::Empty);
        assert_eq!(context_tokens_input("0"), NumberField::Valid, "0 可存");
        assert_eq!(
            context_tokens_input(&CONTEXT_TOKENS_MAX.to_string()),
            NumberField::Valid
        );
        assert_eq!(
            context_tokens_input(&(CONTEXT_TOKENS_MAX + 1).to_string()),
            NumberField::OutOfRange
        );
        assert_eq!(context_tokens_input("12abc"), NumberField::Unparsable);
        assert_eq!(context_tokens_input("-1"), NumberField::Unparsable);
    }

    #[test]
    fn api_base_follows_the_normalizer() {
        assert!(api_base_is_valid(""));
        assert!(api_base_is_valid("   "));
        assert!(api_base_is_valid("http://127.0.0.1:8080"));
        assert!(api_base_is_valid("https://api.example.com/v1"));
        assert!(api_base_is_valid("  https://api.example.com/v1  "), "trim");
        assert!(!api_base_is_valid("ftp://x"));
        assert!(!api_base_is_valid("example.com/v1"), "缺少 http(s):// 前缀");
        assert!(!api_base_is_valid("localhost:8080"));
        // 大小写敏感：`normalize_api_base` 不认大写 scheme，校验不能比它宽
        //（否则保存时放行、出站时被 normalize 丢掉）。
        assert!(!api_base_is_valid("HTTPS://example.com"));
    }
}
