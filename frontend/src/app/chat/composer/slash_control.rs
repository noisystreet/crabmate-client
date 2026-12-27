//! Web composer：控制面 `/` 命令（不经模型）。密钥从不入聊天记录。

use crabmate_client_api::slash_caps::{Surface, supports};
use crabmate_client_api::slash_heads::{Head, head_of};
use leptos::prelude::*;

use crate::app::chat::handles::ComposerStreamShell;
use crate::app::settings::shortcuts_block::shortcut_rows;
use crate::chat_session_state::ChatSessionSignals;
use crate::i18n::{self, Locale};

mod handlers;
use handlers::*;

/// Web 端**真正独占**的斜杠 head（TUI 没有 handler，故不在 `slash_heads` 里）。
///
/// 只剩三条界面级的：`/api-base` 与 `/api-key` 改的是浏览器 / 壳的本机设置，
/// `/clear` 清的是这段 Web transcript（不碰服务端会话）—— 它们在 TUI 没有等价落点。
///
/// `version` / `skills` / `context` / `config` / `agent` / `export` 曾在这张表里，
/// issue #444 之后三端都有 handler，已升级为共享 `Head`（查 `slash_caps`）：
/// 留着就是第二份名单，`/version` 那种「能敲但 help 不写」的漂移会再来一次。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::chat) enum WebOnly {
    ApiBase,
    Clear,
    ApiKey,
}

impl WebOnly {
    /// 全部端独占命令 —— 菜单与测试都从它派生，别再手抄第四遍。
    ///
    /// 这三条名字曾散在四处（判定表 / 菜单 push ×3 / 测试数组 / 展示侧保留词），
    /// 我在补菜单时漏掉 `/api-base` 就是那么发生的。
    pub(in crate::app::chat) const ALL: &'static [Self] =
        &[Self::ApiBase, Self::Clear, Self::ApiKey];

    /// 规范 head 名（不含 `/`）；无连字符写法是别名，不在本表里。
    pub(in crate::app::chat) fn as_str(self) -> &'static str {
        match self {
            Self::ApiBase => "api-base",
            Self::Clear => "clear",
            Self::ApiKey => "api-key",
        }
    }
}

fn web_only_head(raw: &str) -> Option<WebOnly> {
    // `apibase` / `apikey` 是无连字符的肌肉记忆写法，与带连字符的一样收。
    match raw {
        "apibase" => Some(WebOnly::ApiBase),
        "apikey" => Some(WebOnly::ApiKey),
        // 正名只认 `WebOnly::as_str()` 一处，避免判定表与菜单各写一份。
        other => WebOnly::ALL.iter().copied().find(|w| w.as_str() == other),
    }
}

/// `/<head>` 的 head（去 `/`、取首词、小写）。不是 `/` 开头返回 `None`。
fn slash_head(trimmed: &str) -> Option<String> {
    let s = trimmed.trim();
    s.strip_prefix('/')?
        .split_whitespace()
        .next()
        .map(|h| h.to_ascii_lowercase())
}

/// `/help` 的正文。
///
/// 三件事与 TUI 共用同一口径（`tui_mode/help.rs` 的 `help_rows`）：**命令集与 usage** 来自
/// 共享条目表（`crabmate_client_api::help`，按 `Surface::Desktop` 过滤）、**左列补齐**来自
/// 共享的 `help::left_cell`（按显示宽度，不是字符数）、**分组标题**同一套措辞。
/// 摘要走本端 i18n（缺翻译时回落共享表里的中文）。
///
/// 为什么不再手写：旧版是一串按主题拼的长行，和 TUI 那份各自生长 —— 加一个命令要改两处，
/// 漏了一处就变成「能敲但 help 不写」（`/version` 曾如此）。现在两端只共用一份命令集。
///
/// 正文形态跟 `markdown_render` 走：真 → **等宽围栏**（transcript 的 markdown 正文是
/// `white-space: normal`，即 `layout-chat.css` 的 `.msg-md-prose`，围栏外的补齐空格会被浏览器
/// 折叠成单个空格，列对齐就只在源码里成立）；假（`CM_WEB_DISABLE_MARKDOWN`）→ 纯文本正文，
/// 否则那三个反引号会按字面显示（列对齐在这种模式下本来也保不住）。
fn help_text(loc: Locale, markdown_render: bool) -> String {
    let mut rows: Vec<String> = vec![i18n::composer_help_group_commands(loc).to_string()];
    for e in crabmate_client_api::help::entries(Surface::Desktop) {
        // usage 与摘要同一层覆盖：共享表的占位符是中文（TUI 的口径），英文 locale 换 ASCII。
        let usage = i18n::composer_slash_usage(loc, e.head).unwrap_or(e.usage);
        rows.push(help_row(usage, desktop_summary(e.head, loc)));
    }
    // Web 独占命令：菜单与这里都从 `WebOnly::ALL` 派生，不再手抄第四遍。
    for w in WebOnly::ALL {
        rows.push(help_row(
            &format!("/{}", w.as_str()),
            web_only_summary(*w, loc),
        ));
    }
    // 快捷键组：与 TUI 的 `快捷键 / keys` 同一个分组；条目取自设置页那一行说明
    // （`shortcuts_block::shortcut_rows`）—— 只列已接线的动作，键位由共享键位表渲染。
    rows.push(i18n::composer_help_group_keys(loc).to_string());
    for (keys, action) in shortcut_rows(loc) {
        rows.push(help_row(&keys, action));
    }

    let body = rows.join("\n");
    let mut out = String::new();
    if markdown_render {
        out.push_str("```\n");
        out.push_str(&body);
        out.push_str("\n```\n\n");
    } else {
        out.push_str(&body);
        out.push_str("\n\n");
    }
    out.push_str(i18n::composer_help_footer(loc));
    out
}

/// 左列宽度（与 TUI 的 `help::USAGE_COL` 同一口径，数值取共享层的 `help::LEFT_COL`）。
const HELP_COL: usize = crabmate_client_api::help::LEFT_COL;

/// `/help` 的一行 = 共享左列 + 右列摘要。左列由 `help::left_cell` 按**显示宽度**补齐
/// （`{:<HELP_COL$}` 按字符数补，含汉字的 usage 会把右列顶歪 —— TUI 曾栽在这里）。
fn help_row(left: &str, right: &str) -> String {
    let mut line = crabmate_client_api::help::left_cell(left, HELP_COL);
    line.push_str(right);
    line
}

/// Web 独占命令的摘要（共享 `Head` 之外的那三条）。
fn web_only_summary(w: WebOnly, loc: Locale) -> &'static str {
    match w {
        WebOnly::ApiBase => i18n::composer_slash_builtin_api_base(loc),
        WebOnly::Clear => i18n::composer_slash_builtin_clear(loc),
        WebOnly::ApiKey => i18n::composer_slash_builtin_api_key(loc),
    }
}

/// 共享 head 的摘要：优先本端 i18n，缺翻译回落共享表的中文（不是空白）。
fn desktop_summary(head: Head, loc: Locale) -> &'static str {
    use Head as H;
    match head {
        H::Help => i18n::composer_slash_builtin_help(loc),
        H::Status => i18n::composer_slash_builtin_status(loc),
        H::Settings => i18n::composer_slash_builtin_settings(loc),
        H::Model => i18n::composer_slash_builtin_model(loc),
        H::Mode => i18n::composer_slash_builtin_mode(loc),
        H::Role => i18n::composer_slash_builtin_role(loc),
        H::Perm => i18n::composer_slash_builtin_perm(loc),
        H::Workspace => i18n::composer_slash_builtin_workspace(loc),
        H::Version => i18n::composer_slash_builtin_version(loc),
        H::Skills => i18n::composer_slash_builtin_skills(loc),
        H::Context => i18n::composer_slash_builtin_context(loc),
        H::Config => i18n::composer_slash_builtin_config(loc),
        H::Agent => i18n::composer_slash_builtin_agent(loc),
        H::Export => i18n::composer_slash_builtin_export(loc),
        // 端独占 head（Desktop 不该走到）或将来新增而暂无翻译：回落共享中文。
        _ => crabmate_client_api::help::entry(head).map_or("", |e| e.summary),
    }
}

/// 是否为 Web 控制斜杠（应拦截，不发送给模型）。`/<skill-id>` 除外。
///
/// 「这一端支不支持」不再手写：共享 head 查 `slash_caps`（`Surface::Desktop`），
/// 端独占的查 [`web_only_head`]。两边都由测试与分派表夹住 —— 改一处漏一处会有测试失败，
/// 而不是变成「拦下来没人实现」或「实现了却敲不出来」。
#[must_use]
pub(in crate::app::chat) fn is_web_control_slash(trimmed: &str) -> bool {
    let Some(head) = slash_head(trimmed) else {
        return false;
    };
    match head_of(&head) {
        Some(h) => supports(Surface::Desktop, h),
        None => web_only_head(&head).is_some(),
    }
}

#[derive(Clone, Copy)]
pub(in crate::app::chat) struct WebSlashControlCtx {
    pub chat: ChatSessionSignals,
    pub locale: RwSignal<Locale>,
    pub draft: RwSignal<String>,
    pub selected_agent_role: RwSignal<Option<String>>,
    pub agent_role_user_override: RwSignal<bool>,
    /// 会话模式与「用户显式选过」标记：与底栏 Ask / Plan / Act 那组是**同一个**信号，
    /// `/mode` 只是把同一件事写成命令形式（issue #444 PR-A）。
    pub selected_session_mode: RwSignal<String>,
    pub session_mode_user_override: RwSignal<bool>,
    pub apply_assistant_display_filters: RwSignal<bool>,
}

/// 尝试处理控制斜杠：返回 `true` 表示已消费（勿走 LLM）。
pub(in crate::app::chat) fn try_handle_web_control_slash(
    text: &str,
    shell: &ComposerStreamShell,
    ctx: WebSlashControlCtx,
) -> bool {
    if !is_web_control_slash(text) {
        return false;
    }
    let Some(head) = slash_head(text) else {
        return false;
    };
    let loc = ctx.locale.get_untracked();
    let args: Vec<&str> = text.split_whitespace().skip(1).collect();

    // 共享 head 与端独占 head 分两层分派：前者由 `slash_caps` 决定谁能进来，
    // 后者不在 `Head` 里（TUI 没有 handler），必须单独查表。
    let consumed = match head_of(&head) {
        Some(h) => dispatch_shared(h, &args, shell, ctx, loc),
        None => match web_only_head(&head) {
            Some(which) => {
                dispatch_web_only(which, &args, shell, ctx, loc);
                true
            }
            None => false,
        },
    };
    if consumed {
        ctx.draft.set(String::new());
    }
    consumed
}

/// 共享 head 的分派。`supports(Surface::Desktop, …)` 说支持而这里没臂 = 真 bug：
/// 兜底写一句提示，不要静默吞掉命令（那正是本轮重构要消灭的失效形态）。
fn dispatch_shared(
    head: Head,
    args: &[&str],
    shell: &ComposerStreamShell,
    ctx: WebSlashControlCtx,
    loc: Locale,
) -> bool {
    match head {
        Head::Help => set_ok(
            ctx.chat,
            shell,
            help_text(loc, shell.markdown_render.get_untracked()),
        ),
        Head::Workspace => handle_workspace(args, shell, ctx.chat, loc),
        Head::Model => handle_model(args, shell, ctx.chat, loc),
        // issue #444 PR-A：这四条一直有 UI 入口，命令形式只是第二个入口 ——
        // `/role` 归一到既有 `/agent set`、`/status` 归一到既有 `/config`（无参摘要），
        // `/mode` / `/perm` 写的是状态栏那组同一信号。没有新增真相源。
        Head::Mode => handle_mode(args, shell, ctx),
        Head::Role => handle_role(args, shell, ctx),
        Head::Perm => handle_perm(args, shell, ctx),
        Head::Status => handle_status(shell, ctx),
        // issue #444 PR-B：设置页早就有顶栏入口，命令只是第二个入口 ——
        // 只写 `#/settings/<section>`，显隐由既有的 hashchange 监听器驱动（见 `handle_settings`）。
        Head::Settings => handle_settings(args, shell, ctx.chat),
        // 曾放在 `WebOnly` 里的六条：三端都有 handler 之后归共享分派，
        // 但实现一行没改 —— 变的只是「谁能进来」的判定来源。
        Head::Version => set_ok(
            ctx.chat,
            shell,
            format!("CrabMate Web · {}", env!("CARGO_PKG_VERSION")),
        ),
        Head::Skills => handle_skills(shell, ctx.chat, loc),
        Head::Context => handle_context(shell, ctx.chat, loc),
        Head::Config => handle_config(args, shell, ctx.chat, loc),
        Head::Agent => handle_agent(args, shell, ctx),
        Head::Export => handle_export(args, shell, ctx, loc),
        other => set_ok(
            ctx.chat,
            shell,
            format!("未知控制命令 /{}；输入 /help", other.as_str()),
        ),
    }
    true
}

fn dispatch_web_only(
    which: WebOnly,
    args: &[&str],
    shell: &ComposerStreamShell,
    ctx: WebSlashControlCtx,
    loc: Locale,
) {
    match which {
        WebOnly::ApiBase => handle_api_base(args, shell, ctx.chat, loc),
        WebOnly::Clear => handle_clear(shell, ctx),
        WebOnly::ApiKey => handle_api_key(args, shell, ctx.chat, loc),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crabmate_client_api::slash_caps::supported;

    /// 拦截判定与能力表必须互为镜像：表里有 → 拦得住；表里没有 → 原样发给模型。
    ///
    /// 这条以前是「两份手写名单」（拦截一份、分派一份），漏一处就是
    /// 「拦下来没人实现」或「实现了却敲不出来」—— 现在两侧都指向 `slash_caps`。
    #[test]
    fn caps_and_the_intercept_list_cannot_drift() {
        for head in supported(Surface::Desktop) {
            let line = format!("/{}", head.as_str());
            assert!(is_web_control_slash(&line), "{line} 在 caps 里却没被拦截");
        }
        for head in Head::ALL {
            if supports(Surface::Desktop, *head) {
                continue;
            }
            let line = format!("/{}", head.as_str());
            assert!(
                !is_web_control_slash(&line),
                "{line} 不在 caps 里却被拦截 —— 会变成「拦下来没人实现」"
            );
        }
    }

    /// issue #444 之后这六条从「Web 独占」升级为共享 head：判定来源换了，
    /// 「敲出来不发模型」的契约没变。
    #[test]
    fn shared_info_heads_are_intercepted() {
        for line in [
            "/agent", "/export", "/config", "/context", "/skills", "/version",
        ] {
            assert!(is_web_control_slash(line), "{line} 是共享命令却没被拦截");
        }
        // 真正 Web 独占的三条（含无连字符的肌肉记忆写法）。
        for line in ["/api-base", "/apibase", "/clear", "/api-key", "/apikey"] {
            assert!(is_web_control_slash(line), "{line} 是端独占命令却没被拦截");
        }
        // 大小写与前缀空白同样认（`slash_head` 负责归一）。
        assert!(is_web_control_slash("  /VERSION  "));
        assert!(is_web_control_slash("/Agent list"));
    }

    #[test]
    fn unknown_and_skill_slashes_pass_through() {
        // `/my-skill` 是运行期才知道的 skill；`/data/proj` 是路径。都不该被拦。
        for line in ["/my-skill", "/data/proj", "hello", "/", ""] {
            assert!(!is_web_control_slash(line), "{line} 不该被当成控制命令");
        }
    }

    /// `/help` 正文必须覆盖本端拦截集：`/version` 曾经「能敲但 help 不写」。
    #[test]
    fn help_text_lists_every_intercepted_head() {
        for head in supported(Surface::Desktop) {
            let needle = format!("/{}", head.as_str());
            assert!(
                help_text(Locale::ZhHans, true).contains(&needle),
                "help 漏了 {needle}"
            );
        }
        for name in [
            "/agent",
            "/export",
            "/config",
            "/api-base",
            "/context",
            "/clear",
            "/api-key",
            "/skills",
            "/version",
            "/mode",
            "/role",
            "/perm",
            "/status",
        ] {
            assert!(
                help_text(Locale::ZhHans, true).contains(name),
                "help 漏了 {name}"
            );
        }
    }

    /// 正文必须整块落在等宽围栏里：markdown 正文是 `white-space: normal`，围栏外的空格
    /// 会被折叠 —— 列对齐就只剩源码里成立。
    #[test]
    fn help_text_is_wrapped_in_a_code_fence() {
        let text = help_text(Locale::ZhHans, true);
        let body = text
            .strip_prefix("```\n")
            .and_then(|r| r.split_once("\n```\n"))
            .expect("正文要有一对包住全部行的等宽围栏");
        assert!(body.0.contains("命令 / commands"), "命令组标题在围栏内");
        assert!(body.0.contains("快捷键 / keys"), "快捷键组标题在围栏内");
    }

    /// markdown 关掉（`CM_WEB_DISABLE_MARKDOWN`）时**不能**带围栏：`plaintext_to_safe_html`
    /// 不认反引号，三个反引号会按字面显示在 `/help` 正文里。
    #[test]
    fn help_text_drops_the_fence_when_markdown_is_off() {
        let text = help_text(Locale::ZhHans, false);
        assert!(
            !text.contains("```"),
            "markdown 关掉时不该出现围栏标记：{text:?}"
        );
        assert!(text.contains("/version"), "命令还在");
        assert!(text.contains("快捷键 / keys"), "分组还在");
    }

    /// 英文 locale 的 `/help` 正文里不该混宽字符（共享表的 usage 用中文占位符，由
    /// `i18n::composer_slash_usage` 覆盖；页脚同样走 i18n）。两种正文形态都查。
    ///
    /// 判据复用共享的 `help::display_width`：纯窄字符的 `display_width` 等于字符数，混进一个
    /// 汉字（或任何全角）就立刻不相等 —— 不必在测试里再抄一份「哪些字占两格」的区间表。
    #[test]
    fn english_help_text_has_no_wide_chars() {
        use crabmate_client_api::help::display_width;
        for markdown_render in [true, false] {
            let text = help_text(Locale::En, markdown_render);
            assert_eq!(
                display_width(&text),
                text.chars().count(),
                "英文 help 里混了宽字符（markdown_render={markdown_render}）：\n{text}"
            );
            assert!(text.contains("/workspace [<path>|off]"), "{text}");
        }
    }

    /// 每行的右列都从同一个显示列起（`2 + HELP_COL`）—— 含汉字的 usage 也一视同仁。
    ///
    /// 回归要点：旧写法 `{:<HELP_COL$}` 按**字符数**补齐，`/workspace [<路径>|off]` 的汉字
    /// 占两格，那几行的右列被顶右，整表参差。
    #[test]
    fn help_rows_start_their_right_column_on_one_display_column() {
        use crabmate_client_api::help::display_width;
        for e in crabmate_client_api::help::entries(Surface::Desktop) {
            let summary = desktop_summary(e.head, Locale::ZhHans);
            let usage = i18n::composer_slash_usage(Locale::ZhHans, e.head).unwrap_or(e.usage);
            let row = help_row(usage, summary);
            assert!(row.ends_with(summary), "{} 的摘要没落在行尾", usage);
            assert_eq!(
                display_width(&row) - display_width(summary),
                2 + HELP_COL,
                "{} 的右列起点漂了：{row:?}",
                usage
            );
        }
    }

    /// Desktop 的摘要是**本端 i18n**，共享表那条「摘要 ≤ 44 显示列」的门禁量不到它 ——
    /// 这里补同口径的一条：译文（英文更容易）撑得太宽会把右列顶到屏幕外。
    #[test]
    fn desktop_summaries_stay_short_enough_to_scan() {
        use crabmate_client_api::help::display_width;
        // 一次列全（逐个 assert 只会报第一条，改一条再跑一轮）：这门的价值是「改措辞时
        // 当场看见哪一条撑破了」，不是「早就红过」。
        let mut too_wide: Vec<String> = Vec::new();
        for loc in [Locale::ZhHans, Locale::En] {
            for e in crabmate_client_api::help::entries(Surface::Desktop) {
                if display_width(e.usage) > HELP_COL {
                    too_wide.push(format!(
                        "{loc:?} {} 的 usage 超出左列 {HELP_COL} 列",
                        e.usage
                    ));
                }
                let s = desktop_summary(e.head, loc);
                if display_width(s) > 44 {
                    too_wide.push(format!(
                        "{loc:?} {}（{} 列）：{s}",
                        e.usage,
                        display_width(s)
                    ));
                }
            }
            for w in WebOnly::ALL {
                let s = web_only_summary(*w, loc);
                if display_width(s) > 44 {
                    too_wide.push(format!(
                        "{loc:?} /{}（{} 列）：{s}",
                        w.as_str(),
                        display_width(s)
                    ));
                }
            }
        }
        assert!(
            too_wide.is_empty(),
            "这些摘要太宽（右列被顶出屏幕；TUI 同一口径的界是 44 显示列）：\n{}",
            too_wide.join("\n")
        );
    }
}
