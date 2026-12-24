/**
 * 会话 seed 与发送消息（issue #776 P1：`helpers.ts` 按域拆出的 session 域）。
 *
 * `seedSession` 把「写 prefs / 会话桶 → 一次导航 → 等 composer → 复核桶」绑在一起，
 * 理由见它自己的注释（别在加载后改桶再 reload）。
 */
import { expect, type Page } from "@playwright/test";
import {
  apiUrl,
  applyWebApiBearerHeaders,
  homeUrlWithOptionalWebBearer,
  resolveWebApiBearerToken,
} from "./api";
import { TESTID } from "./testids";

/** `seedSession` 的选项（issue #776 P1：`test.extend` fixture 也要用它）。 */
export type SeedSessionOptions = {
  sidePanelView?: string;
  session?: Record<string, unknown>;
  /** 完整会话列表（多会话用例）；提供时忽略 `session`，且 `sid` 应在其中。 */
  sessions?: Record<string, unknown>[];
  /** 主题（默认 `crabmate-light`）。 */
  theme?: string;
  /** 右列宽度 px（默认 280）。 */
  sideWidth?: number;
  /** 写入 `show_turn_context_inject`（聊天主列是否展示逐轮注入 / 压缩旁注卡）。
   *
   * **opt-in**：不传就不写这个键，落回 serve 侧的默认 `false`。原因见 prefs 构造处的注释。 */
  showTurnContextInject?: boolean;
};

/** 设置 prefs、session，再导航一次等待输入框就绪（避免 SPA 防抖 PUT 盖住 seed）。
 *
 * `opts.sidePanelView` 覆盖 `side_panel_view`（默认 `"hidden"`，即右列收起；
 * 需要状态栈可见的用例传 `"workspace"`）。
 * `opts.session` 覆盖 / 追加会话字段（`server_conversation_id`、`server_revision`、
 * `layout_schema_version`、`messages`、`title` …）。**必须在首帧前就写进桶**：页面已载入
 * 后再 PUT 桶，会与 SPA 自己的 400ms 防抖回写竞态 —— 它用内存里的旧列表整体覆盖桶，
 * 慢机器上（CI）表现为「reload 后会话回到 seed 前的空状态」，报错却是下游的元素不存在。
 * 故本函数把「写桶 → 一次导航」绑在一起，调用方不要再「加载后改桶再 reload」。*/
export async function seedSession(
  page: Page,
  sid: string,
  opts: SeedSessionOptions = {},
) {
  await applyWebApiBearerHeaders(page);

  const bearer = resolveWebApiBearerToken();
  const jsonHeaders: Record<string, string> = {
    "Content-Type": "application/json",
  };
  if (bearer) {
    jsonHeaders.Authorization = `Bearer ${bearer}`;
  }

  const prefs = {
    locale: "zh",
    theme: opts.theme ?? "crabmate-light",
    side_panel_view: opts.sidePanelView ?? "hidden",
    side_width: opts.sideWidth ?? 280,
    editor_layout_mode: false,
    status_bar_visible: true,
    // 只有显式要的 spec 才写这个键。它是「聊天主列是否展示逐轮注入 / 压缩旁注卡」的开关，
    // 无条件写 `true` 会让任何构造了 `context_inject` / `context_trim` 事件的 spec 凭空多出卡片，
    // 悄悄改掉别人的 transcript 断言前提。
    ...(opts.showTurnContextInject === undefined
      ? {}
      : { show_turn_context_inject: opts.showTurnContextInject }),
  };
  const rawSessions = opts.sessions ?? [{ id: sid, ...opts.session }];
  const sessionsBody = {
    sessions: rawSessions.map((s) => ({
      title: "e2e",
      draft: "",
      messages: [],
      updated_at: Date.now(),
      pinned: false,
      starred: false,
      ...s,
    })),
    active_session_id: sid,
  };

  // 用 APIRequestContext 写入，不先加载旧桶进 WASM，杜绝「旧列表防抖回写」竞态。
  const prefsRes = await page.request.put(apiUrl("/user-data/prefs"), {
    data: prefs,
    headers: jsonHeaders,
  });
  expect(prefsRes.ok(), `seedSession prefs PUT ${prefsRes.status()}`).toBe(
    true,
  );

  const putRes = await page.request.put(
    apiUrl("/user-data/workspaces/current/sessions"),
    {
      data: sessionsBody,
      headers: jsonHeaders,
    },
  );
  expect(putRes.ok(), `seedSession sessions PUT ${putRes.status()}`).toBe(true);

  const got = await page.request.get(
    apiUrl("/user-data/workspaces/current/sessions"),
    {
      headers: bearer ? { Authorization: `Bearer ${bearer}` } : undefined,
    },
  );
  expect(got.ok(), `seedSession sessions GET ${got.status()}`).toBe(true);
  const before = (await got.json()) as {
    sessions?: { id?: string }[];
    active_session_id?: string;
  };
  expect(
    (before.sessions ?? []).some((s) => s.id === sid) &&
      before.active_session_id === sid,
    `seedSession bucket must contain ${sid}`,
  ).toBe(true);

  // `domcontentloaded` 而不是 `networkidle`：SPA 首屏后会挂水合 / 轮询请求，「500ms 无在途连接」
  // 永远等不到；一超时就报 `page.goto: Timeout`，把真正的原因（服务没响应）盖成了超时。
  // 就绪由下面的 composer 选择器保证（与 `session_assertions.ts` 的 reload 同口径）。
  await page.goto(homeUrlWithOptionalWebBearer("/"), {
    waitUntil: "domcontentloaded",
    timeout: 20000,
  });
  await page.waitForSelector(`[data-testid="${TESTID.chatComposerInput}"]`, {
    timeout: 15000,
  });

  // 等过防抖窗口，确认 SPA 没有把 seed 桶写坏。
  await expect
    .poll(
      async () => {
        const r = await page.request.get(
          apiUrl("/user-data/workspaces/current/sessions"),
          {
            headers: bearer ? { Authorization: `Bearer ${bearer}` } : undefined,
          },
        );
        if (!r.ok()) return false;
        const data = (await r.json()) as {
          sessions?: { id?: string }[];
          active_session_id?: string;
        };
        return (
          data.active_session_id === sid &&
          (data.sessions ?? []).some((s) => s.id === sid)
        );
      },
      { timeout: 15000 },
    )
    .toBe(true);
}

/** 冷启动不再恢复上次活动会话；点开会话轨上的指定会话（水合 / 历史用例）。 */
export async function openSessionInRail(page: Page, sid: string) {
  const row = page.getByTestId(`nav-session-${sid}`);
  await expect(row).toBeVisible({ timeout: 15_000 });
  await row.click();
}

/** 在页面中发送消息（填值 + Enter）。*/
export async function sendMessage(page: Page, text: string) {
  await page.focus(`[data-testid="${TESTID.chatComposerInput}"]`);
  await page.evaluate((msg: string) => {
    const el = document.querySelector<HTMLTextAreaElement>(
      '[data-testid="chat-composer-input"]',
    );
    if (!el) return;
    const s = Object.getOwnPropertyDescriptor(
      HTMLTextAreaElement.prototype,
      "value",
    )!.set!;
    s.call(el, msg);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  }, text);
  await page.keyboard.press("Enter");
}
