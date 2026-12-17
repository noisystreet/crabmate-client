//! 终端流工具过程：一行摘要 + 可选折叠详情（Phase 3）。

use super::diff_render::detail_body_inner_html;
use crate::i18n::{self, Locale};
use crate::markdown::plaintext_to_safe_html;
use crate::message_format::{
    stored_tool_message_compact_text, stored_tool_message_detail_text, strip_ansi_codes,
};
use crate::sse_dispatch::ToolJobState;
use crate::storage::{StoredMessage, StoredMessageState};
use crate::timeline_scan::timeline_tool_ok;
use crabmate_client_api::message_card::ToolOutcome;
use crabmate_tool_card::{
    ToolCardLocale, tool_detail_scrub_row_redundancy, tool_human_name, tool_signal_beside_tool,
};

const LIVE_TAIL_MAX_CHARS: usize = 120;

fn truncate_one_line(s: &str, max_chars: usize) -> String {
    let flat: String = s
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        return flat;
    }
    let mut out: String = flat.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn tool_id(message: &StoredMessage) -> String {
    message
        .tool_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("tool")
        .to_string()
}

/// 工具行左侧标签：与 compact 标题同源的人类名（无映射时回退 id）。
fn tool_row_label(message: &StoredMessage, locale: Locale) -> String {
    tool_human_name(tool_card_locale(locale), &tool_id(message))
}

fn tool_row_outcome(message: &StoredMessage) -> ToolOutcome {
    if message
        .state
        .as_ref()
        .is_some_and(StoredMessageState::is_loading)
    {
        return ToolOutcome::Running;
    }
    if message
        .state
        .as_ref()
        .is_some_and(StoredMessageState::is_error)
    {
        return ToolOutcome::Failed;
    }
    // 工具结果写入的是 TimelineUiJson{ok}，不是 StoredMessageState::Error。
    if message
        .state
        .as_ref()
        .and_then(timeline_tool_ok)
        .is_some_and(|ok| !ok)
    {
        return ToolOutcome::Failed;
    }
    // 流结束/重启收口后 `state` 已清，靠 reasoning 保留的 status 行区分完成与中断。
    if message.reasoning_text.contains("status: stopped (user)") {
        return ToolOutcome::Stopped;
    }
    if message
        .reasoning_text
        .contains("status: interrupted (stale)")
    {
        return ToolOutcome::Interrupted;
    }
    if tool_compact_looks_failed(message) {
        return ToolOutcome::Failed;
    }
    ToolOutcome::Done
}

/// 无 timeline `ok` 时的兜底：失败标题前缀或非 0 `(exit=N)`。
fn tool_compact_looks_failed(message: &StoredMessage) -> bool {
    let text = message.text.trim();
    if text.is_empty() {
        return false;
    }
    let name = tool_id(message);
    if text.starts_with(&format!("{name}失败"))
        || text.starts_with(&format!("{name} failed"))
        || text.starts_with("命令执行失败")
        || text.starts_with("Command run failed")
    {
        return true;
    }
    non_zero_exit_in_parens(text)
}

fn non_zero_exit_in_parens(text: &str) -> bool {
    let Some(rest) = text.split_once("(exit=").map(|(_, r)| r) else {
        return false;
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return false;
    }
    digits.parse::<i32>().is_ok_and(|n| n != 0)
}

/// 行首状态符（固定宽槽，避免切换时布局跳动）；符号留端，词表在共享层 `message_card`。
fn outcome_mark(outcome: ToolOutcome) -> &'static str {
    match outcome {
        ToolOutcome::Running => "⏳",
        ToolOutcome::Done => "✅",
        ToolOutcome::Failed | ToolOutcome::Stopped | ToolOutcome::Interrupted => "⚠️",
        // 结果不明不并进 ⚠️（那是替服务端猜成败）；`tool_row_outcome` 目前不产出它。
        ToolOutcome::Unknown => "❔",
    }
}

fn outcome_aria_label(outcome: ToolOutcome, locale: Locale) -> &'static str {
    match outcome {
        ToolOutcome::Running => i18n::status_tool_running(locale),
        ToolOutcome::Done => i18n::chat_tui_tool_status_done(locale),
        ToolOutcome::Failed => i18n::chat_tui_tool_status_failed(locale),
        ToolOutcome::Stopped => i18n::status_tool_stopped_user(locale),
        ToolOutcome::Interrupted => i18n::status_tool_interrupted_stale(locale),
        ToolOutcome::Unknown => i18n::status_tool_unknown(locale),
    }
}

fn tool_card_locale(locale: Locale) -> ToolCardLocale {
    match locale {
        Locale::ZhHans => ToolCardLocale::ZhHans,
        Locale::En => ToolCardLocale::En,
    }
}

fn prepare_overlay_text(message: &StoredMessage, overlay: &str) -> String {
    if message.tool_name.as_deref() == Some("terminal_session") {
        strip_ansi_codes(overlay)
    } else {
        overlay.to_string()
    }
}

fn tool_summary_line(
    message: &StoredMessage,
    locale: Locale,
    live_output_overlay: Option<&str>,
) -> String {
    let id = tool_id(message);
    let mut compact = stored_tool_message_compact_text(message, locale);
    if compact.trim().is_empty()
        && let Some(overlay) = live_output_overlay.filter(|s| !s.is_empty())
    {
        compact = truncate_one_line(&prepare_overlay_text(message, overlay), LIVE_TAIL_MAX_CHARS);
    }
    // 工具名已在 `.chat-tui-tool-name`；勿把 compact 里的 id / 人类名再拼进 one-line。
    tool_signal_beside_tool(&id, &compact, tool_card_locale(locale))
        .map(|s| truncate_one_line(&s, crabmate_tool_card::COMPACT_MAX_CHARS))
        .unwrap_or_default()
}

fn tool_detail_body(
    message: &StoredMessage,
    locale: Locale,
    live_output_overlay: Option<&str>,
    one_line: &str,
) -> String {
    let mut detail = stored_tool_message_detail_text(message, locale);
    if let Some(overlay) = live_output_overlay.filter(|s| !s.is_empty()) {
        let chunk = prepare_overlay_text(message, overlay);
        if detail.is_empty() {
            detail = chunk;
        } else if !detail.contains(chunk.trim()) {
            detail = format!("{detail}\n{chunk}");
        }
    }
    // 机器状态行不进展开区（issue #616 的 C）：`status: running` 在非 Loading 态是没走到收口的
    // 残留，`status: stopped/interrupted` 是收口写的数据层标记 —— 状态符与 label 已表达同一件
    // 事，展开区再显示一行未本地化的英文只会中英混杂。
    let loading = matches!(
        message.state,
        Some(crate::storage::StoredMessageState::Loading)
    );
    detail = crate::message_loading::strip_machine_status_lines(&detail, loading);
    tool_detail_scrub_row_redundancy(
        &tool_id(message),
        &detail,
        one_line,
        tool_card_locale(locale),
    )
}

/// 工具折叠行可增量更新的字段（与 DOM `.chat-tui-tool-status` / `.chat-tui-tool-one-line` 对应）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolRowLiveFields {
    /// 行首状态符（⏳ 执行中 / ✅ 完成 / ⚠️ 失败与中断）。
    pub status: String,
    /// `aria-label` / `title` 可读文案（完成 / 失败 / 执行中…）。
    pub status_label: String,
    pub one_line: String,
    /// 非空则折叠行带 `<details>`（结构变化时须整段 ReplaceAll）。
    pub detail: Option<String>,
}

impl ToolRowLiveFields {
    #[inline]
    pub(crate) fn wants_details(&self) -> bool {
        self.detail.is_some()
    }
}

/// 路径 token 尾随的标点（`,  ；：·|)` 等）：去掉后仍与目标路径相等即视为同一 token。
fn is_path_token_trailing_punct(c: char) -> bool {
    matches!(
        c,
        ',' | '，' | ';' | '；' | ':' | '：' | '·' | '|' | '｜' | ')' | '）'
    )
}

fn path_token_matches(token: &str, path: &str) -> bool {
    token == path || token.trim_end_matches(is_path_token_trailing_punct) == path
}

/// 纯分隔符 token（`·`、`→`、`|`、`,` 等，无实义）；路径剥离后残留的首尾分隔符一并去掉。
fn is_separator_only_token(tok: &str) -> bool {
    !tok.is_empty()
        && tok.chars().all(|c| {
            matches!(
                c,
                '·' | '｜' | '|' | ':' | '：' | ',' | '，' | ';' | '；' | '-' | '>' | '→' | '»'
            )
        })
}

/// 行尾已用同一路径作「打开此文件」链接时，从 one-line 摘要里剥掉该路径 token，
/// 避免同一文件名在一行内连出两遍。仅在路径作为**独立 token**（可带尾随标点）出现时剥离；
/// 否则原样返回，避免半截替换留下 `a/` 残片。
fn strip_path_from_one_line(one_line: &str, open_file_path: Option<&str>) -> String {
    let Some(path) = open_file_path.map(str::trim).filter(|p| !p.is_empty()) else {
        return one_line.to_string();
    };
    let mut removed = false;
    let mut kept: Vec<&str> = Vec::new();
    for tok in one_line.split_whitespace() {
        if path_token_matches(tok, path) {
            removed = true;
        } else {
            kept.push(tok);
        }
    }
    if !removed {
        return one_line.to_string();
    }
    while kept.first().is_some_and(|t| is_separator_only_token(t)) {
        kept.remove(0);
    }
    while kept.last().is_some_and(|t| is_separator_only_token(t)) {
        kept.pop();
    }
    kept.join(" ")
}

/// 从工具消息提取 live 行字段；`open_file_path` 仅供 one-line 去重（详情判定与路径无关）。
#[must_use]
pub(crate) fn tool_row_live_fields(
    message: &StoredMessage,
    locale: Locale,
    live_output_overlay: Option<&str>,
    open_file_path: Option<&str>,
) -> ToolRowLiveFields {
    let summary = tool_summary_line(message, locale, live_output_overlay);
    // detail 用**未剥离**的 summary 计算，保持既有 scrub 行为不变。
    let detail = tool_detail_body(message, locale, live_output_overlay, &summary);
    let detail_trim = detail.trim();
    let detail = if !detail_trim.is_empty() && detail_trim != summary.trim() {
        Some(detail_trim.to_string())
    } else {
        None
    };
    let outcome = tool_row_outcome(message);
    ToolRowLiveFields {
        status: outcome_mark(outcome).to_string(),
        status_label: outcome_aria_label(outcome, locale).to_string(),
        one_line: strip_path_from_one_line(&summary, open_file_path),
        detail,
    }
}

/// 后台任务实时输出区 HTML（`/output` 增量累积，`seq` 升序）：一行一 span，stderr 走差异化
/// 配色；环形缓冲丢早段（`truncated`）时附常驻提示；空输出返回空串不占位。
/// 独立成函数以控制 `tool_process_body_html` 的复杂度（lizard CCN ≤ 10）。
#[must_use]
fn job_output_block_html(job: &ToolJobState, locale: Locale) -> String {
    if job.output_lines.is_empty() && !job.output_truncated {
        return String::new();
    }
    let mut html = String::new();
    html.push_str("<div class=\"chat-tui-tool-job-output\" role=\"log\" aria-label=\"");
    html.push_str(&plaintext_to_safe_html(i18n::tool_job_output_label(locale)));
    html.push_str("\" data-testid=\"chat-tui-tool-job-output\">");
    if !job.output_lines.is_empty() {
        html.push_str("<pre>");
        for it in &job.output_lines {
            let cls = if it.stream == "stderr" {
                "chat-tui-tool-job-line chat-tui-tool-job-stderr"
            } else {
                "chat-tui-tool-job-line"
            };
            html.push_str(&format!(
                "<span class=\"{cls}\">{}</span>",
                plaintext_to_safe_html(&it.text)
            ));
        }
        html.push_str("</pre>");
    }
    if job.output_truncated {
        html.push_str("<div class=\"chat-tui-tool-job-truncated\">");
        html.push_str(&plaintext_to_safe_html(
            &i18n::tool_job_output_truncated_hint(locale),
        ));
        html.push_str("</div>");
    }
    html.push_str("</div>");
    html
}

/// 「打开此文件」行尾控件 HTML（宽屏且 SSE 期捕获到路径才渲染）：链接文字即工作区相对路径，
/// `title` 同样的完整路径（行内截断时悬停可见），`aria-label` 保留可读动作文案。
fn open_file_bar_html(path: Option<&str>, locale: Locale) -> String {
    let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
        return String::new();
    };
    format!(
        "<button class=\"chat-tui-tool-open-file\" type=\"button\" \
         data-file-path=\"{p}\" title=\"{p}\" aria-label=\"{aria}\">{p}</button>",
        p = plaintext_to_safe_html(path),
        aria = plaintext_to_safe_html(&format!("{} {path}", i18n::tool_open_file_button(locale))),
    )
}

/// 工具回合 body 内层 HTML（折叠态单行固定高度；详情展开后才增高）。
/// `job` 为后台任务（`run_command` 的 `async:true`）轮询快照：非终态显示状态徽标与取消按钮，
/// 终态在详情中追加输出/错误；无 job 时与普通工具行为一致。
/// `open_file_path` 为「打开此文件」目标（工作区相对路径；宽屏且有路径时行尾注入路径链接）。
#[must_use]
pub(crate) fn tool_process_body_html(
    message: &StoredMessage,
    locale: Locale,
    live_output_overlay: Option<&str>,
    job: Option<&ToolJobState>,
    open_file_path: Option<&str>,
) -> String {
    let id = tool_id(message);
    let label = tool_row_label(message, locale);
    let mut fields = tool_row_live_fields(message, locale, live_output_overlay, open_file_path);
    let mut job_bar = String::new();
    let mut job_output_html = String::new();
    if let Some(job) = job {
        let terminal = job.is_terminal();
        if terminal {
            fields.status = if job.status == "succeeded" {
                "✅".to_string()
            } else {
                "⚠️".to_string()
            };
        } else {
            fields.status = "⏳".to_string();
        }
        fields.status_label = i18n::tool_job_status_label(locale, &job.status);
        let job_line = i18n::tool_job_detail_line(locale, &job.id, &job.status);
        if let Some(detail) = fields.detail.as_mut() {
            if !detail.contains(&job_line) {
                detail.push('\n');
                detail.push_str(&job_line);
            }
        } else {
            fields.detail = Some(job_line);
        }
        if !terminal {
            job_bar = format!(
                "<button class=\"chat-tui-tool-job-cancel\" type=\"button\" \
                 data-tool-job-id=\"{jid}\" data-tool-call-id=\"{tid}\">{label}</button>",
                jid = plaintext_to_safe_html(&job.id),
                tid = plaintext_to_safe_html(message.tool_call_id.as_deref().unwrap_or("")),
                label = plaintext_to_safe_html(i18n::tool_job_cancel_button(locale)),
            );
        }
        // 实时输出（`/output` 增量累积）渲染由 `job_output_block_html` 承担（控制本函数 CCN）。
        job_output_html = job_output_block_html(job, locale);
    }
    let emoji = i18n::tool_kind_emoji_curated(&id)
        .map(|e| format!("<span class=\"chat-tui-tool-emoji\" aria-hidden=\"true\">{e}</span>"))
        .unwrap_or_default();
    let open_file_bar = open_file_bar_html(open_file_path, locale);
    let row_inner = format!(
        "<span class=\"chat-tui-tool-status\" aria-label=\"{aria}\" title=\"{aria}\">{status}</span>\
         {emoji}\
         <span class=\"chat-tui-tool-name\" title=\"{id}\">{name}</span>\
         <span class=\"chat-tui-tool-one-line\">{one}</span>",
        aria = plaintext_to_safe_html(&fields.status_label),
        status = plaintext_to_safe_html(&fields.status),
        emoji = emoji,
        id = plaintext_to_safe_html(&id),
        name = plaintext_to_safe_html(&label),
        one = plaintext_to_safe_html(&fields.one_line),
    );
    let mut html = String::new();
    html.push_str("<div class=\"chat-tui-tool-process\" data-testid=\"chat-tui-tool-process\">");
    if let Some(detail_trim) = fields.detail.as_deref() {
        // summary 即整行工具条；展开后 pre 落在固定行之外。
        html.push_str("<details class=\"chat-tui-tool-details\">");
        html.push_str("<summary class=\"chat-tui-tool-row\" title=\"");
        html.push_str(&plaintext_to_safe_html(i18n::msg_tool_detail_expand_title(
            locale,
        )));
        html.push_str("\">");
        html.push_str(&row_inner);
        html.push_str(&job_bar);
        html.push_str(&open_file_bar);
        html.push_str("<span class=\"chat-tui-tool-expand\" aria-hidden=\"true\">▸</span>");
        html.push_str("</summary>");
        // 容器用 `<div>` 而非 `<pre>`：diff 段要逐行 `<span>`，而 `<pre>` 只容 phrasing content。
        // innerHTML 仍由 Rust 逐段转义后拼接（见 `detail_body_inner_html`）。
        html.push_str("<div class=\"chat-tui-tool-detail-body\">");
        html.push_str(&detail_body_inner_html(detail_trim, locale));
        html.push_str("</div></details>");
    } else {
        html.push_str("<div class=\"chat-tui-tool-row\">");
        html.push_str(&row_inner);
        html.push_str(&job_bar);
        html.push_str(&open_file_bar);
        html.push_str("</div>");
    }
    html.push_str(&job_output_html);
    html.push_str("</div>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::StoredMessageState;

    fn tool_msg(name: &str, text: &str, detail: &str, loading: bool) -> StoredMessage {
        StoredMessage {
            id: "t1".into(),
            role: "assistant".into(),
            text: text.into(),
            reasoning_text: detail.into(),
            image_urls: vec![],
            state: loading.then_some(StoredMessageState::Loading),
            is_tool: true,
            tool_call_id: Some("tc1".into()),
            tool_name: Some(name.into()),
            created_at: 0,
        }
    }

    #[test]
    fn loading_tool_shows_running_status() {
        let m = tool_msg("read_file", "读取中…", "", true);
        let fields = tool_row_live_fields(&m, Locale::ZhHans, None, None);
        assert_eq!(fields.status, "⏳");
        assert!(
            fields.status_label.contains("执行中"),
            "{}",
            fields.status_label
        );
        let html = tool_process_body_html(&m, Locale::ZhHans, None, None, None);
        assert!(html.contains("chat-tui-tool-process"), "{html}");
        assert!(html.contains("chat-tui-tool-row"), "{html}");
        assert!(html.contains("读取文件"), "{html}");
        assert!(html.contains("title=\"read_file\""), "{html}");
        assert!(html.contains("⏳"), "{html}");
        assert!(html.contains("工具执行中"), "{html}");
        assert!(!html.contains("<details"), "{html}");
    }

    #[test]
    fn interrupted_stale_status_label_not_done() {
        let message = StoredMessage {
            id: "t1".into(),
            role: "system".into(),
            text: "已中断 · 工具：http_fetch".into(),
            reasoning_text: "tool: http_fetch\nstatus: interrupted (stale)".into(),
            image_urls: vec![],
            state: None,
            is_tool: true,
            tool_call_id: None,
            tool_name: Some("http_fetch".into()),
            created_at: 0,
        };
        let fields = tool_row_live_fields(&message, Locale::ZhHans, None, None);
        assert_eq!(fields.status, "⚠️");
        assert_eq!(fields.status_label, "已中断");
    }

    #[test]
    fn a_finished_tool_row_drops_the_stale_running_line() {
        let message = StoredMessage {
            id: "t2".into(),
            role: "system".into(),
            text: "命令执行 cargo test".into(),
            reasoning_text: "tool: run_command\nstatus: running\n$ cargo test".into(),
            image_urls: vec![],
            // 非 Loading = 已完成 / 已中断，占位模板里那一行是残留。
            state: None,
            is_tool: true,
            tool_call_id: Some("tc2".into()),
            tool_name: Some("run_command".into()),
            created_at: 0,
        };
        let html = tool_process_body_html(&message, Locale::ZhHans, None, None, None);
        assert!(
            !html.contains("status: running"),
            "残留的占位行必须被剥掉：{html}"
        );
        assert!(html.contains("cargo test"), "其余内容要保留：{html}");
    }

    #[test]
    fn a_running_tool_row_keeps_its_status_line() {
        let message = StoredMessage {
            id: "t3".into(),
            role: "system".into(),
            text: "命令执行 cargo test".into(),
            reasoning_text: "tool: run_command\nstatus: running\n$ cargo test".into(),
            image_urls: vec![],
            state: Some(crate::storage::StoredMessageState::Loading),
            is_tool: true,
            tool_call_id: Some("tc3".into()),
            tool_name: Some("run_command".into()),
            created_at: 0,
        };
        let html = tool_process_body_html(&message, Locale::ZhHans, None, None, None);
        assert!(
            html.contains("status: running"),
            "Loading 态那一行是真的，不能剥：{html}"
        );
    }

    #[test]
    fn finished_tool_with_detail_gets_details() {
        let m = tool_msg(
            "read_file",
            "读取成功",
            "fn main() {\n    println!(\"hi\");\n}",
            false,
        );
        let html = tool_process_body_html(&m, Locale::ZhHans, None, None, None);
        assert!(html.contains("chat-tui-tool-one-line"), "{html}");
        assert!(
            html.contains("summary class=\"chat-tui-tool-row\""),
            "{html}"
        );
        assert!(html.contains("<details"), "{html}");
        assert!(html.contains("println"), "{html}");
        assert!(html.contains("✅"), "{html}");
        assert!(html.contains("aria-label=\"完成\""), "{html}");
    }

    #[test]
    fn failed_and_interrupted_share_warning_mark() {
        let failed = StoredMessage {
            id: "t1".into(),
            role: "assistant".into(),
            text: "失败".into(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: Some(StoredMessageState::Error),
            is_tool: true,
            tool_call_id: Some("tc1".into()),
            tool_name: Some("run_command".into()),
            created_at: 0,
        };
        let fields = tool_row_live_fields(&failed, Locale::ZhHans, None, None);
        assert_eq!(fields.status, "⚠️");
        assert_eq!(fields.status_label, "失败");
    }

    /// `Unknown` 不并进失败视觉档：符号与 aria 都自成一档（`Stopped` 仍走 ⚠️）。
    #[test]
    fn unknown_outcome_keeps_its_own_mark() {
        let unknown = ToolOutcome::Unknown;
        assert_eq!(outcome_mark(unknown), "❔");
        assert_eq!(outcome_aria_label(unknown, Locale::ZhHans), "结果不明");
        assert_eq!(outcome_mark(ToolOutcome::Stopped), "⚠️");
    }

    #[test]
    fn timeline_ok_false_shows_warning_not_check() {
        use crate::timeline_scan::timeline_state_tool;
        let m = StoredMessage {
            id: "t1".into(),
            role: "system".into(),
            text: "cargo_check失败 cargo check (exit=101)".into(),
            reasoning_text: "exit=101".into(),
            image_urls: vec![],
            state: Some(timeline_state_tool("t1", false)),
            is_tool: true,
            tool_call_id: Some("tc1".into()),
            tool_name: Some("cargo_check".into()),
            created_at: 0,
        };
        let fields = tool_row_live_fields(&m, Locale::ZhHans, None, None);
        assert_eq!(fields.status, "⚠️");
        assert_eq!(fields.status_label, "失败");
        assert_eq!(fields.one_line, "cargo check (exit=101)");
        assert!(!fields.one_line.contains("失败"), "{:?}", fields.one_line);
    }

    #[test]
    fn live_overlay_fills_empty_compact() {
        let m = tool_msg("run_command", "", "", true);
        let html = tool_process_body_html(&m, Locale::ZhHans, Some("line1\nline2"), None, None);
        assert!(html.contains("line1"), "{html}");
    }

    #[test]
    fn empty_compact_does_not_echo_tool_name_in_one_line() {
        let m = tool_msg("git_status", "", "", true);
        let fields = tool_row_live_fields(&m, Locale::ZhHans, None, None);
        assert!(
            fields.one_line.is_empty(),
            "空 compact 不应回退成工具名: {:?}",
            fields.one_line
        );
    }

    #[test]
    fn one_line_strips_redundant_tool_name_keeps_paren_mode() {
        let m = tool_msg(
            "git_diff_stat",
            "git_diff_stat (working)",
            "stat output",
            false,
        );
        let fields = tool_row_live_fields(&m, Locale::ZhHans, None, None);
        assert_eq!(fields.one_line, "(working)");
        let html = tool_process_body_html(&m, Locale::ZhHans, None, None, None);
        assert!(html.contains("title=\"git_diff_stat\""), "{html}");
        // 长尾工具无 curated emoji，避免随机哈希图标。
        assert!(
            !html.contains("chat-tui-tool-emoji"),
            "hashed emoji should be omitted: {html}"
        );
        assert!(html.contains("(working)"), "{html}");
        assert!(html.contains("✅"), "{html}");
        assert!(html.contains("aria-label=\"完成\""), "{html}");
    }

    #[test]
    fn row_label_uses_human_name_with_id_title() {
        let m = tool_msg(
            "run_command",
            "命令执行 cargo clippy --workspace",
            "ok",
            false,
        );
        let html = tool_process_body_html(&m, Locale::ZhHans, None, None, None);
        assert!(html.contains(">命令执行<"), "{html}");
        assert!(html.contains("title=\"run_command\""), "{html}");
        assert!(html.contains("chat-tui-tool-emoji"), "{html}");
        assert!(html.contains("⚡"), "{html}");
        assert!(html.contains("cargo clippy --workspace"), "{html}");
    }

    #[test]
    fn run_command_one_line_shows_invocation_while_running() {
        let m = tool_msg(
            "run_command",
            "cargo test --all -- --nocapture",
            "tool: run_command\nstatus: running\n$ cargo test --all -- --nocapture",
            true,
        );
        let fields = tool_row_live_fields(&m, Locale::ZhHans, None, None);
        assert_eq!(fields.one_line, "cargo test --all -- --nocapture");
    }

    #[test]
    fn detail_scrubs_redundant_title_and_one_line() {
        let m = tool_msg(
            "run_command",
            "命令执行 cargo check",
            "命令执行\n\ncargo check\n\nextra detail line",
            false,
        );
        let fields = tool_row_live_fields(&m, Locale::ZhHans, None, None);
        assert_eq!(fields.one_line, "cargo check");
        let detail = fields.detail.expect("should keep unique detail");
        assert!(!detail.contains("命令执行"), "{detail}");
        assert!(
            !detail
                .lines()
                .next()
                .is_some_and(|l| l.trim() == "cargo check"),
            "{detail}"
        );
        assert!(detail.contains("extra detail line"), "{detail}");
    }

    fn job_state(status: &str) -> ToolJobState {
        ToolJobState {
            id: "tooljob_0123".into(),
            status: status.into(),
            exit_code: None,
            stdout: None,
            stderr: None,
            summary: None,
            error_code: None,
            failure_category: None,
            workspace_changed: false,
            output_lines: Vec::new(),
            next_output_cursor: 0,
            output_truncated: false,
            output_eof: false,
        }
    }

    fn job_state_with_output(status: &str, truncated: bool) -> ToolJobState {
        let mut s = job_state(status);
        s.output_lines = vec![
            crate::sse_dispatch::ToolJobOutputLine {
                seq: 1,
                stream: "stdout".into(),
                text: "  Compiling foo v0.1.0\n".into(),
            },
            crate::sse_dispatch::ToolJobOutputLine {
                seq: 2,
                stream: "stderr".into(),
                text: "warning: unused variable `x`\n".into(),
            },
        ];
        s.next_output_cursor = 3;
        s.output_truncated = truncated;
        s.output_eof = status != "running" && status != "queued";
        s
    }

    #[test]
    fn tool_job_running_shows_badge_and_cancel_button() {
        let m = tool_msg("run_command", "后台任务：cargo test", "cargo test", false);
        let html =
            tool_process_body_html(&m, Locale::ZhHans, None, Some(&job_state("running")), None);
        assert!(html.contains("⏳"), "{html}");
        assert!(html.contains("后台任务运行中"), "{html}");
        assert!(html.contains("后台任务 tooljob_0123：running"), "{html}");
        assert!(
            html.contains("class=\"chat-tui-tool-job-cancel\""),
            "{html}"
        );
        assert!(html.contains("data-tool-job-id=\"tooljob_0123\""), "{html}");
        assert!(html.contains("data-tool-call-id=\"tc1\""), "{html}");
        assert!(html.contains(">取消<"), "{html}");
    }

    #[test]
    fn tool_job_queued_also_shows_cancel_button() {
        let m = tool_msg("run_command", "排队中", "", false);
        let html =
            tool_process_body_html(&m, Locale::ZhHans, None, Some(&job_state("queued")), None);
        assert!(html.contains("⏳"), "{html}");
        assert!(html.contains("后台任务排队中"), "{html}");
        assert!(html.contains("chat-tui-tool-job-cancel"), "{html}");
    }

    #[test]
    fn tool_job_terminal_drops_cancel_button() {
        let m = tool_msg("run_command", "完成", "", false);
        let html = tool_process_body_html(
            &m,
            Locale::ZhHans,
            None,
            Some(&job_state("succeeded")),
            None,
        );
        assert!(html.contains("✅"), "{html}");
        assert!(html.contains("后台任务成功"), "{html}");
        assert!(!html.contains("chat-tui-tool-job-cancel"), "{html}");

        let failed =
            tool_process_body_html(&m, Locale::ZhHans, None, Some(&job_state("failed")), None);
        assert!(failed.contains("⚠️"), "{failed}");
        assert!(failed.contains("后台任务失败"), "{failed}");
        assert!(!failed.contains("chat-tui-tool-job-cancel"), "{failed}");

        let cancelled = tool_process_body_html(
            &m,
            Locale::ZhHans,
            None,
            Some(&job_state("cancelled")),
            None,
        );
        assert!(cancelled.contains("⚠️"), "{cancelled}");
        assert!(cancelled.contains("后台任务已取消"), "{cancelled}");
        assert!(
            !cancelled.contains("chat-tui-tool-job-cancel"),
            "{cancelled}"
        );
    }

    #[test]
    fn no_job_keeps_plain_tool_row() {
        let m = tool_msg("run_command", "命令执行 ls", "ok", false);
        let html = tool_process_body_html(&m, Locale::ZhHans, None, None, None);
        assert!(!html.contains("chat-tui-tool-job-cancel"), "{html}");
        assert!(!html.contains("后台任务"), "{html}");
    }

    #[test]
    fn open_file_button_renders_only_with_path() {
        let m = tool_msg("create_file", "新建文件 src/lib.rs", "", false);
        let html = tool_process_body_html(&m, Locale::ZhHans, None, None, Some("src/lib.rs"));
        assert!(
            html.contains("chat-tui-tool-open-file"),
            "有路径应渲染按钮: {html}"
        );
        assert!(html.contains("data-file-path=\"src/lib.rs\""), "{html}");
        assert!(html.contains("title=\"src/lib.rs\""), "{html}");
        assert!(
            html.contains(">src/lib.rs<"),
            "链接文字应为相对路径: {html}"
        );
        // 行尾已展示路径 → one-line 不再重复同一文件名。
        assert!(
            html.contains("chat-tui-tool-one-line\">新建文件</span>"),
            "one-line 应剥掉与链接重复的路径: {html}"
        );
        let bare = tool_process_body_html(&m, Locale::ZhHans, None, None, None);
        assert!(
            !bare.contains("chat-tui-tool-open-file"),
            "无路径不应渲染按钮: {bare}"
        );
    }

    #[test]
    fn one_line_drops_path_already_shown_by_open_file_link() {
        // 整行即路径 → 剥空（行尾链接已展示）。
        assert_eq!(
            strip_path_from_one_line("src/lib.rs", Some("src/lib.rs")),
            ""
        );
        // 标题 + 路径 → 只留标题。
        assert_eq!(
            strip_path_from_one_line("创建文件 src/lib.rs", Some("src/lib.rs")),
            "创建文件"
        );
        // 带尾随标点的路径 token 一并剥离。
        assert_eq!(
            strip_path_from_one_line("修改 src/lib.rs, 共 3 处", Some("src/lib.rs")),
            "修改 共 3 处"
        );
        // 路径不是独立 token（子串/不同文件）→ 原样，避免半截替换。
        assert_eq!(
            strip_path_from_one_line("读取 a/src/lib.rs", Some("src/lib.rs")),
            "读取 a/src/lib.rs"
        );
        assert_eq!(
            strip_path_from_one_line("读取 a.rs", Some("src/lib.rs")),
            "读取 a.rs"
        );
        // 无路径 → 原样。
        assert_eq!(strip_path_from_one_line("src/lib.rs", None), "src/lib.rs");
    }

    #[test]
    fn tool_job_renders_live_output_with_stderr_mark_and_truncated_hint() {
        let m = tool_msg("run_command", "后台任务：cargo test", "cargo test", false);
        let html = tool_process_body_html(
            &m,
            Locale::ZhHans,
            None,
            Some(&job_state_with_output("running", true)),
            None,
        );
        assert!(
            html.contains("data-testid=\"chat-tui-tool-job-output\""),
            "{html}"
        );
        assert!(html.contains("chat-tui-tool-job-stderr"), "{html}");
        assert!(html.contains("Compiling foo v0.1.0"), "{html}");
        assert!(html.contains("warning: unused variable"), "{html}");
        // 转义安全：文本不被当作 HTML 注入。
        assert!(
            !html.contains("<script"),
            "output text must be escaped: {html}"
        );
        assert!(html.contains("输出过长已截断"), "截断提示应显示: {html}");
        // 非终态仍保留取消按钮。
        assert!(html.contains("chat-tui-tool-job-cancel"), "{html}");
    }

    #[test]
    fn tool_job_terminal_keeps_tail_output_without_cancel() {
        let m = tool_msg("run_command", "完成", "", false);
        let html = tool_process_body_html(
            &m,
            Locale::ZhHans,
            None,
            Some(&job_state_with_output("succeeded", false)),
            None,
        );
        assert!(html.contains("✅"), "{html}");
        assert!(html.contains("Compiling foo v0.1.0"), "{html}");
        assert!(html.contains("warning: unused variable"), "{html}");
        assert!(!html.contains("chat-tui-tool-job-cancel"), "{html}");
        assert!(!html.contains("输出过长已截断"), "{html}");
    }
}
