/**
 * 应用级 fixture（issue #776 P1「`test.extend` fixture」）。
 *
 * 三条：
 *
 * - `seed(sid, opts?)` —— 跑 `seedSession(page, sid, opts)`。57 个 spec 原先各写
 *   `await seedSession(page, SID)`，拿到 fixture 后写 `await seed(SID)`（`page` 由 fixture 绑定，
 *   不会传错页）；`seedSession` 仍导出，页内辅助函数里要用时照旧可以调。
 * - `chat` —— 聊天页面的 Page Object（`chat_page.ts` 的 `ChatPage`：状态栏 / 正文列 /
 *   输入框 / 发送键 / 滚动容器 + `openSession` / `send` / `expectReady`）。
 * - **自动 bearer**（`auto: true`）—— 每个用例的 `page` 一开始就带上 Web API Bearer 头
 *   （`applyWebApiBearerHeaders`）。原先只有 `seedSession` 内部调它，所以「不 seed 只导航」的
 *   用例里 `page.evaluate` 的 fetch 会漏头；现在与 `seedSession` 同源、幂等。
 *
 * console / pageerror 取证不在这里（那是 `diagnostics.ts` 的 `diagnostics` 自动 fixture）：
 * 链是 `@playwright/test` → 本文件的 `test` → `diagnostics.ts` 再 extend，spec 照旧只从
 * `../fixtures/diagnostics` 导 `test` / `expect`（门禁 `check-e2e-diagnostics-import` 盯着那条）。
 */
import { test as base } from "@playwright/test";
import { applyWebApiBearerHeaders } from "./api";
import { ChatPage } from "./chat_page";
import { seedSession, type SeedSessionOptions } from "./session";

/** `seed(sid, opts?)`：见本文件头注。 */
export type SeedFixture = (
  sid: string,
  opts?: SeedSessionOptions,
) => Promise<void>;

export const test = base.extend<{
  seed: SeedFixture;
  chat: ChatPage;
  webBearer: void;
}>({
  seed: async ({ page }, use) => {
    await use((sid, opts) => seedSession(page, sid, opts));
  },
  chat: async ({ page }, use) => {
    await use(new ChatPage(page));
  },
  webBearer: [
    async ({ page }, use) => {
      await applyWebApiBearerHeaders(page);
      await use();
    },
    { auto: true },
  ],
});
