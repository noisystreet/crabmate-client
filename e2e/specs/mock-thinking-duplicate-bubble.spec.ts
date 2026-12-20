/**
 * 复现：**思考过程中同一段思考被画在两条气泡上**（完成后又变回一条）。
 *
 * 用户反馈：「有时思考过程中，前后各有一条消息气泡，重复了，完成后变回一条」。
 *
 * 观察到的时序线索：单轮「思考 → 旁白 → 工具 → 终答」在采样里出现**两个空的 assistant 气泡**
 * （旁白前后各一个）。本文件把**两轮思考**（工具前一段、工具后一段）也一起盯上：每段文字各数
 * 「被画在几个 `section.chat-tui-turn` 里」，任一时刻 > 1 就是重复。
 *
 * 采样：MutationObserver + 16ms 定时器，记录每一瞬的气泡序列（诊断用）。
 *
 * 运行：
 *   ./scripts/e2e-playwright.sh specs/mock-thinking-duplicate-bubble.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import {
  installDelayedMockSse,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";

const STREAM_DELAY_MS = 120;
const THINK_1 = "第一轮：我先看看工作区里装了哪些技能，";
const THINK_2 = "第二轮：技能清单拿到了，再决定要不要调用工具。";
const COMMENTARY = "我先列一下技能清单。";
const FINAL_ANSWER = "当前工作区未设置，列不出完整清单。";
const TOOL_CALL_ID = "tc_think_dup";
const TOOL_NAME = "skill_manage";
const TOOL_SUMMARY = "Skill install/list/remove";

interface DupSample {
  /** 每段「盯着的文字」各被画在几个 `section.chat-tui-turn` 里（>1 = 重复）。 */
  bubblesWith: number[];
  /** `.chat-tui-turn--think` 个数。 */
  thinkSections: number;
  /** 各气泡的（角色, 前 20 字）快照，诊断用。 */
  turns: string[];
  atMs: number;
}

function frame(id: number, payload: string): string {
  return `id: ${id}\ndata: ${payload}\n\n`;
}

/** 单轮：思考 → answer_phase → 旁白 → 工具 → 终答。 */
function singleRoundSse(): string[] {
  const r = (type: Record<string, unknown>) => JSON.stringify(type);
  return [
    frame(1, r({ type: "REASONING_MESSAGE_CONTENT", delta: THINK_1 })),
    frame(2, r({ type: "CUSTOM", customType: "assistant_answer_phase" })),
    frame(3, COMMENTARY),
    frame(
      4,
      r({
        type: "TOOL_CALL_START",
        toolCallId: TOOL_CALL_ID,
        name: TOOL_NAME,
        summary: TOOL_SUMMARY,
      }),
    ),
    frame(
      5,
      r({
        type: "TOOL_CALL_RESULT",
        toolCallId: TOOL_CALL_ID,
        content: "错误：未设置工作区。",
        metadata: { name: TOOL_NAME, ok: false, summary: TOOL_SUMMARY },
      }),
    ),
    frame(
      6,
      r({
        type: "CUSTOM",
        customType: "turn_tool_phase_end",
        data: { phase: "tool_end" },
      }),
    ),
    frame(7, r({ type: "CUSTOM", customType: "assistant_answer_phase" })),
    frame(8, FINAL_ANSWER),
    frame(9, r({ type: "RUN_FINISHED", threadId: "", runId: "1" })),
  ];
}

/** 两轮：工具前思考 → 工具 → **工具后再思考** → 终答（用户说的「前后各有一条」）。 */
function twoRoundSse(): string[] {
  const r = (type: Record<string, unknown>) => JSON.stringify(type);
  return [
    frame(1, r({ type: "REASONING_MESSAGE_CONTENT", delta: THINK_1 })),
    frame(2, r({ type: "CUSTOM", customType: "assistant_answer_phase" })),
    frame(3, COMMENTARY),
    frame(
      4,
      r({
        type: "TOOL_CALL_START",
        toolCallId: TOOL_CALL_ID,
        name: TOOL_NAME,
        summary: TOOL_SUMMARY,
      }),
    ),
    frame(
      5,
      r({
        type: "TOOL_CALL_RESULT",
        toolCallId: TOOL_CALL_ID,
        content: "错误：未设置工作区。",
        metadata: { name: TOOL_NAME, ok: false, summary: TOOL_SUMMARY },
      }),
    ),
    frame(
      6,
      r({
        type: "CUSTOM",
        customType: "turn_tool_phase_end",
        data: { phase: "tool_end" },
      }),
    ),
    frame(7, r({ type: "REASONING_MESSAGE_CONTENT", delta: THINK_2 })),
    frame(8, r({ type: "CUSTOM", customType: "assistant_answer_phase" })),
    frame(9, FINAL_ANSWER),
    frame(10, r({ type: "RUN_FINISHED", threadId: "", runId: "1" })),
  ];
}

async function installDupSampler(page: Page, needles: string[]) {
  await page.evaluate((watch: string[]) => {
    const w = window as unknown as {
      __cmDupSamples?: DupSample[];
      __cmDupTimer?: number;
    };
    w.__cmDupSamples = [];
    const started = performance.now();
    const sample = () => {
      const turns = [
        ...document.querySelectorAll<HTMLElement>("section.chat-tui-turn"),
      ];
      // 用 textContent：折叠的 <details> 里 innerText 取不到正文，会漏判「重复」。
      const withText = (needle: string) =>
        turns.filter((el) => (el.textContent ?? "").includes(needle)).length;
      w.__cmDupSamples!.push({
        bubblesWith: watch.map(withText),
        thinkSections: document.querySelectorAll(".chat-tui-turn--think")
          .length,
        turns: turns.map((el) => {
          const role = [...el.classList]
            .find((c) => c.startsWith("chat-tui-turn--"))
            ?.replace("chat-tui-turn--", "");
          const text = (el.innerText ?? "").replace(/\s+/g, " ").trim();
          return `${role}:${text.slice(0, 20)}`;
        }),
        atMs: Math.round(performance.now() - started),
      });
    };
    sample();
    w.__cmDupTimer = window.setInterval(sample, 16) as unknown as number;
  }, needles);
}

async function readSamples(page: Page): Promise<DupSample[]> {
  return page.evaluate(() => {
    const w = window as unknown as { __cmDupSamples?: DupSample[] };
    return [...(w.__cmDupSamples ?? [])];
  });
}

/** 时间轴（连续相同的压成一行），失败信息里用。 */
function timeline(samples: DupSample[], needles: string[]): string {
  const out: string[] = [];
  let prev = "";
  for (const s of samples) {
    const key = s.turns.join(" | ");
    if (key !== prev) {
      out.push(
        `${s.atMs}ms think=${s.thinkSections} n=[${s.bubblesWith.join(",")}] ${key}`,
      );
      prev = key;
    }
  }
  return out.join("\n");
}

for (const scenario of [
  {
    name: "单轮思考",
    sse: singleRoundSse,
    needles: [THINK_1],
    firstText: THINK_1,
  },
  {
    name: "两轮思考（工具前后各一段）",
    sse: twoRoundSse,
    needles: [THINK_1, THINK_2],
    firstText: THINK_1,
  },
]) {
  test(`${scenario.name}：同一段思考不得同时画在两条气泡上`, async ({
    page,
  }) => {
    const sid = `s_e2e_think_dup_${Date.now()}`;
    // 顺序要紧：`seedSession` 里有 `goto`，而 `installDelayedMockSse` 是 `page.evaluate`
    // 打补丁（打在「当前文档」上）—— 先装再 goto 的话补丁就没了。
    await seedSession(page, sid);
    await installDelayedMockSse(page, scenario.sse(), STREAM_DELAY_MS);
    await installDupSampler(page, scenario.needles);
    await sendMessage(page, "你有哪些技能");

    const transcript = page.getByTestId("chat-tui-transcript");
    await expect(transcript).toContainText(scenario.firstText, {
      timeout: 20_000,
    });
    await expect(page.getByTestId("status-bar")).toContainText("就绪", {
      timeout: 45_000,
    });

    const samples = await readSamples(page);
    expect(samples.length, "采样器应采到样本").toBeGreaterThan(10);

    // 注意：**工具前后各一个 `turn-think-*` 段是既有设计**（2706b30 保末轮思考），
    // 所以这里不数 think 段个数，只数「同一段文字有没有被画在两条气泡上」。
    for (const [i, needle] of scenario.needles.entries()) {
      const worst = samples.reduce(
        (acc, s) => (s.bubblesWith[i]! > acc.bubblesWith[i]! ? s : acc),
        samples[0]!,
      );
      expect(
        worst.bubblesWith[i],
        `${scenario.name}：第 ${i + 1} 段思考被画在 ${worst.bubblesWith[i]} 条气泡上` +
          `（atMs=${worst.atMs}）\n${timeline(samples, scenario.needles)}`,
      ).toBeLessThanOrEqual(1);
    }
  });
}
