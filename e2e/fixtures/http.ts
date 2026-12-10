/**
 * 改写真实接口响应里的个别字段，其余原样回给页面。
 *
 * 为什么不是「手写一份 mock 响应体」：`/status` / `/user-data/prefs` 这类 DTO 字段很多，
 * 手写快照会随产品演进漂移（今天补一个字段就悄悄失效）；这里用 `route.fetch()` 取真响应，
 * 只改被测字段，漂移面最小。
 */
import { Page } from "@playwright/test";

/**
 * `page.route` 的匹配器。**只接受 `RegExp` 或 pathname 判定函数**，不接受 glob 字符串：
 * `**\/status*` 会把 `/status-<hash>.css` 这类构建产物一起拦下，报错却是
 * 「Unexpected token '/' ... is not valid JSON」（Issue #678 实测踩过一次）。
 */
export type UrlMatch = RegExp | ((url: URL) => boolean);

/**
 * 拦截匹配的 JSON 响应，用 `patch` 改写后回给页面。
 *
 * 两条硬约束（都来自 Issue #678 的实测）：
 * - **必须在首次导航前注册**（`seedSession` 内部就 `page.goto`）：首屏水合会立刻拉
 *   `/status` / `/user-data/prefs`，晚一步就拦不到。
 * - 匹配器要精确（见 [`UrlMatch`]）。
 */
/**
 * `stubJson` 的可选约束。
 *
 * `method` 限定只改写哪个 HTTP 方法：`page.route` 的匹配器只看 URL，而**同一条路径上
 * GET（hydrate 读）与 PUT（前端回写）都会进这个 handler**。只想钉住读响应的用例若连
 * PUT 一起拦，收尾时页面仍在写的那条 PUT 会让 handler 里的 `route.fetch()` 撞上
 * 「测试已结束」——那是本文件第 2 条约束的反面：拦得太多同样是错。
 */
export type StubJsonOptions = {
  /** 只改写该 HTTP 方法；省略则改写全部方法（旧行为）。 */
  method?: string;
};

/**
 * 判断「测试 / 页面已结束」类错误：属于收尾噪音，不是断言失败。
 */
function isTestEndedError(err: unknown): boolean {
  const msg = err instanceof Error ? err.message : String(err);
  return (
    msg.includes("Test ended") ||
    msg.includes("has been closed") ||
    msg.includes("Target page, context or browser has been closed")
  );
}

export async function stubJson<T extends Record<string, unknown>>(
  page: Page,
  match: UrlMatch,
  patch: (body: T) => T,
  options: StubJsonOptions = {},
): Promise<void> {
  await page.route(match, async (route) => {
    if (options.method && route.request().method() !== options.method) {
      await route.fallback();
      return;
    }
    try {
      const response = await route.fetch();
      const body = (await response.json()) as T;
      await route.fulfill({ response, json: patch(body) });
    } catch (err) {
      // 页面在测试收尾时仍可能发出请求，于是 `route.fetch()` 抛
      // `route.fetch: Test ended.`。它冒出去会变成 Playwright 的
      // 「1 error was not a part of any test」→ 整个 job exit 1，而报错指向的是
      // 一条根本没断言过的请求（2026-12-09 的 E2E run 48331126283 即此类）。
      // 页面既然已经关了，把这条路由收掉即可。
      if (!isTestEndedError(err)) throw err;
      await route.abort().catch(() => {});
    }
  });
}
