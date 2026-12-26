/**
 * 移动端壳层回归：Pixel 7 设备档位（isMobile / hasTouch）下的导航抽屉、主列全宽与 data-narrow-viewport 标记。
 *
 * 运行：cd e2e && no_proxy=127.0.0.1,localhost npx playwright test specs/mock-mobile-shell.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import { devices, type Page } from "@playwright/test";
import { TESTID } from "../fixtures/testids";

// 设备档位（而非只改 viewport 宽度）：`devices["Pixel 7"]` 一起来的是
// isMobile / hasTouch / deviceScaleFactor / UA —— 真机上的触屏与移动视口语义才在。
// **必须在文件顶层**：device 档位带 `defaultBrowserType`，Playwright 不允许在
// `test.use(...)` 的 describe 组里设它（会报「forces a new worker」）。
test.use({ ...devices["Pixel 7"] });

/** 左缘右划打开会话抽屉（顶栏汉堡已移除）。 */
async function openNavDrawerBySwipe(page: Page) {
  const vp = page.viewportSize()!;
  const y = Math.floor(vp.height / 2);
  await page.mouse.move(8, y);
  await page.mouse.down();
  await page.mouse.move(100, y, { steps: 8 });
  await page.mouse.up();
  await expect(page.locator(".nav-rail")).toHaveClass(/nav-rail-mobile-open/, {
    timeout: 5_000,
  });
}

test.describe("移动端壳层", () => {
  test("narrow viewport sets data-narrow-viewport and edge swipe opens nav drawer", async ({
    page,
    seed,
  }) => {
    const sid = `s_e2e_mobile_shell_${Date.now()}`;
    await seed(sid);

    await expect
      .poll(async () =>
        page.evaluate(() =>
          document.documentElement.hasAttribute("data-narrow-viewport"),
        ),
      )
      .toBe(true);

    // 设备档位钉住**不是只改了宽度**：触屏点 / 粗指针 / 移动 UA 都来自
    // `devices["Pixel 7"]`（有人把它换回 `test.use({ viewport })` 的话这三条会红）。
    expect(
      await page.evaluate(() => navigator.maxTouchPoints),
      "hasTouch：真机有触屏",
    ).toBeGreaterThan(0);
    expect(
      await page.evaluate(() => window.matchMedia("(pointer: coarse)").matches),
      "hasTouch 的指针档位是 coarse",
    ).toBe(true);
    // 移动 UA 那一半也是档位给的（Pixel 7 的描述符写的是 Android UA）。
    expect(
      await page.evaluate(() => /Android/.test(navigator.userAgent)),
      "设备档位给的 Android UA",
    ).toBe(true);

    const navRail = page.locator(".nav-rail");
    await expect(navRail).not.toHaveClass(/nav-rail-mobile-open/);
    await expect(page.locator(".shell-topbar-nav")).toHaveCount(0);

    await openNavDrawerBySwipe(page);

    const backdrop = page.getByTestId(TESTID.navRailBackdrop);
    await expect(backdrop).toBeVisible();
    await backdrop.click();
    await expect(navRail).not.toHaveClass(/nav-rail-mobile-open/);
  });

  test("chat column uses full width when side panel hidden on mobile", async ({
    page,
    seed,
  }) => {
    const sid = `s_e2e_mobile_chat_width_${Date.now()}`;
    await seed(sid);

    const chatWidth = await page.evaluate(() => {
      const chat = document.querySelector<HTMLElement>(".chat-column");
      const main = document.querySelector<HTMLElement>(".main-row");
      if (!chat || !main) return 0;
      return (
        chat.getBoundingClientRect().width / main.getBoundingClientRect().width
      );
    });

    expect(chatWidth).toBeGreaterThan(0.92);
  });

  test("nav toggle search opens filter panel from drawer", async ({
    page,
    seed,
  }) => {
    const sid = `s_e2e_mobile_search_btn_${Date.now()}`;
    await seed(sid);

    await openNavDrawerBySwipe(page);

    const filter = page.locator("#nav-session-filter");
    await expect(filter).toBeHidden();

    await page.getByTestId(TESTID.navToggleSearch).click();
    await expect(filter).toBeVisible();
    await expect(page.getByTestId(TESTID.navToggleSearch)).toHaveAttribute(
      "aria-expanded",
      "true",
    );

    // DOM 守卫（issue #847）：开关在「会话」列表头那一行（吸顶的 `.nav-rail-scroll-head`），
    // 不再挂在品牌行 —— 它开出来的面板作用的就是下面那份列表。
    await expect(
      page
        .locator(".nav-rail-scroll-head-row")
        .getByTestId(TESTID.navToggleSearch),
    ).toBeVisible();
    await expect(
      page
        .locator(".nav-rail-brand-actions")
        .getByTestId(TESTID.navToggleSearch),
    ).toHaveCount(0);

    await page.getByTestId(TESTID.navToggleSearch).click();
    await expect(filter).toBeHidden();
  });

  test("side panel opens as right drawer with backdrop", async ({
    page,
    seed,
  }) => {
    const sid = `s_e2e_mobile_side_drawer_${Date.now()}`;
    await seed(sid);

    await expect(page.getByTestId(TESTID.sideColumnBackdrop)).toBeHidden();
    await expect(page.locator(".side-column")).toHaveClass(
      /side-column-rail-only/,
    );

    // 窄屏主屏无浮动工具栏；自右缘左划打开右侧抽屉
    const vp = page.viewportSize()!;
    const y = Math.floor(vp.height / 2);
    const startX = vp.width - 8;
    await page.mouse.move(startX, y);
    await page.mouse.down();
    await page.mouse.move(startX - 90, y, { steps: 8 });
    await page.mouse.up();

    const side = page.locator(".side-column");
    await expect(side).not.toHaveClass(/side-column-rail-only/);
    await expect(page.getByTestId(TESTID.sideColumnBackdrop)).toBeVisible();
    await expect(page.getByTestId(TESTID.sidePanel)).toBeVisible();
    await expect(page.getByTestId(TESTID.sideShellToolbar)).toBeVisible();
    await expect(page.getByTestId(TESTID.settingsOpen)).toBeVisible();
    await expect(page.getByTestId(TESTID.sideViewTrigger)).toBeVisible();

    const box = await side.boundingBox();
    expect(box).toBeTruthy();
    if (box) {
      // 宽度按**运行时**的视口算（设备档位换掉后不该再硬编码 390）。
      expect(box.width).toBeLessThan(vp.width * 0.95);
      expect(box.x + box.width).toBeGreaterThan(vp.width - 8);
    }

    await page.getByTestId(TESTID.sideColumnBackdrop).click();
    await expect(page.locator(".side-column")).toHaveClass(
      /side-column-rail-only/,
    );
    await expect(page.getByTestId(TESTID.sideColumnBackdrop)).toBeHidden();
  });

  test("main chat hides floating shell toolbar on mobile", async ({
    page,
    seed,
  }) => {
    const sid = `s_e2e_mobile_no_float_tb_${Date.now()}`;
    await seed(sid);

    await expect(page.locator(".shell-main-toolbar--rail-float")).toHaveCount(
      0,
    );
    await expect(page.getByTestId(TESTID.sideShellToolbar)).toHaveCount(0);
    await expect(page.getByTestId(TESTID.settingsOpen)).toHaveCount(0);
  });

  test("session context menu delete opens in-app shell confirm", async ({
    page,
    seed,
  }) => {
    const sid = `s_e2e_mobile_del_confirm_${Date.now()}`;
    await seed(sid);

    await openNavDrawerBySwipe(page);

    const row = page.getByTestId(`nav-session-${sid}`);
    await expect(row).toBeVisible();
    await row.dispatchEvent("contextmenu", {
      bubbles: true,
      cancelable: true,
      clientX: 80,
      clientY: 200,
    });

    await expect(page.getByTestId(TESTID.sessionCtxDelete)).toBeVisible();
    await page.getByTestId(TESTID.sessionCtxDelete).click();

    const confirm = page.getByTestId(TESTID.shellConfirmDialog);
    await expect(confirm).toBeVisible();
    await page.getByTestId(TESTID.shellConfirmCancel).click();
    await expect(confirm).toBeHidden();
    await expect(row).toBeVisible();
  });
});
