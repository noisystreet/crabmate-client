/**
 * mock SSE 接线（issue #776 P1：`helpers.ts` 按域拆出的 sse mock 域）。
 *
 * 三条路，**别在 spec 里再自己写 `page.route` 拦 `chat/stream`**（门禁
 * `scripts/check-e2e-chat-stream-route.sh` 会拦）：
 *
 * - `installChatStreamRoute` —— `/chat/stream` 的**唯一入口**：固定正文 / 正文序列 /
 *   按调用序号算正文，可选 `x-stream-job-id` 与额外头，并回一个 POST 计数读口
 * - `installMockSse` —— 上面那条的老签名（固定正文 + `x-stream-job-id: "1"`）
 * - `installDelayedMockSse` —— 页内 fetch 层的 ReadableStream 分批送帧（`__cmMockSseDone` 标收尾），
 *   不是 `page.route`，覆盖真实流式渲染与滚动时序
 *
 * 帧文本本身来自 `fixtures/sse.ts` 的构造器；`MOCK_SSE_CORS_EXPOSE` 是跨 Origin 时
 * 让 `x-conversation-id` / `x-stream-job-id` 对前端可读的那两个响应头。
 */
import type { Page } from "@playwright/test";

/** 跨 Origin mock 响应头：让浏览器把自定义响应头暴露给 JS。
 * serve 侧对应 `access-control-expose-headers: x-conversation-id,x-stream-job-id`；
 * Playwright `route.fulfill` 只自动补 `access-control-allow-origin`（不含 Expose），
 * 缺此头时 `x-conversation-id` 对前端不可读，会话无法绑定 server_conversation_id。 */
export const MOCK_SSE_CORS_EXPOSE = {
  "access-control-expose-headers": "x-conversation-id,x-stream-job-id",
} as const;

/** 一次 `/chat/stream` 的回包：正文，外加可选的额外响应头（与默认头合并且同名覆盖）。 */
export type ChatStreamReply =
  string | { body: string; headers?: Record<string, string> };

/**
 * 第 N 次 POST 回什么：
 *
 * - `string` —— 每次同一份正文；
 * - `string[]` —— 按调用序号取，**不足则沿用最后一条**（多轮用例的常见形态）；
 * - 函数 —— 拿到 `{ index, jobId }` 自己算（`index` 从 0 起，只数 POST）。
 */
export type ChatStreamScript =
  | string
  | string[]
  | ((call: { index: number; jobId: string }) => ChatStreamReply);

export type ChatStreamRouteOptions = {
  /** `x-conversation-id`（默认 `"e2e-conv"`）。 */
  conversationId?: string;
  /**
   * 固定的 `x-stream-job-id`；省略 → 按调用序号 `"1"` / `"2"` …（与 `call.jobId` 同源）。
   * 给固定值的是「同一个 job 再请求一次」这类用例（如 EOF 续流那个 `7`）。
   */
  streamJobId?: string;
  /** 额外响应头（如 `x-approval-session-id`）；与默认头合并且同名覆盖。 */
  headers?: Record<string, string>;
};

function pickReply(
  script: ChatStreamScript,
  index: number,
  jobId: string,
): ChatStreamReply {
  if (typeof script === "string") return script;
  if (typeof script === "function") return script({ index, jobId });
  return script[Math.min(index, script.length - 1)] ?? "";
}

/**
 * 注册 `/chat/stream` 的 mock 路由 —— **E2E 里唯一该写这条 `page.route` 匹配的地方**。
 *
 * 之前 8 个 spec 各写一份（正文序列 / 调用计数 / `x-stream-job-id` 自增或固定 / 额外头），
 * 差异都是「参数」而非「机制」，于是收成这一处；各 spec 用不到的选项就不传。
 *
 * 响应头固定给：`content-type`、`MOCK_SSE_CORS_EXPOSE`、`x-conversation-id`、`x-stream-job-id`
 * —— 与真 serve 一致（真 serve 总是 expose 那两个头），再叠 `opts.headers` / 回包的 `headers`。
 *
 * 返回 `{ posts }`：这条路由**已处理**的 POST 次数（替代各 spec 里的 `let posts = 0` 计数）。
 * 非 POST 请求 `route.continue()` 直放，不计数。
 */
export async function installChatStreamRoute(
  page: Page,
  script: ChatStreamScript,
  opts: ChatStreamRouteOptions = {},
): Promise<{ posts: () => number }> {
  let calls = 0;
  await page.route("**/chat/stream", (route) => {
    if (route.request().method() !== "POST") {
      return route.continue();
    }
    const index = calls;
    calls += 1;
    const jobId = opts.streamJobId ?? String(calls);
    const reply = pickReply(script, index, jobId);
    const { body, headers } =
      typeof reply === "string" ? { body: reply, headers: undefined } : reply;
    return route.fulfill({
      status: 200,
      headers: {
        "content-type": "text/event-stream; charset=utf-8",
        ...MOCK_SSE_CORS_EXPOSE,
        "x-conversation-id": opts.conversationId ?? "e2e-conv",
        "x-stream-job-id": jobId,
        ...opts.headers,
        ...headers,
      },
      body,
    });
  });
  return { posts: () => calls };
}

/** 注册 page.route 拦截 /chat/stream POST -> 返回 mock SSE 正文。
 * 必须携带 x-conversation-id / x-stream-job-id 头，前端据此初始化流式会话。
 * 新代码请直接用 `installChatStreamRoute`（这条只是它的老签名包装）。 */
export function installMockSse(
  page: Page,
  sseBody: string,
  convId = "e2e-conv",
) {
  return installChatStreamRoute(page, sseBody, {
    conversationId: convId,
    streamJobId: "1",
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
