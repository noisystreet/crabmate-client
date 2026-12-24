/**
 * 变更集弹窗的文件列表（#320 / Wave 2.1）—— **DOM 层**守卫。
 *
 * `coding_agent_client.md` §7 记着一笔欠账：文件列表的三档分区 / 「已删除不给链接」只有
 * host 单测，DOM 层没有 Playwright 守卫。这条补上宽屏那一半。
 *
 * 口径（`app/changelist/files.rs`）：
 * - 宽屏且非「已删除」→ 路径是 `<button>`，点了**先关弹窗再进 IDE**（弹层 `z-index: 60`，
 *   不关就等于「点了没反应」）；
 * - 「已删除」永不给链接（文件已不在磁盘上）；
 * - 窄屏 / Android 远端 → 全部纯文本（仍由 `files.rs` 的 host 单测钉住）。
 *
 * 列表来自 `GET /workspace/changelog` 的 Markdown（`domain/changelist.rs` 的过渡期解析），
 * 所以这里用 `page.route` 按服务端 `format_inner` 的实测形状喂正文。
 *
 * 运行：
 *   cd e2e && no_proxy=127.0.0.1,localhost npx playwright test specs/mock-changelist-files.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import { seedSession } from "../fixtures/helpers";
import { TESTID } from "../fixtures/testids";

/** 与 `domain/changelist.rs` 单测里的 `sample_body(true)` 同形。 */
const CHANGELOG_MARKDOWN = [
  "[会话工作区变更集] 下列路径为本会话内工具写入所触碰的工作区相对路径。",
  "",
  "### 已触碰路径（按首次写入顺序）",
  "- src/a.rs",
  "- src/b.rs",
  "- docs/gone.md",
  "",
  "### 相对「会话内首次触碰」基线的 unified diff 摘要",
  "（大文件或路径过多时可能截断；完整内容请以 `read_file` 为准。）",
  "",
  "#### `src/a.rs`",
  "```diff",
  "--- a/src/a.rs",
  "+++ b/src/a.rs",
  "@@ -1 +1 @@",
  "-fn a() {}",
  "+fn a() { let _ = 1; }",
  "```",
  "",
  "#### `src/b.rs` （新建）",
  "```diff",
  "--- a/src/b.rs",
  "+++ b/src/b.rs",
  "@@ -0,0 +1 @@",
  "+fn b() {}",
  "```",
  "",
  "#### `docs/gone.md` （已删除）",
  "```diff",
  "--- a/docs/gone.md",
  "+++ b/docs/gone.md",
  "@@ -1 +0,0 @@",
  "-old",
  "```",
].join("\n");

async function stubChangelog(page: Page) {
  await page.route(/\/workspace\/changelog/, (route) =>
    route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ revision: 7, markdown: CHANGELOG_MARKDOWN }),
    }),
  );
}

/** IDE 打开文件时读内容（`GET /workspace/file?path=…`）—— 让那个 tab 有东西可显示。 */
async function stubWorkspaceFile(page: Page) {
  await page.route(/\/workspace\/file\?/, (route) =>
    route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ content: "fn a() { let _ = 1; }\n", error: null }),
    }),
  );
}

test("宽屏：分区渲染 + 点路径关弹窗进 IDE；已删除不给链接", async ({
  page,
}) => {
  await stubChangelog(page);
  await stubWorkspaceFile(page);
  const sid = `s_e2e_changelist_files_${Date.now()}`;
  await seedSession(page, sid, { sidePanelView: "workspace" });

  // 右列工作区卡片里的「变更预览」按钮
  const openBtn = page.locator(".workspace-changelog-btn");
  await expect(openBtn).toBeVisible({ timeout: 15_000 });
  await openBtn.click();

  await expect(page.locator(".changelist-modal")).toBeVisible({
    timeout: 15_000,
  });
  await expect(page.getByTestId(TESTID.changelistFiles)).toBeVisible();

  // 三档分区都在，且正文顺序（改 → 增 → 删）与分区顺序（增 → 改 → 删）无关。
  await expect(page.getByTestId(TESTID.changelistFilesAdded)).toContainText(
    "src/b.rs",
  );
  await expect(page.getByTestId(TESTID.changelistFilesModified)).toContainText(
    "src/a.rs",
  );
  await expect(page.getByTestId(TESTID.changelistFilesDeleted)).toContainText(
    "docs/gone.md",
  );

  // 「已删除」永远是纯文本：那一组里没有任何按钮。
  await expect(
    page.getByTestId(TESTID.changelistFilesDeleted).locator("button"),
  ).toHaveCount(0);

  // 可点的（修改）是按钮：点它 → 弹窗先关，IDE 打开那个文件。
  const link = page
    .getByTestId(TESTID.changelistFilesModified)
    .getByRole("button", { name: /src\/a\.rs/ });
  await expect(link).toBeVisible();
  await link.click();

  await expect(page.locator(".changelist-modal")).toBeHidden();
  const tab = page.locator(`[data-testid="${TESTID.ideTab0}"]`);
  await expect(tab).toBeVisible({ timeout: 15_000 });
  await expect(tab).toContainText("a.rs");
});
