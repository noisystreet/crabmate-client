/**
 * 失败取证：把浏览器侧说的 `console` / `pageerror` 留在 artifact 里（#776）。
 *
 * 此前失败只有 Playwright report + trace，判「页面是不是自己报错 / 请求是不是 4xx」
 * 只能靠猜（上一次 `CONVERSATION_CONFLICT` 卡在这）。这里给 `context` 里**每个页面**
 * 挂两个监听器（`context.on("page")` 也接上，多标签 / popup 才算得进来），用例
 * **失败**（`status !== expectedStatus`）时把记下的行写成
 * `test-results/<用例>/console-and-pageerror.txt` 并 attach，随 artifact 上传。
 *
 * 用法：spec 照旧写，只把 `test` / `expect` 的来源换成本模块：
 *
 *   import type { Page } from "@playwright/test";
 *   import { test, expect } from "../fixtures/diagnostics";
 *
 * 别从 `@playwright/test` 直接拿 `test` —— 那条路的 `page` 上没有监听器，console 会
 * 静默丢掉（`scripts/check-e2e-diagnostics-import.sh` 盯着这条）。
 *
 * 自动 fixture（`auto: true`）：spec 不用显式引用。
 *
 * 本文件的 `test` 是在 `app_fixtures.ts` 的 `test`（`seed` / 自动 bearer）上再 extend 的；
 * spec 仍只从这里导 `test` / `expect`。
 *
 * 已知盲点：只覆盖**本用例的 context**。自己 `browser.newContext()` 另起上下文时
 * 拿不到那边的输出（当前只有 `mock-storage-consistency.spec.ts` 这么干）——真要抓，
 * 得给那个 context 的 page 自己挂监听器。
 */
import { test as base } from "./app_fixtures";
import { expect } from "@playwright/test";
import type { ConsoleMessage, Page } from "@playwright/test";
import { mkdir, writeFile } from "node:fs/promises";
import { dirname } from "node:path";

/** 每个用例最多记这么多行 —— 死循环日志不该把 artifact 撑爆。 */
const MAX_LINES = 500;

export const test = base.extend<{ diagnostics: void }>({
  diagnostics: [
    async ({ context }, use, testInfo) => {
      const lines: string[] = [];
      const push = (line: string) => {
        if (lines.length < MAX_LINES) {
          lines.push(line);
        } else if (lines.length === MAX_LINES) {
          lines.push(`…（已记满 ${MAX_LINES} 条，其余丢弃）`);
        }
      };
      const onConsole = (msg: ConsoleMessage) =>
        push(`[console.${msg.type()}] ${msg.text()}`);
      const onPageError = (err: Error) =>
        push(`[pageerror] ${err.stack ?? err.message}`);
      const attach = (page: Page) => {
        page.on("console", onConsole);
        page.on("pageerror", onPageError);
      };

      context.on("page", attach);
      for (const page of context.pages()) attach(page);

      await use();

      context.off("page", attach);
      for (const page of context.pages()) {
        page.off("console", onConsole);
        page.off("pageerror", onPageError);
      }

      // 只在「失败了」时写：通过的用例不需要这份噪声。
      if (testInfo.status !== testInfo.expectedStatus) {
        const body =
          lines.join("\n") || "(该用例没有 console / pageerror 输出)";
        // 先落成文件再 attach：`body` 式 attach 只进 HTML report，`test-results/`
        // 下没有可 grep 的文本（实测过），CI artifact 里就不便直接看。
        const file = testInfo.outputPath("console-and-pageerror.txt");
        await mkdir(dirname(file), { recursive: true });
        await writeFile(file, body, "utf8");
        await testInfo.attach("console-and-pageerror", {
          path: file,
          contentType: "text/plain",
        });
      }
    },
    { auto: true },
  ],
});

export { expect };
