//! 「可展开片段」的跨端结构与判定（issue #849 第二半）。
//!
//! 与 [`crate::message_card`] 同一取舍：**判定**共享，措辞与符号留端。这里只有两件东西：
//!
//! 1. 一段可展开的文本**该行内展开还是走浮层**（[`inline_ok`] + 两个阈值常量 —— 阈值必须单源，
//!    两端各写一个数就会出现「同一段输出在 Desktop 行内、在 TUI 浮层」这种对不上的观感）；
//! 2. **按 key 的开合表**（[`ExpandOpen`]）：key 的类型由端决定 —— TUI 用行的 `uid`（见
//!    `crates/crabmate-tui` 的 `state/line.rs`），Desktop 用段 key（`data-tui-fold-key`）。
//!
//! 描述符（种类 / 标题 / 默认开合）**刻意没有**：眼下只有 TUI 的「工具输出」一种读者，先加一层
//! 没人读的结构就是死字段（issue #656 里那三个 `raw`/`baseline`/`dirty` 的教训）。等第二个端
//! 真的要吃同一份时再抽。
//!
//! 不触碰 IO / Tauri / `web-sys` / `reqwest` / `tokio`（`crabmate-client-api` 边界）。

use std::collections::HashSet;
use std::hash::Hash;

/// 行内展开的**行数**上限：再多就别塞进 transcript 里了，交给浮层。
///
/// 6 是「一眼扫完」的量级（与 `DETAIL_TAIL_ROWS` 那种尾行读数无关，纯粹是可读性）。
pub const INLINE_MAX_LINES: usize = 6;

/// 行内展开的**单行宽**上限（按**字符**近似，宽字符只多不少）。
///
/// 行内展开会挤在正文列里（还要扣掉沟槽与前缀），超过这个宽度折行出来的块比正文还宽，
/// 反而不如浮层（那里有独立的 120 列上限）。
///
/// 用 `chars().count()` 而不是显示宽：本 crate 不带 `unicode-width` 依赖（见 `Cargo.toml`
/// 的边界说明），而这条线只是「别把正文撑爆」的粗判 —— 宽字符会更宽，但那只是更早走浮层，
/// 不是错误。
pub const INLINE_MAX_COLS: usize = 100;

/// 一段文本能不能**行内**展开：行数与**每行**字符数都不超过阈值才算可以。
///
/// 空文本算「可以」——判空是调用方的事（没有正文就不该有展开入口）。
#[must_use]
pub fn inline_ok(text: &str) -> bool {
    let mut lines = 0usize;
    for line in text.lines() {
        lines += 1;
        if lines > INLINE_MAX_LINES {
            return false;
        }
        if line.chars().count() > INLINE_MAX_COLS {
            return false;
        }
    }
    true
}

/// 按 key 记的开合表（`key` 的类型由端决定）。
///
/// 只提供**纯**动作：问一个 key 开没开、翻一个 key、收起一个无关的 key 列表。持久化不在这里
/// （开合态是「这一屏的意图」，不跨进程；真要持久化，键的归属得先过 storage-scope 那道门）。
#[derive(Debug, Clone)]
pub struct ExpandOpen<K: Eq + Hash> {
    open: HashSet<K>,
}

impl<K: Eq + Hash> Default for ExpandOpen<K> {
    fn default() -> Self {
        Self {
            open: HashSet::new(),
        }
    }
}

impl<K: Eq + Hash> ExpandOpen<K> {
    /// 这个 key 现在开着吗。
    pub fn is_open(&self, key: &K) -> bool {
        self.open.contains(key)
    }

    /// 翻一个 key，返回**切换之后**是否打开（`true` = 刚打开）。
    pub fn toggle(&mut self, key: K) -> bool {
        if self.open.remove(&key) {
            false
        } else {
            self.open.insert(key);
            true
        }
    }

    /// 收起一个 key（不存在时是空操作）。
    pub fn close(&mut self, key: &K) {
        self.open.remove(key);
    }

    /// 全部收起（切会话 / 清空 transcript 时用）。
    pub fn clear(&mut self) {
        self.open.clear();
    }

    /// 现在开着几个。
    #[must_use]
    pub fn len(&self) -> usize {
        self.open.len()
    }

    /// 一个都没开？
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_ok_counts_lines_and_columns() {
        assert!(inline_ok(""), "空串算可以（判空是调用方的事）");
        assert!(inline_ok("a\nb"));
        let six = ["x"; INLINE_MAX_LINES].join("\n");
        assert!(inline_ok(&six), "正好到上限仍可行内");
        let seven = ["x"; INLINE_MAX_LINES + 1].join("\n");
        assert!(!inline_ok(&seven), "行数超一条就交给浮层");

        let wide = "字".repeat(INLINE_MAX_COLS);
        assert!(inline_ok(&wide), "正好到上限仍可行内");
        let wider = "字".repeat(INLINE_MAX_COLS + 1);
        assert!(!inline_ok(&wider), "单行超宽就交给浮层");
    }

    #[test]
    fn the_open_table_toggles_and_clears() {
        let mut open: ExpandOpen<u64> = ExpandOpen::default();
        assert!(open.is_empty());
        assert!(!open.is_open(&7));

        assert!(open.toggle(7), "第一次是打开");
        assert!(open.is_open(&7));
        assert_eq!(open.len(), 1);

        assert!(!open.toggle(7), "再翻一次是关掉");
        assert!(!open.is_open(&7));

        open.toggle(1);
        open.toggle(2);
        open.close(&1);
        assert!(!open.is_open(&1), "close 收掉指定 key");
        assert!(open.is_open(&2), "别的 key 不受影响");

        open.clear();
        assert!(open.is_empty(), "clear 全收");
    }

    #[test]
    fn the_open_table_takes_any_key_type() {
        // Desktop 的段 key 是字符串；同一份结构两种 key 都能用（key 的类型由端定）。
        let mut open: ExpandOpen<String> = ExpandOpen::default();
        assert!(open.toggle("turn-3/run-1".to_string()));
        assert!(open.is_open(&"turn-3/run-1".to_string()));
    }
}
