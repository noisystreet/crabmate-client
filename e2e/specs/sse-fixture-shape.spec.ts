/**
 * `fixtures/sse.ts` 的**形状核对**（issue #776 P1）：构造器产出的每一帧，都要与仓根
 * `fixtures/sse_ag_ui_golden.jsonl` 里的规范 JSON 对得上。
 *
 * 只查形状，不查语义：`type`（+ `customType`）必须是金样里出现过的组合；**字段名**必须
 * 是金样字段的子集（多出字段即红），只有下面 `ALLOWED_EXTRA` 里登记的客户端扩展例外。
 *
 * 纯 Node，不需要 page / serve；它只是把「协议改了要改哪儿」钉在一处可核对的地方。
 */
import fs from "node:fs";
import path from "node:path";
import { test, expect } from "../fixtures/diagnostics";
import * as sse from "../fixtures/sse";

/** 金样里没写、但 e2e mock 一直在发（客户端扩展）的字段。新增要在这里登记。 */
const ALLOWED_EXTRA: Record<string, readonly string[]> = {
  // TOOL_CALL_START：金样用 parentMessageId，e2e 用 summary 作为行标题。
  TOOL_CALL_START: ["summary"],
  // CUSTOM/command_approval：e2e 需要断言「始终允许」的 key（allowlistKey）。
  "CUSTOM:command_approval": ["allowlistKey"],
};

type GoldenFrame = Record<string, unknown>;

/** 金样文件：`描述<TAB>JSON<TAB>期望分类`，`#` 起头是注释。 */
function loadGolden(): Map<string, GoldenFrame[]> {
  const file = path.join(
    __dirname,
    "..",
    "..",
    "fixtures",
    "sse_ag_ui_golden.jsonl",
  );
  const out = new Map<string, GoldenFrame[]>();
  for (const line of fs.readFileSync(file, "utf8").split("\n")) {
    if (!line.trim() || line.startsWith("#")) continue;
    const parts = line.split("\t");
    if (parts.length < 2) continue;
    // 金样里也有「非 JSON 当 plain」这类样例行（`hello world`），跳过解析不了的。
    let frame: GoldenFrame;
    try {
      frame = JSON.parse(parts[1]) as GoldenFrame;
    } catch {
      continue;
    }
    const key = goldenKey(frame);
    if (!key) continue;
    out.set(key, [...(out.get(key) ?? []), frame]);
  }
  return out;
}

function goldenKey(frame: GoldenFrame): string | null {
  const type = frame.type;
  if (typeof type !== "string") return null;
  if (type !== "CUSTOM") return type;
  return typeof frame.customType === "string"
    ? `CUSTOM:${frame.customType}`
    : null;
}

/** 帧体（`data:` 后面那段）→ 解析出的对象；解析不出来就红。 */
function parseBody(body: string): GoldenFrame {
  return JSON.parse(body) as GoldenFrame;
}

/**
 * 断言一帧的形状与金样一致：`type`（+ `customType`）命中同一组合，字段名 ⊆ 金样字段。
 * 允许的客户端扩展按同一个 key（`TOOL_CALL_START` / `CUSTOM:command_approval` …）登记在
 * `ALLOWED_EXTRA`。
 */
function expectMatchesGolden(
  frame: GoldenFrame,
  golden: Map<string, GoldenFrame[]>,
) {
  const key = goldenKey(frame);
  expect(
    key,
    `帧缺少可识别的 type/customType：${JSON.stringify(frame)}`,
  ).not.toBeNull();
  const candidates = golden.get(key!);
  expect(
    candidates,
    `${key} 不在 fixtures/sse_ag_ui_golden.jsonl 里`,
  ).toBeDefined();

  const allowedExtra = ALLOWED_EXTRA[key!] ?? [];
  // 顶层：至少与金样中的某一条「字段名 ⊆ 那一条 ∪ 扩展」相符。
  const topOk = candidates!.some((g) =>
    Object.keys(frame).every((k) => k in g || allowedExtra.includes(k)),
  );
  expect(
    topOk,
    `${key} 的顶层字段与金样不符：builder=${JSON.stringify(Object.keys(frame))} ` +
      `golden=${JSON.stringify(candidates!.map((c) => Object.keys(c)))}`,
  ).toBe(true);

  const data = frame.data;
  if (data && typeof data === "object" && !Array.isArray(data)) {
    const dataKeys = Object.keys(data as GoldenFrame);
    const dataOk = candidates!.some((g) => {
      const gd = g.data;
      if (!gd || typeof gd !== "object") return false;
      return dataKeys.every(
        (k) => k in (gd as GoldenFrame) || allowedExtra.includes(k),
      );
    });
    expect(
      dataOk,
      `${key} 的 data 字段与金样不符：builder=${JSON.stringify(dataKeys)}`,
    ).toBe(true);
  }
}

test("信封：id / data / 空行，与手写字面量逐字节一致", () => {
  expect(sse.frame(7, "hello")).toBe("id: 7\ndata: hello\n\n");
  expect(sse.frame(null, "hello")).toBe("data: hello\n\n");
  expect(sse.frame(undefined, "hello")).toBe("data: hello\n\n");
  // 帧体里的换行属于 payload，不该被信封改写。
  expect(sse.frame(2, sse.delta("第一段\n第二段"))).toBe(
    "id: 2\ndata: 第一段\n第二段\n\n",
  );
});

test("自增与游标两种写法给出顺次 id", () => {
  const next = sse.frameSeq(1);
  expect(next("a")).toBe("id: 1\ndata: a\n\n");
  expect(next("b")).toBe("id: 2\ndata: b\n\n");

  const cursor = { id: 5 };
  expect(sse.frameAt(cursor, "a")).toBe("id: 5\ndata: a\n\n");
  expect(sse.frameAt(cursor, "b")).toBe("id: 6\ndata: b\n\n");
  expect(cursor.id).toBe(7);

  expect(sse.numbered(["a", "b"], 3)).toEqual([
    "id: 3\ndata: a\n\n",
    "id: 4\ndata: b\n\n",
  ]);
  expect(sse.sseBody(["id: 1\ndata: a\n\n", "id: 2\ndata: b\n\n"])).toBe(
    "id: 1\ndata: a\n\nid: 2\ndata: b\n\n",
  );
  // 一帧多条 data: 行 —— 每一行都要带 data: 前缀（`join("\n")` 会漏）。
  expect(sse.multiDataFrame(4, ["a", "b"])).toBe("id: 4\ndata: a\ndata: b\n\n");
});

test("每个帧体的形状都在金样里", () => {
  const golden = loadGolden();
  const bodies: string[] = [
    sse.assistantAnswerPhase(),
    sse.assistantAnswerPhase({ phase: "answer" }),
    sse.turnSegmentStart({ segmentId: "seg-1" }),
    sse.turnSegmentStart({ segmentId: "seg-1", kind: "answer" }),
    sse.turnSegmentEnd({ segmentId: "seg-1" }),
    sse.toolRunning(),
    sse.parsingToolCalls(),
    sse.turnToolPhaseEnd(),
    sse.conversationSaved({ revision: 1 }),
    sse.timelineLog({ kind: "k", title: "t" }),
    sse.timelineLog({ kind: "k", title: "t", detail: "d" }),
    sse.commandApproval({ command: "ls", args: "-la" }),
    sse.commandApproval({ command: "ls", args: "-la", allowlistKey: "ls" }),
    sse.clarificationQuestionnaire({
      questionnaireId: "q1",
      intro: "请补充",
      questions: [{ id: "a", label: "A?", required: true }],
    }),
    sse.textMessageContent("第一段"),
    sse.reasoning("想一下"),
    sse.runFinished(),
    sse.runFinished({ threadId: "th", runId: "r" }),
    sse.runError({ message: "boom", code: "E2E" }),
    sse.toolCallStart({ toolCallId: "tc-1", name: "read_file" }),
    sse.toolCallStart({
      toolCallId: "tc-1",
      name: "read_file",
      summary: "读取文件",
    }),
    sse.toolCallArgs({ toolCallId: "tc-1", args: "{}" }),
    // 有的 mock 只发 toolCallId（`TOOL_CALL_ARGS` 的 args 可省）。
    sse.toolCallArgs({ toolCallId: "tc-1" }),
    sse.toolCallResult({ toolCallId: "tc-1", content: "ok" }),
    sse.toolCallResult({
      toolCallId: "tc-1",
      content: "ok",
      metadata: { name: "read_file", ok: true, summary: "读取成功" },
    }),
    sse.toolCallEnd({ toolCallId: "tc-1" }),
    sse.custom("workspace_changed", { changed: true }),
  ];
  for (const body of bodies) {
    expectMatchesGolden(parseBody(body), golden);
  }
});

test("剧本：id 顺次、结尾帧符合预期、每帧都能解析或就是裸文本", () => {
  const turns: Array<{ frames: string[]; lastContains: string }> = [
    {
      frames: sse.zeroToolTurn({ commentary: "先看一下", answer: "终答" }),
      lastContains: "RUN_FINISHED",
    },
    {
      frames: sse.zeroToolTurn({ answer: "只有终答" }),
      lastContains: "RUN_FINISHED",
    },
    {
      // 给了 `saved` 就在 RUN_FINISHED 之后再补一帧 conversation_saved。
      frames: sse.zeroToolTurn({ answer: "终答", saved: { revision: 7 } }),
      lastContains: "conversation_saved",
    },
    {
      frames: sse.toolTurn({
        commentary: "先读文件",
        tools: [
          { toolCallId: "t1", name: "read_file", summary: "读", result: "ok" },
          { toolCallId: "t2", name: "list_dir", summary: "列", result: "ok" },
        ],
        answer: "终答",
      }),
      lastContains: "RUN_FINISHED",
    },
    {
      frames: sse.thinkingTurn({ reasoning: ["想一", "想二"], answer: "终答" }),
      lastContains: "RUN_FINISHED",
    },
    {
      frames: sse.thinkingTurn({
        reasoning: "想一下",
        commentary: "旁白",
        answer: "终答",
      }),
      lastContains: "RUN_FINISHED",
    },
  ];
  for (const { frames, lastContains } of turns) {
    expect(frames.length).toBeGreaterThan(1);
    frames.forEach((line, index) => {
      expect(line.startsWith(`id: ${index + 1}\ndata: `)).toBe(true);
      expect(line.endsWith("\n\n")).toBe(true);
    });
    expect(frames[frames.length - 1]).toContain(lastContains);
  }
});
