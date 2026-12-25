/**
 * 生成过程中：工具前描述（旁白）应先出现，再展示工具调用。
 *
 * 真实 SSE 顺序（delayed）：
 *   assistant_answer_phase → 旁白 delta → parsing_tool_calls → TOOL_CALL_START → …
 *
 * 期望：
 *   1. 旁白先于工具出现在 transcript
 *   2. 自工具首次可见起，任意 DOM 快照中旁白 turn 下标均 < 工具 turn
 *
 * 失败形态（用户反馈「现在是反的」）：
 *   工具行先插入且 pin loading 到末尾 → 旁白仍挂 loading、落在工具之后；
 *   或 flush 前若干帧可见「工具在上、描述在下」。
 *
 * 运行：
 *   cd e2e && no_proxy=127.0.0.1,localhost npx playwright test specs/mock-commentary-before-tool-order.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import { sendMessage } from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  frameSeq,
  parsingToolCalls,
  runFinished,
  toolCallResult,
  toolCallStart,
  toolRunning,
  turnSegmentEnd,
  turnSegmentStart,
  turnToolPhaseEnd,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";
import {
  COMMENTARY,
  CONV_ID,
  CREATE_HELLO_CPP_SIGNAL,
  TOOL_SUMMARY,
  buildCommentaryThenToolSse,
  buildMidProcessSecondToolSse,
  installDelayedSse,
  installOrderSampler,
  readCommentaryToolDomOrder,
  readOrderSamples,
} from "../fixtures/commentary_order";
test("during stream, pre-tool commentary must appear above its tool call", async ({
  page,
  seed,
}) => {
  const chunks = buildCommentaryThenToolSse();
  const sid = `s_e2e_commentary_before_tool_${Date.now()}`;

  await installDelayedSse(page, chunks, CONV_ID);
  await seed(sid);
  await installOrderSampler(page, COMMENTARY, TOOL_SUMMARY);
  await sendMessage(page, "查看工作区结构");

  const transcript = page.getByTestId(TESTID.chatTuiTranscript);

  // ① 旁白应先出现（工具尚未可见）
  await expect(transcript).toContainText(COMMENTARY, { timeout: 20_000 });
  const beforeTool = await readCommentaryToolDomOrder(
    page,
    COMMENTARY,
    TOOL_SUMMARY,
  );
  expect(
    beforeTool.commentaryIdx,
    `commentary missing before tool: ${JSON.stringify(beforeTool)}`,
  ).toBeGreaterThanOrEqual(0);
  expect(
    beforeTool.toolIdx,
    `tool must not appear before commentary finishes streaming: ${JSON.stringify(beforeTool)}`,
  ).toBe(-1);

  // ② 工具出现后立刻读序 + 采样历史不得出现反序
  await expect(transcript).toContainText(TOOL_SUMMARY, { timeout: 20_000 });
  const atToolVisible = await readCommentaryToolDomOrder(
    page,
    COMMENTARY,
    TOOL_SUMMARY,
  );
  expect(
    atToolVisible.commentaryIdx,
    `commentary missing when tool visible: ${JSON.stringify(atToolVisible)}`,
  ).toBeGreaterThanOrEqual(0);
  expect(
    atToolVisible.toolIdx,
    `tool missing: ${JSON.stringify(atToolVisible)}`,
  ).toBeGreaterThanOrEqual(0);
  expect(
    atToolVisible.commentaryIdx,
    `IMMEDIATE when tool visible: commentary must be above tool (got tool-first). turns=${JSON.stringify(atToolVisible.turnLabels)}`,
  ).toBeLessThan(atToolVisible.toolIdx);

  await expect(page.getByTestId(TESTID.statusBar)).toContainText("就绪", {
    timeout: 45_000,
  });

  const samples = await readOrderSamples(page);
  const bothVisible = samples.filter((s) => s.bothVisible);
  expect(
    bothVisible.length,
    "expected at least one sample with both commentary and tool visible",
  ).toBeGreaterThan(0);
  const inverted = bothVisible.filter((s) => s.inverted);
  expect(
    inverted,
    `stream order inverted (tool above commentary) in ${inverted.length} sample(s): ${JSON.stringify(inverted.slice(0, 5))}`,
  ).toEqual([]);

  const afterReady = await readCommentaryToolDomOrder(
    page,
    COMMENTARY,
    TOOL_SUMMARY,
  );
  expect(afterReady.commentaryIdx).toBeLessThan(afterReady.toolIdx);
});

test("mid-process second commentary must stay above its create tool during stream", async ({
  page,
  seed,
}) => {
  const secondCommentary = "目录是空的，接下来创建 hello.cpp。";
  const chunks = buildMidProcessSecondToolSse();
  const sid = `s_e2e_mid_commentary_order_${Date.now()}`;

  await installDelayedSse(page, chunks, `${CONV_ID}-mid`);
  await seed(sid);
  await installOrderSampler(page, secondCommentary, CREATE_HELLO_CPP_SIGNAL);
  await sendMessage(page, "创建简单 c++ 文件");

  const transcript = page.getByTestId(TESTID.chatTuiTranscript);
  await expect(transcript).toContainText(secondCommentary, { timeout: 30_000 });
  await expect(transcript).toContainText(CREATE_HELLO_CPP_SIGNAL, {
    timeout: 20_000,
  });

  const atToolVisible = await readCommentaryToolDomOrder(
    page,
    secondCommentary,
    CREATE_HELLO_CPP_SIGNAL,
  );
  expect(atToolVisible.commentaryIdx).toBeGreaterThanOrEqual(0);
  expect(atToolVisible.toolIdx).toBeGreaterThanOrEqual(0);
  expect(
    atToolVisible.commentaryIdx,
    `mid-process IMMEDIATE: second commentary must be above create tool. turns=${JSON.stringify(atToolVisible.turnLabels)}`,
  ).toBeLessThan(atToolVisible.toolIdx);

  await expect(page.getByTestId(TESTID.statusBar)).toContainText("就绪", {
    timeout: 45_000,
  });

  const samples = await readOrderSamples(page);
  const inverted = samples.filter((s) => s.bothVisible && s.inverted);
  expect(
    inverted,
    `mid-process inverted samples: ${JSON.stringify(inverted.slice(0, 5))}`,
  ).toEqual([]);
});

test("when commentary arrives after tool_call, it must still render above the tool", async ({
  page,
  seed,
}) => {
  // 形态 A：工具 SSE 先到，旁白晚到 — 用户仍期望「描述在工具之上」
  const lateCommentary = "工作区是空的。";
  const createSummary = "创建文件";
  const next = frameSeq(1);
  const chunks = [
    next(assistantAnswerPhase()),
    next(
      toolCallStart({
        toolCallId: "tc_read",
        name: "read_dir",
        summary: "列出目录",
      }),
    ),
    next(
      toolCallResult({
        toolCallId: "tc_read",
        content: "empty",
        metadata: { name: "read_dir", ok: true, summary: "列出目录" },
      }),
    ),
    next(
      turnSegmentStart({
        segmentId: "seg-before-tc_create",
        kind: "commentary",
        beforeToolCallId: "tc_create",
      }),
    ),
    next(
      toolCallStart({
        toolCallId: "tc_create",
        name: "create_file",
        summary: createSummary,
      }),
    ),
    // 旁白晚于 create 工具声明
    next(lateCommentary),
    next(turnSegmentEnd({ segmentId: "seg-before-tc_create" })),
    next(
      toolCallResult({
        toolCallId: "tc_create",
        content: "ok",
        metadata: {
          name: "create_file",
          ok: true,
          summary: createSummary,
        },
      }),
    ),
    next(turnToolPhaseEnd()),
    next(assistantAnswerPhase()),
    next("完成。"),
    next(runFinished()),
  ];

  const sid = `s_e2e_late_order_${Date.now()}`;
  await installDelayedSse(page, chunks, `${CONV_ID}-late`);
  await seed(sid);
  await installOrderSampler(page, lateCommentary, createSummary);
  await sendMessage(page, "在空工作区创建文件");

  const transcript = page.getByTestId(TESTID.chatTuiTranscript);
  await expect(transcript).toContainText(createSummary, { timeout: 20_000 });
  await expect(transcript).toContainText(lateCommentary, { timeout: 20_000 });
  const whenCommentaryArrives = await readCommentaryToolDomOrder(
    page,
    lateCommentary,
    createSummary,
  );
  expect(whenCommentaryArrives.commentaryIdx).toBeGreaterThanOrEqual(0);
  expect(whenCommentaryArrives.toolIdx).toBeGreaterThanOrEqual(0);
  expect(
    whenCommentaryArrives.commentaryIdx,
    `late commentary must jump above create tool immediately. turns=${JSON.stringify(whenCommentaryArrives.turnLabels)}`,
  ).toBeLessThan(whenCommentaryArrives.toolIdx);

  await expect(page.getByTestId(TESTID.statusBar)).toContainText("就绪", {
    timeout: 45_000,
  });
  const inverted = (await readOrderSamples(page)).filter(
    (s) => s.bothVisible && s.inverted,
  );
  expect(
    inverted,
    `late-commentary inverted while both visible: ${JSON.stringify(inverted.slice(0, 5))}`,
  ).toEqual([]);
});
