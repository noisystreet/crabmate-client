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
        /// 这次调用**参数**指向的文件（issue #845；共享层 `args_path` 的结果）。
        ///
        /// `TOOL_CALL_START` 自带 `arguments` / `argsPreview`，所以工具还在跑时
        /// `/detail` 的 `o` 就能开文件，不必等 `TOOL_CALL_RESULT` 的 `primary_path`。
        path: Option<String>,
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
        // 参数侧路径（#845）：工具还在跑就能回答「这行指哪个文件」，与 Desktop 的
        // *Open this file* 同一份规则（共享层 `args_path`）。完整参数优先、截断预览兜底。
        let path =
            crabmate_tool_card::args_path(&name, args_preview.as_deref(), args_full.as_deref());
        acc.borrow_mut().tool_start(ToolStartSlot {
            tool_call_id,
            name,
            note,
            path,
        });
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

/// `TOOL_CALL_START` 收到的开始态：`resolve` 原样折成 [`LineAction::ToolStart`]。
///
/// 命名结构体而不是四元组 —— `note` 与 `path` 都是 `Option<String>`，元组里排错位置
/// 编译器不会吭声。
struct ToolStartSlot {
    tool_call_id: Option<String>,
    name: String,
    note: Option<String>,
    path: Option<String>,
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
    tool_start: Option<ToolStartSlot>,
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

    fn tool_start(&mut self, slot: ToolStartSlot) {
        self.tool_start.get_or_insert(slot);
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
    } else if let Some(start) = collected.tool_start {
        LineAction::ToolStart {
            tool_call_id: start.tool_call_id.unwrap_or_default(),
            name: start.name,
            note: start.note,
            path: start.path,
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
#[path = "chat_classify_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "chat_classify_timeline_tests.rs"]
mod timeline_tests;
