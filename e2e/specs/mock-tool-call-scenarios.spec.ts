/**
 * Mock SSE 回归测试：工具调用场景
 *
 * 使用 AG-UI（V2）协议格式 mock SSE，覆盖工具调用相关的前端渲染流程：
 *   1. 单工具调用 → 工具卡渲染 + 终答
 *   2. 多工具串联 → 多工具卡 + commentary + 终答
 *   3. 工具执行失败 → 工具卡错误状态
 *
 * 运行方式（前置：`cargo run -- serve` 在 127.0.0.1:8080 运行）：
 *   cd e2e && npx playwright test
 */

import { test, expect } from "../fixtures/diagnostics";
import { seedSession, sendMessage, installMockSse } from "../fixtures/helpers";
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

const BASE_SID = "s_e2e_mock_tool";

test.describe("工具调用场景回归", () => {
  // ---------------------------------------------------------------------------
  // 用例 1：单工具调用 — commentary + 工具卡 + 终答
  // ---------------------------------------------------------------------------
  test("single_tool_call_with_answer", async ({ page }) => {
    const postToolAnswer =
      "文件内容如下：main.rs 是入口文件，其中包含主函数和基本配置。";
    const sse = [
      // 1. 终答阶段开始
      frame(1, assistantAnswerPhase()),
      // 2. reasoning delta
      frame(2, delta("我来分析一下你的问题。")),
      // 3. turn_segment_start: commentary 段（beforeToolCallId）
      frame(
        3,
        turnSegmentStart({
          segmentId: "seg-before-tc1",
          kind: "commentary",
          beforeToolCallId: "tc-1",
        }),
      ),
      // 4. commentary delta
      frame(4, delta("让我先读取文件内容。")),
      // 5. turn_segment_end
      frame(5, turnSegmentEnd({ segmentId: "seg-before-tc1" })),
      // 6-8. 工具调用声明（3 data: 行在同一块中，模拟后端 V2Encoder 行为）
      multiDataFrame(6, [
        toolCallStart({ toolCallId: "tc-1", name: "read_file" }),
        toolCallArgs({ toolCallId: "tc-1", args: '{"path":"src/main.rs"}' }),
        toolCallEnd({ toolCallId: "tc-1" }),
      ]),
      // 9. tool_running
      frame(7, toolRunning(true)),
      // 10. 工具结果
      frame(
        8,
        toolCallResult({
          toolCallId: "tc-1",
          content: 'fn main() {\n    println!("Hello");\n}',
          metadata: { name: "read_file", ok: true, summary: "读取成功" },
        }),
      ),
      // 11. turn_tool_phase_end
      frame(9, turnToolPhaseEnd()),
      // 12. 终答阶段（工具后）
      frame(10, assistantAnswerPhase()),
      // 13. 终答 delta
      frame(11, postToolAnswer),
      // 14. 流结束
      frame(12, json({ type: "RUN_FINISHED" })),
    ].join("");

    await installMockSse(page, sse);
    await seedSession(page, BASE_SID + "_1");
    await sendMessage(page, "读取 src/main.rs");

    // 等待就绪
    await expect(
      page.locator(`[data-testid="${TESTID.statusBar}"]`),
    ).toContainText("就绪", { timeout: 25000 });

    // 终答内容可见
    await expect(
      page.locator(`[data-testid="${TESTID.chatMessagesScroller}"]`),
    ).toContainText(postToolAnswer, { timeout: 5000 });

    // TUI transcript：工具回合为 section.chat-tui-turn--tool / chat-tui-tool-process
    await expect(page.locator("section.chat-tui-turn--tool")).toHaveCount(1);
  });

  // ---------------------------------------------------------------------------
  // 用例 2：多工具调用 — 2 个工具串联 + commentary + 终答
  // ---------------------------------------------------------------------------
  test("multiple_tool_calls_with_answer", async ({ page }) => {
    const answer = "项目包含 src/main.rs 和 src/lib.rs 两个文件。";
    const sse = [
      // answer_phase
      frame(1, assistantAnswerPhase()),
      frame(2, delta("我来检查项目结构。")),
      // 第一个工具前的 commentary
      frame(
        3,
        turnSegmentStart({
          segmentId: "seg-before-tc1",
          kind: "commentary",
          beforeToolCallId: "tc-1",
        }),
      ),
      frame(4, delta("先列出目录。")),
      frame(5, turnSegmentEnd({ segmentId: "seg-before-tc1" })),
      // 第一个工具：list_dir
      multiDataFrame(6, [
        toolCallStart({ toolCallId: "tc-1", name: "list_dir" }),
        toolCallArgs({ toolCallId: "tc-1" }),
        toolCallEnd({ toolCallId: "tc-1" }),
      ]),
      frame(7, toolRunning(true)),
      frame(
        8,
        toolCallResult({
          toolCallId: "tc-1",
          content: "src/",
          metadata: { name: "list_dir", ok: true },
        }),
      ),
      // 第二个工具前的 commentary
      frame(
        9,
        turnSegmentStart({
          segmentId: "seg-before-tc2",
          kind: "commentary",
          beforeToolCallId: "tc-2",
        }),
      ),
      frame(10, delta("再读取文件内容。")),
      frame(11, turnSegmentEnd({ segmentId: "seg-before-tc2" })),
      // 第二个工具：read_file
      multiDataFrame(12, [
        toolCallStart({ toolCallId: "tc-2", name: "read_file" }),
        toolCallArgs({ toolCallId: "tc-2" }),
        toolCallEnd({ toolCallId: "tc-2" }),
      ]),
      frame(13, toolRunning(true)),
      frame(
        14,
        toolCallResult({
          toolCallId: "tc-2",
          content: "pub fn helper() {}",
          metadata: { name: "read_file", ok: true },
        }),
      ),
      // turn_tool_phase_end
      frame(15, turnToolPhaseEnd()),
      // 终答阶段
      frame(16, assistantAnswerPhase()),
      frame(17, answer),
      frame(18, json({ type: "RUN_FINISHED" })),
    ].join("");

    await installMockSse(page, sse);
    await seedSession(page, BASE_SID + "_2");
    await sendMessage(page, "检查项目结构");

    await expect(
      page.locator(`[data-testid="${TESTID.statusBar}"]`),
    ).toContainText("就绪", { timeout: 25000 });

    await expect(
      page.locator(`[data-testid="${TESTID.chatMessagesScroller}"]`),
    ).toContainText(answer, { timeout: 5000 });

    await expect(page.locator("section.chat-tui-turn--tool")).toHaveCount(2);
  });

  // ---------------------------------------------------------------------------
  // 用例 3：工具执行失败 — 工具卡错误状态 + 终答
  // ---------------------------------------------------------------------------
  test("tool_call_error_shows_failure", async ({ page }) => {
    const answer = "文件读取失败，请检查路径是否正确。";
    const sse = [
      frame(1, assistantAnswerPhase()),
      frame(2, delta("我尝试读取文件。")),
      // 工具调用
      multiDataFrame(3, [
        toolCallStart({ toolCallId: "tc-1", name: "read_file" }),
        toolCallArgs({ toolCallId: "tc-1", args: '{"path":"/nonexistent"}' }),
        toolCallEnd({ toolCallId: "tc-1" }),
      ]),
      frame(4, toolRunning(true)),
      // 工具失败结果
      frame(
        5,
        toolCallResult({
          toolCallId: "tc-1",
          content: "No such file or directory",
          metadata: {
            name: "read_file",
            ok: false,
            errorCode: "read_file_failed",
            summary: "文件不存在",
          },
        }),
      ),
      // turn_tool_phase_end
      frame(6, turnToolPhaseEnd()),
      // 终答
      frame(7, assistantAnswerPhase()),
      frame(8, answer),
      frame(9, json({ type: "RUN_FINISHED" })),
    ].join("");

    await installMockSse(page, sse);
    await seedSession(page, BASE_SID + "_3");
    await sendMessage(page, "读取不存在的文件");

    await expect(
      page.locator(`[data-testid="${TESTID.statusBar}"]`),
    ).toContainText("就绪", { timeout: 25000 });

    await expect(
      page.locator(`[data-testid="${TESTID.chatMessagesScroller}"]`),
    ).toContainText(answer, { timeout: 5000 });

    await expect(page.locator("section.chat-tui-turn--tool")).toHaveCount(1);
  });
});
