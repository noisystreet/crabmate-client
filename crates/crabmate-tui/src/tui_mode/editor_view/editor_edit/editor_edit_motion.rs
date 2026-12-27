//! 普通模式与只读光标的**词移动**、行首非空白与行内找字符：`w` `b` `e` `^` `f<c>` `t<c>`。
//!
//! 纯函数：`&[String]` + `(row, col)` → 新 `(row, col)`。编辑态（`raw` 原文行）与只读光标
//! （`lines`，tab 已展开）共用同一份 —— 两处各写一套词边界，迟早长歪。
//!
//! 与 vim 的差异（刻意简化，写在这里免得下次照着 vim 对表）：
//!
//! - 词 = 「空白 / 词字符（字母数字下划线）/ 其它标点」三类里的**同一类连续串**；
//! - `w` 跨行落**下一行行首**（vim 落下一个词首或首非空白）；
//! - `b` 跨行落上一行**最后一个字符**；
//! - `e` 落词尾，后面没有词就不动；
//! - 不做 `W` / `B` / `E`：`w` 已经按「同类串」切，vim 里 `W` 那套「非空白串」的区分在这里落不出差别。

/// 词类：连续同类字符算一个词。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class_of(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

/// 一行的字符数组（越界行当空行）。
fn chars_of(lines: &[String], row: usize) -> Vec<char> {
    lines
        .get(row)
        .map(|l| l.chars().collect())
        .unwrap_or_default()
}

/// `w` / `b` / `e` 三种词步。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui_mode::editor_view) enum WordStep {
    Forward,
    Back,
    End,
}

/// `n` 个词步之后的 `(行, 列)`：到文首 / 文末就不动（越界仍由 `clamp` 收）。
pub(in crate::tui_mode::editor_view) fn word_step(
    lines: &[String],
    row: usize,
    col: usize,
    n: usize,
    step: WordStep,
) -> (usize, usize) {
    match step {
        WordStep::Forward => word_forward(lines, row, col, n),
        WordStep::Back => word_back(lines, row, col, n),
        WordStep::End => word_end(lines, row, col, n),
    }
}

fn word_forward(lines: &[String], row: usize, col: usize, n: usize) -> (usize, usize) {
    let (mut r, mut c) = (row, col);
    for _ in 0..n.max(1) {
        let chars = chars_of(lines, r);
        let next = next_word_start(&chars, c);
        if next < chars.len() {
            c = next;
        } else if r + 1 < lines.len() {
            r += 1;
            c = 0;
        } else {
            break;
        }
    }
    (r, c)
}

fn word_back(lines: &[String], row: usize, col: usize, n: usize) -> (usize, usize) {
    let (mut r, mut c) = (row, col);
    for _ in 0..n.max(1) {
        let chars = chars_of(lines, r);
        match prev_word_start(&chars, c) {
            Some(p) => c = p,
            None if r > 0 => {
                r -= 1;
                c = chars_of(lines, r).len().saturating_sub(1);
            }
            None => break,
        }
    }
    (r, c)
}

fn word_end(lines: &[String], row: usize, col: usize, n: usize) -> (usize, usize) {
    let (mut r, mut c) = (row, col);
    for _ in 0..n.max(1) {
        let chars = chars_of(lines, r);
        match next_word_end(&chars, c) {
            Some(e) => c = e,
            None if r + 1 < lines.len() => {
                r += 1;
                c = next_word_end(&chars_of(lines, r), 0).unwrap_or(0);
            }
            None => break,
        }
    }
    (r, c)
}

/// 行内从 `from` 往后**下一个词首**的下标；`chars.len()` = 这一行没有下一个词（该换行了）。
fn next_word_start(chars: &[char], from: usize) -> usize {
    let mut i = from.min(chars.len());
    let Some(first) = chars.get(i) else {
        return chars.len();
    };
    let cls = class_of(*first);
    if cls != Class::Space {
        while i < chars.len() && class_of(chars[i]) == cls {
            i += 1;
        }
    }
    while i < chars.len() && class_of(chars[i]) == Class::Space {
        i += 1;
    }
    i
}

/// 行内从 `from` 往前**上一个词首**；`None` = 这一行前面没有词（该往上一行走）。
fn prev_word_start(chars: &[char], from: usize) -> Option<usize> {
    let mut i = from.min(chars.len());
    while i > 0 && class_of(chars[i - 1]) == Class::Space {
        i -= 1;
    }
    if i == 0 {
        return None;
    }
    i -= 1;
    // 跳过空白之后 `chars[i]` 一定不是空白，按它的类往回吃到词首。
    let cls = class_of(chars[i]);
    while i > 0 && class_of(chars[i - 1]) == cls {
        i -= 1;
    }
    Some(i)
}

/// 行内从 `from` 之后**下一个词尾**（至少前进一格）；`None` = 这一行后面没有词。
fn next_word_end(chars: &[char], from: usize) -> Option<usize> {
    let mut i = from + 1;
    while i < chars.len() && class_of(chars[i]) == Class::Space {
        i += 1;
    }
    let cls = class_of(*chars.get(i)?);
    while i + 1 < chars.len() && class_of(chars[i + 1]) == cls {
        i += 1;
    }
    Some(i)
}

/// `^`：行内第一个非空白字符（空行 / 全空白落 0）。
pub(in crate::tui_mode::editor_view) fn first_non_blank(lines: &[String], row: usize) -> usize {
    lines
        .get(row)
        .and_then(|l| l.chars().position(|c| !c.is_whitespace()))
        .unwrap_or(0)
}

/// `f<c>` / `t<c>`：行内 `col` 之后第 `nth` 个 `target` 的列。
///
/// `till`（`t`）= 停在它前一格；找不到给 `None`（光标不动 —— vim 那边是响铃，这里没有铃）。
pub(super) fn find_char(
    lines: &[String],
    row: usize,
    col: usize,
    target: char,
    nth: usize,
    till: bool,
) -> Option<usize> {
    let chars = chars_of(lines, row);
    let mut seen = 0usize;
    for (i, c) in chars.iter().enumerate().skip(col + 1) {
        if *c != target {
            continue;
        }
        seen += 1;
        if seen == nth.max(1) {
            return Some(if till { i.saturating_sub(1) } else { i });
        }
    }
    None
}

impl super::EditorEdit {
    /// `w` / `b` / `e`：直接落到 `(row, col)`（越界由 `handle` 的 `clamp` 收）。
    pub(super) fn word_move(&mut self, n: usize, step: WordStep) {
        let (row, col) = word_step(&self.raw, self.row, self.col, n, step);
        self.row = row;
        self.col = col;
    }

    /// `^`：行内第一个非空白字符。
    pub(super) fn goto_first_non_blank(&mut self) {
        self.col = first_non_blank(&self.raw, self.row);
    }

    /// `f<c>` / `t<c>`：没找到就不动光标。
    pub(super) fn find_in_line(&mut self, target: char, nth: usize, till: bool) {
        if let Some(col) = find_char(&self.raw, self.row, self.col, target, nth, till) {
            self.col = col;
        }
    }
}
