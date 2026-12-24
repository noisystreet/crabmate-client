/**
 * 思考段的 **owner 唯一**：工具批开着时来的 reasoning 归本批锚定的 `turn-think-{tcid}`，
 * 不再往 loading 尾泡的 overlay 写（否则会长出第二条 `turn-think` 段）。
 *
 * 现场（用户反馈「思考过程中前后各有一条消息气泡，重复了」）：`TOOL_CALL_START` 已发、
 * `TOOL_CALL_RESULT` 还没回的窗口里又来了一段 `REASONING_MESSAGE_CONTENT` —— 锚定行
 * （工具前，甲段）与 loading 尾泡（工具后，乙段）**同时**渲染成「思考」折叠块。
 * 修法：`TurnLayout::try_append_reasoning_to_anchor`（工具批开着 → 追加到锚定行）。
 *
 * 两个场景互为反面，防止把修法做成「思考全塞一条」：
 *   1. 批开着又来思考 → **恰好 1 段**，正文 = 甲 + 乙（都进锚定行）；
 *   2. 批收尾（`turn_tool_phase_end`）之后再来思考 → **恰好 2 段**，正文各自独立
 *      （保住 `2706b30`「收尾后末轮思考不再丢失」）。
 */
import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import {
  installDelayedMockSse,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  json,
  numbered,
  reasoning,
  runFinished,
  toolCallResult,
  toolCallStart,
  turnToolPhaseEnd,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

const STREAM_DELAY_MS = 90;
const T1 = "甲段思考：先看工作区。";
const T2 = "乙段思考：再决定要不要调工具。";
const COMMENT = "我先列一下技能清单。";
const FINAL = "当前工作区未设置，列不出完整清单。";
const TC = "tc_single_owner";

const phase = assistantAnswerPhase();
const toolStart = toolCallStart({
  toolCallId: TC,
  name: "skill_manage",
  summary: "Skill install/list/remove",
});
const toolResult = toolCallResult({
  toolCallId: TC,
  content: "错误：未设置工作区。",
  metadata: {
    name: "skill_manage",
    ok: false,
    summary: "Skill install/list/remove",
  },
});
const toolEnd = turnToolPhaseEnd();
const finished = runFinished();

/** 场景 1：工具已声明、结果未回时又来思考（乙段落进锚定行，不新起气泡）。 */
function batchOpenSse(): string[] {
  return numbered([
    reasoning(T1),
    phase,
    json(COMMENT),
    toolStart,
    reasoning(T2),
    toolResult,
    toolEnd,
    phase,
    json(FINAL),
    finished,
  ]);
}

/** 场景 2：工具批收尾之后再来思考（新一轮 → 独立一段）。 */
function twoRoundSse(): string[] {
  return numbered([
    reasoning(T1),
    phase,
    json(COMMENT),
    toolStart,
    toolResult,
    toolEnd,
    reasoning(T2),
    phase,
    json(FINAL),
    finished,
  ]);
}

interface ThinkBlock {
  body: string;
  summary: string;
}

/** 收尾后把 DOM 里的思考段读出来（正文用 `textContent`：折叠态 `innerText` 取不到）。 */
async function readThinks(page: Page): Promise<ThinkBlock[]> {
  return page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>(".chat-tui-turn--think")].map(
      (el) => ({
        body:
          (el.querySelector(".chat-tui-think-body") as HTMLElement | null)
            ?.textContent ?? "",
        summary:
          (el.querySelector(".chat-tui-think-summary") as HTMLElement | null)
            ?.textContent ?? "",
      }),
    ),
  );
}

async function runTurn(page: Page, frames: string[]) {
  const sid = `s_e2e_think_owner_${Date.now()}`;
  // 顺序要紧：`seedSession` 里有 `goto`，而 `installDelayedMockSse` 是 `page.evaluate`
  // 打在「当前文档」上的补丁。
  await seedSession(page, sid);
  await installDelayedMockSse(page, frames, STREAM_DELAY_MS);
  await sendMessage(page, "你有哪些技能");
  await expect(page.getByTestId(TESTID.statusBar)).toContainText("就绪", {
    timeout: 45_000,
  });
}

test("工具批开着时来的思考追加到锚定行：只有 1 段，正文含甲+乙", async ({
  page,
}) => {
  await runTurn(page, batchOpenSse());
  const thinks = await readThinks(page);
  expect(
    thinks.length,
    `只该有 1 个思考段（工具前那条锚定行），实际 ${JSON.stringify(thinks)}`,
  ).toBe(1);
  expect(thinks[0]!.body).toContain(T1);
  expect(
    thinks[0]!.body,
    "工具批开着时来的那段思考也应落进这一条（不是另起一段）",
  ).toContain(T2);
});

test("工具批收尾之后来的思考另起一段：恰好 2 段，正文各自独立", async ({
  page,
}) => {
  await runTurn(page, twoRoundSse());
  const thinks = await readThinks(page);
  expect(
    thinks.length,
    `新一轮思考应独立成段（共 2 段），实际 ${JSON.stringify(thinks)}`,
  ).toBe(2);
  expect(thinks[0]!.body).toContain(T1);
  expect(thinks[0]!.body).not.toContain(T2);
  expect(thinks[1]!.body).toContain(T2);
  expect(thinks[1]!.body).not.toContain(T1);
});

/** 场景 3：**一批两个工具**，批中又来思考（不能现建 `turn-think-tc2` 的第二条）。 */
function twoToolsInBatchSse(): string[] {
  return numbered([
    reasoning(T1),
    phase,
    json(COMMENT),
    toolStart,
    toolCallStart({
      toolCallId: "tc_second",
      name: "skill_manage",
      summary: "Skill install/list/remove",
    }),
    reasoning(T2),
    toolResult,
    toolCallResult({
      toolCallId: "tc_second",
      content: "错误：未设置工作区。",
      metadata: {
        name: "skill_manage",
        ok: false,
        summary: "Skill install/list/remove",
      },
    }),
    toolEnd,
    phase,
    json(FINAL),
    finished,
  ]);
}

/** 场景 4：批中来的 delta 是「正文里已经出现过的片段」（单字 / 标点）—— **不能丢**。 */
const R1 = "甲乙丙";
function repeatedDeltaSse(): string[] {
  return numbered([
    reasoning(R1),
    phase,
    json(COMMENT),
    toolStart,
    reasoning("丙"),
    reasoning("丁"),
    toolResult,
    toolEnd,
    phase,
    json(FINAL),
    finished,
  ]);
}

test("一批两个工具：批中思考仍只有 1 段（不许现建 turn-think-tc2）", async ({
  page,
}) => {
  await runTurn(page, twoToolsInBatchSse());
  const thinks = await readThinks(page);
  expect(
    thinks.length,
    `一批两工具时只该有 1 个思考段，实际 ${JSON.stringify(thinks)}`,
  ).toBe(1);
  expect(thinks[0]!.body).toContain(T1);
  expect(thinks[0]!.body).toContain(T2);
});

test("批中 delta 与正文已有片段重复（单字）时不能被丢", async ({ page }) => {
  await runTurn(page, repeatedDeltaSse());
  const thinks = await readThinks(page);
  expect(thinks.length).toBe(1);
  expect(
    thinks[0]!.body.replace(/\s+$/, ""),
    `"丙" 那条 delta 不能被幂等分支吃掉（=甲乙丙丙丁）`,
  ).toBe("甲乙丙丙丁");
});
