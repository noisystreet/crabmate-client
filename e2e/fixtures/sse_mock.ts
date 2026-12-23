/**
 * mock SSE 接线（issue #776 P1：`helpers.ts` 按域拆出的 sse mock 域）。
 *
 * 两条路：`installMockSse`（`page.route` 一次性返回整段正文）与
 * `installDelayedMockSse`（页内 ReadableStream 分批送帧，`__cmMockSseDone` 标收尾）。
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
