/**
 * 流式期间的会话落盘策略（#752 B）。
 *
 * 拍板：**流式正文不再触发整份会话表落盘**。`stream_overlay_revision` 每个 delta 都
 * bump，而一次落盘要把整份会话表序列化成 JSON 再
 * `PUT /user-data/workspaces/current/sessions`（O(总文本)），流式中每停顿 >400ms 就
 * 来一次。收尾由 `on_done` 的 keepalive PUT 落一次；**结构**变更（会话增删改名 /
 * 工具行提交 / 终态收口写回 `sessions`）照旧落盘。
 *
 * 代价（已拍板，见 issue）：流式中途崩溃 / 被杀丢本轮正文。
 *
 * 运行：
 *   cd e2e && no_proxy=127.0.0.1,localhost npx playwright test specs/mock-stream-persist.spec.ts
 */
import { expect, test, type Page } from "@playwright/test";
import {
  apiUrl,
  installDelayedMockSse,
  installMockSse,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";

const SESSIONS_PATH = "/user-data/workspaces/current/sessions";
/** 帧间隔取前端 `PERSIST_SESSIONS_DEBOUNCE_MS`（400ms）的 1.75 倍：
 *  改前每个帧间停顿都会走掉一次防抖落盘，改后一次都不该有。 */
const FRAME_GAP_MS = 700;
const DELTA_COUNT = 8;

/**
 * 数页面对会话桶的 PUT。`put_current_web_sessions*` 走 `window.fetch(Request)`
 * （`user_data.rs` 的 `fetch_with_request`），所以 method / url 要从 request 对象上取。
 * 必须在 `seedSession`（内部会 `goto`）之前装：`addInitScript` 早于页面脚本。
 */
async function installSessionPutCounter(page: Page) {
  await page.addInitScript((path: string) => {
    const w = window as unknown as { __cmSessionPuts?: number };
    w.__cmSessionPuts = 0;
    const originalFetch = window.fetch.bind(window);
    window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
      const url =
        typeof input === "string"
          ? input
          : input instanceof URL
            ? input.href
            : input.url;
      const method = (
        init?.method ?? (input instanceof Request ? input.method : "GET")
      ).toUpperCase();
      if (method === "PUT" && url.includes(path)) {
        w.__cmSessionPuts = (w.__cmSessionPuts ?? 0) + 1;
      }
      return originalFetch(input as RequestInfo, init);
    }) as typeof window.fetch;
  }, SESSIONS_PATH);
}

async function sessionPutCount(page: Page): Promise<number> {
  return page.evaluate(
    () =>
      (window as unknown as { __cmSessionPuts?: number }).__cmSessionPuts ?? -1,
  );
}

/**
 * 等 PUT 计数稳定下来（`settleMs` 内不再变）再返回读数。
 *
 * 取基线得用它而不是固定 `waitForTimeout`：发送那次的 400ms 防抖落盘是异步的，
 * 慢机器上会把「还没到的结构落盘」当成流中的违规增长（假红）。
 */
async function settledPutCount(page: Page, settleMs = 600, timeoutMs = 8_000) {
  const deadline = Date.now() + timeoutMs;
  let last = await sessionPutCount(page);
  let stableFor = 0;
  while (Date.now() < deadline) {
    await page.waitForTimeout(120);
    const now = await sessionPutCount(page);
    if (now !== last) {
      last = now;
      stableFor = 0;
      continue;
    }
    stableFor += 120;
    if (stableFor >= settleMs) break;
  }
  return last;
}

/**
 * 采 PUT 计数**直到流走到末段 delta**：窗口的起止由 DOM（末段是否已出现）决定，
 * 不用帧间隔做墙钟算术。返回窗口内峰值与样本数。
 */
async function samplePutsWhileStreaming(page: Page) {
  const lastLine = new RegExp(
    `PERSIST-GATE-LINE-${String(DELTA_COUNT - 1).padStart(2, "0")}`,
  );
  let max = await sessionPutCount(page);
  let samples = 0;
  const deadline = Date.now() + 20_000;
  while (Date.now() < deadline) {
    if (await page.getByText(lastLine).first().isVisible()) break;
    max = Math.max(max, await sessionPutCount(page));
    samples += 1;
    await page.waitForTimeout(80);
  }
  return { max, samples };
}

/** 服务端桶里该会话的 messages（经页面 fetch，走当前 API 基址 + Bearer）。 */
async function persistedMessages(page: Page, sid: string) {
  return page.evaluate(
    async ({ url, sessionId }) => {
      const res = await fetch(url);
      const data = (await res.json()) as {
        sessions?: { id?: string; messages?: { text?: string }[] }[];
      };
      return data.sessions?.find((s) => s.id === sessionId)?.messages ?? [];
    },
    { url: apiUrl(SESSIONS_PATH), sessionId: sid },
  );
}

/** N 段正文 delta + 终答结束的帧序列（每帧一条，交给 delay 版 mock 逐帧喂）。 */
function multiChunkFrames(): string[] {
  const frames = [
    `data: {"type":"CUSTOM","customType":"assistant_answer_phase"}\n\n`,
  ];
  for (let i = 0; i < DELTA_COUNT; i += 1) {
    const n = String(i).padStart(2, "0");
    frames.push(`data: PERSIST-GATE-LINE-${n} 填充文字撑高度\n\n`);
  }
  frames.push(`data: {"type":"RUN_FINISHED"}\n\n`);
  return frames;
}

test("流式期间不整表落盘，收尾落一次", async ({ page }) => {
  await installSessionPutCounter(page);
  const sid = `s_e2e_stream_persist_${Date.now()}`;
  await seedSession(page, sid);

  await installDelayedMockSse(page, multiChunkFrames(), FRAME_GAP_MS);
  await sendMessage(page, "e2e stream persist gate");

  await expect(page.getByText(/PERSIST-GATE-LINE-00/).first()).toBeVisible({
    timeout: 15_000,
  });

  // 「发消息」那次**结构**落盘（400ms 防抖）按拍板照落：等它到达并稳定，再取基线。
  await expect
    .poll(() => sessionPutCount(page), { timeout: 10_000 })
    .toBeGreaterThan(0);
  const baseline = await settledPutCount(page);

  // 从第 4 段起一直采到末段出现（窗口起止由 DOM 决定，不看墙钟算术）：
  // 旧行为在这段窗口里每个 700ms 停顿落一次整表，新行为必须一次都不落。
  await expect(page.getByText(/PERSIST-GATE-LINE-03/).first()).toBeVisible({
    timeout: 15_000,
  });
  const { max, samples } = await samplePutsWhileStreaming(page);
  expect(samples, "采样窗口必须真的覆盖流式中段").toBeGreaterThan(5);
  expect(
    max,
    `流式中不得整表落盘（#752 B）：基线 ${baseline}，窗口内峰值 ${max}`,
  ).toBe(baseline);

  // 收尾：至少落一次，且终答确实进了桶（不是只落了 loading 空壳）。
  await expect(page.getByTestId("status-bar")).toContainText("就绪", {
    timeout: 30_000,
  });
  const finalLine = `PERSIST-GATE-LINE-${String(DELTA_COUNT - 1).padStart(2, "0")}`;
  await expect
    .poll(
      async () =>
        JSON.stringify(await persistedMessages(page, sid)).includes(finalLine),
      { timeout: 15_000 },
    )
    .toBe(true);
  expect(
    await sessionPutCount(page),
    "收尾应至少落一次（keepalive / 结构落盘）",
  ).toBeGreaterThan(baseline);
});

test("出错收尾仍落盘（终态结构落盘兜底）", async ({ page }) => {
  await installSessionPutCounter(page);
  const sid = `s_e2e_stream_persist_err_${Date.now()}`;
  await seedSession(page, sid);

  await installMockSse(
    page,
    [
      `id: 1\ndata: {"type":"CUSTOM","customType":"assistant_answer_phase"}\n\n`,
      `id: 2\ndata: PERSIST-ERR-LINE 文本\n\n`,
      `id: 3\ndata: {"type":"RUN_ERROR","error":{"message":"e2e intentional failure","code":"E2E_STREAM_FAIL"}}\n\n`,
    ].join(""),
  );

  await sendMessage(page, "e2e persist error");
  await expect(page.getByText("对话失败").first()).toBeVisible({
    timeout: 20_000,
  });

  // 出错路径不调 `persist_chat_sessions_at_stream_end`，靠的正是
  // 「终态写回 sessions → 结构落盘」这条兜底。
  await expect
    .poll(
      async () =>
        JSON.stringify(await persistedMessages(page, sid)).includes(
          "e2e intentional failure",
        ),
      { timeout: 15_000 },
    )
    .toBe(true);
});

test("用户中止仍落盘（中止前的正文进桶）", async ({ page }) => {
  await installSessionPutCounter(page);
  const sid = `s_e2e_stream_persist_abort_${Date.now()}`;
  await seedSession(page, sid);

  // 长流：远没到末段就点「停止」。中止路径同样不调
  // `persist_chat_sessions_at_stream_end`，靠 `user_abort.rs` 的
  // `flush_stream_overlay_for_message` + 收口写回 `sessions` → 结构落盘；
  // 断言「已流出的正文 + 收口标记」都进了桶，而不只是空壳。
  const frames = [
    `data: {"type":"CUSTOM","customType":"assistant_answer_phase"}\n\n`,
  ];
  for (let i = 0; i < 20; i += 1) {
    const n = String(i).padStart(2, "0");
    frames.push(`data: ABORT-GATE-LINE-${n} 中止前的正文\n\n`);
  }
  frames.push(`data: {"type":"RUN_FINISHED"}\n\n`);
  await installDelayedMockSse(page, frames, 900);

  await sendMessage(page, "e2e persist abort");
  await expect(page.getByText(/ABORT-GATE-LINE-00/).first()).toBeVisible({
    timeout: 15_000,
  });

  await page.getByTestId("chat-stop-button").click();

  await expect
    .poll(
      async () => {
        const text = JSON.stringify(await persistedMessages(page, sid));
        return text.includes("ABORT-GATE-LINE-00") && text.includes("已停止");
      },
      { timeout: 15_000 },
    )
    .toBe(true);
});
