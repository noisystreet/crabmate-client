/**
 * Mock SSE 回归测试：单流内气泡轮换不多产生空气泡
 *
 * 覆盖场景：后端在同一 SSE 流内发送第二轮 turn_segment_start(kind="answer")，
 * 验证旋转后不会因双重轮换产生多余的空气泡。
 *
 * 事件顺序模拟真实后端行为：
 *   assistant_answer_phase → delta(第一轮) → turn_segment_start(kind=answer)
 *   → assistant_answer_phase → delta(第二轮) → RUN_FINISHED
 *
 * 若存在双重轮换 bug，会导致第二轮产生 2 个气泡（1 个空 + 1 个有内容），
 * 本测试断言助手气泡数 = 2，且轮内容完整。
 */

import { test, expect } from "../fixtures/diagnostics";
import { seedSession, sendMessage, installMockSse } from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  delta,
  frame,
  json,
  turnSegmentStart,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

const TURN1_TEXT = "第一轮：分析项目结构。";
const TURN2_TEXT = "第二轮：生成构建脚本。";

test("单流内两轮气泡轮换不多产生空气泡", async ({ page }) => {
  // 模拟真实后端事件序列（同一 SSE 流内）
  const sse = [
    // 第一轮
    frame(1, assistantAnswerPhase()),
    frame(2, delta(TURN1_TEXT)),
    // 第二轮：turn_segment_start + assistant_answer_phase（顺序与后端一致）
    frame(3, turnSegmentStart({ segmentId: "seg-2", kind: "answer" })),
    frame(4, assistantAnswerPhase()),
    frame(5, delta(TURN2_TEXT)),
    // 流结束
    frame(6, json({ type: "RUN_FINISHED" })),
  ].join("");

  await installMockSse(page, sse);
  await seedSession(page, "s_e2e_stream_rotation_" + Date.now());
  await sendMessage(page, "分析并构造项目");

  // 等待流结束
  await expect(
    page.locator(`[data-testid="${TESTID.statusBar}"]`),
  ).toContainText("就绪", { timeout: 25000 });

  // 两轮的回答正文均可见
  const scroller = page.locator(
    `[data-testid="${TESTID.chatMessagesScroller}"]`,
  );
  await expect(scroller).toContainText(TURN1_TEXT, { timeout: 5000 });
  await expect(scroller).toContainText(TURN2_TEXT, { timeout: 5000 });

  // 核心断言：非工具 TUI 回合恰好为 3（用户 + 第一轮助手 + 第二轮助手）
  // 若存在双重轮换 bug，会产生第 4 个空助手卡
  const nonToolTurns = await page.evaluate(
    () =>
      document.querySelectorAll(
        "section.chat-tui-turn--user, section.chat-tui-turn--assistant",
      ).length,
  );
  expect(nonToolTurns).toBe(3);
  const emptyAssistants = await page.evaluate(() => {
    const turns = document.querySelectorAll("section.chat-tui-turn--assistant");
    let n = 0;
    for (const turn of turns) {
      const text = (turn.querySelector(".chat-tui-body")?.textContent ?? "")
        .replace(/\s+/g, " ")
        .trim();
      if (!text) n += 1;
    }
    return n;
  });
  expect(emptyAssistants).toBe(0);
});
