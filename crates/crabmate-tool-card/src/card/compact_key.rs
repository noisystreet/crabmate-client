//! 工具卡片「紧凑副标题」：从 `tool_output` / 摘要行提取单行信号。

use crate::ToolCardInput;
use crate::locale::{self, ToolCardLocale};

const COMPACT_SEPARATOR: &str = " ";

fn join_compact_parts(left: &str, right: &str) -> String {
    format!("{left}{COMPACT_SEPARATOR}{right}")
}

fn structured_preview_run_command_invocation(
    preview: Option<&serde_json::Value>,
) -> Option<String> {
    let v = preview?;
    let inv = v
        .get("invocation")
        .or_else(|| {
            v.get("structured_payload")
                .and_then(|p| p.get("invocation"))
        })
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(inv.to_string())
}

/// invocation 回显的终止标记行（镜像 Server `CommandOutcome::render_body` 的固定格式）。
///
/// 回显**可以跨多行**（多行 `script`、多行 `-m` 的 commit message），遇到这些行才算结束。
fn is_invocation_terminator(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("退出码：") || matches!(t, "标准输出：" | "标准错误：" | "(无输出)")
}

/// 空白折叠成单行：多行 invocation 与 Server 折成单行的 `summary` 内容相同、排版不同（#767）。
pub(super) fn fold_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `run_command` 正文里的 `命令：…` 回显段：`(invocation, 回显之后的行)`。
///
/// 镜像 Server `cm_tool_result::run_command::split_invocation_and_body`：
/// - invocation **可以跨多行**（多行 `script`、多行 `-m`），只取 `.lines().next()` 会把命令截半
///   —— 卡片 compact 信号与详情标题 `$ …` 于是都只剩第一行（#767）；
/// - **超时 / 取消会在 `命令：` 前面多一行提示**（Server 用 `find("命令：")` 定位，曾因只认首行
///   让整段变空），所以这里也扫到 `命令：` 行为止：跳过的提示行**不并入 invocation**，但留在
///   「回显之后的行」前面 —— 剥回显时不会顺手吞掉它。
///
/// 找不到 `命令：` 行（老 serve 的纯文本结果没有这段回显）返回 `None`。
pub(super) fn split_run_command_echo(output: &str) -> Option<(String, Vec<&str>)> {
    let mut lines = output.lines();
    let mut notice: Vec<&str> = Vec::new();
    let head = loop {
        let line = lines.next()?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(rest) = line.trim().strip_prefix("命令：") {
            break rest;
        }
        notice.push(line);
    };
    let mut parts: Vec<&str> = vec![head.trim()];
    let mut rest: Vec<&str> = Vec::new();
    for line in &mut lines {
        if is_invocation_terminator(line) {
            rest.push(line);
            break;
        }
        parts.push(line.trim_end());
    }
    rest.extend(lines);
    let inv = parts.join("\n").trim().to_string();
    if inv.is_empty() {
        return None;
    }
    notice.extend(rest);
    Some((inv, notice))
}

/// 正文 `命令：…` 的回显 invocation（可跨多行），否则 `run_command_exit_v1.invocation`。
pub(super) fn compact_run_command_invocation(info: &ToolCardInput) -> Option<String> {
    if info.name.trim() != "run_command" {
        return None;
    }
    if let Some((inv, _)) = split_run_command_echo(&info.output) {
        return Some(inv);
    }
    structured_preview_run_command_invocation(info.structured_preview.as_ref())
}

fn first_nonempty_line_with_prefix<'a>(output: &'a str, prefix: &str) -> Option<&'a str> {
    for line in output.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        if let Some(v) = line.strip_prefix(prefix) {
            let v = v.trim();
            if !v.is_empty() {
                return Some(v);
            }
        }
        break;
    }
    None
}

fn compact_path_prefix_from_output(info: &ToolCardInput) -> Option<String> {
    let v = first_nonempty_line_with_prefix(&info.output, "路径：")?;
    Some(v.to_string())
}

fn compact_from_to_from_output(info: &ToolCardInput) -> Option<String> {
    for line in info.output.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("从→到：") {
            let rest = rest.trim();
            if !rest.is_empty() {
                return Some(rest.to_string());
            }
        }
        break;
    }
    None
}

fn parse_search_in_files_json_header(line: &str) -> Option<(usize, Option<u64>)> {
    let v = serde_json::from_str::<serde_json::Value>(line).ok()?;
    if v.get("kind").and_then(|x| x.as_str()) != Some("crabmate_tool_output") {
        return None;
    }
    if v.get("tool").and_then(|x| x.as_str()) != Some("search_in_files") {
        return None;
    }
    let match_count = v.get("match_count").and_then(|x| x.as_u64());
    Some((1, match_count))
}

fn parse_search_pat_and_scope(lines: &[&str], start_idx: usize) -> Option<(String, String)> {
    let mut pat: Option<String> = None;
    let mut scope: Option<String> = None;
    for line in lines.iter().skip(start_idx) {
        if let Some(v) = line.strip_prefix("搜索：") {
            pat = Some(v.trim().trim_matches('"').to_string());
        } else if let Some(v) = line.strip_prefix("范围：") {
            scope = Some(v.trim().to_string());
        }
    }
    let pat = pat?;
    let sc = scope.unwrap_or_else(|| ".".to_string());
    Some((pat, sc))
}

fn compact_search_from_tool_output(output: &str, loc: ToolCardLocale) -> Option<String> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let (start_idx, match_count) = parse_search_in_files_json_header(lines[0]).unwrap_or((0, None));
    let (pat, sc) = parse_search_pat_and_scope(&lines, start_idx)?;
    let mut right = format!("{pat} · {sc}");
    if let Some(n) = match_count.filter(|&n| n > 0) {
        right.push_str(" · ");
        right.push_str(&locale::tool_search_compact_hits_suffix(loc, n as usize));
    }
    Some(join_compact_parts(
        locale::tool_search_compact_header_label(loc),
        &right,
    ))
}

fn path_from_summary_read_file_english(joined: &str) -> Option<String> {
    let needle = "read file:";
    let idx = joined.find(needle)?;
    let rest = joined[idx + needle.len()..].trim();
    if rest.is_empty() {
        return None;
    }
    let end = rest
        .find(" [")
        .or_else(|| rest.find(" enc="))
        .unwrap_or(rest.len());
    let path = rest[..end].trim();
    if path.is_empty() {
        None
    } else {
        Some(path.to_string())
    }
}

fn read_file_tool_output_value(first_line: &str) -> Option<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_str(first_line).ok()?;
    if v.get("kind").and_then(|x| x.as_str()) != Some("crabmate_tool_output") {
        return None;
    }
    if v.get("tool").and_then(|x| x.as_str()) != Some("read_file") {
        return None;
    }
    Some(v)
}

fn read_file_line_count_from_json(v: &serde_json::Value) -> Option<usize> {
    let total = v.get("total_lines").and_then(|x| x.as_u64());
    let returned = v.get("line_count_returned").and_then(|x| x.as_u64());
    match (total, returned) {
        (Some(t), _) if t > 0 => Some(t as usize),
        (None, Some(r)) if r > 0 => Some(r as usize),
        (Some(0), Some(r)) if r > 0 => Some(r as usize),
        _ => None,
    }
}

/// skill 的约定文件名：`<id>/SKILL.md` 是 skill 的标准布局。
const SKILL_FILE_NAME: &str = "SKILL.md";

/// skill 根目录名：就在它下面的 md 没有 id 目录可退。
const SKILLS_DIR_NAME: &str = "skills";

/// 读 skill 文件时的展示名：`.crabmate/skills/api-design/SKILL.md` → `api-design`。
///
/// `SKILL.md` 是每个 skill 都一样的约定文件名，卡片上写它等于没说调用的是哪个 skill；所在
/// 目录才是 skill 的身份。上一层目录就是 `skills` 时没有 id 目录可退，才保留文件名本身。
/// 非 skill 文件返回 `None`，调用方照旧用原路径。
///
/// 与 `crabmate-client-api` 的 `timeline_skill::skill_display_name` 同一口径 —— 那边管
/// skill 调用卡的展示名，这里管 `read_file` 工具卡的标题；两份实现是因为本 crate 被
/// Server 以独立副本引用，不能反向依赖 client-api。
fn skill_file_display_name(path: &str) -> Option<String> {
    let mut parts = path.rsplit(['/', '\\']);
    let base = parts.next().unwrap_or("").trim();
    if !base.eq_ignore_ascii_case(SKILL_FILE_NAME) {
        return None;
    }
    let id = parts
        .next()
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case(SKILLS_DIR_NAME));
    Some(id.unwrap_or(base).to_string())
}

fn compact_read_file_from_output(output: &str, loc: ToolCardLocale) -> Option<String> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return None;
    }
    let first = trimmed.lines().next()?.trim();
    let v = read_file_tool_output_value(first)?;
    let path = v.get("path").and_then(|x| x.as_str())?.trim();
    if path.is_empty() {
        return None;
    }
    let shown = skill_file_display_name(path).unwrap_or_else(|| path.to_string());
    let line_count = read_file_line_count_from_json(&v);
    Some(match line_count {
        Some(n) => join_compact_parts(&shown, &locale::tool_read_file_lines_suffix(loc, n)),
        None => shown,
    })
}

pub(super) fn compact_from_named_output(
    info: &ToolCardInput,
    loc: ToolCardLocale,
) -> Option<String> {
    match info.name.trim() {
        "run_command" => {
            // invocation 可跨多行（#767）：compact 契约是一行，折叠后交出去。
            if let Some(inv) = compact_run_command_invocation(info) {
                return Some(fold_ws(&inv));
            }
        }
        "create_file" | "modify_file" => {
            if let Some(s) = compact_path_prefix_from_output(info) {
                return Some(s);
            }
        }
        "copy_file" | "move_file" => {
            if let Some(s) = compact_from_to_from_output(info) {
                return Some(s);
            }
        }
        "search_in_files" => {
            if let Some(s) = compact_search_from_tool_output(&info.output, loc) {
                return Some(s);
            }
        }
        "read_file" => {
            if let Some(s) = compact_read_file_from_output(&info.output, loc) {
                return Some(s);
            }
        }
        _ => {}
    }
    None
}

fn compact_read_dir_from_summary_lines(lines: &[&str], loc: ToolCardLocale) -> Option<String> {
    let joined = lines.join(" ");
    let dir = joined
        .split(locale::tool_read_dir_label_dir(loc))
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .or_else(|| {
            joined
                .split(locale::tool_read_dir_label_dir(ToolCardLocale::ZhHans))
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
        })
        .unwrap_or(".");
    let shown = joined
        .split(locale::tool_read_dir_label_shown(loc))
        .nth(1)
        .and_then(|rest| {
            rest.chars()
                .skip_while(|c| c.is_whitespace())
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<usize>()
                .ok()
        })
        .unwrap_or(0);
    Some(join_compact_parts(
        dir,
        &locale::tool_read_dir_compact_entries(loc, shown),
    ))
}

fn compact_read_file_from_summary_lines(lines: &[&str], loc: ToolCardLocale) -> Option<String> {
    let joined = lines.join(" ");
    let path = path_from_summary_read_file_english(&joined)
        .or_else(|| {
            joined
                .split(locale::tool_read_file_label_path(loc))
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .map(str::to_string)
        })
        .or_else(|| {
            joined
                .split(locale::tool_read_file_label_path(ToolCardLocale::ZhHans))
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .map(str::to_string)
        })
        .or_else(|| {
            joined
                .split("path:")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .map(str::to_string)
        })
        .unwrap_or_else(|| locale::tool_read_file_default_path(loc).to_string());
    let line_count = joined
        .split(locale::tool_read_file_label_lines(loc))
        .nth(1)
        .and_then(|rest| {
            rest.chars()
                .skip_while(|c| c.is_whitespace())
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<usize>()
                .ok()
        })
        .or_else(|| {
            joined.split("lines:").nth(1).and_then(|rest| {
                rest.chars()
                    .skip_while(|c| c.is_whitespace())
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<usize>()
                    .ok()
            })
        })
        .or_else(|| {
            joined
                .split(locale::tool_read_file_label_lines(ToolCardLocale::ZhHans))
                .nth(1)
                .and_then(|rest| {
                    rest.chars()
                        .skip_while(|c| c.is_whitespace())
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<String>()
                        .parse::<usize>()
                        .ok()
                })
        });
    Some(match line_count {
        Some(n) => join_compact_parts(&path, &locale::tool_read_file_lines_suffix(loc, n)),
        None => path,
    })
}

fn compact_search_from_summary_lines(lines: &[&str], loc: ToolCardLocale) -> Option<String> {
    let joined = lines.join(" ");
    let keyword = joined
        .split(locale::tool_search_label_keyword(loc))
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .or_else(|| {
            joined
                .split(locale::tool_search_label_keyword(ToolCardLocale::ZhHans))
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
        })
        .or_else(|| {
            joined
                .split("pattern:")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
        })
        .unwrap_or(locale::tool_search_default_keyword(loc));
    let hit_count = joined
        .split(locale::tool_search_label_hits(loc))
        .nth(1)
        .and_then(|rest| {
            rest.chars()
                .skip_while(|c| c.is_whitespace())
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<usize>()
                .ok()
        })
        .or_else(|| {
            joined.split("hits:").nth(1).and_then(|rest| {
                rest.chars()
                    .skip_while(|c| c.is_whitespace())
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<usize>()
                    .ok()
            })
        })
        .or_else(|| {
            joined
                .split(locale::tool_search_label_hits(ToolCardLocale::ZhHans))
                .nth(1)
                .and_then(|rest| {
                    rest.chars()
                        .skip_while(|c| c.is_whitespace())
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<String>()
                        .parse::<usize>()
                        .ok()
                })
        });
    Some(match hit_count {
        Some(n) => join_compact_parts(
            &format!(
                "{} {keyword}",
                locale::tool_search_compact_keyword_word(loc)
            ),
            &locale::tool_search_compact_hits_suffix(loc, n),
        ),
        None => format!(
            "{} {keyword}",
            locale::tool_search_compact_keyword_word(loc)
        ),
    })
}

pub(super) fn compact_key_signal(
    info: &ToolCardInput,
    summary: &str,
    loc: ToolCardLocale,
) -> Option<String> {
    if let Some(s) = compact_from_named_output(info, loc) {
        return Some(s);
    }

    let lines = summary
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return None;
    }
    let name = info.name.trim();
    if name == "read_dir" {
        return compact_read_dir_from_summary_lines(&lines, loc);
    }
    if name == "read_file" {
        return compact_read_file_from_summary_lines(&lines, loc);
    }
    if name == "search_in_files" {
        return compact_search_from_summary_lines(&lines, loc);
    }
    lines
        .iter()
        .find(|l| locale::summary_line_looks_like_compact_signal(l, loc))
        .map(|s| s.to_string())
        .or_else(|| lines.first().map(|s| (*s).to_string()))
}
