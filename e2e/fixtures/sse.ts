/**
 * SSE 帧构造器 —— mock 帧的**唯一来源**（issue #776 P1）。
 *
 * 为什么：spec 里手写 `'id: N\ndata: {"type":"CUSTOM","customType":"…"}\n\n'` 有 226 处、
 * 41 个文件，协议一改就得满仓改字符串。这里把**信封**（`id:` / `data:` / 空行）与常见帧体
 * 收成一处；字段形状以仓根 `fixtures/sse_ag_ui_golden.jsonl` 为准，由
 * `specs/sse-fixture-shape.spec.ts` 核对。
 *
 * 门禁 `scripts/check-e2e-custom-type.sh`（`e2e/specs/**` 不许再手写 `customType`）与
 * `scripts/check-e2e-sse-literal.sh`（不许再手写 `\ndata: ` 帧文本）—— 帧只从这里的构造器出。
 *
 * 分两层：**帧**（`frame` 等，带 id 与信封）与**帧体**（`delta` / `custom` / `toolCallStart`
 * 等，就是 `data:` 后面那段）。帧体可以喂给 `frame(id, body)`，也可以塞进 `numbered()`。
 */

/** `data:` 行后面那段文本：JSON 字符串，或纯文本 delta。 */
export type SseBody = string;

/** 一帧 SSE：`[id: N\n]data: <body>\n\n`。`id` 省略 / null → 不写 `id:` 行。 */
export function frame(id: number | null | undefined, body: SseBody): string {
  const head = typeof id === "number" ? `id: ${id}\n` : "";
  return `${head}data: ${body}\n\n`;
}

/** 自增 id 的帧写法（替代各 spec 里的 `let id = 1; const next = (p) => …`）。 */
export function frameSeq(start = 1): (body: SseBody) => string {
  let id = start;
  return (body: SseBody) => {
    const line = frame(id, body);
    id += 1;
    return line;
  };
}

/** 带游标的帧写法（替代各 spec 里的 `nextId(state, payload)`）。 */
export function frameAt(cursor: { id: number }, body: SseBody): string {
  const line = frame(cursor.id, body);
  cursor.id += 1;
  return line;
}

/** 给一串帧体顺次编号 → 帧数组。 */
export function numbered(bodies: SseBody[], start = 1): string[] {
  return bodies.map((body, index) => frame(start + index, body));
}

/** 把帧（或帧体）拼成一个 SSE 响应体，给 `installMockSse`。 */
export function sseBody(frames: string[]): string {
  return frames.join("");
}

/**
 * 一帧里塞**多条 `data:` 行**：`id: N\ndata: A\ndata: B\n\n`。
 *
 * SSE 允许多行 `data:`（拼起来是一个事件）；后端 V2Encoder 的批量帧就是这个形状，
 * 现有几个 mock 也照它写。注意别写成 `frame(id, [a, b].join("\n"))` —— 那样只有第一行
 * 带 `data: ` 前缀，字节就变了。
 */
export function multiDataFrame(id: number, bodies: SseBody[]): string {
  return (
    `id: ${id}\n` + bodies.map((body) => `data: ${body}\n`).join("") + "\n"
  );
}

// ── 帧体：文本与通用 JSON ────────────────────────────────────────────────

/** 纯文本 delta 帧体 —— mock 里的正文是裸文本，不是 JSON。 */
export function delta(text: string): SseBody {
  return text;
}

/** 任意 JSON 帧体。 */
export function json(payload: unknown): SseBody {
  return JSON.stringify(payload);
}

/** `CUSTOM` 帧体：`{"type":"CUSTOM","customType":"…","data":…}`；`data` 可省。 */
export function custom(type: string, data?: unknown): SseBody {
  return JSON.stringify(
    data === undefined
      ? { type: "CUSTOM", customType: type }
      : { type: "CUSTOM", customType: type, data },
  );
}

// ── 帧体：AG-UI 内置帧 ──────────────────────────────────────────────────

/** 正文 delta 帧体（`TEXT_MESSAGE_CONTENT`）—— 与纯文本 `delta()` 的区别是它带 JSON 信封。 */
export function textMessageContent(text: string): SseBody {
  return json({ type: "TEXT_MESSAGE_CONTENT", delta: text });
}

/** 思考 delta。 */
export function reasoning(deltaText: string, messageId?: string): SseBody {
  return json({
    type: "REASONING_MESSAGE_CONTENT",
    ...(messageId === undefined ? {} : { messageId }),
    delta: deltaText,
  });
}

export function runFinished(
  opts: {
    threadId?: string;
    runId?: string;
    tiktokenPromptTokens?: Record<string, unknown>;
  } = {},
): SseBody {
  return json({
    type: "RUN_FINISHED",
    threadId: opts.threadId ?? "",
    runId: opts.runId ?? "1",
    ...(opts.tiktokenPromptTokens === undefined
      ? {}
      : { tiktokenPromptTokens: opts.tiktokenPromptTokens }),
  });
}

export function runError(err: {
  message: string;
  code?: string;
  requestId?: string;
  threadId?: string;
  runId?: string;
}): SseBody {
  return json({
    type: "RUN_ERROR",
    ...(err.threadId === undefined ? {} : { threadId: err.threadId }),
    ...(err.runId === undefined ? {} : { runId: err.runId }),
    error: {
      message: err.message,
      ...(err.code === undefined ? {} : { code: err.code }),
      ...(err.requestId === undefined ? {} : { requestId: err.requestId }),
    },
  });
}

export function toolCallStart(call: {
  toolCallId: string;
  name: string;
  summary?: string;
  parentMessageId?: string;
}): SseBody {
  return json({
    type: "TOOL_CALL_START",
    toolCallId: call.toolCallId,
    name: call.name,
    ...(call.summary === undefined ? {} : { summary: call.summary }),
    ...(call.parentMessageId === undefined
      ? {}
      : { parentMessageId: call.parentMessageId }),
  });
}

export function toolCallArgs(call: {
  toolCallId: string;
  /** 有的 mock 只发 `toolCallId`（不带参数）—— 见 `mock-tool-call-scenarios`。 */
  args?: string;
}): SseBody {
  return json({
    type: "TOOL_CALL_ARGS",
    toolCallId: call.toolCallId,
    ...(call.args === undefined ? {} : { args: call.args }),
  });
}

export function toolCallResult(call: {
  toolCallId: string;
  content: string;
  metadata?: Record<string, unknown>;
}): SseBody {
  return json({
    type: "TOOL_CALL_RESULT",
    toolCallId: call.toolCallId,
    content: call.content,
    ...(call.metadata === undefined ? {} : { metadata: call.metadata }),
  });
}

export function toolCallEnd(call: { toolCallId: string }): SseBody {
  return json({ type: "TOOL_CALL_END", toolCallId: call.toolCallId });
}

// ── 帧体：CUSTOM 的命名快捷（防把 customType 拼错） ──────────────────────

/** `assistant_answer_phase`：`data` 常省（裸帧），金样里带 `{phase:"answer"}`。 */
export function assistantAnswerPhase(data?: { phase?: string }): SseBody {
  return custom("assistant_answer_phase", data);
}

export function turnSegmentStart(seg: {
  segmentId: string;
  kind?: string;
  beforeToolCallId?: string;
}): SseBody {
  return custom("turn_segment_start", seg);
}

export function turnSegmentEnd(seg: { segmentId: string }): SseBody {
  return custom("turn_segment_end", seg);
}

export function toolRunning(running = true): SseBody {
  return custom("tool_running", { running });
}

export function parsingToolCalls(parsing = true): SseBody {
  return custom("parsing_tool_calls", { parsing });
}

export function turnToolPhaseEnd(phase = "tool_end"): SseBody {
  return custom("turn_tool_phase_end", { phase });
}

export function conversationSaved(saved: {
  revision: number;
  tiktokenPromptTokens?: Record<string, unknown>;
}): SseBody {
  return custom("conversation_saved", saved);
}

export function timelineLog(log: {
  kind: string;
  title: string;
  detail?: string;
}): SseBody {
  return custom("timeline_log", log);
}

export function commandApproval(approval: {
  command: string;
  args: string;
  allowlistKey?: string;
}): SseBody {
  return custom("command_approval", approval);
}

export function clarificationQuestionnaire(q: {
  questionnaireId: string;
  intro: string;
  questions: Array<{ id: string; label: string; required?: boolean }>;
}): SseBody {
  return custom("clarification_questionnaire", q);
}

// ── 剧本（三种高频形态） ────────────────────────────────────────────────

/** 旁白段的三帧：旁白正文 → 段结束 → 回到答案相位。`commentary` 省略 → 一帧不发。 */
function commentaryBodies(commentary: string | undefined): SseBody[] {
  if (commentary === undefined) return [];
  return [
    delta(commentary),
    turnSegmentEnd({ segmentId: "seg-commentary" }),
    assistantAnswerPhase(),
  ];
}

/** 零工具回合：旁白 → 终答 → RUN_FINISHED（给了 `saved` 就再补 `conversation_saved`）。 */
export function zeroToolTurn(turn: {
  commentary?: string;
  answer: string;
  saved?: { revision: number };
}): string[] {
  return numbered([
    assistantAnswerPhase(),
    ...commentaryBodies(turn.commentary),
    delta(turn.answer),
    runFinished(),
    ...(turn.saved === undefined ? [] : [conversationSaved(turn.saved)]),
  ]);
}

/** 工具回合：旁白 → N 个工具（start → result）→ tool_end → 终答 → RUN_FINISHED。 */
export function toolTurn(turn: {
  commentary?: string;
  tools: Array<{
    toolCallId: string;
    name: string;
    summary?: string;
    result: string;
    ok?: boolean;
  }>;
  answer: string;
}): string[] {
  const bodies: SseBody[] = [assistantAnswerPhase()];
  if (turn.commentary !== undefined) {
    bodies.push(delta(turn.commentary));
    bodies.push(turnSegmentEnd({ segmentId: "seg-commentary" }));
    bodies.push(parsingToolCalls(true));
    bodies.push(toolRunning(true));
  }
  for (const tool of turn.tools) {
    bodies.push(
      toolCallStart({
        toolCallId: tool.toolCallId,
        name: tool.name,
        summary: tool.summary,
      }),
    );
  }
  for (const tool of turn.tools) {
    bodies.push(
      toolCallResult({
        toolCallId: tool.toolCallId,
        content: tool.result,
        metadata: {
          name: tool.name,
          ok: tool.ok ?? true,
          summary: tool.summary,
        },
      }),
    );
  }
  bodies.push(turnToolPhaseEnd());
  bodies.push(turnSegmentStart({ segmentId: "seg-final", kind: "answer" }));
  bodies.push(assistantAnswerPhase());
  bodies.push(delta(turn.answer));
  bodies.push(runFinished());
  return numbered(bodies);
}

/** 思考回合：思考 delta → 旁白 → 终答 → RUN_FINISHED。 */
export function thinkingTurn(turn: {
  reasoning: string | string[];
  commentary?: string;
  answer: string;
}): string[] {
  const thoughts = Array.isArray(turn.reasoning)
    ? turn.reasoning
    : [turn.reasoning];
  return numbered([
    ...thoughts.map((t) => reasoning(t)),
    assistantAnswerPhase(),
    ...commentaryBodies(turn.commentary),
    delta(turn.answer),
    runFinished(),
  ]);
}
