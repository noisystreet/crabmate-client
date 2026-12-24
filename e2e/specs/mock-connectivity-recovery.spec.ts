/**
 * issue #23：网络 / 前台恢复后**只补失败项**。
 *
 * 覆盖三条验收：
 * 1. `/status` 首次失败 → 底栏出现重试入口（手动路径仍在，是这里的基线）
 * 2. `online` → 自动重试成功 → 重试入口消失
 * 3. 连续多个恢复事件 → 冷却只放行一次（不并发发起重复请求）
 *
 * 用 `page.route` 控制「先失败后放行」，**不构造** `/status` 的响应体 —— 那形状随契约变，
 * mock 一份就多一处漂移。放行时 `route.continue()` 打真实 serve（E2E 环境本就要求它）。
 */

import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import { seedSession, waitForDomQuiet } from "../fixtures/helpers";
import { TESTID } from "../fixtures/testids";

/** 底栏 `/status` 失败时的重试按钮（`status_bar::StatusFetchErrorPanel`）。 */
const RETRY = `[data-testid="${TESTID.statusFetchRetry}"]`;

type StatusGate = {
  /** 累计被拦截的 `/status` 请求数。 */
  calls: number;
  /** `true` 时一律 503，`false` 时放行到真实 serve。 */
  failing: boolean;
};

/** 装一个可切换的 `/status` 拦截器（须在 `seedSession` 之前调用，首屏请求才能被拦）。 */
async function installStatusGate(page: Page): Promise<StatusGate> {
  const gate: StatusGate = { calls: 0, failing: true };
  // 正则而非 `**/status`：真实请求带查询串（`/status?view=shell`），glob 匹配不到，
  // 拦截会静默失效、首屏拿到的是一份成功响应（重试入口因此永远不出现）。
  await page.route(/\/status(\?.*)?$/, async (route) => {
    gate.calls += 1;
    if (gate.failing) {
      await route.fulfill({
        status: 503,
        contentType: "application/json",
        body: "{}",
      });
      return;
    }
    await route.continue();
  });
  return gate;
}

/** 模拟浏览器/WebView 报「网络恢复」。 */
async function fireOnline(page: Page) {
  await page.evaluate(() => {
    window.dispatchEvent(new Event("online"));
  });
}

/** 一次派发 `times` 个 `online`（同步一轮）：模拟 Android 切网时 online / visible 抖动。 */
async function fireOnlineBurst(page: Page, times: number) {
  await page.evaluate((n) => {
    for (let i = 0; i < n; i += 1) {
      window.dispatchEvent(new Event("online"));
    }
  }, times);
}

test("online 恢复后自动重试 /status 并收起错误面板", async ({ page }) => {
  const gate = await installStatusGate(page);
  await seedSession(page, "s_e2e_conn_recover");

  // 首屏失败：重试入口可见（这条也保证手动路径没被削弱）。
  await expect(page.locator(RETRY)).toBeVisible();
  const before = gate.calls;

  gate.failing = false;
  await fireOnline(page);

  // 自动重试成功：错误面板收起。
  await expect(page.locator(RETRY)).toBeHidden();
  expect(gate.calls).toBeGreaterThan(before);
});

test("多个恢复事件不会并发发起重复请求", async ({ page }) => {
  // 一直失败：这样每次事件都还有「可补」的目标，冷却才是唯一的约束。
  const gate = await installStatusGate(page);
  await seedSession(page, "s_e2e_conn_dedupe");
  await expect(page.locator(RETRY)).toBeVisible();

  const before = gate.calls;
  // 冷却窗（1.5s）内**恰好**一次：`<= 1` 会让「一次都没发」也通过，
  // 那正是「恢复根本没生效」的形态。
  // 等两个信号，不再 `waitForTimeout(600)` 猜窗口：
  //   1. 那一次恢复真打到了 route（`expect.poll`）；
  //   2. 它的响应落地、状态栏把它收成失败态（`waitForResponse` + DOM 静默）。
  // 走到 2 时，同一次派发里若还有第二个请求，早该已经打到 route。
  const recovered = page.waitForResponse((r) =>
    /\/status(\?.*)?$/.test(r.url()),
  );
  // 一次派发 5 个事件，模拟 Android 切网时 online / visible 抖动。
  await fireOnlineBurst(page, 5);
  await expect
    .poll(() => gate.calls - before, {
      message: "5 个抖动事件应恰好放行一次恢复",
    })
    .toBe(1);
  await recovered;
  await waitForDomQuiet(page, `[data-testid="${TESTID.statusBar}"]`);
  expect(gate.calls - before, "5 个抖动事件只该放行一次恢复").toBe(1);
});

test("冷却窗内后续事件不再放行恢复（#815）", async ({ page }) => {
  // 冷却闸读 `Date.now()`。把日期**冻住** ⇒ 1.5s 冷却窗永不过期，断言才是确定的
  // （`setFixedTime` 只假 Date，定时器照常跑，页面渲染不受影响）。
  await page.clock.setFixedTime(new Date("2026-12-20T00:00:00Z"));

  const gate = await installStatusGate(page);
  await seedSession(page, "s_e2e_conn_cooldown");
  await expect(page.locator(RETRY)).toBeVisible();

  const before = gate.calls;
  const recovered = page.waitForResponse((r) =>
    /\/status(\?.*)?$/.test(r.url()),
  );
  // 抖动一批 → 恰好放行一次恢复。注意这一步会把 `/status` 置成 `Fetching` ——
  // 旧代码正是在这里把退避额度 `healed()` 清零的（#815）。
  await fireOnlineBurst(page, 5);
  await expect
    .poll(() => gate.calls - before, {
      message: "5 个抖动事件应恰好放行一次恢复",
    })
    .toBe(1);
  await recovered;
  await waitForDomQuiet(page, `[data-testid="${TESTID.statusBar}"]`);

  // 再单独来一个事件：时间冻着 ⇒ 仍在冷却窗内 ⇒ 不该再放行。
  await fireOnline(page);
  // 「不该放行」是负向断言，所以拿**手动重试**当探针：它不受冷却闸管，成功即收起错误
  // 面板（可等的信号）。走到那一刻，上面那个事件若真发过请求也早已落地。
  gate.failing = false;
  await page.locator(RETRY).click();
  await expect(page.locator(RETRY)).toBeHidden();
  expect(
    gate.calls - before,
    "冷却窗内多派的事件不得再放行（1 次自动 + 1 次手动）",
  ).toBe(2);
});

test("手动重试入口仍然有效", async ({ page }) => {
  const gate = await installStatusGate(page);
  await seedSession(page, "s_e2e_conn_manual");
  await expect(page.locator(RETRY)).toBeVisible();

  gate.failing = false;
  const before = gate.calls;
  await page.locator(RETRY).click();

  await expect(page.locator(RETRY)).toBeHidden();
  expect(gate.calls).toBeGreaterThan(before);
});
