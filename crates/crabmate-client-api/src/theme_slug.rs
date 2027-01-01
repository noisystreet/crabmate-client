//! 主题 slug 的**名字表**（纯命名，无 IO）。
//!
//! 名字两端各列过一遍：Web（`frontend/src/app_prefs.rs` 的 `THEME_SLUGS` / `THEME_CSS_SLUGS`）
//! 与 TUI（`tui_mode/palette.rs` 的 `THEME_NAMES` / `THEME_OPTIONS`）。加一个主题要改
//! `frontend/themes/<slug>.css` **和两处名字表** —— 漏在 Web 那侧只是选不到，漏在 TUI 那侧是
//! `CM_TUI_THEME=<新名>` 被当未知名忽略（症状像「终端不认这个主题」）。
//!
//! 这里只管**名字**：颜色值不搬（`scripts/check-token-mirrors.sh` 已把 TUI palette 逐槽钉在
//! `styles/tokens.css` / `themes/*.css` 上），TUI 与 Web 的**呈现差异**也不搬
//! （终端拿不到 OS 明暗 ⇒ `system` 只是偏好层的取值；终端另有透明底与旧默认深色两个自家名字）。

/// 可写在 `<html data-theme>` 上的 CSS 预设 slug（**不含** `system`）。
///
/// 深色基线 `crabmate-dark` 由 `styles/tokens.css` 的 `:root` 提供（无独立 CSS 文件），
/// 其余各有 `frontend/themes/<slug>.css`。
pub const THEME_CSS_SLUGS: &[&str] = &[
    "crabmate-dark",
    "crabmate-light",
    "material-dark",
    "high-contrast-dark",
    "shadcn-dark",
    "shadcn-light",
];

/// 「跟随 OS 明暗」的偏好值：只存在于偏好层，**绝不**写进 `data-theme`。
pub const THEME_SYSTEM: &str = "system";

/// 偏好里可选的主题（含 [`THEME_SYSTEM`]）：**`system` 在首项，其后就是 [`THEME_CSS_SLUGS`]**。
///
/// 两张表只差这一项 —— 由 `pref_slugs_are_the_css_slugs_plus_system` 钉住（加主题时漏改
/// 任一张就红）。
pub const THEME_SLUGS: &[&str] = &[
    "system",
    "crabmate-dark",
    "crabmate-light",
    "material-dark",
    "high-contrast-dark",
    "shadcn-dark",
    "shadcn-light",
];

/// 默认主题：偏好缺失或非法值（含**已废弃的旧 slug**：`light` / `dark` / `material` /
/// `high-contrast` / `shadcn`）时的回退。
pub const DEFAULT_THEME_SLUG: &str = "shadcn-light";

/// 归一化一个偏好值：`trim` 后命中 [`THEME_SLUGS`] 就原样返回，否则回退
/// [`DEFAULT_THEME_SLUG`]。
///
/// **不**折叠大小写、**不**认旧 slug 的同义词 —— 那些是已废弃的取值，回退到默认比替用户猜
/// 一个近义主题更诚实（猜错会静默换掉用户的界面配色）。
#[must_use]
pub fn normalize_theme_slug(raw: &str) -> String {
    let t = raw.trim();
    if THEME_SLUGS.contains(&t) {
        t.to_string()
    } else {
        DEFAULT_THEME_SLUG.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 两张表只差首项 `system`；`system` 绝不在 CSS 表里（写进 `data-theme` 会让
    /// `[data-theme]` 规则全落空）。
    #[test]
    fn pref_slugs_are_the_css_slugs_plus_system() {
        assert_eq!(THEME_SLUGS[0], THEME_SYSTEM);
        assert_eq!(&THEME_SLUGS[1..], THEME_CSS_SLUGS);
        assert!(!THEME_CSS_SLUGS.contains(&THEME_SYSTEM));
    }

    #[test]
    fn the_default_is_one_of_the_css_slugs() {
        assert!(THEME_CSS_SLUGS.contains(&DEFAULT_THEME_SLUG));
    }

    #[test]
    fn normalize_keeps_known_slugs_and_falls_back_for_old_or_unknown_ones() {
        assert_eq!(normalize_theme_slug(" crabmate-dark \n"), "crabmate-dark");
        assert_eq!(normalize_theme_slug("system"), THEME_SYSTEM);
        for old in [
            "light",
            "dark",
            "material",
            "high-contrast",
            "shadcn",
            "",
            "nope",
        ] {
            assert_eq!(normalize_theme_slug(old), DEFAULT_THEME_SLUG, "{old}");
        }
    }

    /// 命名约定：每个 CSS slug 以 `-light` / `-dark` 收尾 —— `theme_css_is_light` 按后缀判
    /// 明暗（Android 壳据此切状态栏图标）。新增一个不带后缀的 slug 就会让它判错。
    #[test]
    fn every_css_slug_carries_a_lightness_suffix() {
        for s in THEME_CSS_SLUGS {
            assert!(s.ends_with("-light") || s.ends_with("-dark"), "{s}");
        }
    }
}
