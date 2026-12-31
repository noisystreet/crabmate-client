/**
 * 一实例一工作区（#890）：`POST /workspace` 遇 409 自动「复位 → 再设」，以及「恢复默认工作区根」。
 *
 * 单测已经钉住分类（`parse_workspace_set_classified`：409 + 顶层 `code` → `AlreadySet`），
 * 本文件只守**接进 DOM 的那一层** —— 也就是单测证明不了的两件事：
 *   1. 用户敲 `/workspace <新路径>` 时，客户端真的按「设 → 复位（空 path）→ 再设」发三次请求
 *      （`post_workspace_set_rebind` 的三步只在浏览器里跑）；
 *   2. 文件菜单里确实有一个「恢复默认工作区根」入口，点它发空路径，并把顶栏标题换成默认根。
 *
 * mock 只顶替 `/workspace`（GET 目录列表与 POST 设根同一个 URL，按 method 分流），判据照抄
 * 服务端（`../server/src/web/workspace/handlers.rs` 的 `set_workspace_from_raw_path`）：
 * 已绑定 + 提交**不同**路径 → 409 `WORKSPACE_ALREADY_SET`；空路径永远放行并复位。
 * 其余端点仍打真 serve（`scripts/e2e-playwright.sh` 起的那台）。
 */

import { test, expect } from "../fixtures/diagnostics";
import type { Page, Route } from "@playwright/test";

import { TESTID } from "../fixtures/testids";

const SID = "sess-workspace-rebind";

/** 服务端那一侧「已绑定」的路径（mock 状态）。 */
const BOUND = "/tmp/e2e-bound";
/** serve 默认根：复位（`bound === ""`）之后 `GET /workspace` 回的路径。 */
const DEFAULT_ROOT = "/tmp/e2e-default";
/** 用户要切去的目标路径。 */
const TARGET = "/tmp/e2e-target";

/**
 * 顶替 `/workspace`，并记录每次 POST 的**原始 body**。
 *
 * 记录原始串而不是解析后的对象：复位那一步的 body 是 `{}`（`WorkspaceSetBody.path` 带
 * `skip_serializing_if`，空路径干脆不出现），「发的就是空路径复位」这句话要能被断言住。
 */
async function stubWorkspace(page: Page): Promise<string[]> {
  const posts: string[] = [];
  let bound = BOUND;
  await page.route(/\/workspace(\?.*)?$/, async (route: Route) => {
    const req = route.request();
    const reply = (status: number, body: unknown) =>
      route.fulfill({
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
      });
    if (req.method() !== "POST") {
      // 复位之后服务端回的是默认根，不是空串。
      return reply(200, {
        path: bound === "" ? DEFAULT_ROOT : bound,
        entries: [],
        error: null,
      });
    }
    const raw = req.postData() ?? "";
    posts.push(raw);
    const parsed = JSON.parse(raw || "{}") as { path?: string };
    const path = (parsed.path ?? "").trim();
    if (path === "") {
      bound = "";
      return reply(200, { ok: true, path: "" });
    }
    if (bound !== "" && bound !== path) {
      return reply(409, {
        ok: false,
        code: "WORKSPACE_ALREADY_SET",
        error: `该实例已绑定工作区 ${bound}；换工作区请先复位（POST /workspace 空路径）或另起实例`,
      });
    }
    bound = path;
    return reply(200, { ok: true, path });
  });
  return posts;
}

test.describe("一实例一工作区", () => {
  test("`/workspace <新路径>`：409 后自动「复位 → 再设」，共三次 POST", async ({
    page,
    seed,
    chat,
  }) => {
    const posts = await stubWorkspace(page);
    await seed(SID);
    await chat.openSession(SID);

    await expect(async () => {
      await chat.composer.fill(`/workspace ${TARGET}`);
      // 斜杠补全菜单开着时 Enter 是「接受候选」，先收掉；首屏 `initialized` 之前的发送会被
      // 忽略，所以这一段包在 `toPass` 里重试，而不是靠 sleep 猜时间（同 mock-help-panel）。
      await page.keyboard.press("Escape");
      await page.keyboard.press("Enter");
      await expect.poll(() => posts.length).toBeGreaterThan(0);
    }).toPass({ timeout: 15_000 });

    await expect(page.getByTestId(TESTID.workspaceRootTitle)).toHaveText(
      TARGET,
      {
        timeout: 10_000,
      },
    );

    // 顺序即语义：先设（撞 409）→ 空路径复位 → 再设。取前三条，容忍 `toPass` 的重试。
    expect(posts.slice(0, 3)).toEqual([
      JSON.stringify({ path: TARGET }),
      "{}",
      JSON.stringify({ path: TARGET }),
    ]);
  });

  test("文件菜单「恢复默认工作区根」发空路径，顶栏标题换成默认根", async ({
    page,
    seed,
  }) => {
    const posts = await stubWorkspace(page);
    await seed(SID);

    await page.getByTestId(TESTID.chatMenuFile).click();
    await page.getByTestId(TESTID.shellMenuResetWorkspace).click();

    // 复位只发一次（不是两步）：目标本来就是「回到未绑定」。
    await expect(page.getByTestId(TESTID.workspaceRootTitle)).toHaveText(
      DEFAULT_ROOT,
      {
        timeout: 15_000,
      },
    );
    expect(posts).toEqual(["{}"]);
  });
});
