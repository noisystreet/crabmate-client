import { expect, Page, Route } from "@playwright/test";
import * as fs from "fs";
import * as path from "path";

// ---------------------------------------------------------------------------
// 辅助函数：seed 会话 & prefs，mock SSE 拦截
// ---------------------------------------------------------------------------

/**
 * 远程 serve API 基址（无尾 `/`）；空 = 同 Origin。
 * crabmate-web 托管页面（4173）时，API 走独立纯 API serve（8080），
 * 由脚本导出 `CRABMATE_API_BASE` 注入；同 Origin 手动模式为空串。
 */
export function apiBase(): string {
  return (process.env.CRABMATE_API_BASE || "").trim().replace(/\/+$/, "");
}

/** 把 API 相对路径拼到 API 基址；同 Origin 时原样返回。 */
export function apiUrl(path: string): string {
  const base = apiBase();
  if (!base) return path;
  return `${base}${path}`;
}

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
  opts: {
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
  } = {},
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
  await page.waitForSelector('[data-testid="chat-composer-input"]', {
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
  await page.focus('[data-testid="chat-composer-input"]');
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

/** 跨 Origin mock 响应头：让浏览器把自定义响应头暴露给 JS。
 * serve 侧对应 `access-control-expose-headers: x-conversation-id,x-stream-job-id`；
 * Playwright `route.fulfill` 只自动补 `access-control-allow-origin`（不含 Expose），
 * 缺此头时 `x-conversation-id` 对前端不可读，会话无法绑定 server_conversation_id。 */
export const MOCK_SSE_CORS_EXPOSE = {
  "access-control-expose-headers": "x-conversation-id,x-stream-job-id",
} as const;

/** 注册 page.route 拦截 /chat/stream POST -> 返回 mock SSE 正文。
 * 必须携带 x-conversation-id / x-stream-job-id 头，前端据此初始化流式会话。 */
export function installMockSse(
  page: Page,
  sseBody: string,
  convId = "e2e-conv",
) {
  return page.route("**/chat/stream", (route) => {
    if (route.request().method() !== "POST") {
      return route.continue();
    }
    return route.fulfill({
      status: 200,
      headers: {
        "content-type": "text/event-stream; charset=utf-8",
        ...MOCK_SSE_CORS_EXPOSE,
        "x-conversation-id": convId,
        "x-stream-job-id": "1",
      },
      body: sseBody,
    });
  });
}

/** 用浏览器 ReadableStream 分批返回 SSE，覆盖真实流式渲染与滚动时序。 */
export async function installDelayedMockSse(
  page: Page,
  sseEvents: string[],
  delayMs = 35,
  convId = "e2e-streaming-conv",
) {
  await page.evaluate(
    ({ events, delay, conversationId }) => {
      // 「本轮 mock 流已送完」的标记（`waitForMockSseDone` 等它）：安装时复位，
      // 最后一帧 enqueue 后置位 —— 与是否绘制无关，hidden 期间也能用。
      (window as unknown as { __cmMockSseDone?: boolean }).__cmMockSseDone =
        false;
      const originalFetch = window.fetch.bind(window);
      const mockedFetch: typeof window.fetch = async (input, init) => {
        const requestUrl =
          typeof input === "string"
            ? input
            : input instanceof URL
              ? input.href
              : input.url;
        const method =
          init?.method ?? (input instanceof Request ? input.method : "GET");
        if (
          !requestUrl.includes("/chat/stream") ||
          method.toUpperCase() !== "POST"
        ) {
          return originalFetch(input, init);
        }

        const encoder = new TextEncoder();
        const body = new ReadableStream<Uint8Array>({
          start(controller) {
            let index = 0;
            const pushNext = () => {
              if (index >= events.length) {
                controller.close();
                (
                  window as unknown as { __cmMockSseDone?: boolean }
                ).__cmMockSseDone = true;
                return;
              }
              controller.enqueue(encoder.encode(events[index]));
              index += 1;
              window.setTimeout(pushNext, delay);
            };
            pushNext();
          },
        });
        return new Response(body, {
          status: 200,
          headers: {
            "content-type": "text/event-stream; charset=utf-8",
            "x-conversation-id": conversationId,
            "x-stream-job-id": "1",
          },
        });
      };
      window.fetch = mockedFetch;
    },
    { events: sseEvents, delay: delayMs, conversationId: convId },
  );
}

/**
 * 等 `installDelayedMockSse` 装的那条流把**最后一帧**交出去（`__cmMockSseDone`）。
 *
 * 判「本轮流收尾」用它而不是 DOM 文本：`document.hidden` 时页面不绘制，
 * 文本永远等不到，但 mock 的定时器照常送帧。
 */
export async function waitForMockSseDone(page: Page, timeoutMs = 20_000) {
  await page.waitForFunction(
    () =>
      (window as unknown as { __cmMockSseDone?: boolean }).__cmMockSseDone ===
      true,
    undefined,
    { timeout: timeoutMs },
  );
}

/**
 * 等 `selector` 的 DOM 连续 `stableFrames` 帧没有变化（`waitForFunction` 的 rAF
 * 轮询，一帧采样一次）。
 *
 * 与 `mock-scroll-behavior` 里「高度连续 8 帧不变」同源：用**信号**表达稳定，
 * 不睡固定墙钟 —— 慢机器自动等更久、快机器立刻返回。判据取 `innerHTML`：
 * 正文被掏空这种回归也算变化，不会漏。
 */
export async function waitForDomQuiet(
  page: Page,
  selector: string,
  stableFrames = 8,
  timeoutMs = 10_000,
) {
  await page.waitForFunction(
    ({ sel, need }: { sel: string; need: number }) => {
      const w = window as unknown as {
        __cmDomQuiet?: { sel: string; html: string; n: number };
      };
      const el = document.querySelector(sel);
      if (!el) return false;
      const html = el.innerHTML;
      const prev = w.__cmDomQuiet;
      const next =
        prev && prev.sel === sel && prev.html === html
          ? { sel, html, n: prev.n + 1 }
          : { sel, html, n: 0 };
      w.__cmDomQuiet = next;
      return next.n >= need;
    },
    { sel: selector, need: stableFrames },
    { timeout: timeoutMs },
  );
}

/** 等待页面中出现指定文本（超时 ms）。*/
export async function waitForText(page: Page, text: string, timeoutMs = 20000) {
  await page.waitForFunction((t) => document.body.innerText.includes(t), text, {
    timeout: timeoutMs,
  });
}

// ---------------------------------------------------------------------------
// 真实 LLM 测试辅助函数
// ---------------------------------------------------------------------------

/** 健康检查：poll /health 直到后端就绪。*/
export async function waitForHealth(
  baseUrl: string,
  maxRetries = 15,
  intervalMs = 1000,
) {
  for (let i = 0; i < maxRetries; i++) {
    try {
      const resp = await fetch(`${baseUrl}/health`);
      if (resp.ok) return;
    } catch {
      // 后端尚未就绪
    }
    await new Promise((r) => setTimeout(r, intervalMs));
  }
  throw new Error(`后端 ${baseUrl} 在 ${maxRetries * intervalMs}ms 内未就绪`);
}

/** 环境变量 / 本地 TOML 中的明文模型密钥（可选）。不含本页已存密钥。 */
export function resolveOptionalApiKeyFromEnvOrToml(): string {
  const env = process.env.API_KEY?.trim();
  if (env) return env;

  const projectRoot = path.resolve(process.cwd(), "..");
  for (const name of ["config.toml", ".agent_demo.toml"] as const) {
    const fromFile = readApiKeyFromToml(path.join(projectRoot, name));
    if (fromFile) return fromFile;
  }
  return "";
}

/** 浏览器访问受保护 `/user-data` 等接口所需的 Web API Bearer（≠ 模型 API_KEY）。 */
export function resolveWebApiBearerToken(): string {
  return (process.env.CM_WEB_API_BEARER_TOKEN || "").trim();
}

/** handoff 键名 golden（单一来源）：与 crabmate-client-api 单测共读同一份 JSON，
 * 防两侧常量漂移（Rust 侧守护见 `crabmate-client-api` `golden_file_matches_constants`）。 */
let handoffKeysCache: { apiBase: string; bearer: string } | undefined;

function loadHandoffKeys(): { apiBase: string; bearer: string } {
  if (handoffKeysCache) return handoffKeysCache;
  const goldenPath = path.resolve(
    process.cwd(),
    "..",
    "crates/crabmate-client-api/tests/golden/handoff_keys.json",
  );
  const golden = JSON.parse(fs.readFileSync(goldenPath, "utf8")) as {
    api_base_hash_key?: string;
    web_api_bearer_hash_key?: string;
  };
  const apiBase = golden.api_base_hash_key ?? "";
  const bearer = golden.web_api_bearer_hash_key ?? "";
  if (!apiBase || !bearer) {
    throw new Error(`handoff golden 缺键: ${goldenPath}`);
  }
  const keys = { apiBase, bearer };
  handoffKeysCache = keys;
  return keys;
}

/** 首页 URL；跨 Origin 时带 `#<api_base 键>=` 交接（WASM 消费后写入 localStorage 供刷新），
 * 设了 `CM_WEB_API_BEARER_TOKEN` 时再带 Bearer 交接。键名来自 handoff golden JSON，
 * 与 `crabmate-client-api` `API_BASE_HASH_KEY` / `BEARER_HASH_KEY` 由测试守护一致。 */
export function homeUrlWithOptionalWebBearer(pathname = "/"): string {
  const keys = loadHandoffKeys();
  const parts: string[] = [];
  const api = apiBase();
  if (api) {
    parts.push(`${keys.apiBase}=${encodeURIComponent(api)}`);
  }
  const bearer = resolveWebApiBearerToken();
  if (bearer) {
    parts.push(`${keys.bearer}=${encodeURIComponent(bearer)}`);
  }
  if (parts.length === 0) return pathname;
  const sep = pathname.includes("#") ? "&" : "#";
  return `${pathname}${sep}${parts.join("&")}`;
}

/**
 * 为 Playwright 页内 `fetch`（含 `page.evaluate`）注入 Authorization。
 * 仅 localStorage/hash 不够：裸 fetch 不走前端 `api` 封装。
 */
export async function applyWebApiBearerHeaders(page: Page): Promise<void> {
  const bearer = resolveWebApiBearerToken();
  if (!bearer) return;
  await page.setExtraHTTPHeaders({
    Authorization: `Bearer ${bearer}`,
  });
}

/** 经已加载页面探测本机是否已有模型 `client_llm` 密钥（水合标志 / E2E 注入）。 */
export async function isClientLlmSetOnClient(page: Page): Promise<boolean> {
  return page.evaluate(() => {
    const w = window as unknown as {
      __CRABMATE_E2E_CLIENT_LLM_KEY?: string;
      __CRABMATE_CLIENT_LLM_KEY_SET?: boolean;
    };
    if (
      typeof w.__CRABMATE_E2E_CLIENT_LLM_KEY === "string" &&
      w.__CRABMATE_E2E_CLIENT_LLM_KEY.trim()
    ) {
      return true;
    }
    return w.__CRABMATE_CLIENT_LLM_KEY_SET === true;
  });
}

/**
 * 真实 LLM 凭证是否可用：明文 `API_KEY` / TOML，或 E2E 已注入本机密钥。
 * 调用前须已完成带 Web Bearer 的页面导航（见 `setupRealLLMSessionPreferringKeyring`）。
 */
export async function ensureRealLlmModelCredential(
  page: Page,
  apiKey: string,
): Promise<boolean> {
  if (apiKey.trim()) return true;
  return isClientLlmSetOnClient(page);
}

function readApiKeyFromToml(filePath: string): string {
  try {
    const raw = fs.readFileSync(filePath, "utf8");
    const inAgentSection: string[] = [];
    let inAgent = false;
    for (const line of raw.split("\n")) {
      const trimmed = line.trim();
      if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
        inAgent = trimmed.slice(1, -1).trim() === "agent";
        continue;
      }
      if (inAgent && trimmed.startsWith("api_key")) {
        const eqIdx = trimmed.indexOf("=");
        if (eqIdx === -1) continue;
        let val = trimmed.slice(eqIdx + 1).trim();
        if (
          (val.startsWith('"') && val.endsWith('"')) ||
          (val.startsWith("'") && val.endsWith("'"))
        ) {
          val = val.slice(1, -1);
        }
        if (val) inAgentSection.push(val);
      }
    }
    if (inAgentSection.length > 0) {
      return inAgentSection[inAgentSection.length - 1];
    }
  } catch {
    /* ignore */
  }
  return "";
}

export type RealLlmSetupOptions = {
  apiBase?: string;
  model?: string;
  contextTokens?: string;
  thinkingMode?: string;
};

/** 为真实 LLM 测试设置会话：API key + LLM 配置 + prefs + 空会话。
 *
 * 流程：
 *   1. 经 addInitScript 注入 `__CRABMATE_E2E_CLIENT_LLM_KEY`（浏览器无钥匙串时的测试钩子）
 *   2. 导航至首页并等待输入框就绪
 *   3. 设置 LLM 覆盖配置（api_base、model 等）
 *   4. 设置用户偏好
 *   5. 创建空会话
 *   6. 重载页面等待 UI 就绪（init script 仍生效）
 */
export async function setupRealLLMSession(
  page: Page,
  sid: string,
  apiKey: string,
  llmConfig?: RealLlmSetupOptions,
) {
  const cfg = {
    apiBase: llmConfig?.apiBase ?? "https://api.deepseek.com",
    model: llmConfig?.model ?? "deepseek-v4-flash",
    contextTokens: llmConfig?.contextTokens ?? "1000000",
    thinkingMode: llmConfig?.thinkingMode ?? "off",
  };

  await page.addInitScript((key: string) => {
    (
      window as unknown as { __CRABMATE_E2E_CLIENT_LLM_KEY?: string }
    ).__CRABMATE_E2E_CLIENT_LLM_KEY = key.trim();
  }, apiKey);

  // 思考模式为本机两态（on/off），存 webview localStorage；服务端 llm-overrides 不再存储。
  await page.addInitScript((mode: string) => {
    try {
      localStorage.setItem(
        "crabmate-llm-thinking-mode",
        mode.trim() === "on" ? "on" : "off",
      );
    } catch {
      /* ignore */
    }
  }, cfg.thinkingMode);

  await applyWebApiBearerHeaders(page);
  // 同 `seedSession`：等 `domcontentloaded` + composer，不用 `networkidle`（理由见那里）。
  await page.goto(homeUrlWithOptionalWebBearer("/"), {
    waitUntil: "domcontentloaded",
    timeout: 20000,
  });
  await page.waitForSelector('[data-testid="chat-composer-input"]', {
    timeout: 15000,
  });

  // 设置 LLM 覆盖配置
  await page.evaluate(
    ({ url, c }: { url: string; c: typeof cfg }) =>
      fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          client_llm: {
            api_base: c.apiBase,
            model: c.model,
            llm_context_tokens: c.contextTokens,
            llm_thinking_mode: c.thinkingMode,
          },
        }),
      }),
    { url: apiUrl("/user-data/llm-overrides"), c: cfg },
  );

  // 设置 prefs
  await page.evaluate(
    (url: string) =>
      fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          locale: "zh",
          theme: "crabmate-light",
          side_panel_view: "hidden",
          side_width: 280,
          editor_layout_mode: false,
          status_bar_visible: true,
        }),
      }).catch(() => {}),
    apiUrl("/user-data/prefs"),
  );

  // 创建空会话
  await page.evaluate(
    ({ url, s }: { url: string; s: string }) => {
      const body = JSON.stringify({
        sessions: [
          {
            id: s,
            title: "e2e-real-llm",
            draft: "",
            messages: [],
            updated_at: Date.now(),
            pinned: false,
            starred: false,
          },
        ],
        active_session_id: s,
      });
      return fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body,
      }).catch(() => {});
    },
    { url: apiUrl("/user-data/workspaces/current/sessions"), s: sid },
  );

  // 重载等待 UI（Bearer 已在首屏 hash 交接后写入本页存储）
  await page.reload({ waitUntil: "networkidle", timeout: 20000 });
  await page.waitForSelector('[data-testid="chat-composer-input"]', {
    timeout: 15000,
  });
}

/**
 * 优先明文 `API_KEY`；否则依赖页面已注入的 E2E 密钥钩子（无则后续 ensure 会 skip）。
 */
export async function setupRealLLMSessionPreferringKeyring(
  page: Page,
  sid: string,
  apiKey?: string,
  llmConfig?: RealLlmSetupOptions,
) {
  const key = (apiKey ?? resolveOptionalApiKeyFromEnvOrToml()).trim();
  if (key) {
    await setupRealLLMSession(page, sid, key, llmConfig);
    return;
  }

  const cfg = {
    apiBase: llmConfig?.apiBase ?? "https://api.deepseek.com",
    model: llmConfig?.model ?? "deepseek-v4-flash",
    contextTokens: llmConfig?.contextTokens ?? "1000000",
    thinkingMode: llmConfig?.thinkingMode ?? "off",
  };

  // 思考模式为本机两态（on/off），存 webview localStorage；服务端 llm-overrides 不再存储。
  await page.addInitScript((mode: string) => {
    try {
      localStorage.setItem(
        "crabmate-llm-thinking-mode",
        mode.trim() === "on" ? "on" : "off",
      );
    } catch {
      /* ignore */
    }
  }, cfg.thinkingMode);

  await applyWebApiBearerHeaders(page);
  // 同 `seedSession`：等 `domcontentloaded` + composer，不用 `networkidle`（理由见那里）。
  await page.goto(homeUrlWithOptionalWebBearer("/"), {
    waitUntil: "domcontentloaded",
    timeout: 20_000,
  });
  await page.waitForSelector('[data-testid="chat-composer-input"]', {
    timeout: 15_000,
  });

  await page.evaluate(
    ({ url, c }: { url: string; c: typeof cfg }) =>
      fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          client_llm: {
            api_base: c.apiBase,
            model: c.model,
            llm_context_tokens: c.contextTokens,
            llm_thinking_mode: c.thinkingMode,
          },
        }),
      }),
    { url: apiUrl("/user-data/llm-overrides"), c: cfg },
  );

  await page.evaluate(
    (url: string) =>
      fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          locale: "zh",
          theme: "crabmate-light",
          side_panel_view: "hidden",
          side_width: 280,
          editor_layout_mode: false,
          status_bar_visible: true,
        }),
      }).catch(() => {}),
    apiUrl("/user-data/prefs"),
  );

  await page.evaluate(
    ({ url, s }: { url: string; s: string }) => {
      const body = JSON.stringify({
        sessions: [
          {
            id: s,
            title: "e2e-real-llm",
            draft: "",
            messages: [],
            updated_at: Date.now(),
            pinned: false,
            starred: false,
          },
        ],
        active_session_id: s,
      });
      return fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body,
      }).catch(() => {});
    },
    { url: apiUrl("/user-data/workspaces/current/sessions"), s: sid },
  );

  await page.reload({ waitUntil: "networkidle", timeout: 20_000 });
  await page.waitForSelector('[data-testid="chat-composer-input"]', {
    timeout: 15_000,
  });
}

/** 等待状态栏出现「就绪」文本（真实 LLM 调用可能耗时较长）。*/
export async function waitForReady(page: Page, timeout = 120_000) {
  // Playwright 签名为 waitForFunction(fn, arg?, options?)；不可把 options 当作第 2 参。
  await page.waitForFunction(
    () => document.body.innerText.includes("就绪"),
    undefined,
    { timeout },
  );
}

/** 等待就绪；若弹出审批对话框则点「始终允许」。 */
export async function waitForReadyWhileApproving(
  page: Page,
  timeoutMs = 180_000,
) {
  const deadline = Date.now() + timeoutMs;
  const statusBar = page.locator('[data-testid="status-bar"]');
  const approvalModal = page.locator('[data-testid="approval-modal"]');
  while (Date.now() < deadline) {
    if (await approvalModal.isVisible().catch(() => false)) {
      const allowAlways = page.locator('[data-testid="approval-allow-always"]');
      if (await allowAlways.isVisible().catch(() => false)) {
        await allowAlways.click();
      } else {
        await page.locator('[data-testid="approval-allow-once"]').click();
      }
      await expect(approvalModal).not.toBeVisible({ timeout: 10_000 });
      continue;
    }
    if ((await statusBar.textContent())?.includes("就绪")) return;
    // 等的是「两个信号之一」：审批框出现、或状态栏变成「就绪」—— 不是睡 250 ms 再看。
    // 上限 5 s 只为回到 `while` 判 deadline（`deadline - Date.now()` 更小时以它为准）。
    await page
      .waitForFunction(
        () => {
          const modal = document.querySelector(
            '[data-testid="approval-modal"]',
          );
          // 与 Playwright 的 `isVisible()` 同口径（有盒且不是 visibility:hidden）——
          // 口径不一致会让这里立刻返回 true 而 `isVisible()` 仍为 false，白转整个 deadline。
          if (
            modal &&
            modal.getClientRects().length > 0 &&
            getComputedStyle(modal).visibility !== "hidden"
          ) {
            return true;
          }
          const bar = document.querySelector('[data-testid="status-bar"]');
          return (bar?.textContent ?? "").includes("就绪");
        },
        undefined,
        {
          timeout: Math.min(5_000, Math.max(1, deadline - Date.now())),
          polling: 100,
        },
      )
      .catch(() => {}); // 超时 / 页面在导航：回到 while 再判一次 deadline
  }
  throw new Error(`流在 ${timeoutMs}ms 内未进入就绪状态`);
}
