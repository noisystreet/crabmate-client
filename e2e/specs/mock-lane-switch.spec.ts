/**
 * 单窗口多 lane：切 lane 要换**数据**，不只是换显示（#569）。
 *
 * 报告的缺陷是：连两台不同 serve，点另一条 lane 主区内容不变。根因有两层，本文件各守一条：
 *
 *   1. **数据面**（已修）：请求基址只有 `ACTIVE` 一个出口，后台那条的请求打到了前台那条的
 *      serve 上。现在每条 lane 的会话桶按它自己的 `ScopeHolder` 读 —— 用例断言「第二条
 *      lane 的请求命中了它自己那个 origin」。
 *   2. **整屏交互**（已修）：`connection_report` 第一帧读 `connections_registered()` 时，那份
 *      「全局」signal 被建在 memo 的 computation 作用域里 —— run 完即被 dispose，此后每次读都
 *      wasm panic；wasm32 上 panic 是 trap（`unreachable`），`js-sys` 任务的 `RefCell` 借用
 *      永久不还，`spawn_local` 那条链一起死，表现就是「页面还画着，切 lane / 点会话都没反应」。
 *      现在这三个应用级单例在 `bootstrap_app_shell` 里建在 `App` 的 owner 上。
 *      用例断言「点 #2 前台切过去且主区换成 B 台的内容」——修之前必红。
 *
 *      同一族还有一条**只在这条浏览器里测不出来**的：`mount_to` 的 owner 会注册为「当前 owner」
 *      的子节点，而「新建 lane」是从某个 DOM 分支的点击回调里调用的 —— 那个分支一 cleanup，
 *      新 lane 的信号与接线 `Effect` 全部连带 dispose。修法是在 `App` 的 owner 下挂载。
 *      它需要真 WebKitGTK + 真壳才复现（Chromium 里点了就建好，不会露）。
 *
 * 浏览器里没有 Tauri 壳，所以这里装一个**最小假壳**：只实现 `ctl_list_instances`（两个可连
 * 实例）与 `list_connections`（本窗口那一行）。与 `mock-storage-scope.spec.ts` 同一范式 ——
 * 初始化脚本先于前端模块执行，等价于壳的 `initialization_script`。第二台 serve 用
 * `page.route` 顶替（`lane-b.test` 不需要能解析，路由在请求发出前就拦下了）。
 */
import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";

import {
  apiBase,
  homeUrlWithOptionalWebBearer,
  installDelayedMockSse,
} from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  frame,
  json,
  textMessageContent,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

/** 第二台 serve 的「地址」：不可解析，只用于让请求落到本 spec 的 route 上。 */
const LANE_B_ORIGIN = "https://lane-b.test";

/** 第二台那边唯一的会话 id。 */
const LANE_B_SESSION = "sess-lane-b";

/**
 * 装最小假壳：左栏连接区要 `list_connections`（非空才渲染整块），「可连实例」要
 * `ctl_list_instances`。其余命令一律 resolve `null`。
 */
async function installFakeShell(
  page: Page,
  extraInstances: unknown[] = [],
): Promise<void> {
  const origin = apiBase() || "http://127.0.0.1:8080";
  const instances = [
    { name: "lane-a", observed: "ready", base_url: origin, enabled: true },
    {
      name: "lane-b",
      observed: "ready",
      base_url: LANE_B_ORIGIN,
      enabled: true,
    },
    ...extraInstances,
  ];
  // 本窗口已登记的那一行：`lane-a` 因此从「可连实例」里被过滤掉，只剩 lane-b 可点。
  const connections = [
    {
      key: "lane-a",
      display_name: "lane-a",
      authority: new URL(origin).host,
      active: true,
      status: "Idle",
      unread: false,
      context: null,
      busy_secs: null,
    },
  ];
  await page.addInitScript(
    (payload: {
      instances: unknown[];
      connections: unknown[];
      connKey: string;
    }) => {
      const w = window as unknown as Record<string, unknown>;
      w["__TAURI_INTERNALS__"] = {
        invoke: (cmd: string) => {
          if (cmd === "ctl_list_instances") {
            return Promise.resolve(JSON.stringify(payload.instances));
          }
          if (cmd === "list_connections") {
            return Promise.resolve(JSON.stringify(payload.connections));
          }
          return Promise.resolve(null);
        },
      };
      w["__CM_CONN_KEY__"] = payload.connKey;
    },
    { instances, connections, connKey: "e2e-lane" },
  );
}

/** 第二台的响应：会话桶有实质内容，其余给空对象；命中的路径记进 `hits`。 */
async function routeLaneB(page: Page, hits: string[]): Promise<void> {
  await page.route(`${LANE_B_ORIGIN}/**`, async (route) => {
    const pathname = new URL(route.request().url()).pathname;
    hits.push(pathname);
    if (pathname.endsWith("/user-data/workspaces/current/sessions")) {
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          sessions: [
            {
              id: LANE_B_SESSION,
              title: "lane-b",
              draft: "",
              messages: [],
              updated_at: Date.now(),
              pinned: false,
              starred: false,
            },
          ],
          active_session_id: LANE_B_SESSION,
        }),
      });
      return;
    }
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: "{}",
    });
  });
}

/** 打开 UI → 点「连接」建出第二条 lane，返回前台 slot 与 lane 行 locator。 */
async function openSecondLane(page: Page, extraInstances: unknown[] = []) {
  await installFakeShell(page, extraInstances);
  await page.goto(homeUrlWithOptionalWebBearer("/"), {
    waitUntil: "domcontentloaded",
    timeout: 20000,
  });
  await page.waitForSelector(`[data-testid="${TESTID.chatComposerInput}"]`, {
    timeout: 15000,
  });

  const connect = page.getByTestId(TESTID.navRailCtlConnect).first();
  await expect(connect).toBeVisible({ timeout: 15000 });
  await connect.click();

  // 每条 lane 有自己一整棵子树（含侧栏），行要限定在前台那条里数。
  const activeSlot = page.locator(".lane-slot--active");
  const laneRows = activeSlot.getByTestId(TESTID.navRailLaneRow);
  await expect(laneRows).toHaveCount(2, { timeout: 15000 });
  return { activeSlot, laneRows };
}

test("第二条 lane 的会话桶按它自己的 serve 取（#569）", async ({ page }) => {
  const hits: string[] = [];
  await installFakeShell(page);
  await routeLaneB(page, hits);
  await page.goto(homeUrlWithOptionalWebBearer("/"), {
    waitUntil: "domcontentloaded",
    timeout: 20000,
  });
  await page.waitForSelector(`[data-testid="${TESTID.chatComposerInput}"]`, {
    timeout: 15000,
  });

  const connect = page.getByTestId(TESTID.navRailCtlConnect).first();
  await expect(connect).toBeVisible({ timeout: 15000 });
  await connect.click();

  // 修 #569 之前这条断言必红：请求走 `ACTIVE`，命中的是 A 台的样子。
  await expect
    .poll(() => hits.filter((p) => p.endsWith("/sessions")).length, {
      timeout: 15000,
    })
    .toBeGreaterThan(0);
});

// 切换本身已修（见文件头 §2），从 `test.fixme` 恢复。
test("点第二条 lane 会把前台切过去（#569）", async ({ page }) => {
  const hits: string[] = [];
  await routeLaneB(page, hits);
  const { activeSlot, laneRows } = await openSecondLane(page);

  await laneRows.nth(1).click();
  await expect(activeSlot).toHaveAttribute("data-lane", "1", {
    timeout: 15000,
  });
  await expect(
    activeSlot.getByTestId(`nav-session-${LANE_B_SESSION}`),
  ).toBeVisible({
    timeout: 15000,
  });

  // 切回 #1：lane-b 的会话不能跟过来（那正是「切了不换内容」的反例）。
  await activeSlot.getByTestId(TESTID.navRailLaneRow).nth(0).click();
  await expect(activeSlot).toHaveAttribute("data-lane", "0", {
    timeout: 15000,
  });
  await expect(
    activeSlot.getByTestId(`nav-session-${LANE_B_SESSION}`),
  ).toHaveCount(0);
});

test("lane 行右键 → 断开连接：那一行消失，状态栏留一句提示", async ({
  page,
}) => {
  await routeLaneB(page, []);
  const { activeSlot, laneRows } = await openSecondLane(page);

  // 右键第 2 条（lane-b）：菜单里只有一项「断开连接」。
  await laneRows.nth(1).click({ button: "right" });
  const disconnect = activeSlot.getByTestId(TESTID.ctxLaneDisconnect);
  await expect(disconnect).toBeVisible({ timeout: 15000 });
  await disconnect.click();

  // 那一行没了、前台仍是第 0 条（摘的不是当前，指针不动）。
  await expect(activeSlot.getByTestId(TESTID.navRailLaneRow)).toHaveCount(1, {
    timeout: 15000,
  });
  await expect(activeSlot).toHaveAttribute("data-lane", "0");
  // 状态栏那句一次性提示（窗口级 `notice`）。
  await expect(page.getByTestId(TESTID.statusBar)).toContainText("已断开", {
    timeout: 15000,
  });
});

test("只剩一条 lane 时右键断开：不断，只提示", async ({ page }) => {
  await routeLaneB(page, []);
  const { activeSlot, laneRows } = await openSecondLane(page);
  // 先断掉第 2 条 —— 只剩一条。
  await laneRows.nth(1).click({ button: "right" });
  await activeSlot.getByTestId(TESTID.ctxLaneDisconnect).click();
  await expect(activeSlot.getByTestId(TESTID.navRailLaneRow)).toHaveCount(1, {
    timeout: 15000,
  });

  // 再断最后一条：不许断（与 TUI `/lane detach` 同规则），要说明为什么。
  await activeSlot.getByTestId(TESTID.navRailLaneRow).nth(0).click({
    button: "right",
  });
  await activeSlot.getByTestId(TESTID.ctxLaneDisconnect).click();
  await expect(activeSlot.getByTestId(TESTID.navRailLaneRow)).toHaveCount(1, {
    timeout: 15000,
  });
  await expect(page.getByTestId(TESTID.statusBar)).toContainText("唯一的连接", {
    timeout: 15000,
  });
});

test("断开当前前台那一条：前台退回第 0 条（指针修位）", async ({ page }) => {
  await routeLaneB(page, []);
  const { activeSlot, laneRows } = await openSecondLane(page);
  // 先切到 lane-b，让「被断的那条」正好是前台。
  await laneRows.nth(1).click();
  await expect(activeSlot).toHaveAttribute("data-lane", "1", {
    timeout: 15000,
  });

  await activeSlot.getByTestId(TESTID.navRailLaneRow).nth(1).click({
    button: "right",
  });
  await activeSlot.getByTestId(TESTID.ctxLaneDisconnect).click();

  // 摘的是末尾那条当前 → 退回新的末尾（0），而不是越界 / 指到不存在的下一条。
  await expect(activeSlot.getByTestId(TESTID.navRailLaneRow)).toHaveCount(1, {
    timeout: 15000,
  });
  await expect(activeSlot).toHaveAttribute("data-lane", "0", {
    timeout: 15000,
  });
});

/**
 * 切到 lane-b 之后，prefs 的读写必须落到 **lane-b 自己**的 serve（`#856`）。
 *
 * 修之前：prefs 的同步状态是每条 lane 一份、请求却走 `ACTIVE`。新建 lane 的那一刻前台
 * 还是 lane-a，所以 lane-b 那半的对齐点（值 + `revision`）来自 **lane-a**；切过去之后
 * PUT 打 lane-b 却戴着 lane-a 的 `revision` —— 新 serve 回 409，老 serve 连 `If-Match`
 * 这个预检头都不放行，`fetch` 直接 reject，右下角就是「偏好保存失败：fetch: JsValue」。
 */
test("切到第二条 lane 后 prefs 读它自己的 serve，If-Match 是它给的 revision（#856）", async ({
  page,
}) => {
  const prefsGets: string[] = [];
  const prefsPuts: (string | null)[] = [];
  await routeLaneB(page, []);
  // 后注册的 route 优先：lane-b 的 prefs 单独回一份带 revision 的 DTO。
  await page.route(`${LANE_B_ORIGIN}/**`, async (route) => {
    const req = route.request();
    if (!new URL(req.url()).pathname.endsWith("/user-data/prefs")) {
      await route.fallback();
      return;
    }
    // 跨源 + 自定义头（`If-Match` / `Authorization`）要预检：不回答就根本发不出 PUT。
    const cors = {
      "access-control-allow-origin": req.headers()["origin"] ?? "*",
      "access-control-allow-credentials": "true",
      "access-control-allow-methods": "GET,PUT,OPTIONS",
      "access-control-allow-headers":
        req.headers()["access-control-request-headers"] ?? "*",
      "access-control-expose-headers": "etag",
    };
    if (req.method() === "OPTIONS") {
      await route.fulfill({ status: 204, headers: cors });
      return;
    }
    if (req.method() === "PUT") {
      prefsPuts.push(req.headers()["if-match"] ?? null);
      await route.fulfill({
        status: 204,
        headers: { ...cors, etag: '"8"' },
      });
      return;
    }
    prefsGets.push(new URL(req.url()).pathname);
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      headers: cors,
      body: JSON.stringify({ revision: 7 }),
    });
  });

  const { activeSlot, laneRows } = await openSecondLane(page);
  await laneRows.nth(1).click();
  await expect(activeSlot).toHaveAttribute("data-lane", "1", {
    timeout: 15000,
  });

  // 切到前台要**重新读一次**、且打在 lane-b 的 origin 上：修之前这里恒为 0（lane-b 的
  // prefs 在它还在后台时就由 lane-a 的 serve 读掉了，切前台不会补读）。
  await expect
    .poll(() => prefsGets.length, { timeout: 15000 })
    .toBeGreaterThan(0);
  // 随后的写回带的必须是 lane-b 刚给的那版 revision。
  await expect
    .poll(() => prefsPuts.length, { timeout: 15000 })
    .toBeGreaterThan(0);
  expect(prefsPuts[0]).toBe('"7"');
});

test("断开第 0 条后再新建一条并切换：不会两条 lane 同时可见", async ({
  page,
}) => {
  // 第三台 serve：断开 lane-a 之后它进了「其它窗口」（`list_connections` 里还在），
  // 可连实例里只剩 lane-c —— 要再建一条只能靠它。
  const laneC = "https://lane-c.test";
  await page.route(`${laneC}/**`, (route) =>
    route.fulfill({ status: 200, contentType: "application/json", body: "{}" }),
  );
  await routeLaneB(page, []);
  const { activeSlot, laneRows } = await openSecondLane(page, [
    { name: "lane-c", observed: "ready", base_url: laneC, enabled: true },
  ]);

  // 切到 lane-b（前台 = 1），再断掉页面最初那条（index 0）—— 之后 lane-b 变成新的 #0。
  await laneRows.nth(1).click();
  await expect(activeSlot).toHaveAttribute("data-lane", "1", {
    timeout: 15000,
  });
  await laneRows.nth(0).click({ button: "right" });
  await activeSlot.getByTestId(TESTID.ctxLaneDisconnect).click();
  await expect(activeSlot.getByTestId(TESTID.navRailLaneRow)).toHaveCount(1, {
    timeout: 15000,
  });
  await expect(activeSlot).toHaveAttribute("data-lane", "0", {
    timeout: 15000,
  });

  // 再建一条（lane-a 的 authority 现在空出来了）并切过去。
  await page.getByTestId(TESTID.navRailCtlConnect).first().click();
  await expect(activeSlot.getByTestId(TESTID.navRailLaneRow)).toHaveCount(2, {
    timeout: 15000,
  });
  await activeSlot.getByTestId(TESTID.navRailLaneRow).nth(1).click();

  // 任何时刻只能有一条 slot 是 `--active`：多一条就是 `LaneSlots` 的 vec 被写坏了
  // （被摘掉那条的 slot 又写回去了，活着那条被顶出 vec → `apply_active` 管不到它）。
  await expect(page.locator(".lane-slot--active")).toHaveCount(1, {
    timeout: 15000,
  });
});

test("断开一条正在流式的 lane：不会把页面打死，剩下的那条照常在前台", async ({
  page,
}) => {
  await routeLaneB(page, []);
  const { activeSlot, laneRows } = await openSecondLane(page);
  await laneRows.nth(1).click();
  await expect(activeSlot).toHaveAttribute("data-lane", "1", {
    timeout: 15000,
  });

  const frames = [
    frame(1, assistantAnswerPhase()),
    ...Array.from({ length: 40 }, (_, i) =>
      frame(i + 2, textMessageContent(`chunk-${i} `)),
    ),
    frame(99, json({ type: "RUN_FINISHED" })),
  ];
  await installDelayedMockSse(page, frames, 100);
  // 两条 lane 都在 DOM 里 → page 级选择器会挑到隐藏那条，这里限定在前台 slot 内。
  const composer = activeSlot.getByTestId(TESTID.chatComposerInput);
  await composer.fill("probe streaming");
  await composer.press("Enter");
  await expect(activeSlot).toContainText("chunk-1", { timeout: 15000 });

  // 流还在跑（每帧 100ms、共 41 帧）的时候右键断开：先走用户中止链路，再 unmount。
  // 守的是「abort 之后被 dispose 的信号还有人读」那类 panic —— 一旦 panic，wasm 是 trap，
  // 整页就死了（下面这两条会超时）。
  await activeSlot
    .getByTestId(TESTID.navRailLaneRow)
    .nth(1)
    .click({ button: "right" });
  await activeSlot.getByTestId(TESTID.ctxLaneDisconnect).click();

  await expect(page.locator(".lane-slot--active")).toHaveCount(1, {
    timeout: 15000,
  });
  await expect(page.getByTestId(TESTID.statusBar)).toBeVisible({
    timeout: 15000,
  });
});
