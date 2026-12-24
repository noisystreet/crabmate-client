/**
 * 设置页（打开 / 关闭 / section 导航 / MCP JSON 导入与保存）回归。
 *
 * 由 `desktop-tauri/src-tauri/tests/victauri_settings.rs`（3 个）与
 * `victauri_settings2.rs` 的 `import_mcp_json_adds_server_rows`（1 个）迁入（#152 Wave 2）。
 *
 * 注：`victauri_settings2` 另外两个用例已拆解（#548 Wave 5），都不在本文件：
 * `model_and_api_key_save` 的**页面行为**（新增预设 → 列表出现 → 服务端不含明文密钥）
 * 迁到 `mock-settings-model-registry.spec.ts`，而它的「密钥进设备钥匙串」那半由
 * `crates/crabmate-connect` 的 keyring 单测覆盖（浏览器没有钥匙串）；
 * `web_api_bearer_not_in_local_storage` 按设计**降级**不改写 —— 浏览器路径本就允许
 * 弱存储并弹显式警告，键名单一来源由 `scripts/check-storage-scope.sh` 守住。
 */

import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import {
  apiUrl,
  resolveWebApiBearerToken,
  seedSession,
} from "../fixtures/helpers";
import { TESTID } from "../fixtures/testids";

/** 设置页可见 = 同时带 `settings-page-visible` 类（与迁移前的判定一致）。 */
const SETTINGS_VISIBLE = `[data-testid="${TESTID.settingsPage}"].settings-page-visible`;

async function openSettings(page: Page, section?: string) {
  await page.getByTestId(TESTID.settingsOpen).click();
  await expect(page.locator(SETTINGS_VISIBLE)).toBeVisible();
  if (section) {
    await page.getByTestId(`settings-nav-${section}`).click();
  }
}

async function closeSettings(page: Page) {
  await page.getByTestId(TESTID.settingsBack).click();
  await expect(page.locator(SETTINGS_VISIBLE)).toHaveCount(0);
}

async function hashOf(page: Page) {
  return page.evaluate(() => window.location.hash || "");
}

test("MCP 导航写入 URL hash 并高亮导航项", async ({ page }) => {
  await seedSession(page, "s_e2e_settings_nav");
  await openSettings(page, "mcp");

  expect(await hashOf(page)).toContain("settings/mcp");
  await expect(page.getByTestId(TESTID.settingsMcpBlock)).toBeVisible();
  await expect(page.getByTestId(TESTID.settingsNavMcp)).toHaveClass(/active/);
});

test("设置页可以从主界面打开并关闭", async ({ page }) => {
  await seedSession(page, "s_e2e_settings_open");

  await openSettings(page);
  await expect(page.getByTestId(TESTID.settingsPage)).toBeVisible();

  await closeSettings(page);
});

test("设置页 section 导航切换 hash", async ({ page }) => {
  await seedSession(page, "s_e2e_settings_section");
  await openSettings(page);

  // 导航项里 `Shortcuts` 的 testid 为 None（`settings_page/layout.rs`），
  // 故只覆盖有 testid 的 section。
  for (const section of ["llm", "tools", "appearance"]) {
    await page.getByTestId(`settings-nav-${section}`).click();
    expect(
      await hashOf(page),
      `hash should contain settings/${section}`,
    ).toContain(`settings/${section}`);
  }

  await closeSettings(page);
});

test("导入 MCP JSON 后保存会 PUT mcp-servers", async ({ page }) => {
  await seedSession(page, "s_e2e_mcp_import");
  await openSettings(page, "mcp");

  const mcpConfig = {
    mcpServers: {
      "e2e-import": { command: "npx", args: ["-y", "echo", "mcp-e2e"] },
    },
  };
  await page
    .getByTestId(TESTID.settingsMcpImportJson)
    .fill(JSON.stringify(mcpConfig));

  // 「应用导入」绕过「保存全部」直接写服务端 MCP 配置（页面没有撤销入口），故先弹
  // 项目内确认框（`shell-confirm-*`，见 `mcp_json_import.rs` 的 `confirm_in_page`）。
  const confirm = page.getByTestId(TESTID.shellConfirmDialog);
  await page.getByTestId(TESTID.settingsMcpImportApply).click();
  await expect(confirm).toBeVisible();

  // 取消：什么都不写，也不出「已导入」反馈；粘贴的 JSON 留在输入框里。
  await page.getByTestId(TESTID.shellConfirmCancel).click();
  await expect(confirm).toBeHidden();
  await expect(page.getByText("已导入")).toBeHidden();

  await page.getByTestId(TESTID.settingsMcpImportApply).click();
  await expect(confirm).toBeVisible();
  await page.getByTestId(TESTID.shellConfirmOk).click();
  await expect(confirm).toBeHidden();
  await expect(page.getByText("已导入")).toBeVisible();

  // 保存请求：记录是否真的发了 PUT（用 204 挡掉写库）
  let saved = false;
  await page.route("**/user-data/mcp-servers", (route) => {
    if (route.request().method() !== "PUT") return route.continue();
    saved = true;
    return route.fulfill({ status: 204, body: "" });
  });

  await page.getByTestId(TESTID.settingsMcpSave).click();

  // 保存成功后的反馈文案不是稳定契约（且本地化），断言「确实发出了 PUT」更贴近行为
  await expect.poll(() => saved, { timeout: 15_000 }).toBe(true);
});

test("「显示逐轮注入」开关经真 PUT 落盘，刷新后仍为开", async ({ page }) => {
  // Issue #680：该字段原先只存在于 Client 侧 DTO，serve 的 `UserPrefs` 没有它
  //（crates.io 0.9.1 及更早），于是 PUT 被 serde 静默丢弃、GET 也不回显 ——
  // 刷新即回默认 false，且没有任何报错。0.10.0 起 serve 有该字段，这里走真路径：
  // 点开关 → PUT → 服务端 GET 回显 → 刷新后 UI 仍为开。
  const token = resolveWebApiBearerToken();
  const authHeaders: Record<string, string> = token
    ? { Authorization: `Bearer ${token}` }
    : {};

  await seedSession(page, "s_e2e_show_turn_context_persist");
  await openSettings(page, "appearance");

  const toggle = page.getByTestId(TESTID.settingsShowTurnContextInject);
  // 开关的选中态用 **class** 断言，不要用 `aria-checked`：`SettingsToggleSwitch` 是用
  // `prop:aria-checked` 写的，Leptos 对 `prop:` 走 DOM property，ARIA attribute 不会出现在
  // HTML 里（`toHaveAttribute` 只会拿到 `null`）。
  await expect(toggle).not.toHaveClass(/settings-model-toggle-on/);

  const putPrefs = page.waitForRequest(
    (req) => req.method() === "PUT" && req.url().includes("/user-data/prefs"),
    { timeout: 10_000 },
  );
  await toggle.click();
  await expect(toggle).toHaveClass(/settings-model-toggle-on/);
  const sent = await putPrefs;
  expect(
    sent.postData() ?? "",
    "PUT 必须带上该键：缺了它就等于 serve 仍收到默认 false",
  ).toContain('"show_turn_context_inject":true');

  // 服务端真落盘（不是只改了页面内存里的 signal）。用 poll 而不是「PUT 发出后立刻 GET」：
  // `waitForRequest` 只保证请求已发出，前端 prefs 写入可能有防抖 / 在途，直接 GET 会读到旧值。
  await expect
    .poll(
      async () => {
        const res = await page.request.get(apiUrl("/user-data/prefs"), {
          headers: authHeaders,
        });
        expect(res.ok(), `prefs GET ${res.status()}`).toBe(true);
        const body = (await res.json()) as {
          show_turn_context_inject?: boolean;
        };
        return body.show_turn_context_inject ?? false;
      },
      { timeout: 10_000 },
    )
    .toBe(true);

  // 刷新后 hydrate 到的仍是开 —— 这条是 Issue #680 的验收本体。
  // reload 会保留 `#/settings/appearance`，`hash_routing` 的首屏 effect 自己就会把设置页打开；
  // 所以这里**不要**再点 `settings-open`（那是侧栏工具栏按钮，设置页全屏时点不到）。
  await page.reload({ waitUntil: "domcontentloaded" });
  await expect(page.locator(SETTINGS_VISIBLE)).toBeVisible({
    timeout: 15_000,
  });
  await expect(
    page.getByTestId(TESTID.settingsShowTurnContextInject),
  ).toHaveClass(/settings-model-toggle-on/);
});
