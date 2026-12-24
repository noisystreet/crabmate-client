/**
 * 连接分域的 `localStorage`（#457 W0-2/W0-3）。
 *
 * `localStorage` 属于 origin、不属于 WebView 实例，所以 Desktop 的多个连接窗口共用
 * 一份命名空间：键名必须带连接标识（`<base>#<conn>`），否则两个窗口互相覆盖。
 *
 * 浏览器里没有 Tauri 壳，但 `page.addInitScript` 与壳侧
 * `WebviewWindowBuilder::initialization_script` 同效 —— 都先于页面脚本执行 ——
 * 因此这条用例覆盖的正是壳内真实经历的那条读写路径（纯函数单测覆盖不到它）。
 *
 * 四条要守住的性质：
 *   1. 有标识 → 键名带后缀，且旧键值**迁移**过来；
 *   2. 分域键已存在 → 旧键**不再**参与（迁移只发生一次，不覆盖新值）；
 *   3. 没有标识（纯浏览器 / Android / 主窗口）→ 沿用旧键名，一个字节都不动。
 *   4. 一级键命中 → **直接采用、不迁移**：它是「这个窗口最近一次连接」的值，没有锚就
 *      不替它认领一台 serve（`resolve_scoped_read` 对一级键返回 `backfill = false`）；
 *   5. **多标签**（`context.newPage()` 两页同 origin）：同连接标识共享同一份分域键、
 *      不同标识互不串值 —— 这正是 Desktop 多连接窗口共用一份命名空间的成因（#776 P2）。
 */
import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";

import { apiUrl, homeUrlWithOptionalWebBearer } from "../fixtures/helpers";
import { TESTID } from "../fixtures/testids";

/** 思考模式：本机两态、且按连接分域（换成另一台 serve 时模型配置本就不同）。 */
const THINKING_MODE_KEY = "crabmate-llm-thinking-mode";

/** 壳注入的标识所在的 JS 全局名（与 `api::storage_scope::INJECTED_GLOBAL` 同源）。 */
const INJECTED_GLOBAL = "__CM_CONN_KEY__";

/** 一级键「当前对应哪台」的锚基础名（与 `api::storage_scope::CONN_FP_ANCHOR_KEY` 同源）。 */
const ANCHOR_KEY = "crabmate-conn-fp";

/**
 * 打开业务 UI，并（可选）在页面脚本之前预置存储状态。
 *
 * 预置必须走 `addInitScript`：它先于前端模块执行，等价于壳的
 * `initialization_script`；用 `page.evaluate` 在导航后写就太晚了，水合已经读过。
 */
async function openWithStorage(
  page: Page,
  seed: {
    connKey?: string;
    legacy?: string;
    scoped?: string;
    /** 连接级键（`<base>#<conn>@<fp>`）的指纹与值 —— 模拟「这个窗口以前连过这一台」。 */
    connFp?: string;
    connValue?: string;
    /** 锚（`crabmate-conn-fp#<conn>`）：一级键当前属于哪台。 */
    anchor?: string;
  },
): Promise<void> {
  await page.addInitScript(
    (args: {
      connKey?: string;
      legacy?: string;
      scoped?: string;
      connFp?: string;
      connValue?: string;
      anchor?: string;
      keys: string[];
    }) => {
      const [baseKey, globalName, anchorKey] = args.keys;
      try {
        if (typeof args.connKey === "string") {
          (window as unknown as Record<string, unknown>)[globalName] =
            args.connKey;
          if (typeof args.anchor === "string") {
            localStorage.setItem(`${anchorKey}#${args.connKey}`, args.anchor);
          }
          if (typeof args.scoped === "string") {
            localStorage.setItem(`${baseKey}#${args.connKey}`, args.scoped);
          }
          if (
            typeof args.connFp === "string" &&
            typeof args.connValue === "string"
          ) {
            localStorage.setItem(
              `${baseKey}#${args.connKey}@${args.connFp}`,
              args.connValue,
            );
          }
        }
        if (typeof args.legacy === "string") {
          localStorage.setItem(baseKey, args.legacy);
        }
      } catch {
        /* ignore */
      }
    },
    { ...seed, keys: [THINKING_MODE_KEY, INJECTED_GLOBAL, ANCHOR_KEY] },
  );

  await page.goto(homeUrlWithOptionalWebBearer("/"), {
    waitUntil: "domcontentloaded",
    timeout: 20_000,
  });
  // 等前端挂载完成：思考模式在这一刻已经从 `localStorage` 读过一次。
  await page.waitForSelector(`[data-testid="${TESTID.chatComposerInput}"]`, {
    timeout: 20_000,
  });
}

/** 列出以某前缀开头的键（用于断言「连接级键」这种带指纹后缀的形态）。 */
async function keysWithPrefix(page: Page, prefix: string): Promise<string[]> {
  return page.evaluate(
    (p: string) => Object.keys(localStorage).filter((k) => k.startsWith(p)),
    prefix,
  );
}

/** 读一个键：返回 `null`（键不存在）或它的值。 */
async function readKey(page: Page, key: string): Promise<string | null> {
  return page.evaluate((k: string) => localStorage.getItem(k), key);
}

test("有连接标识时键名分域，旧值迁移到连接级键", async ({ page }) => {
  await openWithStorage(page, { connKey: "lane-a", legacy: "on" });

  // 迁移落点是**连接级**键（带指纹后缀）：一级键只表示「最近一次连接」。
  const connKeys = await keysWithPrefix(page, `${THINKING_MODE_KEY}#lane-a@`);
  expect(connKeys, "迁移必须落到连接级键").toHaveLength(1);
  expect(await readKey(page, connKeys[0])).toBe("on");
  // 旧键不删：回滚到旧版本时还能读到同一份值（明文 token 才需要删，它是另一条路径）。
  expect(await readKey(page, THINKING_MODE_KEY)).toBe("on");
});

test("一级键没有锚时直接采用，不迁移出连接级键", async ({ page }) => {
  // 一级键（`#<label>`）=「这个窗口最近一次连接」的值，读侧**直接采用**；一次性迁移只发生在
  // 更旧的**裸键**上（`frontend/src/api/browser.rs::read_scoped_local_storage_raw_on`）。
  // 这里同时证明「值真的生效」：思考模式信号由 localStorage hydrate，状态栏开关应亮。
  await openWithStorage(page, { connKey: "lane-a", scoped: "on" });

  // 不凭空造连接级键：没有锚时替这份值认领一台 serve，等于把「切台串配置」写进存储。
  expect(
    await keysWithPrefix(page, `${THINKING_MODE_KEY}#lane-a@`),
    "一级键命中时不该回填连接级键",
  ).toEqual([]);
  // 值真的生效：产品用 `settings-model-toggle-on` 表达「开」。
  // 注：`aria-checked` 目前只以 JS property 存在（Leptos `prop:` 前缀不落 DOM attribute），
  // 属独立的 a11y 问题，不在本 spec 范围 —— 所以这里断言产品实际用来表达状态的 class。
  await expect(
    page.locator(`[data-testid="${TESTID.statusThinkingToggle}"]`),
  ).toHaveClass(/settings-model-toggle-on/);
  // 一级键保持原样（只读，不覆盖）。
  expect(await readKey(page, `${THINKING_MODE_KEY}#lane-a`)).toBe("on");
});

test("锚指向别台时不借用一级键的值", async ({ page }) => {
  // 一级键里有 "on"，但锚说它属于另一台。当前这一台不能把它读成自己的配置，
  // 否则「设置跟着串台」会以另一种形式回来。
  await openWithStorage(page, {
    connKey: "lane-a",
    scoped: "on",
    anchor: "deadbeef",
  });

  expect(
    await keysWithPrefix(page, `${THINKING_MODE_KEY}#lane-a@`),
    "不借用就不该凭空造出连接级键",
  ).toEqual([]);
  // 一级键保持原样（既没被读走，也没被覆盖）。
  expect(await readKey(page, `${THINKING_MODE_KEY}#lane-a`)).toBe("on");
});

test("分域键已存在时旧键不参与，迁移只发生一次", async ({ page }) => {
  await openWithStorage(page, {
    connKey: "lane-a",
    legacy: "on",
    scoped: "off",
  });

  // 分域键是权威：旧键里的 `on` 不能把已经存在的 `off` 覆盖回去。
  expect(await readKey(page, `${THINKING_MODE_KEY}#lane-a`)).toBe("off");
});

test("没有连接标识时沿用旧键名，不产生分域后缀", async ({ page }) => {
  await openWithStorage(page, { legacy: "on" });

  expect(await readKey(page, THINKING_MODE_KEY)).toBe("on");
  // 只认本键的分域形态：其它 localStorage 键（主题、locale、草稿）不属于本用例的范围。
  const scopedKeys = await page.evaluate(
    (base: string) =>
      Object.keys(localStorage).filter((k) => k.startsWith(`${base}#`)),
    THINKING_MODE_KEY,
  );
  expect(scopedKeys, "无标识的页面不该出现分域键").toEqual([]);
});

/**
 * 多标签（issue #776 P2「至少一个多标签并发用例」）：`localStorage` 属于 **origin**、
 * 不属于某一页 —— Desktop 的多个连接窗口（都跑在 `tauri.localhost`）共用一份命名空间，
 * 正是分域键要存在的理由。这里用 `context.newPage()` 在同一 context 里开第二页
 * （同 origin、共享存储），把「共享的是同一份存储」与「分域键仍各认各的」两件事钉住。
 */
test("多标签：同一连接标识的两页共享分域键，值在第二页也生效", async ({
  context,
  page,
}) => {
  await openWithStorage(page, { connKey: "lane-a", scoped: "on" });

  // 第二页只带标识、**不预置**值 —— 它要读到的是第一页写下的那份。
  const tabB = await context.newPage();
  await openWithStorage(tabB, { connKey: "lane-a" });

  expect(await readKey(tabB, `${THINKING_MODE_KEY}#lane-a`)).toBe("on");
  await expect(
    tabB.locator(`[data-testid="${TESTID.statusThinkingToggle}"]`),
  ).toHaveClass(/settings-model-toggle-on/);

  // 第二页的裸 `fetch` 也带着 Web API Bearer —— `webBearer` fixture 挂在 **context** 级
  // （只挂 `page` 级的话 `context.newPage()` 出来的这页是裸的，这里会 401）。
  const status = await tabB.evaluate(
    async (url: string) => (await fetch(url)).status,
    apiUrl("/user-data/prefs"),
  );
  expect(status, "第二页的 fetch 应带 Bearer（context 级 fixture）").toBe(200);
});

test("多标签：连接标识不同的两页互不串值", async ({ context, page }) => {
  await openWithStorage(page, { connKey: "lane-a", scoped: "on" });

  const tabB = await context.newPage();
  await openWithStorage(tabB, { connKey: "lane-b" });

  // lane-b 没有自己的值 → 开关不亮；lane-a 的 `on` 不会顺着共享存储串过去。
  await expect(
    tabB.locator(`[data-testid="${TESTID.statusThinkingToggle}"]`),
  ).not.toHaveClass(/settings-model-toggle-on/);
  expect(
    await keysWithPrefix(tabB, `${THINKING_MODE_KEY}#lane-b@`),
    "不该替 lane-b 造出连接级键",
  ).toEqual([]);
  // lane-a 的值也没被第二页的打开动过。
  expect(await readKey(page, `${THINKING_MODE_KEY}#lane-a`)).toBe("on");
});
