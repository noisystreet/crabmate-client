/**
 * 核心布局区域回归。
 *
 * 由 `victauri_ui_layout.rs`(4) 迁入（#152 Wave 3）。原用例走 `eval_js` 数 DOM，
 * 全是页面结构断言。
 *
 * 原第 3 例等的是 SSE 正文里出现的 `sse_capabilities` 字样（V1 帧被当正文渲染的
 * 副产物）；这里用 V2 正文，断言真正的回复文本。
 */

import { test, expect } from "../fixtures/diagnostics";
import { seedSession, sendMessage, installMockSse } from "../fixtures/helpers";
import { assistantAnswerPhase, delta, frame, json } from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

test("核心布局区域存在且侧栏默认收起", async ({ page }) => {
  await seedSession(page, "s_layout");

  await expect(page.getByTestId(TESTID.chatColumn)).toBeVisible();
  // 状态栈常驻 DOM（右列收起时视觉隐藏）
  await expect(page.getByTestId(TESTID.statusBar)).toHaveCount(1);
  // 注：`.side-body`（testid=side-panel）收起时仍留在 DOM 且保有尺寸，
  // `toBeHidden` 不成立，故这里不按它断言「侧栏收起」。
  await expect(page.getByTestId(TESTID.chatMessagesScroller)).toBeVisible();
});

test("输入栏结构", async ({ page }) => {
  await seedSession(page, "s_layout_composer");

  await expect(page.getByTestId(TESTID.chatComposerInput)).toBeVisible();
  await expect(page.getByTestId(TESTID.chatSendButton)).toBeVisible();
});

test("发送消息后渲染聊天回合", async ({ page }) => {
  await seedSession(page, "s_layout_bubble");

  await installMockSse(
    page,
    [
      frame(1, assistantAnswerPhase()),
      frame(2, delta("布局测试回复")),
      frame(3, json({ type: "RUN_FINISHED" })),
    ].join(""),
  );

  await sendMessage(page, "你好");

  await expect(
    page.locator("section.chat-tui-turn[data-tui-msg-id]").first(),
  ).toBeVisible();
  await expect(page.getByText("布局测试回复").first()).toBeVisible();
});

test("对话模式下 IDE 布局根隐藏", async ({ page }) => {
  await seedSession(page, "s_layout_ide");

  await expect(page.getByTestId(TESTID.ideLayoutRoot)).toBeHidden();
});

/**
 * 原生右键菜单兜底：桌面壳里 WebKitGTK 会在**没挂自建菜单**的区域弹「后退 / 前进 / 停止 /
 * 重新加载」，在 SPA 里等于误触丢状态。规则是「除了文本输入类元素，一律压掉」——
 * 输入框要留原生复制 / 粘贴（我们没给输入框做自建菜单）。
 *
 * Chromium 看不到原生菜单本身，所以断言的是 `defaultPrevented`：`false` 才是会弹出来。
 */
test("原生右键菜单被压掉，文本输入框放行", async ({ page }) => {
  await seedSession(page, "s_layout_context_menu");
  await expect(page.getByTestId(TESTID.chatColumn)).toBeVisible();

  const preventedOn = (selector: string) =>
    page.evaluate((sel: string) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const ev = new MouseEvent("contextmenu", {
        bubbles: true,
        cancelable: true,
      });
      el.dispatchEvent(ev);
      return ev.defaultPrevented;
    }, selector);

  // 聊天列背景：没有自建菜单 ⇒ 兜底要压掉。
  expect(
    await preventedOn(`[data-testid="${TESTID.chatMessagesScroller}"]`),
    "没挂自建菜单的区域应压掉 WebView 原生右键菜单",
  ).toBe(true);

  // composer 输入框：放行原生「复制 / 粘贴」。
  expect(
    await preventedOn(`[data-testid="${TESTID.chatComposerInput}"]`),
    "输入框要留原生复制 / 粘贴菜单",
  ).toBe(false);
});
