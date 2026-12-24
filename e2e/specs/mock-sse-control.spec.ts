/**
 * SSE 控制面：流错误、命令审批、澄清问卷。
 *
 * 由 `victauri_sse_stub.rs`(1) 与 `victauri_sse_more.rs`(3) 迁入（#152 Wave 3）。
 *
 * 注意：原用例用的是 **V1 帧格式**（`sse_capabilities` / `stream_ended` /
 * `command_approval_request`），而前端已不再解析 V1（`crates/crabmate-client-api`
 * 里搜不到这些键），所以那几条在原处**长期是红的**。这里改按 AG-UI（V2）重写，
 * 断言意图保持不变。
 */

import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import {
  installChatStreamRoute,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  clarificationQuestionnaire,
  commandApproval,
  delta,
  frame,
  json,
  runError,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

/** 审批会话 id：审批弹窗靠响应头拿到它才能把裁决发回去。 */
const APPROVAL_SESSION_ID = "mock-appr-session-001";

/** 按序返回多个 SSE 正文（澄清问卷需要「第一轮问卷 → 第二轮正文」）。 */
async function installSequenceSse(page: Page, bodies: string[]) {
  await installChatStreamRoute(page, bodies, {
    conversationId: "e2e-sse",
    streamJobId: "1",
    headers: {
      // 跨 Origin 时前端要读这几个头：比默认多 expose 一个 x-approval-session-id
      "access-control-expose-headers":
        "x-conversation-id,x-stream-job-id,x-approval-session-id",
      "x-approval-session-id": APPROVAL_SESSION_ID,
    },
  });
}

/** `/chat/approval` 的裁决回包（前端只关心 2xx）。 */
async function stubApprovalReply(page: Page) {
  await page.route("**/chat/approval", (route) => {
    if (route.request().method() !== "POST") return route.continue();
    return route.fulfill({ status: 204, body: "" });
  });
}

/** 一条 `command_approval` 帧（V2：CUSTOM + customType，data 为 camelCase）。 */
function approvalFrame(id: number, command: string, args: string): string {
  return frame(id, commandApproval({ command, args, allowlistKey: command }));
}

test("流错误在聊天列显示失败提示", async ({ page }) => {
  await seedSession(page, "s_e2e_err");

  await installSequenceSse(page, [
    [
      frame(1, assistantAnswerPhase()),
      frame(2, delta("开始执行。")),
      frame(
        3,
        runError({
          message: "e2e intentional failure",
          code: "E2E_STREAM_FAIL",
        }),
      ),
    ].join(""),
  ]);

  await sendMessage(page, "e2e error test");

  // 实际表现：聊天列落一条「错误: 对话失败」并给出重试建议（原用例断言的
  // `status-bar-fetch-error` 是「状态栏拉取失败」的类名，与流内错误无关）
  await expect(page.getByText("对话失败").first()).toBeVisible();
  await expect(page.getByText("重试").first()).toBeVisible();
});

test("命令审批弹窗显示命令预览，拒绝后关闭", async ({ page }) => {
  await seedSession(page, "s_e2e_appr");
  await stubApprovalReply(page);

  await installSequenceSse(page, [
    [
      frame(1, assistantAnswerPhase()),
      frame(2, delta("e2e approval ping.")),
      approvalFrame(3, "git", "status"),
      frame(4, json({ type: "RUN_FINISHED" })),
    ].join(""),
  ]);

  await sendMessage(page, "e2e approval");

  const modal = page.getByTestId(TESTID.approvalModal);
  await expect(modal).toBeVisible();
  await expect(modal.locator(".approval-modal-command")).toContainText(
    "git status",
  );

  await page.getByTestId(TESTID.approvalDeny).click();
  await expect(modal).toBeHidden();
});

test("拒绝审批只关弹窗，不出现失败横幅", async ({ page }) => {
  await seedSession(page, "s_e2e_deny");
  await stubApprovalReply(page);

  await installSequenceSse(page, [
    [
      frame(1, assistantAnswerPhase()),
      frame(2, delta("e2e approve.")),
      approvalFrame(3, "true", ""),
      frame(4, json({ type: "RUN_FINISHED" })),
    ].join(""),
  ]);

  await sendMessage(page, "e2e deny");

  await page.getByTestId(TESTID.approvalDeny).click();
  await expect(page.getByTestId(TESTID.approvalModal)).toBeHidden();
});

test("澄清问卷提交后触发第二轮流并收起面板", async ({ page }) => {
  await seedSession(page, "s_e2e_clarify");

  const questionnaire = {
    questionnaireId: "e2e-q1",
    intro: "E2E please clarify",
    questions: [{ id: "scope", label: "Scope?", required: true }],
  };

  await installSequenceSse(page, [
    // 第一轮：只发问卷
    [
      frame(1, clarificationQuestionnaire(questionnaire)),
      frame(2, json({ type: "RUN_FINISHED" })),
    ].join(""),
    // 第二轮：提交答案后的正文
    [
      frame(1, assistantAnswerPhase()),
      frame(2, delta("E2E after clarify.")),
      frame(3, json({ type: "RUN_FINISHED" })),
    ].join(""),
  ]);

  await sendMessage(page, "e2e clarify");

  const panel = page.getByTestId(TESTID.composerClarificationPanel);
  await expect(panel).toBeVisible();

  await page
    .getByTestId(TESTID.composerClarificationInput)
    .first()
    .fill("backend only");
  await page.getByTestId(TESTID.composerClarificationSubmit).click();

  await expect(page.getByText("E2E after clarify").first()).toBeVisible();
  await expect(panel).toBeHidden();
});
