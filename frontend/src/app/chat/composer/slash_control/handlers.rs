//! 控制面斜杠命令的逐条实现（自 `slash_control.rs` 拆出，见 issue #664）。
//!
//! 入口与分派留在 `super`（[`super::try_handle_web_control_slash`] / `dispatch_shared` /
//! `dispatch_web_only`）；本文件只放「一条命令做什么」，全部 `pub(super)` 供分派调用。
//! 密钥从不入聊天记录（与 `super` 同一约定）。

use super::WebSlashControlCtx;
use std::sync::Arc;

use crabmate_client_api::chat_export::ExportFormat;
use crabmate_client_api::slash_args::AgentSub;
use crabmate_client_api::slash_render::{SkillRow, skill_lines};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::client_llm_storage::{
    clear_client_llm_api_key_storage_async, persist_client_llm_to_storage_async,
};
use crate::api::llm_secrets_local::PersistKind;
use crate::api::{
    client_llm_storage_has_api_key, fetch_skills, fetch_status, fetch_workspace,
    load_client_llm_text_fields_from_storage, post_config_reload, post_workspace_set_rebind,
};
use crate::app::chat::handles::ComposerStreamShell;
use crate::app::session::ops::{
    export_session_json_for_id, export_session_markdown_for_id, make_message_id,
    message_created_ms, patch_active_session,
};
use crate::app::settings::page::{SettingsSection, open_settings_from_hash};
use crate::app::shell::runtime_context::try_chat_shell_ctx;
use crate::app::shell::status::permission_chip::{
    LevelOutcome, PermTarget, apply_permission_level,
};
use crate::app::shell::status::session_mode_seg::apply_session_mode_selection;
use crate::chat_session_state::ChatSessionSignals;
use crate::domain::session::clear_session_local;
use crate::i18n::{self, Locale};
use crate::storage::StoredMessage;

/// `/clear`：只清本地这段 transcript，**不**动 serve 上的会话记录。
pub(super) fn handle_clear(shell: &ComposerStreamShell, ctx: WebSlashControlCtx) {
    let id = ctx.chat.active_id.get_untracked();
    ctx.chat.update_sessions_composer(|list| {
        // 规则在 `crate::domain::session`；会话已切走时没有本地 transcript 可清，草稿照常清。
        let _ = clear_session_local(list, &id);
    });
    ctx.draft.set(String::new());
    set_ok(ctx.chat, shell, "已清空当前会话消息。");
}

/// `/settings [<section>]`：打开设置页并跳到分区（issue #444 PR-B）。
///
/// 只写 `#/settings/<section>`：显隐由 `settings_page_install_hashchange_listener` 统一驱动，
/// 于是「点顶栏」与「敲命令」是同一条路由 —— 不存在「hash 变了但页面没开」的第二套状态，
/// 也不用把 `settings_page` 信号穿进 composer 那几层 ctx。
///
/// 分区名与 URL slug 同源（`SettingsSection::from_slug`），所以 `/settings llm` 与
/// `#/settings/llm` 是同一个目标；无参等同点顶栏（Appearance）。
pub(super) fn handle_settings(
    args: &[&str],
    shell: &ComposerStreamShell,
    chat: ChatSessionSignals,
) {
    let Some(raw) = args.first().copied() else {
        open_settings_from_hash(SettingsSection::Appearance);
        set_ok(
            chat,
            shell,
            format!("已打开设置页：{}", SettingsSection::Appearance.slug()),
        );
        return;
    };
    match SettingsSection::from_slug(raw) {
        Some(section) => {
            open_settings_from_hash(section);
            set_ok(chat, shell, format!("已打开设置页：{}", section.slug()));
        }
        None => {
            let names: Vec<&str> = SettingsSection::ALL.iter().map(|s| s.slug()).collect();
            set_err(
                shell,
                format!("未知设置分区 `{raw}`；可用：{}", names.join(" / ")),
            );
        }
    }
}

/// 控制斜杠成功/说明：写入会话 system 气泡（不经模型、导出时跳过），勿塞状态栏以免右下角叠字。
pub(super) fn set_ok(
    chat: ChatSessionSignals,
    shell: &ComposerStreamShell,
    msg: impl Into<String>,
) {
    shell.stream.status_err.set(None);
    push_control_slash_notice(chat, msg);
}

fn set_err(shell: &ComposerStreamShell, msg: impl Into<String>) {
    shell.stream.set_error(msg);
}

fn push_control_slash_notice(chat: ChatSessionSignals, msg: impl Into<String>) {
    let text = msg.into();
    let mid = make_message_id();
    let now = message_created_ms();
    patch_active_session(chat.sessions, &chat.active_id.get_untracked(), |s| {
        s.messages.push(StoredMessage {
            id: mid,
            role: "system".into(),
            text,
            reasoning_text: String::new(),
            image_urls: vec![],
            state: None,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: now,
        });
    });
}

pub(super) fn handle_workspace(
    args: &[&str],
    shell: &ComposerStreamShell,
    chat: ChatSessionSignals,
    loc: Locale,
) {
    let stream = shell.stream.clone();
    if args.is_empty() {
        spawn_local(async move {
            match fetch_workspace(&crate::api::connection_scope::active_holder(), None, loc).await {
                Ok(w) => {
                    stream.status_err.set(None);
                    push_control_slash_notice(chat, format!("工作区: {}", w.path));
                }
                Err(e) => stream.set_error(format!("工作区查询失败: {e}")),
            }
        });
        return;
    }
    let path = args.join(" ");
    let refresh = Arc::clone(&shell.refresh_workspace);
    spawn_local(async move {
        match post_workspace_set_rebind(path, loc).await {
            Ok(sw) => {
                refresh();
                stream.status_err.set(None);
                // 复位过就说出来（与 TUI 同一句口径）：复位与新设之间实例根是 serve 默认根。
                // 这条通知可能很短命（换根会触发会话分桶重载，本地那条随时被服务端列表顶掉），
                // 所以 e2e 不断言它 —— 有就比没有好，断言会假红。
                let reset_note = if sw.reset {
                    "（实例原绑定其它工作区，已先自动复位）"
                } else {
                    ""
                };
                push_control_slash_notice(chat, format!("工作区已切换: {}{reset_note}", sw.path));
            }
            // 复位已生效、新路径没落地：根**已经变了**（现在是 serve 默认根），树得跟着换 ——
            // 与 TUI 的 `FailedAfterReset` 同一支，措辞也同一句口径。
            Err(e) if e.reset => {
                refresh();
                stream.set_error(format!(
                    "已复位为 serve 默认根，但新路径未生效: {}",
                    e.cause.message
                ));
            }
            Err(e) => stream.set_error(format!("切换失败: {}", e.cause.message)),
        }
    });
}

/// `/agent [list|ls|set <id>]`：子命令分类交给 `slash_args::AgentSub`。
///
/// `ls` 曾经只有 TUI 认、这里漏掉 —— 同一条命令在 TUI 列角色、在这里打「用法」。
/// 分类下沉后两端共用一份判定，端内只留「怎么列」「怎么写」。
pub(super) fn handle_agent(args: &[&str], shell: &ComposerStreamShell, ctx: WebSlashControlCtx) {
    match AgentSub::parse(args) {
        AgentSub::List => {
            let stream = shell.stream.clone();
            let chat = ctx.chat;
            let loc = ctx.locale.get_untracked();
            let cur = ctx.selected_agent_role.get_untracked();
            spawn_local(async move {
                match fetch_status(&crate::api::connection_scope::active_holder(), loc).await {
                    Ok(s) => {
                        let ids = if s.agent_role_ids.is_empty() {
                            "（未配置多角色；可用 default）".to_string()
                        } else {
                            s.agent_role_ids.join(", ")
                        };
                        let cur_disp = cur
                            .filter(|c| !c.trim().is_empty())
                            .or(s.default_agent_role_id)
                            .unwrap_or_else(|| "default".into());
                        stream.status_err.set(None);
                        push_control_slash_notice(chat, format!("角色: {ids} · 当前 {cur_disp}"));
                    }
                    Err(e) => stream.set_error(format!("获取角色失败: {e}")),
                }
            });
        }
        AgentSub::Set(id) => {
            if id.eq_ignore_ascii_case("default") {
                ctx.selected_agent_role.set(None);
                ctx.agent_role_user_override.set(true);
                set_ok(ctx.chat, shell, "已切到 default（清除显式角色）");
            } else {
                ctx.selected_agent_role.set(Some(id.to_string()));
                ctx.agent_role_user_override.set(true);
                set_ok(ctx.chat, shell, format!("已设角色: {id}"));
            }
        }
        AgentSub::SetMissingId => set_ok(
            ctx.chat,
            shell,
            "用法: /agent set <id> | /agent set default",
        ),
        AgentSub::Unknown(_) => set_ok(
            ctx.chat,
            shell,
            "用法: /agent · /agent list · /agent set <id>",
        ),
    }
}

/// `/export [json|markdown|both]`：格式词表由 `chat_export::ExportFormat::parse` 认
/// （`md` 别名、空串默认 `json` 都在那里），这里只决定导出哪几种。
///
/// 此前这里手写了一份 `"json" | "" / "markdown" | "md" / "both"` —— 共享层早有同一张表，
/// 抄一份只是多了个漂移点。
pub(super) fn handle_export(
    args: &[&str],
    shell: &ComposerStreamShell,
    ctx: WebSlashControlCtx,
    loc: Locale,
) {
    let Some(fmt) = ExportFormat::parse(args.first().copied().unwrap_or("")) else {
        set_ok(ctx.chat, shell, "用法: /export [json|markdown|both]");
        return;
    };
    let id = ctx.chat.active_id.get_untracked();
    let filters = ctx.apply_assistant_display_filters.get_untracked();
    let include_inject = shell.show_turn_context_inject.get_untracked();
    let mut done: Vec<&str> = Vec::new();
    if fmt.wants_json() {
        export_session_json_for_id(ctx.chat.sessions, &id, loc, filters, include_inject);
        done.push("JSON");
    }
    if fmt.wants_markdown() {
        export_session_markdown_for_id(ctx.chat.sessions, &id, loc, filters, include_inject);
        done.push("Markdown");
    }
    set_ok(
        ctx.chat,
        shell,
        format!("已触发 {} 导出下载", done.join(" + ")),
    );
}

/// `/mode [ask|plan|act]`：与底栏 mode 段同一条写入路径。
///
/// 它自己会往会话里写一条 system 提示，所以这里**不再补一句**（两条会重复）。
/// 空参只显示当前档；`off` 不做 —— Web 的默认档来自服务端 prefs，清 override 得先
/// 重新拉一次才算「恢复默认」，那是设置页的活，命令层不假装支持。
pub(super) fn handle_mode(args: &[&str], shell: &ComposerStreamShell, ctx: WebSlashControlCtx) {
    let cur = ctx.selected_session_mode.get_untracked();
    let Some(mode) = args
        .first()
        .copied()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        set_ok(
            ctx.chat,
            shell,
            format!("当前 mode={cur}（/mode ask|plan|act 切换；恢复默认用设置页）"),
        );
        return;
    };
    if !apply_session_mode_selection(
        ctx.chat,
        ctx.selected_session_mode,
        ctx.session_mode_user_override,
        ctx.locale.get_untracked(),
        mode,
    ) {
        set_ok(
            ctx.chat,
            shell,
            "用法: /mode ask|plan|act（恢复默认用设置页）",
        );
    }
}

/// `/role <id>`：`/agent set <id>` 的别名 —— 同一个写路径、同一句提示。
pub(super) fn handle_role(args: &[&str], shell: &ComposerStreamShell, ctx: WebSlashControlCtx) {
    let Some(id) = args
        .first()
        .copied()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        set_ok(
            ctx.chat,
            shell,
            "用法: /role <id>（列表见 /agent list；default 清除）",
        );
        return;
    };
    handle_agent(&["set", id], shell, ctx);
}

/// `/perm [level]`：与底栏权限 chip 同一份守卫与落盘（`apply_permission_level`）。
///
/// 回合进行中会被同一条守卫拒绝且**不改意图** —— 命令形式不该比点选宽松。
pub(super) fn handle_perm(args: &[&str], shell: &ComposerStreamShell, ctx: WebSlashControlCtx) {
    let loc = ctx.locale.get_untracked();
    let level = args
        .first()
        .copied()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(shell_ctx) = try_chat_shell_ctx() else {
        set_ok(ctx.chat, shell, "/perm 需要聊天壳层上下文：请在应用内使用");
        return;
    };
    let Some(level) = level else {
        let cur = shell_ctx.selected_permission_level.get_untracked();
        let shown = cur.unwrap_or_else(|| "（未选择，按 serve 生效档）".to_string());
        set_ok(
            ctx.chat,
            shell,
            format!("当前权限意图: {shown}（/perm <level> 切换）"),
        );
        return;
    };
    shell.stream.status_err.set(None);
    let chat = ctx.chat;
    apply_permission_level(
        level,
        PermTarget {
            selected: shell_ctx.selected_permission_level,
            owner: shell_ctx.permission_intent_owner,
            chat: Some(chat),
            turn_in_flight: Some(shell_ctx.perm_turn_in_flight),
            // 命令层不维护 chip 那份「丢弃过期响应」的代次：连打两次时后一次本来就该赢。
            generation: None,
            pending: None,
        },
        loc,
        move |outcome| push_control_slash_notice(chat, perm_outcome_text(outcome, loc)),
    );
}

/// `/perm` 的落点：把与 chip 相同的那份 [`LevelOutcome`] 写成一行会话提示。
fn perm_outcome_text(outcome: LevelOutcome, loc: Locale) -> String {
    match outcome {
        LevelOutcome::Applied(view) => format!("权限等级已写入：{}", view.level),
        LevelOutcome::IntentOnly => i18n::settings_permission_send_to_apply(loc).to_string(),
        LevelOutcome::UnknownLevel => i18n::settings_permission_unknown_level(loc).to_string(),
        LevelOutcome::TurnRunning => i18n::settings_permission_turn_running(loc).to_string(),
        LevelOutcome::ConversationGone => {
            i18n::settings_permission_conversation_gone(loc).to_string()
        }
        LevelOutcome::Unsupported => i18n::settings_permission_unsupported(loc).to_string(),
        LevelOutcome::WriteFailed { status, code } => {
            let base = if status == 500 {
                i18n::settings_permission_write_retry(loc)
            } else {
                i18n::settings_permission_write_failed(loc)
            };
            let detail = code.unwrap_or_else(|| format!("HTTP {status}"));
            format!("{base} ({detail})")
        }
        LevelOutcome::IoError(e) => {
            format!("{} {e}", i18n::settings_permission_write_failed(loc))
        }
    }
}

/// `/status`：`/config`（无参）的别名 —— 同一份只读摘要，不是第二次读取。
pub(super) fn handle_status(shell: &ComposerStreamShell, ctx: WebSlashControlCtx) {
    handle_config(&[], shell, ctx.chat, ctx.locale.get_untracked());
}

pub(super) fn handle_config(
    args: &[&str],
    shell: &ComposerStreamShell,
    chat: ChatSessionSignals,
    loc: Locale,
) {
    let sub = args.first().copied().unwrap_or("");
    if sub.eq_ignore_ascii_case("reload") {
        let stream = shell.stream.clone();
        spawn_local(async move {
            match post_config_reload(loc).await {
                Ok(msg) => {
                    stream.status_err.set(None);
                    push_control_slash_notice(chat, msg);
                }
                Err(e) => stream.set_error(format!("热重载失败: {e}")),
            }
        });
        return;
    }
    if !sub.is_empty() {
        set_ok(chat, shell, "用法: /config · /config reload");
        return;
    }
    let stream = shell.stream.clone();
    spawn_local(async move {
        match fetch_status(&crate::api::connection_scope::active_holder(), loc).await {
            Ok(s) => {
                stream.status_err.set(None);
                push_control_slash_notice(
                    chat,
                    format!(
                        "model={} · api_base={} · ctx_tokens={} · sqlite_active={}",
                        s.model,
                        s.api_base,
                        s.llm_context_tokens,
                        s.conversation_store_sqlite_active
                    ),
                );
            }
            Err(e) => stream.set_error(format!("/config 失败: {e}")),
        }
    });
}

pub(super) fn handle_model(
    args: &[&str],
    shell: &ComposerStreamShell,
    chat: ChatSessionSignals,
    loc: Locale,
) {
    if args.is_empty() {
        let (base, model, temp, ctx_tok, think) = load_client_llm_text_fields_from_storage();
        let model_disp = if model.trim().is_empty() {
            "(server default)".to_string()
        } else {
            model
        };
        set_ok(
            chat,
            shell,
            format!(
                "model={model_disp} · api_base={base} · temp={temp} · ctx={ctx_tok} · think={think}"
            ),
        );
        return;
    }
    if !args
        .first()
        .copied()
        .unwrap_or("")
        .eq_ignore_ascii_case("set")
    {
        set_ok(chat, shell, "用法: /model · /model set <id>");
        return;
    }
    let name = args.iter().skip(1).copied().collect::<Vec<_>>().join(" ");
    let name = name.trim();
    if name.is_empty() {
        set_ok(chat, shell, "用法: /model set <id>");
        return;
    }
    let (base, _old, temp, ctx_tok, think) = load_client_llm_text_fields_from_storage();
    // 写回要等 `GET` → 合并 → `PUT` 的真实结果才知道成没成（此前 fire-and-forget，失败照样报「已同步」）。
    let model = name.to_string();
    let shell = shell.clone();
    spawn_local(async move {
        match persist_client_llm_to_storage_async(&base, &model, &temp, &ctx_tok, &think, None, loc)
            .await
        {
            Ok(_) => set_ok(
                chat,
                &shell,
                format!("已设 model={model}（已同步 user-data）"),
            ),
            Err(e) => set_err(&shell, format!("写入失败: {e}")),
        }
    });
}

pub(super) fn handle_api_base(
    args: &[&str],
    shell: &ComposerStreamShell,
    chat: ChatSessionSignals,
    loc: Locale,
) {
    if args.is_empty() {
        let (base, model, ..) = load_client_llm_text_fields_from_storage();
        set_ok(chat, shell, format!("api_base={base} · model={model}"));
        return;
    }
    if !args
        .first()
        .copied()
        .unwrap_or("")
        .eq_ignore_ascii_case("set")
    {
        set_ok(chat, shell, "用法: /api-base · /api-base set <url>");
        return;
    }
    let url = args.iter().skip(1).copied().collect::<Vec<_>>().join(" ");
    let url = url.trim();
    if url.is_empty() {
        set_ok(chat, shell, "用法: /api-base set <url>");
        return;
    }
    let (_old, model, temp, ctx_tok, think) = load_client_llm_text_fields_from_storage();
    let base_url = url.to_string();
    let shell = shell.clone();
    spawn_local(async move {
        match persist_client_llm_to_storage_async(
            &base_url, &model, &temp, &ctx_tok, &think, None, loc,
        )
        .await
        {
            Ok(_) => set_ok(
                chat,
                &shell,
                format!("已设 api_base={base_url}（已同步 user-data）"),
            ),
            Err(e) => set_err(&shell, format!("写入失败: {e}")),
        }
    });
}

pub(super) fn handle_context(shell: &ComposerStreamShell, chat: ChatSessionSignals, loc: Locale) {
    let stream = shell.stream.clone();
    spawn_local(async move {
        match fetch_status(&crate::api::connection_scope::active_holder(), loc).await {
            Ok(s) => {
                stream.status_err.set(None);
                push_control_slash_notice(
                    chat,
                    format!(
                        "llm_context_tokens={} · effective_char_budget={} · counting_model={}",
                        s.llm_context_tokens,
                        s.effective_context_char_budget,
                        s.tiktoken_prompt_counting_model
                    ),
                );
            }
            Err(e) => stream.set_error(format!("/context 失败: {e}")),
        }
    });
}

pub(super) fn handle_skills(shell: &ComposerStreamShell, chat: ChatSessionSignals, loc: Locale) {
    let stream = shell.stream.clone();
    spawn_local(async move {
        match fetch_skills(loc).await {
            Ok(d) if !d.enabled => {
                stream.status_err.set(None);
                push_control_slash_notice(chat, "skills 已关闭（skills_enabled=false）");
            }
            Ok(d) if d.skills.is_empty() => {
                stream.status_err.set(None);
                push_control_slash_notice(
                    chat,
                    format!("当前未发现 skills（dir={}）", d.skills_dir),
                );
            }
            Ok(d) => {
                // 抬头 / 条目 / 截断尾行由共享层排版，与 TUI `/skills` 逐字一致 ——
                // 此前这里漏了空描述的分支（会印出 `  /id — `）和截断尾行。
                let rows: Vec<SkillRow> = d
                    .skills
                    .iter()
                    .map(|s| SkillRow {
                        id: s.id.as_str(),
                        description: s.description.as_str(),
                    })
                    .collect();
                let text = skill_lines(&rows).join("\n");
                stream.status_err.set(None);
                push_control_slash_notice(chat, text);
            }
            Err(e) => stream.set_error(format!("列出 skills 失败: {e}")),
        }
    });
}

pub(super) fn handle_api_key(
    args: &[&str],
    shell: &ComposerStreamShell,
    chat: ChatSessionSignals,
    loc: Locale,
) {
    let sub = args.first().copied().unwrap_or("").to_ascii_lowercase();
    match sub.as_str() {
        "" | "help" | "?" => set_ok(
            chat,
            shell,
            "用法: /api-key status · /api-key set <密钥> · /api-key clear（密钥不进对话记录）",
        ),
        "status" => {
            let has = client_llm_storage_has_api_key();
            set_ok(
                chat,
                shell,
                if has {
                    "本机已设置 client_llm API 密钥（值已隐藏）"
                } else {
                    "本机尚未设置 client_llm API 密钥"
                },
            );
        }
        "clear" => {
            let shell = shell.clone();
            spawn_local(async move {
                match clear_client_llm_api_key_storage_async(loc).await {
                    Ok(_) => set_ok(chat, &shell, "已清除 client_llm API 密钥"),
                    Err(e) => set_err(&shell, format!("清除失败: {e}")),
                }
            });
        }
        "set" => {
            let secret = args.iter().skip(1).copied().collect::<Vec<_>>().join(" ");
            let secret = secret.trim().to_string();
            if secret.is_empty() {
                set_ok(chat, shell, "用法: /api-key set <密钥>");
                return;
            }
            let (base, model, temp, ctx_tok, think) = load_client_llm_text_fields_from_storage();
            let shell = shell.clone();
            spawn_local(async move {
                match persist_client_llm_to_storage_async(
                    &base,
                    &model,
                    &temp,
                    &ctx_tok,
                    &think,
                    Some(&secret),
                    loc,
                )
                .await
                {
                    Ok(Some(PersistKind::BrowserInsecure)) => set_ok(
                        chat,
                        &shell,
                        "已写入 API 密钥（不进对话；浏览器弱持久化，建议使用壳）",
                    ),
                    Ok(_) => set_ok(chat, &shell, "已写入 API 密钥（不进对话；已存本机钥匙串）"),
                    Err(e) => set_err(&shell, format!("写入失败: {e}")),
                }
            });
        }
        _ => set_ok(
            chat,
            shell,
            "用法: /api-key status · /api-key set <密钥> · /api-key clear",
        ),
    }
}
