//! 设置的**层次取值**（「谁赢」）：override ＞ user-data 已存值 ＞ `/status` 默认 ＞ 跟随。
//!
//! 「这一项此刻用的是哪一层的值」**只有这一处判定**（#896 之前两端各写一份：TUI
//! `tui_mode/settings.rs` 的 `effective_value`、Desktop `app_prefs.rs` 的
//! `status_bar_effective_model` / `status_bar_effective_llm_context_tokens`）。两个调用方：
//!
//! - TUI `tui_mode/settings.rs::effective_value` —— 三层全给（override / user-data /
//!   serve 默认），归一化是 `normalize_str`（空白 → `None`）；设置面板每行显示来源层。
//! - Desktop `frontend/src/app_prefs.rs::status_bar_effective_model` /
//!   `status_bar_effective_llm_context_tokens` —— 两层（Desktop 没有本进程 override，
//!   第一层恒 `None`），归一化各写（model 只 trim；context tokens 只认正数）。
//!
//! 这里只收**顺序判定与形状**：各字段对「空 / 缺」的语义不同（temperature 要
//! `0.0..=2.0`、context tokens 要正数、model 只 trim），所以 [`resolve_layer`] 只吃
//! **已经归一过**的 `Option<T>`。与 `chat_body` 那套出站取值规则是两件事：那边问
//! 「发不发这个键」，这边问「显示哪一层」。

/// 单字段生效值的来源层（面板行显示 / 状态栏取数用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// 本进程 override（如 TUI 的 `SessionPrefs` / 斜杠 / CLI；怎么标记由消费端定）。
    Override,
    /// serve user-data 已存值（跨端共享）。
    Stored,
    /// `/status?view=shell` 的 serve 默认（override 与 user-data 都没有时只读提示）。
    Default,
    /// 三层都没有 → 跟随 server。
    Follow,
}

/// 「值 + 它来自哪一层」。
///
/// [`resolve_layer`] 的产出恒满足：`Follow` ↔ `value: None`，其余三层 ↔ `value: Some(_)`。
/// 字段是 `pub`（消费端会直接构造，例如 TUI 面板的渲染用例），所以这只是**约定**而非类型
/// 层面的保证 —— 手写构造时不要造出 `Follow` + `Some(_)`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective<T> {
    pub layer: Layer,
    pub value: Option<T>,
}

/// 三层合成的顺序判定：`override` → `stored` → `default`，全空即 [`Layer::Follow`]。
///
/// 吃的是**归一过的**值：`None` = 这一层没有值（空串 / 空白 / 解析不出 / 0 都由调用方先折成
/// `None`）。这里不做 trim、不判空、不解析数字。
#[must_use]
pub fn resolve_layer<T>(
    override_value: Option<T>,
    stored: Option<T>,
    default: Option<T>,
) -> Effective<T> {
    if let Some(v) = override_value {
        return Effective {
            layer: Layer::Override,
            value: Some(v),
        };
    }
    if let Some(v) = stored {
        return Effective {
            layer: Layer::Stored,
            value: Some(v),
        };
    }
    match default {
        Some(v) => Effective {
            layer: Layer::Default,
            value: Some(v),
        },
        None => Effective {
            layer: Layer::Follow,
            value: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Effective, Layer, resolve_layer};

    /// 三层都给了 → 依次取 override / stored / default；全空 → Follow（且无值）。
    #[test]
    fn the_first_present_layer_wins() {
        assert_eq!(
            resolve_layer(Some("o"), Some("s"), Some("d")),
            Effective {
                layer: Layer::Override,
                value: Some("o")
            }
        );
        assert_eq!(
            resolve_layer(None, Some("s"), Some("d")),
            Effective {
                layer: Layer::Stored,
                value: Some("s")
            }
        );
        assert_eq!(
            resolve_layer(None, None, Some("d")),
            Effective {
                layer: Layer::Default,
                value: Some("d")
            }
        );
        assert_eq!(
            resolve_layer::<&str>(None, None, None),
            Effective {
                layer: Layer::Follow,
                value: None
            }
        );
    }

    /// `Follow` 恒无值、其余三层恒有值 —— `resolve_layer` 的构造保证，调用方不必再判。
    #[test]
    fn follow_never_carries_a_value() {
        let follow = resolve_layer::<u32>(None, None, None);
        assert_eq!(follow.layer, Layer::Follow);
        assert_eq!(follow.value, None);
        for e in [
            resolve_layer(Some(1), None, None),
            resolve_layer(None, Some(2), None),
            resolve_layer(None, None, Some(3)),
        ] {
            assert_ne!(e.layer, Layer::Follow);
            assert!(e.value.is_some(), "{e:?}");
        }
    }

    /// 泛型不限 `String`：状态栏的数字槽（context tokens）也用同一条顺序，不必先转字符串。
    #[test]
    fn numbers_go_through_the_same_order() {
        assert_eq!(
            resolve_layer(Some(64000_u32), Some(32000), None).layer,
            Layer::Override
        );
        assert_eq!(
            resolve_layer(None, Some(32000_u32), Some(64000)).value,
            Some(32000)
        );
    }
}
