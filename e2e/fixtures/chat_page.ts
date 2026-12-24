/**
 * 聊天页面的 Page Object（issue #776 P1「Page Object」）。
 *
 * 为什么：spec 里高频重复三件事 —— 打开会话（`openSessionInRail`）、发消息
 * （`sendMessage`），以及一堆 `page.getByTestId(TESTID.x)` 的定位。前两件在
 * `app_fixtures.ts` 里已有别名（`seed`），定位却还没有名字：同一条「状态栏 / 正文列 /
 * 输入框」在几十个 spec 里各写一遍。
 *
 * 用法（`chat` 是 `app_fixtures.ts` 的 fixture，`page` 由它绑定）：
 *
 * ```ts
 * test("…", async ({ seed, chat }) => {
 *   await seed(SID);
 *   await chat.send("你好");          // 动作（= sendMessage(page, …)）
 *   await chat.expectReady();         // 等状态栏「就绪」
 *   await expect(chat.transcript).toContainText("回复");
 * });
 * ```
 *
 * 只收**高频且稳定**的那几个（状态栏 / 正文列 / 输入框 / 发送键 / 滚动容器）—— 每个成员都得有 spec
 * 真在用（别看「可能会用到」就先写上去：`sessionRow(sid)` 那种零调用的，review 时删掉了）；
 * 一次性的定位（某个按钮、某张卡片）仍留在 spec 里用 `TESTID.x` 写 —— 别把 PO 养成第二个
 * `helpers.ts`（那个 793 行单文件拆分的教训，见 `docs/TESTING.md` 与 PR #824）。
 */
import { expect, type Locator, type Page } from "@playwright/test";
import { openSessionInRail, sendMessage } from "./session";
import { TESTID } from "./testids";

export class ChatPage {
  constructor(readonly page: Page) {}

  /** 正文滚动容器（`chat-messages-scroller`）。 */
  get scroller(): Locator {
    return this.page.getByTestId(TESTID.chatMessagesScroller);
  }

  /** 状态栏（「就绪」/ 上下文用量 chip / 拉取失败重试）。 */
  get statusBar(): Locator {
    return this.page.getByTestId(TESTID.statusBar);
  }

  /** 输入框（`chat-composer-input`）。 */
  get composer(): Locator {
    return this.page.getByTestId(TESTID.chatComposerInput);
  }

  /** 发送按钮（`chat-send-button`）。 */
  get sendButton(): Locator {
    return this.page.getByTestId(TESTID.chatSendButton);
  }

  /** 正文列（TUI 形态 transcript）。 */
  get transcript(): Locator {
    return this.page.getByTestId(TESTID.chatTuiTranscript);
  }

  /** 在会话轨上打开一个会话（= `openSessionInRail`；冷启动不再恢复上次活动会话）。 */
  async openSession(sid: string): Promise<void> {
    await openSessionInRail(this.page, sid);
  }

  /** 发一条消息（= `sendMessage`：填值 + Enter）。 */
  async send(text: string): Promise<void> {
    await sendMessage(this.page, text);
  }

  /** 等状态栏出现「就绪」。 */
  async expectReady(timeoutMs = 15_000): Promise<void> {
    await expect(this.statusBar).toContainText("就绪", { timeout: timeoutMs });
  }
}
