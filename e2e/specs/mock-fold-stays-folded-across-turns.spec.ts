/**
 * 复制 / 回归守卫：**折叠过的过程段，在发新一轮消息时不得自己展开**。
 *
 * 现象（issue #715 之外的一条 desktop 报告）：
 *   1. 上一轮的过程行已折成一条摘要（成员 wrap 带 `--folded`，`display: none`）；
 *   2. 用户发一轮新消息（这轮**带工具调用**）；
 *   3. 旧的过程段在流式期间**自己展开**了，收尾后又折回去。
 *
 * 机制预期（本 spec 要钉住的就是它）：
 *   新轮声明工具调用时 `insert_declared_tool` 把 tool 行 push 进 messages、再把 loading
 *   尾泡**挪到末尾** —— 已挂载前缀被破坏 ⇒ `must_full_rebuild` ⇒ live 期间整段重建，
 *   而 `plan_runs` 在有 Loading 行时返回空 ⇒ 摘要节点与 `--folded` 全没了（成员展开、
 *   摘要行消失），等到收口那帧才重新折回来。
 *
 * 断言方式：**逐帧采样**（不是只看收尾）——瞬时的「展开又折回」只有采样抓得住。
 * 采样只盯**旧段**的两个成员 wrap 与它的摘要节点，新轮自己的过程段不参与判定
 * （收口后新轮也会折，那是正确行为）。
 *
 * 运行：cd e2e && no_proxy=127.0.0.1,localhost npx playwright test specs/mock-fold-stays-folded-across-turns.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import {
  installDelayedMockSse,
  openSessionInRail,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  delta,
  frame,
  json,
  multiDataFrame,
  toolCallArgs,
  toolCallEnd,
  toolCallResult,
  toolCallStart,
  toolRunning,
  turnSegmentEnd,
  turnSegmentStart,
  turnToolPhaseEnd,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

const SID = "e2e-fold-across-turns";

function toolRow(id: string, name: string, body: string) {
  return {
    id,
    role: "system",
    text: name,
    reasoning_text: body,
    is_tool: true,
    tool_call_id: id,
    tool_name: name,
    created_at: 2,
  };
}

/** 新一轮（带一个工具调用）的 SSE 事件，逐条延迟推送以留出流式窗口。 */
const NEXT_TURN_EVENTS = [
  frame(1, assistantAnswerPhase()),
  frame(
    2,
    turnSegmentStart({
      segmentId: "seg-before-tc-9",
      kind: "commentary",
      beforeToolCallId: "tc-9",
    }),
  ),
  frame(3, delta("再读一个文件。")),
  frame(4, turnSegmentEnd({ segmentId: "seg-before-tc-9" })),
  multiDataFrame(5, [
    toolCallStart({ toolCallId: "tc-9", name: "read_file" }),
    toolCallArgs({ toolCallId: "tc-9" }),
    toolCallEnd({ toolCallId: "tc-9" }),
  ]),
  frame(6, toolRunning(true)),
  frame(
    7,
    toolCallResult({
      toolCallId: "tc-9",
      content: "第三份结果正文",
      metadata: { name: "read_file", ok: true },
    }),
  ),
  frame(8, turnToolPhaseEnd()),
  frame(9, assistantAnswerPhase()),
  frame(10, delta("第二轮答案。")),
  frame(11, json({ type: "RUN_FINISHED" })),
];

test("折叠过的过程段在发新一轮（带工具调用）期间不得自己展开", async ({
  page,
}) => {
  await seedSession(page, SID, {
    session: {
      messages: [
        {
          id: "u-1",
          role: "user",
          text: "跑两个工具",
          reasoning_text: "",
          created_at: 1,
        },
        toolRow("tc-a", "read_file", "A 的结果正文"),
        toolRow("tc-b", "list_dir", "B 的结果正文"),
        {
          id: "a-1",
          role: "assistant",
          text: "两个工具都跑完了。",
          reasoning_text: "",
          created_at: 3,
        },
      ],
    },
  });
  await openSessionInRail(page, SID);

  const transcript = page.getByTestId(TESTID.chatTuiTranscript);
  const summary = transcript.locator(".chat-tui-fold-summary");
  await expect(summary).toHaveCount(1);
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  const foldKey = await summary.getAttribute("data-tui-fold-key");

  // 逐帧采样旧段：两个成员 wrap 的 `--folded` 类 + 摘要节点是否还在。
  await page.evaluate(() => {
    const w = window as unknown as {
      __foldTrace: string[];
      __foldTimer: number;
    };
    w.__foldTrace = [];
    const rec = () => {
      const t = document.querySelector('[data-testid="chat-tui-transcript"]');
      if (!t) return;
      const state = (id: string) => {
        const wrap = t.querySelector(`[data-tui-wrap-id="${id}"]`);
        if (!wrap) return "missing";
        return wrap.classList.contains("chat-tui-turn-wrap--folded")
          ? "folded"
          : "open";
      };
      const sum = t.querySelector(".chat-tui-fold-summary");
      const key = sum ? sum.getAttribute("data-tui-fold-key") : "no-summary";
      w.__foldTrace.push(`${state("tc-a")}/${state("tc-b")}/${key}`);
    };
    w.__foldTimer = window.setInterval(rec, 25);
  });

  await installDelayedMockSse(page, NEXT_TURN_EVENTS, 60);
  await sendMessage(page, "再来一轮，读第三个文件");

  // 等这一轮收口。
  await expect(
    page.locator(`[data-testid="${TESTID.statusBar}"]`),
  ).toContainText("就绪", { timeout: 30000 });
  await expect(transcript).toContainText("第二轮答案。", { timeout: 10000 });

  const trace = await page.evaluate(() => {
    const w = window as unknown as {
      __foldTrace: string[];
      __foldTimer: number;
    };
    window.clearInterval(w.__foldTimer);
    return w.__foldTrace;
  });
  expect(trace.length).toBeGreaterThan(10);
  const expected = `folded/folded/${foldKey}`;
  const bad = [...new Set(trace.filter((s) => s !== expected))];
  expect(
    bad,
    `旧折叠段在新一轮期间被展开过：非期望采样 ${JSON.stringify(bad)}（期望 ${expected}）`,
  ).toEqual([]);

  // 收尾后旧段仍在折叠态。
  await expect(transcript.locator('[data-tui-wrap-id="tc-a"]')).toBeHidden();
  await expect(transcript.locator('[data-tui-wrap-id="tc-b"]')).toBeHidden();
});
