import { test, expect } from "../fixtures/diagnostics";
import {
  installDelayedMockSse,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  frame,
  json,
  textMessageContent,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

const SID = "e2e-tui-stream-view";

test("终端流按行渲染：流式半行纯文本，结束后 Markdown 生效", async ({
  page,
}) => {
  await seedSession(page, SID);
  await expect(page.getByTestId(TESTID.chatTuiStreamView)).toBeVisible();

  await installDelayedMockSse(
    page,
    [
      frame(1, assistantAnswerPhase()),
      frame(2, textMessageContent("**第一段")),
      frame(3, textMessageContent("，第二段**")),
      frame(4, json({ type: "RUN_FINISHED" })),
    ],
    220,
  );

  await sendMessage(page, "验证终端流");
  const transcript = page.getByTestId(TESTID.chatTuiTranscript);
  await expect(transcript).toContainText("用户");
  await expect(transcript).toContainText("验证终端流");
  await expect(transcript.locator(".chat-tui-turn--user")).toHaveCount(1);

  // 用户回合 section 在流式过程中应保持同一 DOM 节点（append-only）
  const userTurnStable = await page.evaluate(() => {
    const turn = document.querySelector(
      '.chat-tui-turn:not([data-tui-live="1"])',
    );
    if (!turn) return false;
    (turn as HTMLElement).dataset.probe = "stable-user";
    return true;
  });
  expect(userTurnStable).toBe(true);

  // 仅第一段到达时：半行保持字面量，尚未出现第二段；用户 section 未被整树重刷
  await expect(transcript).toContainText("**第一段");
  await expect(transcript).not.toContainText("第二段");
  await expect(transcript.locator("strong")).toHaveCount(0);
  await expect(
    page.locator('.chat-tui-turn[data-probe="stable-user"]'),
  ).toHaveCount(1);

  // 回合结束后 finalize：粗体生效；用户正文仍在（允许落定后因 id/水合变化重建 section）
  await expect(transcript.locator("strong")).toHaveCount(1, {
    timeout: 10_000,
  });
  await expect(transcript.locator("strong")).toHaveText("第一段，第二段");
  await expect(transcript).toContainText("验证终端流");
});
