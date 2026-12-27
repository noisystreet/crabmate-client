//! AG-UI SSE `data:` 块的单行分类：文本 / 思维链 / 命令审批 / 工具调用事件。
//!
//! AG-UI 纯解析已下沉 `crabmate-client-api::ag_ui_parser`；本模块只把共享解析器的回调
//! 收敛成终端所需的 [`LineAction`]（收集器模式），不再自带一份 AG-UI 子集。
//!
//! 独立成模块以免 `chat_stream.rs` 单文件超行数门禁（≤920 行 / CCN ≤10）。

use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

use crabmate_client_api::ag_ui_parser::parse_ag_ui_line;
use crabmate_client_api::context_axis::{
    context_trim_after_used_tokens, context_trim_history_removed,
};
use crabmate_client_api::prompt_tokens::{
    TiktokenPromptTokensSnapshot, tiktoken_from_ag_ui_object,
};
use crabmate_client_api::sse_dispatch::{
    ClarificationQuestionnaireInfo, CommandApprovalData, SseClarifyTraceHooks, SseControlSink,
    SseDispatch, SseNoticeTimelineHooks, SseTurnPhaseHooks, SseWorkspaceToolHooks, TimelineLogInfo,
    ToolResultInfo,
};
use crabmate_client_api::timeline_skill::{SkillInjectInfo, skill_inject_from_detail};
use crabmate_client_api::tool_display::{ToolDisplayInput, tool_display_line};
use serde_json::Value;

use crate::serve::error::TermError;
use crate::tool_row::{
    card_input_from_result, row_detail, row_signal, row_signal_from_output, tool_card_input_running,
};

/// 摘要行缺省工具名（`metadata.name` 缺失时）。
const DEFAULT_TOOL_NAME: &str = "tool";

/// 摘要行字符上限（字符级截断，不切代理对）。
const NOTE_MAX_CHARS: usize = 160;

/// 畸形审批载荷提示。serve 端审批等待无超时，静默跳过会让回合挂起直到用户停止。
const MALFORMED_APPROVAL_HINT: &str =
    "[crabmate-tui] command_approval 数据形状不符契约，已跳过审批；如回合无响应请停止该回合";

/// 一行 AG-UI SSE 的处置动作（与 Web `parser_v2` / `sse_dispatch` 语义对齐的子集）。
#[derive(Debug)]
pub(crate) enum LineAction {
    Skip,
    WriteOut(String),
    WriteErr(String),
    /// 系统提示行（stderr / 全屏 System 事件），如畸形审批数据提醒。
    System(String),
    Approve(CommandApprovalData),
    /// `TOOL_CALL_START`：工具开始（显示工具行开始态）。
    ///
    /// `note` 是事件自带的「要执行什么」（`summary` 或 `arguments` / `argsPreview`）：
    /// 有它才能在执行中就看到实际命令，而不是等 `TOOL_CALL_RESULT` 回来才补。
    ToolStart {
        tool_call_id: String,
        name: String,
        note: Option<String>,
    },
    /// `TOOL_CALL_ARGS`：参数全量帧（启动帧的 `summary`/`argsPreview` 之外的补充）。
    ToolArgs {
        tool_call_id: String,
        args: String,
    },
    /// `TOOL_CALL_RESULT`（非 partial 收尾）：工具结束 + 结果摘要 + 结果全文。
    ///
    /// `note` 是**压成一行**的摘要（工具行只画得下一行），`detail` 是 `output` 原样全文 ——
    /// 两者一起下发，而不是让上层再从 `detail` 里截一行出来：摘要要按 serve 的
    /// `metadata.summary` 优先（见 [`tool_result_action`]），这层知识只在这里有。
    ToolResult {
        tool_call_id: String,
        name: String,
        ok: Option<bool>,
        note: Option<String>,
        /// 完整输出（不含 partial 增量帧）；空输出为 `None`。
        detail: Option<String>,
        /// 这一行工具卡指向的文件（issue #845 项 4；共享层 `primary_path` 的结果）。
        path: Option<String>,
    },
    /// 带 `tiktokenPromptTokens` 的帧（`RUN_FINISHED` / `CUSTOM conversation_saved`）的用量快照：
    /// 这是唯一携带 `used_input_tokens` 的来源（状态行上下文段与会话内水位靠它）。
    PromptTokens(TiktokenPromptTokensSnapshot),
    /// `CUSTOM timeline_log` 里 `kind=context_trim`：服务端压缩 / 裁剪了窗口，
    /// 会话内水位要**回落**到 `after_tokens`（否则只增不减，数字虚高）。
    ContextTrim {
        after: u32,
    },
    /// `CUSTOM timeline_log` 里 `kind=context_inject` 且 `detail.skills` 非空：
    /// 这一轮确实调用了 skill。Desktop 画 skill 卡，TUI 画一行技能行（ADR 0003）。
    ///
    /// `skills` 的两种形状（新对象数组 `{id, source}` / 旧字符串数组 + `forced`）都在共享层
    /// `crabmate_client_api::timeline_skill` 解析，这里只消费结果。
    SkillInject(SkillInjectInfo),
    /// `CUSTOM clarification_questionnaire`：模型要澄清，下发一份 1～12 题的问卷。
    ///
    /// TUI 把它做成待填表单（issue #424），答案随**下一条** `POST /chat/stream` 回传 ——
    /// 与审批不同，它不阻塞本轮流：问卷到的时候这一轮可能还在跑（Server 是在工具成功
    /// 后由 `execute_tools` 补发，工具结果还要回喂模型）。
    Clarify(ClarificationQuestionnaireInfo),
    Plain(String),
}

/// 排查开关：`CM_TUI_SSE_DUMP=<file>` 时把「可能与用量有关」的原始帧追加写入该文件。
///
/// 只在排查「状态栏没有 ctx」时打开。未设置时每行只多一次 `OnceLock` 读（无系统调用、
/// 不碰文件），高频 token 流下开销可忽略；设置后也只写含关键字的那几帧，不会把整条流转存。
fn dump_frame(line: &str) {
    if !dump_worthy(line) {
        return;
    }
    let Some(path) = dump_path() else {
        return;
    };
    // 每帧先落一条判定记录：`carries_snapshot` 是排查「状态行冻住」时唯一的硬事实 ——
    // 「这帧到底有没有带 `tiktokenPromptTokens`」不该靠人肉逐行读 JSON 去数。
    let mut fields = serde_json::Map::new();
    fields.insert(
        "carries_snapshot".to_string(),
        Value::from(carries_snapshot(line)),
    );
    append_diag("frame", Value::Object(fields));
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        // 诊断 dump（CM_TUI_SSE_DUMP）：写盘失败不得中断正在跑的流。
        let _ = writeln!(f, "{line}");
    }
}

/// 该帧是否携带用量快照：与 [`prompt_tokens_from_line`] 同一判据，避免两处口径漂移。
fn carries_snapshot(line: &str) -> bool {
    prompt_tokens_from_line(line).is_some()
}

/// dump 文件路径（`CM_TUI_SSE_DUMP` 未设时为 `None`）；原始帧与诊断记录共用同一份缓存。
fn dump_path() -> Option<&'static PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("CM_TUI_SSE_DUMP").map(PathBuf::from))
        .as_ref()
}

/// 追加一条**诊断记录**（与原始帧同文件）。
///
/// 记录里不带 `type` 字段 —— 真 SSE 帧一定有，所以两种行可以分开取：
/// `grep '"type"'` 拿原始帧、`grep '"kind"'` 拿诊断记录。若把标记塞进原始行，
/// 既破坏「一行一帧」的可读性，也会让按行重放的排查手段失效。
pub(crate) fn append_diag(kind: &str, fields: Value) {
    let Some(path) = dump_path() else {
        return;
    };
    let Value::Object(mut map) = fields else {
        return;
    };
    map.insert("kind".to_string(), Value::String(kind.to_string()));
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        // 同上：诊断写入失败不影响主流程。
        let _ = writeln!(f, "{}", Value::Object(map));
    }
}

/// 值得落盘的关键字：用量快照本身、终止帧、会话保存帧。
fn dump_worthy(line: &str) -> bool {
    // 只看 `tiktoken`/`RUN_FINISHED` 不够：当真快照没来时，需要知道 serve 到底发了哪些控制帧
    // （`RUN_FINISHED` 有没有 `tiktokenPromptTokens`、有没有 `conversation_saved`）。
    // 正文 / 思维链 / 工具参数增量才是高频路径，排除它们之后每回合只剩几行。
    let control = line.contains("tiktoken")
        || line.contains("RUN_FINISHED")
        || line.contains("conversation_saved")
        || line.contains("\"type\":\"");
    control
        && !line.contains("TEXT_MESSAGE_CONTENT")
        && !line.contains("REASONING_MESSAGE_CONTENT")
        && !line.contains("TOOL_CALL_ARGS")
}

/// 帧里的 tiktoken 用量。serve 把它挂在**事件根**（`RUN_FINISHED`，外层键是 camelCase
/// `tiktokenPromptTokens`），`CUSTOM conversation_saved` 则挂在 `data` 下 —— 两处都取，
/// camel/snake 命名差异交给 `tiktoken_from_ag_ui_object`。
///
/// 先做字段名守卫：这条路径每条 SSE 行都要走一遍，而正文增量里不可能出现这个键，
/// 所以高频 token 流不会被这条多解一次 JSON。
fn prompt_tokens_from_line(line: &str) -> Option<TiktokenPromptTokensSnapshot> {
    if !line.contains("tiktokenPromptTokens") && !line.contains("tiktoken_prompt_tokens") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    tiktoken_from_ag_ui_object(&v).or_else(|| v.get("data").and_then(tiktoken_from_ag_ui_object))
}
/// 这一行是不是**回合终态帧**（`RUN_FINISHED` / `RUN_ERROR`）——共享解析器把它们归为
/// `SseDispatch::StreamEnded`。
///
/// 单独开一个谓词的原因：`classify_line` 不消费这个 dispatch（TUI 只按渲染动作走），
/// 而且带 `tiktokenPromptTokens` 的 `RUN_FINISHED` 会在 `classify_line` 入口就被短路成
/// [`LineAction::PromptTokens`] —— 那一帧**同时也是终态**，不能因此漏记。
///
/// `RUN_ERROR` 在本文件里由 `classify_line` 的 `Err(TermError::RunError)` 收口（更早返回），
/// 所以那边不依赖这个 flag；谓词仍把它算终态，是为了语义完整（它同样是回合的结束）。
///
/// #782：读到 EOF 却没见到终态帧说明流被截断，**不能**算回合完成。
pub(crate) fn is_terminal_frame(line: &str) -> bool {
    // 先做一次廉价子串预筛：`handle_sse_data` 是**逐行**（每个正文 delta 也算一行）调用，
    // 而 `parse_with_collector` = serde_json 解析 + 整套 dispatch —— 正文是热路径，
    // 别让每个 delta 都多一次解析。同 `prompt_tokens_from_line` 的做法。
    // 命中子串不代表就是终态帧（正文里也可能出现这两个词），后面仍由解析器判定。
    if !line.contains("RUN_FINISHED") && !line.contains("RUN_ERROR") {
        return false;
    }
    parse_with_collector(line, &RefCell::new(Collected::default())) == SseDispatch::StreamEnded
}

/// 单行 AG-UI SSE → 终端动作。
pub(crate) fn classify_line(line: &str) -> Result<LineAction, TermError> {
    dump_frame(line);
    // 带用量快照的帧先摘出来：其余分支对它无动作，而这是唯一的 token 实测来源。
    if let Some(snap) = prompt_tokens_from_line(line) {
        return Ok(LineAction::PromptTokens(snap));
    }
    let acc = RefCell::new(Collected::default());
    let dispatch = parse_with_collector(line, &acc);
    if dispatch == SseDispatch::Plain {
        // 未知 `type` 的 AG-UI 事件：共享解析器按纯文本回落，TUI 保持现状静默跳过
        // （终端不把原始 JSON 打进聊天正文）。
        if is_ag_ui_event(line) {
            return Ok(LineAction::Skip);
        }
        return Ok(LineAction::Plain(line.to_string()));
    }
    let collected = std::mem::take(&mut *acc.borrow_mut());
    resolve(collected)
}

/// 用一次性收集器跑共享解析器：钩子只写槽位、永不失败，故无需 `?` 传播。
fn parse_with_collector(line: &str, acc: &RefCell<Collected>) -> SseDispatch {
    let mut on_error = |msg: String| acc.borrow_mut().run_error(msg);
    let mut on_delta = |s: String| acc.borrow_mut().text(s);
    let mut on_reasoning_delta = |s: String| acc.borrow_mut().reasoning(s);
    let mut on_tool_call = |name: String,
                            summary: String,
                            args_preview: Option<String>,
                            args_full: Option<String>,
                            _goal_id: Option<String>,
                            tool_call_id: Option<String>| {
        // 事件里已经有「要执行什么」：推导规则统一在 `crabmate_client_api::tool_display`
        // （TUI 与 Web 共用一份）。它会认出 Server 的 `tool: <name>` 占位串，改从参数
        // JSON 里取 `command`/`path`/`pattern`，避免工具行只剩工具名。
        // 先试完整参数、再试截断预览（与 Desktop 同序）。
        let derived = tool_display_line(&ToolDisplayInput {
            name: &name,
            summary: Some(summary.as_str()),
            args: args_full.as_deref(),
        })
        .or_else(|| {
            tool_display_line(&ToolDisplayInput {
                name: &name,
                summary: Some(summary.as_str()),
                args: args_preview.as_deref(),
            })
        });
        // 一行文案走工具卡的 compact 生成器（#731，与 Desktop 同一份）：执行中与跑完
        // 因此是同一句式。取的是**旁侧信号**（标签已经承担名字）；生成不出内容时回退
        // 到上面推导出的那行。
        let note = row_signal(&tool_card_input_running(
            &name,
            &summary,
            derived.as_deref(),
            None,
            None,
        ))
        .or(derived)
        .map(|s| trim_tail(&s));
        acc.borrow_mut().tool_start(tool_call_id, name, note);
    };
    let mut on_tool_args =
        |tool_call_id: String, args: String| acc.borrow_mut().tool_args(tool_call_id, args);
    let mut on_tool_result = |info: ToolResultInfo| acc.borrow_mut().tool_result(info);
    let mut on_approval = |req: CommandApprovalData| acc.borrow_mut().approve(req);
    let mut on_approval_invalid = || acc.borrow_mut().system(MALFORMED_APPROVAL_HINT);
    // 问卷题面整份到达（不是增量）：直接存槽位，交给上层开表单。
    let mut on_clarify = |info: ClarificationQuestionnaireInfo| acc.borrow_mut().clarify(info);
    // `timeline_log`：裁剪后水位回落（ADR 0005）/ 本轮注入的 skill（ADR 0003）。
    // 两者 `detail` 都是字符串化 JSON，解析规则在共享层（与 Web 端同一份口径）。
    let mut on_timeline_log = |info: TimelineLogInfo| match info.kind.trim() {
        "context_trim" => {
            let detail = info.detail.as_deref();
            let Some(after) = context_trim_after_used_tokens(detail) else {
                return;
            };
            // #1345：`history_removed == Some(false)` 只是工具正文被截断——历史没变，
            // 水位不该回落，也就不该落一行「压缩」公告来解释一个不存在的回落。
            if context_trim_history_removed(detail) == Some(false) {
                return;
            }
            acc.borrow_mut().trim(after);
        }
        // 带 `skills` 就是真的调用了 skill：无条件成行（对齐 Desktop 的 skill 卡，
        // 它同样不受「显示每轮注入」开关影响）。
        "context_inject" => {
            let detail = info.detail.as_deref().unwrap_or("");
            let Some(skill) = skill_inject_from_detail(detail) else {
                return;
            };
            acc.borrow_mut().skill_inject(skill);
        }
        _ => {}
    };
    let mut sink = SseControlSink {
        on_error: &mut on_error,
        on_delta: Some(&mut on_delta),
        on_reasoning_delta: Some(&mut on_reasoning_delta),
        workspace_tool: SseWorkspaceToolHooks {
            on_tool_call: Some(&mut on_tool_call),
            on_tool_call_args: Some(&mut on_tool_args),
            on_tool_result: Some(&mut on_tool_result),
            on_command_approval_request: Some(&mut on_approval),
            on_command_approval_invalid: Some(&mut on_approval_invalid),
            ..SseWorkspaceToolHooks::default()
        },
        turn_phase: SseTurnPhaseHooks::default(),
        clarify_trace: SseClarifyTraceHooks {
            // issue #424：以前是 `::default()`（不注册钩子 → 事件落到 `Skip`），
            // 终端用户只看到工具行、看不到题面。现在收进槽位交给 `LineAction::Clarify`。
            on_clarification_questionnaire: Some(&mut on_clarify),
            ..SseClarifyTraceHooks::default()
        },
        notice_timeline: SseNoticeTimelineHooks {
            on_timeline_log: Some(&mut on_timeline_log),
            ..SseNoticeTimelineHooks::default()
        },
    };
    parse_ag_ui_line(line, &mut sink)
}

/// 共享解析器回调的槽位（未消费的事件类型不注册钩子 → 落到 `Skip`）。
#[derive(Default)]
struct Collected {
    /// `TEXT_MESSAGE_CONTENT` 正文增量（同块多行按序拼接）。
    out: Option<String>,
    /// `REASONING_MESSAGE_CONTENT` 思维链增量（同块多行按序拼接）。
    err: Option<String>,
    /// 畸形 `command_approval` 提示行。
    system: Option<String>,
    approval: Option<CommandApprovalData>,
    tool_start: Option<(Option<String>, String, Option<String>)>,
    /// `TOOL_CALL_ARGS`：(tool_call_id, args)。
    tool_args: Option<(String, String)>,
    tool_result: Option<ToolResultInfo>,
    run_error: Option<String>,
    /// `context_trim` 的裁剪后用量（`detail.after_tokens`）。
    context_trim: Option<u32>,
    /// `context_inject` 里本轮被调用的 skill（detail 无 skills 时为 `None`）。
    skill_inject: Option<SkillInjectInfo>,
    /// `clarification_questionnaire` 的题面（一次整份到达）。
    clarify: Option<ClarificationQuestionnaireInfo>,
}

impl Collected {
    fn text(&mut self, s: String) {
        self.out.get_or_insert_with(String::new).push_str(&s);
    }

    fn reasoning(&mut self, s: String) {
        self.err.get_or_insert_with(String::new).push_str(&s);
    }

    fn system(&mut self, hint: &str) {
        self.system.get_or_insert_with(|| hint.to_string());
    }

    fn approve(&mut self, req: CommandApprovalData) {
        self.approval.get_or_insert(req);
    }

    fn tool_start(&mut self, tool_call_id: Option<String>, name: String, note: Option<String>) {
        self.tool_start.get_or_insert((tool_call_id, name, note));
    }

    fn tool_args(&mut self, tool_call_id: String, args: String) {
        self.tool_args.get_or_insert((tool_call_id, args));
    }

    fn tool_result(&mut self, info: ToolResultInfo) {
        self.tool_result.get_or_insert(info);
    }

    fn run_error(&mut self, msg: String) {
        self.run_error.get_or_insert(msg);
    }

    fn trim(&mut self, after: u32) {
        self.context_trim.get_or_insert(after);
    }

    fn skill_inject(&mut self, info: SkillInjectInfo) {
        self.skill_inject.get_or_insert(info);
    }

    fn clarify(&mut self, info: ClarificationQuestionnaireInfo) {
        self.clarify.get_or_insert(info);
    }
}

/// 槽位 → 终端动作（单行数据块至多命中一类；多命中时按下方顺序取优先级）。
fn resolve(collected: Collected) -> Result<LineAction, TermError> {
    if let Some(msg) = collected.run_error {
        // 回合终止：交由上层收口（与 `chat_stream` 的 `?` 传播一致）。
        return Err(TermError::RunError(msg));
    }
    if let Some(action) = timeline_action(&collected) {
        return Ok(action);
    }
    Ok(if let Some(req) = collected.approval {
        LineAction::Approve(req)
    } else if let Some(hint) = collected.system {
        LineAction::System(hint)
    } else if let Some((tool_call_id, name, note)) = collected.tool_start {
        LineAction::ToolStart {
            tool_call_id: tool_call_id.unwrap_or_default(),
            name,
            note,
        }
    } else if let Some((tool_call_id, args)) = collected.tool_args {
        LineAction::ToolArgs { tool_call_id, args }
    } else if let Some(info) = collected.tool_result {
        tool_result_action(info)
    } else if let Some(s) = collected.err {
        LineAction::WriteErr(s)
    } else if let Some(s) = collected.out {
        LineAction::WriteOut(s)
    } else {
        LineAction::Skip
    })
}

/// 旁注类动作（`context_trim` 的水位回落 / `context_inject` 的 skill）：单行数据块
/// 至多命中一类。抽出来是为了 `resolve` 的分支数不随旁注种类增长而爆掉 CCN 门禁。
fn timeline_action(collected: &Collected) -> Option<LineAction> {
    if let Some(after) = collected.context_trim {
        return Some(LineAction::ContextTrim { after });
    }
    if let Some(info) = collected.skill_inject.clone() {
        return Some(LineAction::SkillInject(info));
    }
    collected.clarify.clone().map(LineAction::Clarify)
}

/// 摘要行：`metadata.summary` 优先；缺省回退 `content` 首行截断（不跨行）。
///
/// partial 输出块（长时工具输出流）不由共享解析器送入 `on_tool_result`，故此处不判 partial。
fn tool_result_action(info: ToolResultInfo) -> LineAction {
    // 展示输入的**一份**副本：一行文案（`row_signal`）与详情（`row_detail`）都从它出。
    let card = card_input_from_result(&info);
    // 一行文案：走工具卡的 compact 生成器（#731，与 Desktop 同一份 —— 跑完那一行因此
    // 带人类名与重写后的措辞，而不是 serve 的英文 summary）。
    //
    // 只在 serve **给了 summary** 时走它：compact 只由 summary 生成，没有 summary 时
    // 走它只会得到 `exec失败 (exit=2)`，把原来「输出首行」那条兜底的内容丢掉。
    let summary = card.summary.clone().filter(|s| !s.trim().is_empty());
    let note = summary
        .as_ref()
        .and_then(|_| row_signal(&card))
        .or(summary)
        // 没有 summary（老 serve / 存盘信封缺该字段）时，仍先问共享生成器从**输出正文**
        // 推导的信号：`run_command` 的 `命令：git status` → `git status`。少了这一步，
        // 兜底会落到输出首行整行，而标签槽已经印了人类名 → `命令执行: 命令：git status`。
        .or_else(|| row_signal_from_output(&card))
        .or_else(|| {
            info.output
                .lines()
                .next()
                .map(trim_tail)
                .filter(|s| !s.is_empty())
        });
    // 详情：与 Desktop **同一份可展示文本**（#733：`tool_card_text` → 机器状态行剥离
    // → 与行文案去重）。全文一并带出（issue #428 第 3 条）：`output` 是契约里的完整
    // 字段，上界是 **Server 侧工具输出的长度上限**，不是 SSE 流式截断 —— 这里少带一次，
    // 下游就只能看到摘要，「整段展开」也就没有内容可展开。TUI 自己的内存上限在
    // `state_tools` 里管。
    //
    // 生成器给不出内容（空 name）时才回退 serve 的 raw output：老 serve 的纯文本
    // 结果没有信封，也得有东西可展开。
    let detail = row_detail(&card, note.as_deref().unwrap_or_default())
        .or_else(|| (!info.output.trim().is_empty()).then(|| info.output.clone()));
    LineAction::ToolResult {
        tool_call_id: info.tool_call_id.unwrap_or_default(),
        name: if info.name.is_empty() {
            DEFAULT_TOOL_NAME.to_string()
        } else {
            info.name
        },
        ok: info.ok,
        note,
        detail,
        path: crabmate_tool_card::primary_path(&card),
    }
}

/// 该行是否为带 `type` 的合法 AG-UI JSON（用于区分未知事件与纯文本增量）。
fn is_ag_ui_event(line: &str) -> bool {
    let Ok(val) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    val.get("type").and_then(Value::as_str).is_some()
}

/// 截断到 ≤[`NOTE_MAX_CHARS`] 字符（字符级，不切代理对）。
fn trim_tail(s: &str) -> String {
    s.chars().take(NOTE_MAX_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_text_message_content() {
        let data = r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"你好"}"#;
        match classify_line(data).unwrap() {
            LineAction::WriteOut(s) => assert_eq!(s, "你好"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn dump_keeps_control_frames_and_drops_deltas() {
        assert!(dump_worthy(
            r#"{"type":"RUN_FINISHED","tiktokenPromptTokens":{"prompt_tokens":1}}"#
        ));
        assert!(dump_worthy(
            r#"{"type":"CUSTOM","customType":"conversation_saved"}"#
        ));
        // 控制类事件也留：真没快照时，要靠它判断 serve 发了什么。
        assert!(dump_worthy(r#"{"type":"RUN_STARTED","threadId":"t"}"#));
        // 正文 / 思维链 / 工具参数增量是高频路径，必须排除。
        assert!(!dump_worthy(
            r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"hi"}"#
        ));
        assert!(!dump_worthy(
            r#"{"type":"REASONING_MESSAGE_CONTENT","delta":"想"}"#
        ));
        assert!(!dump_worthy(r#"{"type":"TOOL_CALL_ARGS","delta":"{}"}"#));
    }

    #[test]
    fn run_finished_with_tiktoken_yields_prompt_tokens() {
        // 形状照抄 fixtures/sse_ag_ui_golden.jsonl：快照挂在事件根，外层键是 camelCase。
        let line = r#"{"type":"RUN_FINISHED","threadId":"th-1","runId":"run-2","tiktokenPromptTokens":{"prompt_tokens":900,"tiktoken_model":"gpt-4o","used_input_tokens":1100,"max_input_tokens":9000}}"#;
        match classify_line(line).expect("classify") {
            LineAction::PromptTokens(snap) => {
                assert_eq!(snap.prompt_tokens, 900);
                assert_eq!(snap.used_input_tokens, Some(1100));
                assert_eq!(snap.max_input_tokens, Some(9000));
            }
            other => panic!("期望 PromptTokens，实际 {other:?}"),
        }
    }

    #[test]
    fn conversation_saved_custom_event_yields_prompt_tokens() {
        // 第二个来源：`CUSTOM conversation_saved` 把快照放在 `data` 下。
        let line = r#"{"type":"CUSTOM","customType":"conversation_saved","data":{"revision":43,"tiktokenPromptTokens":{"prompt_tokens":1200,"tiktoken_model":"gpt-4o","used_input_tokens":1500,"max_input_tokens":9000,"counting_source":"provider_usage"}}}"#;
        match classify_line(line).expect("classify") {
            LineAction::PromptTokens(snap) => {
                assert_eq!(snap.prompt_tokens, 1200);
                assert_eq!(snap.used_input_tokens, Some(1500));
                assert_eq!(snap.counting_source.as_deref(), Some("provider_usage"));
            }
            other => panic!("期望 PromptTokens，实际 {other:?}"),
        }
    }

    #[test]
    fn non_ended_lines_are_never_prompt_tokens() {
        // 守卫的回归：正文里出现 "token" 不该被当成用量帧。
        let line = r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"hello token"}"#;
        assert!(!matches!(
            classify_line(line).expect("classify"),
            LineAction::PromptTokens(_)
        ));
    }

    #[test]
    fn carries_snapshot_follows_the_same_guard_as_extraction() {
        // dump 标记必须与真正摘快照走同一判据：标记说「有」而分类拿不到，排查就会指错方向。
        assert!(carries_snapshot(
            r#"{"type":"RUN_FINISHED","tiktokenPromptTokens":{"prompt_tokens":9}}"#
        ));
        assert!(carries_snapshot(
            r#"{"type":"CUSTOM","data":{"tiktoken_prompt_tokens":{"prompt_tokens":9}}}"#
        ));
        assert!(!carries_snapshot(
            r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"hello token"}"#
        ));
    }

    #[test]
    fn reasoning_message_content_goes_to_stderr_channel() {
        let data = r#"{"type":"REASONING_MESSAGE_CONTENT","delta":"想想"}"#;
        match classify_line(data).unwrap() {
            LineAction::WriteErr(s) => assert_eq!(s, "想想"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn classifies_command_approval() {
        let data = r#"{"type":"CUSTOM","customType":"command_approval","data":{"command":"rm","args":"-f"}}"#;
        match classify_line(data).unwrap() {
            LineAction::Approve(req) => {
                assert_eq!(req.command, "rm");
                assert_eq!(req.args, "-f");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn malformed_approval_data_surfaces_system_line() {
        let data = r#"{"type":"CUSTOM","customType":"command_approval","data":{}}"#;
        match classify_line(data).unwrap() {
            LineAction::System(s) => {
                assert!(s.contains("command_approval"));
                assert!(s.contains("已跳过审批"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// `data` 字段整体缺失同样提示（不得静默跳过导致回合挂起）。
    #[test]
    fn approval_without_data_surfaces_system_line() {
        let data = r#"{"type":"CUSTOM","customType":"command_approval"}"#;
        match classify_line(data).unwrap() {
            LineAction::System(s) => {
                assert!(s.contains("command_approval"));
                assert!(s.contains("已跳过审批"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tool_call_start_parses_name_and_id() {
        let data = r#"{"type":"TOOL_CALL_START","toolCallId":"tc-1","name":"exec","parentMessageId":"m1"}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolStart {
                tool_call_id,
                name,
                note,
            } => {
                assert_eq!(tool_call_id, "tc-1");
                assert_eq!(name, "exec");
                assert!(note.is_none(), "无 summary / argsPreview 时不凭空造说明");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// `TOOL_CALL_START` 里的 `argsPreview` 要在**开始**就带到 UI：否则工具行只显示
    /// 工具名，实际命令得等 `TOOL_CALL_RESULT` 回来才看得见。
    #[test]
    fn tool_call_start_carries_args_preview() {
        let data = r#"{"type":"TOOL_CALL_START","toolCallId":"tc-2","name":"run_command","argsPreview":"git status"}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolStart {
                tool_call_id,
                name,
                note,
            } => {
                assert_eq!(tool_call_id, "tc-2");
                assert_eq!(name, "run_command");
                assert_eq!(note.as_deref(), Some("git status"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// 参数位可能是完整参数 **JSON**（共享解析器让 `arguments` 优先于 `argsPreview`）。
    /// 不能原样上屏（`{"path":"a.rs"}` 会把标题印成 JSON 噪音），但也不该整段丢弃——
    /// 共享层按语义槽压成 `path=a.rs` 这样的一行。
    #[test]
    fn tool_call_start_renders_json_arguments_compactly() {
        let data = r#"{"type":"TOOL_CALL_START","toolCallId":"tc-3","name":"create_file","arguments":"{\"path\":\"a.rs\"}"}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolStart { note, .. } => assert_eq!(note.as_deref(), Some("path=a.rs")),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// 本 bug 的端到端回归：Server 下发占位 `summary` 时，参数里的真实命令必须救回来。
    #[test]
    fn placeholder_summary_falls_back_to_args_command() {
        let data = r#"{"type":"TOOL_CALL_START","toolCallId":"tc-5","name":"run_command","summary":"tool: run_command","arguments":"{\"command\":\"git\",\"args\":[\"status\",\"-sb\"]}"}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolStart { note, .. } => {
                assert_eq!(note.as_deref(), Some("git status -sb"))
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// 超长 summary 要截到 [`NOTE_MAX_CHARS`]：工具行只有一行，几百字的摘要会把
    /// 整个 transcript 挤变形。
    #[test]
    fn long_summary_is_truncated() {
        let long = "x".repeat(NOTE_MAX_CHARS + 50);
        let data = format!(
            r#"{{"type":"TOOL_CALL_START","toolCallId":"tc-4","name":"run_command","summary":"{long}"}}"#
        );
        match classify_line(&data).unwrap() {
            LineAction::ToolStart { note, .. } => {
                let note = note.expect("超长 summary 应保留截断后的内容");
                assert_eq!(note.chars().count(), NOTE_MAX_CHARS);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tool_args_frame_carries_full_arguments() {
        let data = r#"{"type":"TOOL_CALL_ARGS","toolCallId":"tc-1","args":"{\"path\":\"a.rs\"}"}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolArgs { tool_call_id, args } => {
                assert_eq!(tool_call_id, "tc-1");
                assert_eq!(args, r#"{"path":"a.rs"}"#);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tool_call_end_is_skipped() {
        assert!(matches!(
            classify_line(r#"{"type":"TOOL_CALL_END","toolCallId":"tc-1"}"#).unwrap(),
            LineAction::Skip
        ));
    }

    #[test]
    fn tool_result_uses_summary_note() {
        let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"huge output...","metadata":{"name":"exec","ok":true,"summary":"exit 0"}}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolResult {
                tool_call_id,
                name,
                ok,
                note,
                detail,
                ..
            } => {
                assert_eq!(tool_call_id, "tc-1");
                assert_eq!(name, "exec");
                assert_eq!(ok, Some(true));
                assert_eq!(note.as_deref(), Some("exit 0"));
                // 摘要与全文同时下发：`/detail` 展开的就是这个，别在这里丢掉。
                assert_eq!(detail.as_deref(), Some("huge output..."));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// #731：一行文案来自共享 compact 生成器（与 Desktop 同一份），所以
    /// `read file: a.rs` 这种 serve 英文 summary 到 TUI 这边已经是 `a.rs`
    /// —— 名字由标签承担，措辞由生成器重写。
    #[test]
    fn tool_result_note_comes_from_the_shared_compact_generator() {
        let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"x","metadata":{"name":"read_file","ok":true,"summary":"read file: a.rs"}}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolResult { note, .. } => {
                assert_eq!(note.as_deref(), Some("a.rs"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tool_result_partial_chunk_skipped() {
        let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"partial out","metadata":{"name":"exec","partial":true}}"#;
        assert!(matches!(classify_line(data).unwrap(), LineAction::Skip));
    }

    #[test]
    fn tool_result_falls_back_to_content_first_line() {
        let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"line1\nline2","metadata":{"name":"exec","ok":false,"exitCode":2}}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolResult {
                ok,
                note,
                name,
                detail,
                ..
            } => {
                assert_eq!(ok, Some(false));
                assert_eq!(name, "exec");
                // 工具行只画得下一行（`note`），全文（`detail`）保留换行 ——
                // 「摘要是一行、详情是全文」这条口径就靠这两个断言钉住。
                assert_eq!(note.as_deref(), Some("line1"));
                // #733：详情改成共享生成器的多行卡片（带失败块），不再是 serve 的裸
                // 输出 —— 与 Desktop 同一个展开区内容。
                let detail = detail.expect("这一帧有输出，就有详情");
                assert!(detail.contains("line2"), "got {detail:?}");
                assert!(detail.contains("工具执行失败"), "失败块应出现: {detail:?}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// 没有 `summary` 的 `run_command`：`命令：…` 那一行折成命令本身，不许把字段名叠在
    /// 标签后面读成 `命令执行: 命令：git status`。
    #[test]
    fn tool_result_without_summary_derives_the_note_from_the_output() {
        let data = r#"{"type":"TOOL_CALL_RESULT","toolCallId":"tc-1","content":"命令：git status\n退出码：0\n标准输出：\n  on main","metadata":{"name":"run_command","ok":true}}"#;
        match classify_line(data).unwrap() {
            LineAction::ToolResult { note, .. } => assert_eq!(note.as_deref(), Some("git status")),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// 未知 AG-UI `type` 静默跳过（不把原始 JSON 当正文打进终端）。
    #[test]
    fn unknown_ag_ui_type_is_skipped() {
        assert!(matches!(
            classify_line(r#"{"type":"NOT_A_REAL_EVENT","x":1}"#).unwrap(),
            LineAction::Skip
        ));
    }

    /// 非 AG-UI 文本增量（非 JSON / 无 `type`）按正文回落。
    #[test]
    fn non_ag_ui_payload_falls_back_to_plain() {
        match classify_line("hello world").unwrap() {
            LineAction::Plain(s) => assert_eq!(s, "hello world"),
            other => panic!("unexpected {other:?}"),
        }
        match classify_line(r#"{"foo":1}"#).unwrap() {
            LineAction::Plain(s) => assert_eq!(s, r#"{"foo":1}"#),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// `RUN_ERROR` 经共享解析器格式化（带 `code` / `request_id` 元信息）后终止回合。
    #[test]
    fn run_error_reports_formatted_reason() {
        let data =
            r#"{"type":"RUN_ERROR","error":{"message":"fail","code":"ERR","requestId":"cm-1"}}"#;
        match classify_line(data) {
            Err(TermError::RunError(msg)) => {
                assert!(msg.contains("fail"));
                assert!(msg.contains("ERR"));
                assert!(msg.contains("cm-1"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// #782：终态判定与 `classify_line` 的动作无关 —— 带 `tiktokenPromptTokens` 的
    /// `RUN_FINISHED` 会被 `classify_line` 短路成 `PromptTokens`，但它**同样是终态**。
    #[test]
    fn terminal_frames_are_recognised_even_when_classified_as_prompt_tokens() {
        assert!(is_terminal_frame(
            r#"{"type":"RUN_FINISHED","threadId":"t","runId":"r"}"#
        ));
        let with_tiktoken = r#"{"type":"RUN_FINISHED","tiktokenPromptTokens":{"prompt_tokens":9}}"#;
        assert!(is_terminal_frame(with_tiktoken));
        assert!(matches!(
            classify_line(with_tiktoken).unwrap(),
            LineAction::PromptTokens(_)
        ));
        assert!(is_terminal_frame(
            r#"{"type":"RUN_ERROR","error":{"message":"fail"}}"#
        ));
        // 非终态：正文 delta / 控制面事件 / 纯文本都不算
        assert!(!is_terminal_frame(
            r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"hi"}"#
        ));
        assert!(!is_terminal_frame(
            r#"{"type":"CUSTOM","customType":"timeline_log"}"#
        ));
        assert!(!is_terminal_frame("plain text"));
    }

    /// 预筛的边界：正文 / 控制面文本里**提到** `RUN_FINISHED` 不算终态帧（仍由解析器判定）。
    #[test]
    fn a_payload_mentioning_run_finished_is_not_a_terminal_frame() {
        assert!(!is_terminal_frame(
            r#"{"type":"TEXT_MESSAGE_CONTENT","delta":"协议要求先发 RUN_FINISHED"}"#
        ));
        assert!(!is_terminal_frame(
            r#"{"type":"CUSTOM","customType":"timeline_log","detail":"RUN_ERROR 的处理"}"#
        ));
    }

    #[test]
    fn run_finished_is_skipped() {
        assert!(matches!(
            classify_line(r#"{"type":"RUN_FINISHED","threadId":"t","runId":"r"}"#).unwrap(),
            LineAction::Skip
        ));
    }
}

#[cfg(test)]
#[path = "chat_classify_tests.rs"]
mod timeline_tests;
