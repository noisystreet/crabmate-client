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
export async function stubJson<T extends Record<string, unknown>>(
  page: Page,
  match: UrlMatch,
  patch: (body: T) => T,
): Promise<void> {
  await page.route(match, async (route) => {
    const response = await route.fetch();
    const body = (await response.json()) as T;
    await route.fulfill({ response, json: patch(body) });
  });
}
