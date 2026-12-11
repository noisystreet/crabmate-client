//! 工具相关 SSE 回调工厂（`on_tool_output_chunk` / `on_tool_result` / `on_tool_call`）。

use std::collections::HashMap;
use std::rc::Rc;

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::super::turn_layout::{ResultOnlyToolStep, TurnLayout};
use crate::api::{OnToolCallFn, fetch_tool_job_output, fetch_tool_job_status};
use crate::app::session::ops::{make_message_id, message_created_ms};
use crate::i18n;
use crate::i18n::Locale;
use crate::message_format::tool_stored_text_from_result_info;
use crate::sse_dispatch::{ToolJobState, ToolOutputChunkInfo, ToolResultInfo};
use crate::storage::{StoredMessage, StoredMessageState};
use crate::timeline_scan::timeline_state_tool;
use crabmate_client_api::tool_display::{ToolDisplayInput, tool_display_line};
use crabmate_tool_card::{
    ToolCardInput, ToolCardLocale, compact_one_line, tool_card_compact_text, tool_card_text,
};

use super::super::super::context::ChatStreamCallbackCtx;
use super::super::super::per_stream_accum::PerStreamAccum;
use super::super::super::stream_control_reducer::StreamControlEvent;
use super::super::helpers::*;

/// 客户端本地输出保留上限（服务端环形 ≤256 KiB；此处兜底，防长时间任务跨轮累积无界）。
const LOCAL_OUTPUT_MAX_BYTES: usize = 1024 * 1024;

/// 轮询节奏：有新输出（活跃）用快档；连续空闲按 ×2 退避到 `idle_cap`。
const MIN_LIVE_MS: u32 = 500;
/// 实时流开启时的空闲退避上限（有输出立即回快档；接近"实时"且空闲不空转）。
const MAX_IDLE_MS: u32 = 30_000;
/// 兼容回退（旧 serve 无 `/output`）时的空闲退避上限：无输出事件信号，故收紧以保
/// 持终态/取消按钮延迟可感知（历史指数退避最坏 ~6.4s，此处封顶 5s）。
const MAX_FALLBACK_MS: u32 = 5_000;

/// 下一轮等待时长：本 tick 有新输出 → 回到快档；否则 ×2 退避（封顶）。
fn next_poll_interval(current_ms: u32, got_new: bool, fast_ms: u32, idle_cap_ms: u32) -> u32 {
    if got_new {
        fast_ms
    } else {
        current_ms.saturating_mul(2).min(idle_cap_ms)
    }
}

/// 把 `/output` 本 tick 增量并入本地窗口并执行上限裁剪（超限丢最旧、标 `truncated`）。
/// 独立成小函数以控制轮询循环复杂度（lizard CCN ≤ 10）。
fn append_output_window(
    poll: &crate::sse_dispatch::ToolJobOutputPoll,
    lines: &mut Vec<crate::sse_dispatch::ToolJobOutputLine>,
    head: &mut usize,
    out_bytes: &mut usize,
    truncated: &mut bool,
) {
    for it in &poll.items {
        *out_bytes += it.text.len();
        lines.push(it.clone());
    }
    while *out_bytes > LOCAL_OUTPUT_MAX_BYTES && lines.len() > *head + 1 {
        *out_bytes = out_bytes.saturating_sub(lines[*head].text.len());
        *head += 1;
        *truncated = true;
    }
}

/// 后台任务轮询：**自适应退避**——有输出时 ~500ms 快档实时滚动（`tail -f` 体感），
/// 连续空闲按 ×2 退避到 30s（旧 serve 回退路径封顶 5s），收到新输出立即回快档；
/// 终态后**无间隔**继续排水直到 `eof=true` 再停止。
/// 每轮同时取一次状态快照（终态 `exit_code`/`summary`、取消按钮可见性由响应式重建保证）。
/// 更新 `tool_job_states` map（tool_call_id → 快照），供气泡输出/状态/取消按钮响应式刷新。
///
/// **兼容回退**：旧服务端无 `/output` 路由（404）时实时流自动关闭，回退到纯状态轮询
/// （行为同历史版本：拉到终态即停）；`404`/`410`（不存在/过期）与网络错误仍停止，保留
/// 最后一次已知快照。本 tick 取不到输出且已终态时立即停止，避免「无 eof 的空转忙轮询」。
fn spawn_tool_job_polling(
    tool_call_id: String,
    job_id: String,
    loc: Locale,
    states: RwSignal<HashMap<String, ToolJobState>>,
) {
    spawn_local(async move {
        let mut cursor: Option<u64> = None;
        let mut lines: Vec<crate::sse_dispatch::ToolJobOutputLine> = Vec::new();
        let mut head: usize = 0;
        let mut out_bytes: usize = 0;
        let mut truncated = false;
        let mut output_ok = true;
        let mut saw_output = false;
        let mut delay_ms = MIN_LIVE_MS;
        let mut idle_cap = MAX_IDLE_MS;
        loop {
            // 1) 实时输出增量（游标续读；环形截断时服务端标 truncated）。
            let poll = if output_ok {
                match fetch_tool_job_output(
                    &crate::api::connection_scope::active_holder(),
                    &job_id,
                    cursor,
                    loc,
                )
                .await
                {
                    Ok(p) => {
                        saw_output = true;
                        Some(p)
                    }
                    // 首拉即失败（旧服务端无 `/output`）：永久回退状态轮询；
                    // 已成功过则视为瞬时抖动：本 tick 跳过输出，下 tick 自愈。
                    Err(_) => {
                        if !saw_output {
                            output_ok = false;
                            idle_cap = MAX_FALLBACK_MS;
                        }
                        None
                    }
                }
            } else {
                None
            };
            let got_new = poll.as_ref().is_some_and(|p| !p.items.is_empty());
            let poll_present = poll.is_some();
            // 2) 状态快照（终态 exit/summary 等；与输出增量合并后整体入 map）。
            let state = match fetch_tool_job_status(
                &crate::api::connection_scope::active_holder(),
                &job_id,
                loc,
            )
            .await
            {
                Ok(s) => s,
                Err(_) => break,
            };
            let terminal = state.is_terminal();
            let mut merged = state;
            merged.output_lines = lines[head..].to_vec();
            merged.output_truncated = truncated;
            let mut drained = false;
            if let Some(p) = poll {
                cursor = Some(p.cursor);
                truncated |= p.truncated;
                drained = p.eof;
                append_output_window(&p, &mut lines, &mut head, &mut out_bytes, &mut truncated);
                merged.output_lines = lines[head..].to_vec();
                merged.next_output_cursor = p.cursor;
                merged.output_truncated = truncated;
                merged.output_eof = p.eof;
            }
            states.update(|m| {
                m.insert(tool_call_id.clone(), merged);
            });
            if drained || (terminal && !poll_present) {
                break;
            }
            if !terminal {
                delay_ms = next_poll_interval(delay_ms, got_new, MIN_LIVE_MS, idle_cap);
                TimeoutFuture::new(delay_ms).await;
            }
        }
    });
}

pub(in super::super) fn make_on_tool_output_chunk(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
) -> Rc<dyn Fn(ToolOutputChunkInfo)> {
    Rc::new(move |info: ToolOutputChunkInfo| {
        if stream_ctx.is_stale() {
            return;
        }
        stream_ctx.scratch.apply_stream_control_event(
            &stream_ctx.shell.stream,
            StreamControlEvent::ToolOutputChunk,
        );
        let tid = info.tool_call_id.trim();
        if tid.is_empty() {
            return;
        }
        // 热路径：只写 tool_output_chunks overlay，不写 sessions。
        stream_ctx.chat.tool_output_chunks.update(|m| {
            m.entry(tid.to_string())
                .and_modify(|t| t.push_str(&info.chunk))
                .or_insert_with(|| {
                    if info.name.as_deref() == Some("terminal_session") {
                        crate::message_format::strip_ansi_codes(&info.chunk)
                    } else {
                        info.chunk.clone()
                    }
                });
        });
    })
}

/// 后台任务（`run_command` 的 `async:true`）：登记初始快照并启动轮询（终态落定后停止）。
/// 无 `tool_job_id` 或无 `tool_call_id` 时直接返回（普通工具结果不受影响）。
fn register_background_tool_job(
    states: RwSignal<HashMap<String, ToolJobState>>,
    info: &ToolResultInfo,
    loc: Locale,
) {
    let Some(job_id) = info.tool_job_id.as_deref().filter(|s| !s.is_empty()) else {
        return;
    };
    let Some(tid) = info
        .tool_call_id
        .as_deref()
        .filter(|t| !t.trim().is_empty())
    else {
        return;
    };
    let initial = ToolJobState {
        id: job_id.to_string(),
        status: info
            .tool_job_status
            .clone()
            .unwrap_or_else(|| "queued".to_string()),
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
    };
    states.update(|m| {
        m.insert(tid.to_string(), initial);
    });
    spawn_tool_job_polling(tid.to_string(), job_id.to_string(), loc, states);
}

pub(in super::super) fn make_on_tool_result(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
) -> Rc<dyn Fn(ToolResultInfo)> {
    Rc::new(move |info: ToolResultInfo| {
        if stream_ctx.is_stale() {
            return;
        }
        stream_ctx
            .scratch
            .apply_stream_control_event(&stream_ctx.shell.stream, StreamControlEvent::ToolResult);
        let loc = stream_ctx.locale.get_untracked();
        let stored = tool_stored_text_from_result_info(&info, loc);
        let t = stored.compact.clone();
        let detail = stored.detail.clone();

        let id = make_message_id();
        let tl_ok = info.ok.unwrap_or(true);
        let state = timeline_state_tool(&id, tl_ok);
        let stream_ctx_rc = Rc::clone(&stream_ctx);
        let mut updated_existing = false;
        let mut inserted_new_tool = false;
        stream_ctx.update_bound_session(|s| {
            let tid = info
                .tool_call_id
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty());
            let idx_by_tid = tid.and_then(|t| index_of_loading_tool_by_call_id(&s.messages, t));
            let fifo_id = idx_by_tid
                .is_none()
                .then(|| stream_ctx_rc.scratch.take_pending_tool_fifo_head())
                .flatten();
            let idx_opt = idx_by_tid.or_else(|| {
                fifo_id
                    .as_deref()
                    .and_then(|pid| index_of_message_id(&s.messages, pid))
            });
            if let Some(idx) = idx_opt {
                let m = &mut s.messages[idx];
                m.text = t.clone();
                m.reasoning_text = detail.clone();
                m.state = Some(state.clone());
                m.is_tool = true;
                if m.tool_call_id.is_none() {
                    m.tool_call_id = info.tool_call_id.clone().filter(|x| !x.trim().is_empty());
                }
                if let Some(tn) = non_empty_trimmed_tool_name(&info.name) {
                    m.tool_name = Some(tn);
                }
                updated_existing = true;
            }
            if !updated_existing {
                let msg = StoredMessage {
                    id: id.clone(),
                    role: "system".to_string(),
                    text: t.clone(),
                    reasoning_text: detail.clone(),
                    image_urls: vec![],
                    state: Some(state.clone()),
                    is_tool: true,
                    tool_call_id: info.tool_call_id.clone().filter(|x| !x.trim().is_empty()),
                    tool_name: non_empty_trimmed_tool_name(&info.name),
                    created_at: message_created_ms(),
                };
                s.messages.push(msg);
                inserted_new_tool = true;
            }
        });
        // 工具结果已写入 sessions，清除 overlay 中累积的工具输出。
        if let Some(tid) = info
            .tool_call_id
            .as_deref()
            .filter(|t| !t.trim().is_empty())
        {
            stream_ctx.chat.tool_output_chunks.update(|m| {
                m.remove(tid);
            });
        }
        // 后台任务（`run_command` 的 `async:true`）：登记初始快照并启动轮询（终态落定后停止）。
        register_background_tool_job(stream_ctx.chat.tool_job_states, &info, loc);
        if inserted_new_tool {
            let tool_name = non_empty_trimmed_tool_name(&info.name).unwrap_or_default();
            let declared = info
                .tool_call_id
                .as_deref()
                .map(str::trim)
                .filter(|tid| !tid.is_empty())
                .map(|tid| ResultOnlyToolStep {
                    tool_call_id: tid,
                    name: tool_name.as_str(),
                    summary: t.as_str(),
                });
            TurnLayout::on_tool_result_inserted(&stream_ctx, id.as_str(), declared);
        } else {
            TurnLayout::pin_loading_tail(&stream_ctx);
        }
    })
}

/// 「打开此文件」：SSE 期从结构化 arguments 提取工作区相对路径，记入运行时 overlay
/// （tool_call_id → path）；重载/水合后无路径 → 不渲染按钮（不做假按钮）。
fn capture_write_tool_file_path(
    stream_ctx: &ChatStreamCallbackCtx,
    tcid: Option<&str>,
    name: &str,
    preview: Option<&str>,
    full: Option<&str>,
) {
    let Some(tcid) = tcid else {
        return;
    };
    let Some(path) = write_tool_file_path(name, preview, full) else {
        return;
    };
    stream_ctx.chat.tool_file_paths.update(|m| {
        m.insert(tcid.to_string(), path);
    });
}

/// 共享渲染器的 locale（工具卡文案在 `crabmate-tool-card`，与 TUI 同一份）。
fn tool_card_locale(locale: Locale) -> ToolCardLocale {
    match locale {
        Locale::ZhHans => ToolCardLocale::ZhHans,
        Locale::En => ToolCardLocale::En,
    }
}

/// 共享推导的薄封装：`full`（完整参数）与 `preview`（截断预览）分别试一次。
fn tool_display_line_for(name: &str, summary: &str, args: Option<&str>) -> Option<String> {
    tool_display_line(&ToolDisplayInput {
        name,
        summary: Some(summary),
        args,
    })
}

pub(in super::super) fn chat_stream_on_tool_call_builder(
    stream_ctx: Rc<ChatStreamCallbackCtx>,
    accum: Rc<PerStreamAccum>,
) -> OnToolCallFn {
    Rc::new(
        move |name: String,
              summary: String,
              preview: Option<String>,
              full: Option<String>,
              goal_id: Option<String>,
              tool_call_id: Option<String>| {
            if stream_ctx.is_stale() {
                return;
            }
            TurnLayout::demote_answer_before_tools(stream_ctx.as_ref(), accum.as_ref());
            // demote keep-ui；sync_turn_projection 同帧原子移交（I14），release 幂等补清 overlay。
            stream_ctx.scratch.apply_stream_control_event(
                &stream_ctx.shell.stream,
                StreamControlEvent::ToolCallDeclared,
            );
            let loc = stream_ctx.locale.get_untracked();
            let card_loc = tool_card_locale(loc);
            // 展示文本推导统一走 `crabmate-client-api` 的共享纯逻辑（TUI 同一份）：它会认出
            // Server 的 `tool: <name>` 占位串，改从参数 JSON 取 `command`/`path`/`pattern`。
            let derived = tool_display_line_for(&name, &summary, full.as_deref())
                .or_else(|| tool_display_line_for(&name, &summary, preview.as_deref()));
            let core = derived.clone().unwrap_or_else(|| {
                if name.trim().is_empty() {
                    i18n::tool_card_fallback(loc).to_string()
                } else {
                    format!("{}{}", i18n::tool_card_prefix(loc), name.trim())
                }
            });
            // 单行与展开区**都交给共享渲染器**（issue #616 的 A）：执行中只是「同一份输入 +
            // `ok = None` + 空 output」；`on_tool_result` 用 `ok = Some(..)` + output 调同一对
            // 函数 —— 两态因此同句式，展开区只追加结果段，而不是换一套模板重画。
            //
            // 名字必须传**工具 id**（`run_command`），不是人类名：共享渲染器的
            // `render_tool_title` 自己就把 id 映射成人类名，而 compact / 详情里所有
            // 「这个工具要不要特殊处理」的判断都按 id 匹配（`compact_run_command_invocation`、
            // `TOOLS_SKIP_APPEND_RAW_OUTPUT`、`terminal_session` 的早退…）。
            // 传人类名不会报错，只会静默失效 —— 最明显的一处是跳过白名单：
            // `read_file` 的详情会把原始输出再拼一遍（「读取文件」不在表里）。
            // 名字为空（异常流 / 旧数据）时**不能**交给渲染器 —— 它对空 name 返回空串，
            // 卡片会一片空白；用 `tool_card_fallback` 兜底。
            let name_trim = name.trim();
            let (text, detail) = if name_trim.is_empty() {
                (
                    compact_one_line(i18n::tool_card_fallback(loc)),
                    String::new(),
                )
            } else {
                let running = ToolCardInput {
                    name: name_trim.to_string(),
                    goal_id,
                    tool_call_id: tool_call_id.clone(),
                    result_version: 1,
                    // `summary` 喂**推导后**的那一行。Server 大多数情况自己就能推出来
                    // （`cm_tool_registry::summary_args`；run_command 的 args 已支持
                    // array / string），但未注册工具、声明 `ToolSummaryKind::None`、或
                    // Dynamic 摘要对空参数返回 None 时，它会退化成 `tool: <name>`。
                    // `derived`（`crabmate-client-api::tool_display`）就是这层兼容：
                    // summary 不是占位就直接用它，是占位才回落到 args 语义槽。
                    // 只喂给 `core`（turn 布局）而让卡片看占位串，执行中的卡片就没有命令。
                    summary: Some(derived.clone().unwrap_or_else(|| summary.clone())),
                    output: String::new(),
                    ok: None,
                    exit_code: None,
                    error_code: None,
                    failure_category: None,
                    structured_preview: None,
                    tool_job_id: None,
                    tool_job_poll_url: None,
                    tool_job_status: None,
                };
                (
                    compact_one_line(&tool_card_compact_text(&running, card_loc)),
                    tool_card_text(&running, card_loc),
                )
            };
            let id = make_message_id();
            let tcid = tool_call_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            capture_write_tool_file_path(
                stream_ctx.as_ref(),
                tcid.as_deref(),
                name.as_str(),
                preview.as_deref(),
                full.as_deref(),
            );
            let tool_msg = StoredMessage {
                id: id.clone(),
                role: "system".to_string(),
                text,
                reasoning_text: detail,
                image_urls: vec![],
                state: Some(StoredMessageState::Loading),
                is_tool: true,
                tool_call_id: tcid.clone(),
                tool_name: non_empty_trimmed_tool_name(&name),
                created_at: message_created_ms(),
            };
            if let Some(ref tcid) = tcid {
                stream_ctx
                    .scratch
                    .on_turn_tool_call(tcid.as_str(), name.trim(), core.as_str());
                TurnLayout::on_tool_call_declared(stream_ctx.as_ref(), tool_msg);
                stream_ctx.scratch.sync_turn_projection(stream_ctx.as_ref());
                TurnLayout::release_loading_after_tool_projection(stream_ctx.as_ref());
                stream_ctx.scratch.sync_stream_preview(stream_ctx.as_ref());
            } else {
                TurnLayout::on_tool_call_declared(stream_ctx.as_ref(), tool_msg);
                stream_ctx.scratch.enqueue_pending_tool_message_id(id);
            }
        },
    )
}
