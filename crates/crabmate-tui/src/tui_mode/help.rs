//! `/help`：命令来自共享条目表，TUI 专属的键位与区域操作在这里补；产出是一层**可滚动浮层**
//! （旧版往 transcript 灌三十条 200~600 字符的长句，把对话顶走且事后无法回看）。
//!
//! 三条分工（与 `crabmate_client_api::help` 的模块文档同一口径）：
//!
//! - **命令 + usage + 摘要**：`crabmate_client_api::help`，与 Desktop 同一份，按
//!   [`Surface::Tui`] 过滤 —— 各端能敲哪些命令由 `slash_caps` 决定，这里不另立名单；
//! - **键位**：`hotkey_docs`（TUI 的 `F6` / `Ctrl+T` 在 Web 上不存在，不共享）；
//! - **区域操作**：会话栏 / 工作区树的键盘导航，Web 是鼠标，没有共同形态。

use crabmate_client_api::help as api_help;
use crabmate_client_api::slash_caps::Surface;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use super::LaneApp;
use super::hotkeys::{self, HotkeyGroup};
use super::state::UiState;
use super::text::{ITEM_SEP, wrap_display, wrap_items};

/// 左列宽度：最长 usage 是 `/copy [assistant|user|path|code]`（32 列）。数值取共享层的
/// `help::LEFT_COL` —— Desktop 的 `/help` 用同一个数，各写一份就会一边改一边不改。
pub(super) const USAGE_COL: usize = api_help::LEFT_COL;

/// 右列起点（= 左列渲染宽：2 空格前缀 + `USAGE_COL`）。折行的续行缩进到这里，
/// 与右列首行对齐 —— 续行从行首顶格开始就分不清它属于哪一条。
///
/// 左列若超出 `USAGE_COL`（`left_cell` 按实际宽画、不再补齐）续行会偏到左面，
/// 对齐随之退化；`usage_column_fits_the_longest_entry` 守着现有条目不会长到那一步。
pub(super) const RIGHT_INDENT: usize = 2 + USAGE_COL;

/// 判定散在别的模块、没有热键条目的键（快捷键分组之外的那些）。
const MISC_KEYS_LINE: &str = "其它键：Ctrl+G 行导航（折叠 / 工具详情）· PgUp/PgDn 翻页 · Ctrl+End 回底部 · 回合中 Enter 排队发送";

/// 分区域操作（会话栏 / 连接 / 工作区 / 审批 / 澄清）。只写「在哪按什么」，长尾规则进 docs。
const AREA_LINES: &[(&str, &str)] = &[
    (
        "会话栏",
        "↑↓ 选 · Enter 用 · n 新建 · r 刷新 · Del 删除（再确认）",
    ),
    (
        "连接",
        "左栏下半列出全部 serve 连接（单条也显示，> 为当前）",
    ),
    (
        "工作区树",
        "↑↓ 选 · Enter/→ 展开 · ← 收起/回父 · r 刷新 · Tab 回输入",
    ),
    (
        "项目切换",
        "p 从项目池选择/切换 · ↑↓ 选 · Enter 切换 · r 刷新",
    ),
    ("审批浮层", "Enter 一次 · a 始终 · Esc/n 拒绝"),
    (
        "澄清问卷",
        "Tab/↑↓ 换题 · Enter 提交 · Esc 收起（等于没答）· F7 重开",
    ),
];

/// 左列的渲染文本：前置 2 空格 + 按**显示宽度**补到 `USAGE_COL` 列。
///
/// 补齐规则在共享层（`crabmate_client_api::help::left_cell`）—— Desktop 的 `/help` 正文用的是
/// 同一个函数。各写一份就会一边按字符数补、一边按显示宽度补，而 `format!("{left:<col$}")`
/// 按字符数补，汉字占两格，`/workspace [<路径>|off]` 这类含中文的 usage 会把右列顶歪。
fn left_cell(left: &str) -> String {
    api_help::left_cell(left, USAGE_COL)
}

/// 浮层的非正文行数：**只有上下边框** —— 标题画在边框上、没有独立页脚行。
///
/// 算多了会让 `take(view)` 多取几行、被 `Paragraph` 按 inner 高度裁掉，表现为
/// 「滚到最底也看不到最后两行」。
const OVERLAY_CHROME_ROWS: u16 = 2;

/// `/help` 浮层的滚动状态。**只存 `scroll`**：正文总行数随终端宽度变（右列要折行），
/// 存一份就会在 resize 之后变成一个越界的上限（「滚到底还差几行」或「多滚出一屏空白」），
/// 所以总行数每次由 [`help_display_rows`] 从当前宽度现算（与 `detail_scroll_bounds` 同一手法）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelpOverlay {
    pub(super) scroll: usize,
}

/// 帮助正文的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HelpRow {
    /// 分组标题（渲染成 accent 色）。
    Group(&'static str),
    /// 左列 + 右列（命令 / 摘要、区域 / 按键、键组 / 键位）。
    Pair { left: String, right: String },
    /// 整行说明（无左列）。
    Note(String),
    /// 右列折行后的续行：缩进 [`RIGHT_INDENT`]、颜色与右列同 —— 它是上一条的剩余部分，
    /// 不是新条目。
    Cont(String),
}

/// 浮层可见的正文行数：渲染与按键共用这一处算式（两处各算一次就会「滚不到底」）。
pub(super) fn help_view_rows(screen_h: u16) -> usize {
    usize::from(screen_h.saturating_sub(OVERLAY_CHROME_ROWS)).max(1)
}

/// 帮助正文的**逻辑**表（未折行）：命令 → 快捷键 → 区域操作。
///
/// 渲染与按键都不直接用它的行数 —— 那是 [`help_display_rows`] 按内框宽度折行之后的事。
/// 每次调用现建（约 35 行、无 IO），不缓存：帮助是**静态表**，为它留一份状态只会多一个
/// 与宽度 / 语言环境脱钩的失效点。
#[must_use]
pub(super) fn help_rows() -> Vec<HelpRow> {
    let mut rows = Vec::new();
    rows.push(HelpRow::Group("命令 / commands"));
    for e in api_help::entries(Surface::Tui) {
        rows.push(HelpRow::Pair {
            left: e.usage.to_string(),
            right: e.summary.to_string(),
        });
    }
    rows.push(HelpRow::Group("快捷键 / keys"));
    for group in HotkeyGroup::ALL {
        rows.push(HelpRow::Pair {
            left: group.label().to_string(),
            right: hotkeys::group_line(group).to_string(),
        });
    }
    rows.push(HelpRow::Note(MISC_KEYS_LINE.to_string()));
    rows.push(HelpRow::Group("区域操作 / panes"));
    for (area, keys) in AREA_LINES {
        rows.push(HelpRow::Pair {
            left: (*area).to_string(),
            right: (*keys).to_string(),
        });
    }
    rows
}

/// 浮层内框宽（正文矩形去掉左右边框）：**折行宽度的唯一来源**。
///
/// 渲染与按键都从它取宽度 —— 两边各减一次边框，改边框时就会「渲染折了、按键没折」，
/// 滚动上界随即对不上。
fn help_inner_width(area: Rect) -> usize {
    usize::from(area.width.saturating_sub(2))
}

/// 帮助正文按**内框宽度**折行后的显示行（渲染与滚动上界共用这一份）。
///
/// 为什么必须折：右列原文动辄 200~600 字符（一个热键分组的 `键 动作 · 键 动作 …` 全在
/// 一行），而 `/help` 的 `Paragraph` 不折行 —— 超出内框的部分被直接裁掉，用户看到的是
/// 一句半截话。
///
/// 折法两条：
/// - 右列按 [`ITEM_SEP`] **分项**装行（一项不劈开），整项超过剩余列数才硬折；
/// - 续行缩进 [`RIGHT_INDENT`]，与右列首行对齐。
fn help_display_rows(width: usize) -> Vec<HelpRow> {
    let mut out = Vec::new();
    for row in help_rows() {
        match row {
            HelpRow::Group(title) => out.push(HelpRow::Group(title)),
            // 整行说明本来就是缩进 2 列的一整句，同样按 2 列缩进折。
            // 折点落在空格上时续行会带一个前导空格（显得多缩一列），裁掉。
            HelpRow::Note(text) => {
                let pieces = wrap_display(&text, width.saturating_sub(2).max(1));
                for piece in pieces.iter().map(|p| p.trim()) {
                    if !piece.is_empty() {
                        out.push(HelpRow::Note(piece.to_string()));
                    }
                }
            }
            HelpRow::Pair { left, right } => push_wrapped_pair(&mut out, left, right, width),
            // 逻辑表里没有续行；真传进来就原样保留。
            cont @ HelpRow::Cont(_) => out.push(cont),
        }
    }
    out
}

/// 一条 `Pair` 的折行：首行带左列，余下的片段是缩进到 [`RIGHT_INDENT`] 的续行。
fn push_wrapped_pair(out: &mut Vec<HelpRow>, left: String, right: String, width: usize) {
    let avail = width.saturating_sub(RIGHT_INDENT);
    if avail == 0 {
        // 内框比左列还窄（不现实的终端）：退回不折，与旧行为一致 ——
        // `wrap_display(_, 0)` 返回空表，会把右列整条折没，比裁掉更糟。
        out.push(HelpRow::Pair { left, right });
        return;
    }
    let mut pieces = wrap_items(&right, ITEM_SEP, avail).into_iter();
    out.push(HelpRow::Pair {
        right: pieces.next().unwrap_or_default(),
        left,
    });
    // 续行同样裁前导空白（硬折可能恰好落在空格后面），空的片段连行都不占。
    for piece in pieces {
        let piece = piece.trim();
        if !piece.is_empty() {
            out.push(HelpRow::Cont(piece.to_string()));
        }
    }
}

impl UiState {
    /// `/help`：打开浮层。**不再**往 transcript 灌行 —— 那正是「看一次顶走三十行、想再看
    /// 又要再顶一次」的来源。
    pub(super) fn show_help(&mut self) {
        // 与 `/detail` 互斥：两个都是占主区的只读浮层，叠着画只会互相盖住。
        self.detail = None;
        self.help = Some(HelpOverlay { scroll: 0 });
    }
}

/// 绘制帮助浮层（`render.rs` 的 body 分支调用）。
///
/// 占满正文区：`/help` 是「查一眼就走」的模态，切成小框会让本就不宽的行更挤。可见行数
/// 与 [`help_view_rows`]、折行与 [`help_display_rows`] 各是同一份 —— 渲染与按键各算
/// 一遍就是「滚不到底」或「多滚出一屏空白」的来源。
pub(super) fn render_help_overlay(frame: &mut Frame, st: &UiState, area: Rect) {
    let Some(overlay) = st.help.as_ref() else {
        return;
    };
    let pal = &st.palette;
    // 先清字形再铺主题底色：浅色主题下否则会和底下正文视觉重叠（与审批 / 澄清浮层同处理）。
    frame.render_widget(Clear, area);
    super::render::paint_bg(frame, area, pal.overlay_bg);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(pal.border))
        .title(Span::styled(
            " 帮助 · Esc 关闭 · ↑↓/PgUp/PgDn 滚动 ",
            Style::new().fg(pal.accent).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    // 折行宽必须等于 `Paragraph` 真正拿到的内框宽，否则折出来的行照样被裁。
    debug_assert_eq!(usize::from(inner.width), help_inner_width(area));
    // 行模型按**内框宽**折行：`Paragraph` 自己不折，超宽的部分会被默默裁掉。
    let rows = help_display_rows(help_inner_width(area));
    let view = help_view_rows(area.height);
    let max = rows.len().saturating_sub(view);
    let scroll = overlay.scroll.min(max);
    let lines: Vec<Line<'static>> = rows
        .into_iter()
        .skip(scroll)
        .take(view)
        .map(|row| match row {
            HelpRow::Group(title) => Line::from(Span::styled(
                title.to_string(),
                Style::new().fg(pal.accent).add_modifier(Modifier::BOLD),
            )),
            HelpRow::Pair { left, right } => Line::from(vec![
                // 左列淡色、右列正文色：与状态行「label / value」同一套层级，扫读时才分得开。
                Span::styled(left_cell(&left), Style::new().fg(pal.muted)),
                Span::styled(right, Style::new().fg(pal.fg)),
            ]),
            // 续行只缩进、不带左列：它属于上一条。
            HelpRow::Cont(text) => Line::from(Span::styled(
                format!("{}{text}", " ".repeat(RIGHT_INDENT)),
                Style::new().fg(pal.fg),
            )),
            HelpRow::Note(text) => Line::from(Span::styled(
                format!("  {text}"),
                Style::new().fg(pal.muted),
            )),
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

// 显式生命周期（不用 `impl LaneApp<'_>`）：与 `detail.rs` / `approve.rs` 同一理由 ——
// lizard 的 C 词法器会把 `'_` 当成未闭合的字符字面量，把后面所有函数体吞进同一个函数。
impl<'a> LaneApp<'a> {
    /// 帮助浮层开着时接管按键；返回 `true` = 这个键归浮层。
    ///
    /// 与 [`Self::consume_detail_key`] 同一条口径：模态期间**一律吃掉**其它键 —— 浮层盖住
    /// 主区，字符漏进输入框就是「关掉之后发现多了几句莫名其妙的话」。
    pub(super) fn consume_help_key(&mut self, key: &KeyEvent) -> bool {
        if self.st.help.is_none() {
            return false;
        }
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
            self.st.help = None;
            return true;
        }
        // 几何取自**渲染层回写的正文矩形**（与 `detail_view_bounds` 同口径）：浮层画在
        // 正文区里，用整屏高度会让 `max_scroll` 偏大 —— 滚到底时尾部内容还在屏外。
        let area = self.st.body_area.unwrap_or_else(|| {
            let (w, h) = self.last_size;
            Rect::new(0, 0, w, h.saturating_sub(6))
        });
        let view = help_view_rows(area.height);
        // 总行数按**当前宽度**现算：右列折行后行数会变，存下的旧值在 resize 后就是错的。
        let total = help_display_rows(help_inner_width(area)).len();
        let Some(overlay) = self.st.help.as_mut() else {
            return true;
        };
        let max = total.saturating_sub(view);
        // **先**夹回合法区间再按键：resize（尤其变宽 → 总行数变少）后 `scroll` 会停在旧宽度
        // 下的越界值，不夹就是「按 PgUp 没反应」—— 先 `-view` 再夹又弹回 max。
        overlay.scroll = overlay.scroll.min(max);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                overlay.scroll = overlay.scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                overlay.scroll = overlay.scroll.saturating_add(1);
            }
            KeyCode::PageUp => overlay.scroll = overlay.scroll.saturating_sub(view),
            KeyCode::PageDown => overlay.scroll = overlay.scroll.saturating_add(view),
            KeyCode::Home => overlay.scroll = 0,
            KeyCode::End => overlay.scroll = max,
            _ => {}
        }
        overlay.scroll = overlay.scroll.min(max);
        true
    }
}

#[cfg(test)]
mod tests {
    use crabmate_client_api::slash_caps::{Surface, supported};
    use ratatui::layout::Rect;
    use unicode_width::UnicodeWidthStr;

    use super::{
        AREA_LINES, HelpRow, RIGHT_INDENT, USAGE_COL, help_display_rows, help_inner_width,
        help_rows, help_view_rows,
    };

    /// `/help` 的命令清单必须覆盖本端**每一个**能敲的共享 head。
    ///
    /// 清单来自共享条目表（不再手写字面量），本用例钉的是「按 Surface::Tui 过滤后仍覆盖
    /// 全部 head」—— 加 head 忘了补条目时，共享层与这里都会红。
    #[test]
    fn help_lists_every_tui_head() {
        let lefts: Vec<String> = help_rows()
            .into_iter()
            .filter_map(|r| match r {
                HelpRow::Pair { left, .. } => Some(left),
                _ => None,
            })
            .collect();
        for head in supported(Surface::Tui) {
            let needle = format!("/{}", head.as_str());
            assert!(
                lefts.iter().any(|l| l.starts_with(&needle)),
                "/help 命令清单漏了 {needle}"
            );
        }
    }

    /// 可见行数必须**等于内框高度**，且滚到底要能看见最后一行；行数还随宽度变（右列要折行）。
    ///
    /// 回归要点：`OVERLAY_CHROME_ROWS` 曾按「边框 + 标题 + 页脚」算成 4，实际只有上下边框
    /// 占行（标题画在边框上），于是 `take(view)` 多取两行被 `Paragraph` 裁掉 —— 表现为
    /// 「滚到最底也看不到最后两行」。
    #[test]
    fn scrolling_to_the_end_reveals_the_last_row() {
        for (w, screen_h) in [(40u16, 8u16), (80, 24), (80, 40)] {
            let rows = help_display_rows(help_inner_width(Rect::new(0, 0, w, screen_h)));
            let view = help_view_rows(screen_h);
            // 内框 = 地区高 - 上下边框（与渲染侧的 `block.inner` 同口径）。
            let inner = usize::from(screen_h.saturating_sub(2)).max(1);
            assert_eq!(
                view, inner,
                "可见行数必须等于内框高度（screen_h={screen_h}）"
            );
            let max = rows.len().saturating_sub(view);
            let shown: Vec<_> = rows.iter().skip(max).take(view).collect();
            assert_eq!(
                shown.last().copied(),
                rows.last(),
                "滚到底必须能看见最后一行（w={w} screen_h={screen_h}）"
            );
        }
    }

    /// `/help` 不再往 transcript 写行（旧行为是灌三十条，把上下文顶走且不可回看）。
    #[test]
    fn opening_help_does_not_touch_the_transcript() {
        use std::sync::mpsc;

        use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

        let client = test_client();
        let mut prefs = test_prefs();
        let (ui_tx, ui_rx) = mpsc::channel();
        let (job_tx, _job_rx) = mpsc::channel();
        let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

        let before = app.st.lines.len();
        app.st.show_help();
        assert!(app.st.help.is_some(), "浮层要打开");
        assert_eq!(app.st.lines.len(), before, "/help 不该再往 transcript 写行");
    }

    /// 左列宽度要容得下最长的那条 usage / 区域名，否则右列被顶歪 —— 对齐一失效就退回「文字墙」。
    ///
    /// 按**显示宽度**量（汉字占两格），不是字符数：最长那条 `/copy [assistant|user|path|code]`
    /// 正好 32 列，而中文 usage 的字符数与显示宽度差着若干列。
    #[test]
    fn usage_column_fits_the_longest_entry() {
        let width = |s: &str| UnicodeWidthStr::width(s);
        for e in crabmate_client_api::help::entries(Surface::Tui) {
            assert!(
                width(e.usage) < USAGE_COL,
                "{} 超出左列宽度 {USAGE_COL}，右列会错位",
                e.usage
            );
        }
        for (area, _) in AREA_LINES {
            assert!(width(area) < USAGE_COL, "区域名 {area} 超出左列宽度");
        }
    }

    /// 每对行的左列渲染后**恒为同一列宽**：含中文的 usage 与纯 ASCII 的必须对齐。
    ///
    /// 回归要点：曾用 `{left:<USAGE_COL$}` 按字符数补齐，而汉字占两格 ——
    /// `/workspace [<路径>|off]` 那一行的右列因此被推右，扫读时整表参差。
    #[test]
    fn pair_cells_align_by_display_width() {
        for left in [
            "/help",
            "/workspace [<路径>|off]",
            "/conv <子命令>",
            "会话栏",
        ] {
            let cell = super::left_cell(left);
            assert_eq!(
                UnicodeWidthStr::width(cell.as_str()),
                2 + USAGE_COL,
                "{left} 的左列渲染宽度必须是 2 + {USAGE_COL}"
            );
            assert!(cell.ends_with(' '), "{left} 的左列必须给右列留出间距");
        }
    }

    /// 显示行的纯文本（含缩进 / 左列补齐）：宽度与内容断言都按它量。
    fn display_text(row: &HelpRow) -> String {
        match row {
            HelpRow::Group(title) => (*title).to_string(),
            HelpRow::Pair { left, right } => format!("{}{}", super::left_cell(left), right),
            HelpRow::Cont(text) => format!("{}{text}", " ".repeat(RIGHT_INDENT)),
            HelpRow::Note(text) => format!("  {text}"),
        }
    }

    /// **显示行一条都不许超出内框宽**。
    ///
    /// 回归要点：右列原文动辄 200~600 字符（一个热键分组的 `键 动作 · 键 动作 …` 全在
    /// 一行），而 `/help` 的 `Paragraph` 不折行 —— 超出的部分被直接裁掉，用户看到的
    /// 就是一句半截话。
    #[test]
    fn display_rows_fit_the_inner_width() {
        for width in [40usize, 60, 78, 120] {
            for row in help_display_rows(width) {
                let text = display_text(&row);
                let w = UnicodeWidthStr::width(text.as_str());
                assert!(w <= width, "「{text}」{w} 列，超出内框 {width}：{row:?}");
            }
        }
    }

    /// 内容字符的多重集（去掉空白与 `·` 分隔符）：折行只该重排它们，不该改它们。
    fn content_chars(text: &str) -> Vec<char> {
        let mut chars: Vec<char> = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '·')
            .collect();
        chars.sort_unstable();
        chars
    }

    /// 折行只换行、不丢字：显示行的内容字符与逻辑表**逐字相同**（比多重集）。
    ///
    /// 空白与 `·` 分隔符不比 —— 装行本来就会重排它们；内容少一个字就是真丢了。
    #[test]
    fn wrapping_keeps_every_content_char() {
        let logical: String = help_rows().iter().map(display_text).collect();
        for width in [40usize, 78, 200] {
            let shown: String = help_display_rows(width).iter().map(display_text).collect();
            assert_eq!(
                content_chars(&shown),
                content_chars(&logical),
                "内框 {width} 折行丢了字"
            );
        }
    }

    /// 内框窄到**不比左列宽**时退回不折（旧行为）：不 panic、不丢字、也不该折出续行。
    ///
    /// 守的是 `push_wrapped_pair` 的 `avail == 0` 早退：少了它 `wrap_display(_, 0)`
    /// 返回空表，右列会被整条折没（比裁掉更糟）。
    #[test]
    fn an_inner_width_without_room_for_the_right_column_keeps_rows_whole() {
        let logical: String = help_rows().iter().map(display_text).collect();
        for width in [0usize, 10, RIGHT_INDENT] {
            let shown = help_display_rows(width);
            assert!(
                !shown.iter().any(|r| matches!(r, HelpRow::Cont(_))),
                "内框 {width} 不该折出续行"
            );
            let text: String = shown.iter().map(display_text).collect();
            assert_eq!(
                content_chars(&text),
                content_chars(&logical),
                "内框 {width} 丢了字"
            );
        }
    }

    /// 装得下的**一整个条目**不许被劈到两行上（`Ctrl+W 进工作区目录树` 得整体在一行）。
    ///
    /// 宽内框（200 列）下每一项都装得下，所以断言它们原样出现；窄内框下装不下的长项
    /// 仍会被硬折（不得已），那时至少 `display_rows_fit_the_inner_width` 守着不出界。
    #[test]
    fn wrapping_keeps_a_fitting_item_on_one_row() {
        let joined: String = help_display_rows(200)
            .iter()
            .map(display_text)
            .collect::<Vec<_>>()
            .join("\n");
        for group in super::HotkeyGroup::ALL {
            for item in super::hotkeys::group_items(group) {
                assert!(joined.contains(&item), "内框 200 把「{item}」劈开了");
            }
        }
    }

    /// resize 之后 `scroll` 可能停在旧宽度下的越界值 —— 那次 `PgUp` 必须「按了就动」。
    ///
    /// 回归要点：夹取只写在 match **之后**时，越界的 `scroll` 先 `-view` 又被夹回 `max`，
    /// 表现是「按半天 PgUp 画面不动」。
    #[test]
    fn page_up_moves_after_the_overlay_gets_wider() {
        use std::sync::mpsc;

        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

        let client = test_client();
        let mut prefs = test_prefs();
        let (ui_tx, ui_rx) = mpsc::channel();
        let (job_tx, _job_rx) = mpsc::channel();
        let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
        app.st.show_help();

        // 窄内框：折行多、`End` 停在一个很大的 scroll 上。
        let narrow = Rect::new(0, 0, 40, 12);
        app.st.body_area = Some(narrow);
        app.consume_help_key(&KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        assert!(
            app.st.help.expect("浮层还在").scroll > 0,
            "窄内框下 End 应该滚下去"
        );

        // 换个宽得多的内框：总行数变少，旧 scroll 越界。
        let wide = Rect::new(0, 0, 200, 12);
        app.st.body_area = Some(wide);
        app.consume_help_key(&KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
        let view = help_view_rows(wide.height);
        let total = help_display_rows(help_inner_width(wide)).len();
        let max = total.saturating_sub(view);
        assert!(max > 0, "200 列下也得有可滚的余量（否则这条用例是空转）");
        assert_eq!(
            app.st.help.expect("浮层还在").scroll,
            max.saturating_sub(view),
            "PgUp 必须立刻上移一页，而不是被旧 scroll 夹回 max 原地不动"
        );
    }
}
