import { test, expect } from "../fixtures/diagnostics";
import { installMockSse, seedSession, sendMessage } from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  delta,
  frame,
  json,
  textMessageContent,
  toolCallResult,
  toolCallStart,
  toolRunning,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

const SID = "e2e-tui-tool-process";

test("终端流工具过程：一行摘要 + 可展开详情", async ({ page }) => {
  const postToolAnswer = "已读取文件内容。";
  const toolOutput = 'fn main() {\n    println!("Hello");\n}';
  const sse = [
    frame(1, assistantAnswerPhase()),
    frame(2, delta("我来读取文件。")),
    frame(
      3,
      toolCallStart({
        toolCallId: "tc-tui-1",
        name: "read_file",
        summary: "读取成功",
      }),
    ),
    frame(4, toolRunning(true)),
    frame(
      5,
      toolCallResult({
        toolCallId: "tc-tui-1",
        content: toolOutput,
        metadata: { name: "read_file", ok: true, summary: "读取成功" },
      }),
    ),
    frame(6, assistantAnswerPhase()),
    frame(7, textMessageContent(postToolAnswer)),
    frame(8, json({ type: "RUN_FINISHED" })),
  ].join("");

  await installMockSse(page, sse);
  await seedSession(page, SID);
  await sendMessage(page, "读取文件");

  await expect(page.getByTestId(TESTID.statusBar)).toContainText("就绪", {
    timeout: 25_000,
  });

  // 收口后这一轮的两条过程行（commentary + 工具行，`MIN_RUN = 2`）会被折进一条摘要
  // （#691 ②），成员 wrap 是 `display: none`：先断言折叠态，点开摘要再断言工具行本身。
  const summary = page
    .getByTestId(TESTID.chatTuiTranscript)
    .locator(".chat-tui-fold-summary");
  await expect(summary).toHaveCount(1, { timeout: 10_000 });
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  await summary.click();
  await expect(summary).toHaveAttribute("aria-expanded", "true");

  const process = page.getByTestId(TESTID.chatTuiToolProcess);
  await expect(process).toHaveCount(1, { timeout: 10_000 });
  await expect(process).toContainText("读取文件");
  await expect(process.locator(".chat-tui-tool-name")).toHaveAttribute(
    "title",
    "read_file",
  );
  await expect(process.locator(".chat-tui-tool-one-line")).toBeVisible();
  await expect(process.locator(".chat-tui-tool-row")).toBeVisible();
  // 折叠态固定单行高度，避免流式 ReplaceAll 抖高
  const rowHeight = await process
    .locator(".chat-tui-tool-row")
    .evaluate((el) => {
      const style = getComputedStyle(el);
      return { height: style.height, maxHeight: style.maxHeight };
    });
  expect(rowHeight.height).toBe(rowHeight.maxHeight);
  expect(parseFloat(rowHeight.height)).toBeGreaterThan(0);
  await expect(page.getByTestId(TESTID.chatTuiTranscript)).toContainText(
    postToolAnswer,
  );

  const details = process.locator("details.chat-tui-tool-details");
  await expect(details).toHaveCount(1);
  await details.locator("summary").click();
  const detailBody = details.locator(".chat-tui-tool-detail-body");
  await expect(detailBody).toBeVisible();
  const detailText = await detailBody.innerText();
  expect(detailText.trim().length).toBeGreaterThan(0);
});
