/**
 * `/help` 帮助面板（#876）。
 *
 * Desktop 的 `/help` 曾是「往 transcript 插一条 `role:"system"` 消息」（`help_text` →
 * `set_ok` → `push_control_slash_notice`）：顶走对话、不可重开、没有模态语义。现在它只开一个
 * **只读模态面板**（`frontend/src/app/chat/composer/help_panel.rs`），正文来自共享条目表
 * （`crabmate_client_api::help`），`Esc` 关、键盘可滚动、重开回顶部。
 *
 * 钉三组 DOM 事实：面板里有分组标题与命令（`<pre>` 的第一行就是命令组标题 —— `view!` 里缩进的
 * 空白不能变成前导空行，`toContainText` 归一空白看不出来）；那段正文**不**在 transcript 里；
 * `Esc` 关掉面板后焦点回到输入框、草稿已清空。
 */

import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import type { ChatPage } from "../fixtures/chat_page";
import { homeUrlWithOptionalWebBearer } from "../fixtures/helpers";
import { TESTID } from "../fixtures/testids";

const SID = "s_e2e_help_panel";

/** 一条用户消息的最小会话：`/help` 与 transcript 断言都要有正文列。 */
function oneMessage() {
  return {
    session: {
      messages: [
        {
          id: "u-1",
          role: "user",
          text: "你好",
          reasoning_text: "",
          created_at: 1,
        },
      ],
    },
  };
}

/**
 * 敲 `/help` 直到面板打开。
 *
 * 两件事都不由我们控制：斜杠补全菜单会先撑开（菜单开着时 Enter 是「接受候选」而不是发送），
 * 所以先 Esc 收掉；首屏 `initialized` 之前的发送会被 `decide_composer_send` 直接忽略，所以
 * 整个动作包在 `toPass` 里重试，而不是靠 sleep 猜时间。
 */
async function openHelp(page: Page, chat: ChatPage) {
  await expect(async () => {
    await chat.composer.fill("/help");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("dialog")).toBeVisible({ timeout: 2_000 });
  }).toPass({ timeout: 15_000 });
}

test("/help 打开只读面板且不写 transcript，Esc 关闭后焦点回到输入框", async ({
  page,
  seed,
  chat,
}) => {
  await seed(SID, oneMessage());
  await chat.openSession(SID);
  await openHelp(page, chat);

  const panel = page.getByRole("dialog");
  await expect(panel).toBeVisible();
  await expect(panel).toContainText("命令 / commands");
  await expect(panel).toContainText("快捷键 / keys");
  await expect(panel).toContainText("/version");

  // 正文是 `<pre>`：**首行**就是命令组标题，且行数不止一两行（共享条目表那一整套）。
  const rows = await panel
    .locator(".help-panel-text")
    .evaluate((el) => (el.textContent ?? "").split("\n"));
  expect(rows[0]).toBe("命令 / commands");
  expect(rows.length).toBeGreaterThan(20);

  // 面板正文不进 transcript（旧形态这里会多一条 system 气泡）。
  await expect(chat.transcript).not.toContainText("命令 / commands");

  await page.keyboard.press("Escape");
  await expect(panel).toBeHidden();
  await expect(chat.transcript).not.toContainText("命令 / commands");
  await expect(chat.composer).toBeFocused();
  await expect(chat.composer).toHaveValue("");
});

test("/help 面板键盘可滚动，重开后回到顶部", async ({ page, chat }) => {
  // 不播种会话：这条只测面板自身的滚动（与 transcript 无关），顺带少一次会话桶写回。
  await page.goto(homeUrlWithOptionalWebBearer("/"), {
    waitUntil: "domcontentloaded",
    timeout: 20_000,
  });
  await expect(chat.composer).toBeVisible();
  // 矮视口：三十多行正文才会真的溢出 `.modal-body`（`overflow: auto`），滚动断言才有意义。
  await page.setViewportSize({ width: 1280, height: 400 });
  await openHelp(page, chat);

  const panel = page.getByRole("dialog");
  // 初始焦点落在滚动容器本身（`tabindex="0"` + `initial_focus_testid`）—— 断言它落到位，
  // 否则 PgDn 会被派给还在输入框上的焦点，这条用例就成了「滚不动」而不是「能滚」。
  const scroller = page.getByTestId(TESTID.helpPanelBody);
  await expect(scroller).toBeFocused();
  expect(await scroller.evaluate((el) => el.scrollTop)).toBe(0);

  await page.keyboard.press("PageDown");
  // 轮询而不是立刻读：Chrome 的键盘滚动是平滑动画，`press` 返回时 `scrollTop` 还没动。
  await expect
    .poll(() => scroller.evaluate((el) => el.scrollTop), { timeout: 5_000 })
    .toBeGreaterThan(0);

  // 重开回到顶部：面板整棵子树挂在 `<Show>` 里，每次打开都是新挂载。
  await page.keyboard.press("Escape");
  await expect(panel).toBeHidden();
  await openHelp(page, chat);
  await expect(panel).toBeVisible();
  await expect(scroller).toBeFocused();
  expect(await scroller.evaluate((el) => el.scrollTop)).toBe(0);
});
