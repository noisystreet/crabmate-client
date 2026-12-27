//! （下面这段原文随搬迁保留：它写的「两条纪律」与正文形状，是本模块唯一的实现依据。）
//!
//! 变更集正文的**过渡期**解析（#320 / Wave 2.1）。
//!
//! 把 `GET /workspace/changelog` 返回的那段 Markdown 里的文件清单抽成结构化条目，供弹窗
//! 分区展示、以及「点路径在 IDE 打开」使用。
//!
//! # 这是临时实现，**不是**契约
//!
//! 该接口至今只回 Markdown（`WorkspaceChangelogResponse` = `{revision, markdown, error}`），
//! 没有结构化字段。本模块因此去解析服务端 `src/cm_tool_fs/changelist.rs::format_inner`
//! 拼出来的正文；而那个函数拼标题与「新建 / 已删除」标注时用的是**中文字面量**，属于服务端
//! 的内部实现细节 —— 它改一句话，这里的匹配就失效。
//!
//! 因此两条纪律：
//!
//! 1. **解析失败不报错、不清空**：找不到清单标题就返回空表，调用方照旧整段渲染正文
//!    （= 引入本模块之前的行为）；
//! 2. **契约一旦给出结构化 changelog，本模块整体删除**。不要把这些标题字面量写进设计文档
//!    或其他模块，也不要让调用方从解析结果反推服务端语义。
//!
//! # 可解析依据（服务端正文的实测形状）
//!
//! ~~~text
//! [会话工作区变更集] ……（首行说明）
//!
//! ### 已触碰路径（按首次写入顺序）
//! - src/a.rs
//! - src/b.rs
//!
//! ### 相对「会话内首次触碰」基线的 unified diff 摘要
//! （大文件或路径过多时可能截断……）
//!
//! #### `src/a.rs`
//! ```diff
//! ……（unified diff）
//! ```
//!
//! #### `src/b.rs` （新建）
//! ```diff
//! ……（unified diff）
//! ```
//! ~~~
//!
//! 三个必须照抄的口径：
//!
//! - 文件清单 = 标题下那些 `- <相对路径>` 行，顺序即「首次写入顺序」，**不带**变更类型；
//! - 变更类型只出现在差异块标题上：`#### `path`` 后接 `（新建）` / `（已删除）`，都没有
//!   就是修改；
//! - 服务端按字符预算截断差异块时，会留下「… 尚有路径未展示…」，于是清单里的某个路径
//!   **没有**差异块。此时它的类型是**未知**，不是修改 —— 见 [`ChangelistFileKind::Unmarked`]。
//!
//! # 为什么在这一层
//!
//! 纯字符串规则，不碰信号 / DOM / IO / 时钟 —— 解析只有一份口径，Web 的变更集弹窗与
//! TUI 的 changelog 只读视图都读它。原先住在 `frontend/src/domain/changelist.rs`（那里的
//! `scripts/check-domain-purity.sh` 保证它是纯规则），消费者从**一个变两个**之后下沉到
//! 这里（issue #845 项 3）—— 两端各留一份必然漂移。前端那个文件现在只是 `pub use` 转发。

use std::collections::{HashMap, HashSet};

/// 变更类型。
///
/// [`Self::Unmarked`] 不是「没变化」，而是「清单里有这个路径、但正文没给出可判定的差异块」
/// （服务端按字符预算裁掉了）。调用方应把它当作「类型未知」展示，**不要**并进修改组。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangelistFileKind {
    /// 差异块标题带「（新建）」：会话内首次触碰时文件不存在。
    Added,
    /// 差异块标题带「（已删除）」：会话内首次触碰后这个路径被删掉了。
    Deleted,
    /// 有差异块但无标注：修改。
    Modified,
    /// 清单里有、但没有差异块（被截断），类型无法判定。
    Unmarked,
}

/// 变更集里的一个文件条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangelistFile {
    /// 工作区相对路径，逐字取自正文（不归一化、不加前缀）。
    pub path: String,
    pub kind: ChangelistFileKind,
}

/// 服务端 `format_inner` 写死在正文里的清单标题（**服务端内部字面量，非契约**）。
const PATH_LIST_HEADING: &str = "### 已触碰路径（按首次写入顺序）";
/// 单个路径的差异块标题前缀，形如 ``#### `src/a.rs` ``。
const DIFF_BLOCK_HEADING_PREFIX: &str = "#### ";
/// 差异块标题上的「新建」标注（含全角括号）。
const NOTE_ADDED: &str = "（新建）";
/// 差异块标题上的「已删除」标注（含全角括号）。
const NOTE_DELETED: &str = "（已删除）";
/// 清单项的列表前缀。
const BULLET_PREFIX: &str = "- ";
/// 围栏代码块标记（差异块正文都在 ``` 之间，其中的 `####` 不是标题）。
const FENCE: &str = "```";

/// 解析变更集正文，得到按「首次写入顺序」排列的文件条目。
///
/// 任何一处对不上服务端形状（找不到清单标题、清单为空、正文是别的 Markdown）都返回空表，
/// 由调用方回落到「整段渲染正文」。空表**不是**错误。
#[must_use]
pub fn parse_changelist_markdown(markdown: &str) -> Vec<ChangelistFile> {
    let mut rest = markdown.lines();
    let found_heading = rest
        .by_ref()
        .any(|line| line.trim_end() == PATH_LIST_HEADING);
    if !found_heading {
        return Vec::new();
    }
    let paths = collect_listed_paths(rest);
    if paths.is_empty() {
        return Vec::new();
    }
    let kinds = collect_block_kinds(markdown);
    paths
        .into_iter()
        .map(|path| ChangelistFile {
            kind: kinds
                .get(path.as_str())
                .copied()
                .unwrap_or(ChangelistFileKind::Unmarked),
            path,
        })
        .collect()
}

/// 从清单标题之后开始收集 `- <路径>` 行；遇到下一个标题（`#` 开头）即停。
///
/// 重复路径只保留首次出现的那条（服务端按插入顺序去重，这里再兜一层，避免正文漂移时
/// 渲染出重复行）。
fn collect_listed_paths<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    let mut seen: HashSet<&'a str> = HashSet::new();
    for line in lines {
        let trimmed = line.trim_end();
        if trimmed.starts_with('#') {
            break;
        }
        if trimmed.is_empty() {
            continue;
        }
        let Some(path) = trimmed.strip_prefix(BULLET_PREFIX) else {
            // 形状漂移：清单区里出现非列表行，就此收手（保留已收到的部分）。
            break;
        };
        let path = path.trim();
        if path.is_empty() || !seen.insert(path) {
            continue;
        }
        paths.push(path.to_string());
    }
    paths
}

/// 扫描全文的差异块标题，得到 `path → 变更类型`。
///
/// 只在围栏之外识别 ``#### `…` ``：差异块正文是 ``` 包起来的多行内容，里面完全可能出现
/// 长得像标题的行。
fn collect_block_kinds(markdown: &str) -> HashMap<String, ChangelistFileKind> {
    let mut kinds: HashMap<String, ChangelistFileKind> = HashMap::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with(FENCE) {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix(DIFF_BLOCK_HEADING_PREFIX) else {
            continue;
        };
        if let Some((path, kind)) = parse_diff_block_heading(rest) {
            kinds.entry(path).or_insert(kind);
        }
    }
    kinds
}

/// 解析 `` `path` `` 与其后的标注，得到路径与变更类型。
///
/// 标题里没有成对的撇号（不是差异块标题）时返回 `None`。
fn parse_diff_block_heading(rest: &str) -> Option<(String, ChangelistFileKind)> {
    let rest = rest.trim_start();
    let body = rest.strip_prefix('`')?;
    let (path, tail) = body.split_once('`')?;
    if path.is_empty() {
        return None;
    }
    let kind = if tail.contains(NOTE_ADDED) {
        ChangelistFileKind::Added
    } else if tail.contains(NOTE_DELETED) {
        ChangelistFileKind::Deleted
    } else {
        ChangelistFileKind::Modified
    };
    Some((path.to_string(), kind))
}

#[cfg(test)]
mod tests {
    use super::{ChangelistFile, ChangelistFileKind, parse_changelist_markdown};

    /// 与服务端 `format_inner` 同形的正文片段（含围栏、空行与末尾换行）。
    fn sample_body(blocks: bool) -> String {
        let mut s = String::from(
            "[会话工作区变更集] 下列路径为本会话内工具写入所触碰的工作区相对路径。\n\n\
             ### 已触碰路径（按首次写入顺序）\n\
             - src/a.rs\n\
             - src/b.rs\n\
             - docs/gone.md\n\n\
             ### 相对「会话内首次触碰」基线的 unified diff 摘要\n\
             （大文件或路径过多时可能截断；完整内容请以 `read_file` 为准。）\n\n",
        );
        if blocks {
            s.push_str(
                "#### `src/a.rs`\n\
                 ```diff\n\
                 --- a/src/a.rs\n\
                 +++ b/src/a.rs\n\
                 @@ -1 +1 @@\n\
                 -fn a() {}\n\
                 +fn a() { let _ = 1; }\n\
                 ```\n\n\
                 #### `src/b.rs` （新建）\n\
                 ```diff\n\
                 --- a/src/b.rs\n\
                 +++ b/src/b.rs\n\
                 @@ -0,0 +1 @@\n\
                 +fn b() {}\n\
                 ```\n\n\
                 #### `docs/gone.md` （已删除）\n\
                 ```diff\n\
                 --- a/docs/gone.md\n\
                 +++ b/docs/gone.md\n\
                 @@ -1 +0,0 @@\n\
                 -old\n\
                 ```\n",
            );
        }
        s
    }

    fn pair(path: &str, kind: ChangelistFileKind) -> ChangelistFile {
        ChangelistFile {
            path: path.to_string(),
            kind,
        }
    }

    #[test]
    fn parses_every_kind_in_list_order() {
        let parsed = parse_changelist_markdown(&sample_body(true));
        assert_eq!(
            parsed,
            vec![
                pair("src/a.rs", ChangelistFileKind::Modified),
                pair("src/b.rs", ChangelistFileKind::Added),
                pair("docs/gone.md", ChangelistFileKind::Deleted),
            ]
        );
    }

    /// 服务端截断差异块后，清单里剩下的路径**没有**块 —— 类型未知，不能算修改。
    #[test]
    fn paths_without_diff_block_are_unmarked_not_modified() {
        let parsed = parse_changelist_markdown(&sample_body(false));
        assert_eq!(
            parsed,
            vec![
                pair("src/a.rs", ChangelistFileKind::Unmarked),
                pair("src/b.rs", ChangelistFileKind::Unmarked),
                pair("docs/gone.md", ChangelistFileKind::Unmarked),
            ]
        );
    }

    #[test]
    fn partially_truncated_body_keeps_known_kinds() {
        let body = "\
             ### 已触碰路径（按首次写入顺序）\n\
             - src/a.rs\n\
             - src/b.rs\n\n\
             ### 相对「会话内首次触碰」基线的 unified diff 摘要\n\n\
             #### `src/a.rs`\n\
             ```diff\n\
             --- a/src/a.rs\n\
             +++ b/src/a.rs\n\
             @@ -1 +1 @@\n\
             -x\n\
             +y\n\
             ```\n\n\
             … 尚有路径未展示（已达 session_workspace_changelist_max_chars≈1000 上限）…\n";
        let parsed = parse_changelist_markdown(body);
        assert_eq!(
            parsed,
            vec![
                pair("src/a.rs", ChangelistFileKind::Modified),
                pair("src/b.rs", ChangelistFileKind::Unmarked),
            ]
        );
    }

    #[test]
    fn empty_and_foreign_markdown_yield_no_entries() {
        assert!(parse_changelist_markdown("").is_empty());
        assert!(parse_changelist_markdown("# 随便一段 Markdown\n\n- 不是变更集\n").is_empty());
        assert!(parse_changelist_markdown("[会话工作区变更集] 只有首行说明").is_empty());
    }

    #[test]
    fn heading_without_bullets_yields_no_entries() {
        let body = "### 已触碰路径（按首次写入顺序）\n\n### 相对「会话内首次触碰」基线的 unified diff 摘要\n";
        assert!(parse_changelist_markdown(body).is_empty());
    }

    /// 清单只跨越到下一个标题为止：摘要区里的列表行不是文件。
    #[test]
    fn list_stops_at_the_next_heading() {
        let body = "\
             ### 已触碰路径（按首次写入顺序）\n\
             - src/a.rs\n\n\
             ### 相对「会话内首次触碰」基线的 unified diff 摘要\n\
             - not-a-file.rs\n";
        let parsed = parse_changelist_markdown(body);
        assert_eq!(parsed, vec![pair("src/a.rs", ChangelistFileKind::Unmarked)]);
    }

    #[test]
    fn repeated_bullets_are_collapsed_keeping_first_position() {
        let body = "\
             ### 已触碰路径（按首次写入顺序）\n\
             - src/a.rs\n\
             - src/b.rs\n\
             - src/a.rs\n";
        let parsed = parse_changelist_markdown(body);
        assert_eq!(
            parsed,
            vec![
                pair("src/a.rs", ChangelistFileKind::Unmarked),
                pair("src/b.rs", ChangelistFileKind::Unmarked),
            ]
        );
    }

    #[test]
    fn paths_with_spaces_and_cjk_survive_verbatim() {
        let body = "\
             ### 已触碰路径（按首次写入顺序）\n\
             - docs/带 空格 的 文档.md\n\n\
             ### 相对「会话内首次触碰」基线的 unified diff 摘要\n\n\
             #### `docs/带 空格 的 文档.md` （新建）\n\
             ```diff\n\
             +x\n\
             ```\n";
        let parsed = parse_changelist_markdown(body);
        assert_eq!(
            parsed,
            vec![pair("docs/带 空格 的 文档.md", ChangelistFileKind::Added)]
        );
    }

    /// 差异块正文里长得像标题的行不该被当成块标题。
    #[test]
    fn heading_lookalikes_inside_fences_are_ignored() {
        let body = "\
             ### 已触碰路径（按首次写入顺序）\n\
             - src/a.rs\n\n\
             ### 相对「会话内首次触碰」基线的 unified diff 摘要\n\n\
             #### `src/a.rs`\n\
             ```diff\n\
             +#### `injected.rs` （新建）\n\
             ```\n";
        let parsed = parse_changelist_markdown(body);
        assert_eq!(parsed, vec![pair("src/a.rs", ChangelistFileKind::Modified)]);
    }

    /// 块标题里没有成对撇号时忽略该行（而不是造出一个空路径条目）。
    #[test]
    fn heading_without_backticks_is_ignored() {
        let body = "\
             ### 已触碰路径（按首次写入顺序）\n\
             - src/a.rs\n\n\
             #### src/a.rs （新建）\n";
        let parsed = parse_changelist_markdown(body);
        assert_eq!(parsed, vec![pair("src/a.rs", ChangelistFileKind::Unmarked)]);
    }
}
