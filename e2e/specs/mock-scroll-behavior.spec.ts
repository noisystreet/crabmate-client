import { test, expect } from "../fixtures/diagnostics";
import { Page } from "@playwright/test";
import {
  installDelayedMockSse,
  openSessionInRail,
  seedSession,
  sendMessage,
  waitForText,
} from "../fixtures/helpers";

const FINAL_MARKER = "scroll-stream-final-marker";

/**
 * 造一个「足够长、可滚动」的会话。
 *
 * 不能用浏览器内手写 fetch 去 PUT sessions：`/user-data/*` 要 Web API Bearer，
 * 手写 fetch 一律 401，sessions 根本没写进 serve —— 会话是空的，消息区没有可滚动
 * 高度，`scrollGapPx` 就恒为 0，看上去像「滚动行为坏了」。
 * `seedSession` 走 `page.request.put`（自带 Bearer），并在 goto 之前写入。
 */
async function seedScrollableSession(page: Page, sid: string, count = 50) {
  const messages = Array.from({ length: count }, (_, index) => ({
    id: `m_${index}`,
    role: index % 2 === 0 ? "user" : "assistant",
    text: `scroll-test-line-${index}`,
  }));
  await seedSession(page, sid, {
    sessions: [{ id: sid, title: "E2E scroll", messages }],
  });
  await openSessionInRail(page, sid);
}

async function prepareScrollableSession(page: Page, prefix: string) {
  await seedScrollableSession(page, `${prefix}_${Date.now()}`);
}

function buildLongSseEvents(chunkCount = 100): string[] {
  const events = [
    'id: 1\ndata: {"type":"CUSTOM","customType":"assistant_answer_phase"}\n\n',
  ];
  for (let index = 0; index < chunkCount; index += 1) {
    const suffix = index === chunkCount - 1 ? FINAL_MARKER : "";
    const chunkId = index.toString().padStart(3, "0");
    const delta =
      `stream-chunk-${chunkId}：这是一段用于验证长内容滚动稳定性的文本，` +
      `包含足够多的字符使消息区域持续增高。${suffix}\n`;
    events.push(
      `id: ${index + 2}\ndata: ${JSON.stringify({
        type: "TEXT_MESSAGE_CONTENT",
        delta,
      })}\n\n`,
    );
  }
  events.push(`id: ${chunkCount + 2}\ndata: {"type":"RUN_FINISHED"}\n\n`);
  return events;
}

async function scrollGapPx(page: Page): Promise<number> {
  return page.evaluate(() => {
    const element = document.querySelector(
      '[data-testid="chat-messages-scroller"]',
    );
    if (!element) return -1;
    return element.scrollHeight - element.scrollTop - element.clientHeight;
  });
}

async function waitForScrollToBottom(page: Page, timeoutMs = 5_000) {
  await page.waitForFunction(
    () => {
      const element = document.querySelector(
        '[data-testid="chat-messages-scroller"]',
      );
      if (!element) return false;
      const gap =
        element.scrollHeight - element.scrollTop - element.clientHeight;
      return gap >= 0 && gap <= 4;
    },
    undefined,
    { timeout: timeoutMs },
  );
}

/** 等浏览器走一帧（rAF）：用「一帧」排拍，不用墙钟睡眠。 */
async function nextFrame(page: Page) {
  await page.evaluate(
    () =>
      new Promise<void>((resolve) => requestAnimationFrame(() => resolve())),
  );
}

/** 滚动容器的 scrollHeight（几何读数）。 */
async function scrollerHeight(page: Page): Promise<number> {
  return page.evaluate(() => {
    const element = document.querySelector(
      '[data-testid="chat-messages-scroller"]',
    );
    return element ? element.scrollHeight : -1;
  });
}

/**
 * 等滚动容器的高度连续 `stableFrames` 帧不变 —— 终态 Markdown 排版落定。
 * 用「连续多少帧没变」表达稳定，而不是固定等一段墙钟。
 */
async function waitForLayoutQuiet(
  page: Page,
  stableFrames = 8,
  timeoutMs = 5_000,
) {
  await page.waitForFunction(
    (need: number) => {
      const w = window as unknown as {
        __cmScrollHeightQuiet?: { h: number; n: number };
      };
      const element = document.querySelector(
        '[data-testid="chat-messages-scroller"]',
      );
      const h = element ? element.scrollHeight : -1;
      const prev = w.__cmScrollHeightQuiet;
      const next = prev && prev.h === h ? { h, n: prev.n + 1 } : { h, n: 0 };
      w.__cmScrollHeightQuiet = next;
      return next.n >= need;
    },
    stableFrames,
    { timeout: timeoutMs },
  );
}

async function scrollUp(page: Page, pixels = 320) {
  await page.evaluate((distance) => {
    const element = document.querySelector(
      '[data-testid="chat-messages-scroller"]',
    );
    if (!element) return;
    element.dispatchEvent(
      new WheelEvent("wheel", {
        deltaY: -distance,
        bubbles: true,
        cancelable: true,
      }),
    );
    element.scrollTop = Math.max(0, element.scrollTop - distance);
  }, pixels);
}

async function dragScrollbarUp(page: Page, pixels = 320) {
  await page.evaluate((distance) => {
    const element = document.querySelector(
      '[data-testid="chat-messages-scroller"]',
    );
    if (!element) return;
    element.dispatchEvent(
      new PointerEvent("pointerdown", {
        bubbles: true,
        button: 0,
        buttons: 1,
        pointerId: 1,
        isPrimary: true,
      }),
    );
    // 与 pointer 双保险：向上滚轮同步 unpin（Observe/指针竞态时仍关跟底）
    element.dispatchEvent(
      new WheelEvent("wheel", {
        deltaY: -distance,
        bubbles: true,
        cancelable: true,
      }),
    );
    element.scrollTop = Math.max(0, element.scrollTop - distance);
    element.dispatchEvent(new Event("scroll", { bubbles: true }));
  }, pixels);
  // 按住 → 松手之间过一帧：`pointer_scroll_active` 在 pointerdown 里同步置位
  //（`frontend/src/app/chat/column.rs`），一帧足够让 rAF / IntersectionObserver
  // 那侧观察到；再派 pointerup 才是「按住拖动 → 松手」的真实时序。
  await nextFrame(page);
  await page.evaluate(() => {
    document
      .querySelector('[data-testid="chat-messages-scroller"]')
      ?.dispatchEvent(
        new PointerEvent("pointerup", {
          bubbles: true,
          button: 0,
          buttons: 0,
          pointerId: 1,
          isPrimary: true,
        }),
      );
  });
}

async function waitForStreamDone(page: Page) {
  await waitForText(page, FINAL_MARKER);
  await expect(page.locator('[data-testid="status-bar"]')).toContainText(
    "就绪",
  );
  // 终态 Markdown 的收尾排版是异步的：等滚动容器高度连续几帧不变再读几何量，
  // 不再固定等一段墙钟（原先这里等 200ms）。
  await waitForLayoutQuiet(page);
}

test("长内容分批生成过程中持续贴底且终态 Markdown 不上跳", async ({ page }) => {
  await prepareScrollableSession(page, "s_e2e_scroll_long");
  await installDelayedMockSse(page, buildLongSseEvents(), 50);
  await sendMessage(page, "long streaming scroll test");

  await page.evaluate(() => {
    const samples: Array<{
      at: number;
      gap: number;
      scrollHeight: number;
      scrollTop: number;
    }> = [];
    const timer = window.setInterval(() => {
      const element = document.querySelector(
        '[data-testid="chat-messages-scroller"]',
      );
      if (element) {
        samples.push({
          at: performance.now(),
          gap: element.scrollHeight - element.scrollTop - element.clientHeight,
          scrollHeight: element.scrollHeight,
          scrollTop: element.scrollTop,
        });
      }
    }, 10);
    Object.assign(window, { __scrollProbe: { samples, timer } });
  });

  await waitForStreamDone(page);
  const samples = await page.evaluate(() => {
    const probe = (
      window as typeof window & {
        __scrollProbe?: {
          samples: Array<{
            at: number;
            gap: number;
            scrollHeight: number;
            scrollTop: number;
          }>;
          timer: number;
        };
      }
    ).__scrollProbe;
    if (!probe) return [];
    window.clearInterval(probe.timer);
    return probe.samples;
  });

  expect(samples.length).toBeGreaterThan(20);
  const first = samples[0]!;
  const last = samples.at(-1)!;
  expect(last.scrollHeight - first.scrollHeight).toBeGreaterThan(1_000);
  expect(last.scrollTop - first.scrollTop).toBeGreaterThan(1_000);
  const firstBottomIndex = samples.findIndex((sample) => sample.gap <= 4);
  expect(firstBottomIndex).toBeGreaterThanOrEqual(0);
  expect(samples[firstBottomIndex]!.at - first.at).toBeLessThan(500);
  const followingSamples = samples.slice(firstBottomIndex);
  let badGapStartedAt: number | undefined;
  let longestBadGapMs = 0;
  for (const sample of followingSamples) {
    if (sample.gap > 16) {
      badGapStartedAt ??= sample.at;
    } else if (badGapStartedAt !== undefined) {
      longestBadGapMs = Math.max(longestBadGapMs, sample.at - badGapStartedAt);
      badGapStartedAt = undefined;
    }
  }
  if (badGapStartedAt !== undefined) {
    longestBadGapMs = Math.max(longestBadGapMs, last.at - badGapStartedAt);
  }
  expect(longestBadGapMs).toBeLessThanOrEqual(200);
  await waitForScrollToBottom(page);
});

test("用户在生成期间上滚后不会被已排队的滚底任务拉回", async ({ page }) => {
  await prepareScrollableSession(page, "s_e2e_scroll_disengage");
  await installDelayedMockSse(page, buildLongSseEvents(), 30);
  await sendMessage(page, "disengage streaming scroll test");
  await waitForText(page, "stream-chunk-003：");
  await waitForScrollToBottom(page);

  await scrollUp(page);
  expect(await scrollGapPx(page)).toBeGreaterThan(100);
  await waitForStreamDone(page);

  expect(await scrollGapPx(page)).toBeGreaterThan(100);
});

test("用户在生成期间拖动滚动条离底后保持当前位置", async ({ page }) => {
  await prepareScrollableSession(page, "s_e2e_scroll_drag");
  await installDelayedMockSse(page, buildLongSseEvents(), 30);
  await sendMessage(page, "drag streaming scroll test");
  await waitForText(page, "stream-chunk-003：");
  await waitForScrollToBottom(page);

  await dragScrollbarUp(page);
  expect(await scrollGapPx(page)).toBeGreaterThan(100);
  await waitForStreamDone(page);

  expect(await scrollGapPx(page)).toBeGreaterThan(100);
});

test("生成期间手动滚回底部后 Observer 恢复自动跟随", async ({ page }) => {
  await prepareScrollableSession(page, "s_e2e_scroll_resume");
  await installDelayedMockSse(page, buildLongSseEvents(120), 30);
  await sendMessage(page, "resume streaming scroll test");
  await waitForText(page, "stream-chunk-003：");
  await waitForScrollToBottom(page);

  await scrollUp(page);
  expect(await scrollGapPx(page)).toBeGreaterThan(100);
  await page.evaluate(() => {
    const element = document.querySelector(
      '[data-testid="chat-messages-scroller"]',
    );
    if (element) element.scrollTop = element.scrollHeight;
  });
  await waitForScrollToBottom(page);
  // 滚回底部后 Observer 应重新接管跟随：等下一段 delta 把内容撑高，再确认仍然贴底
  //（原先这里是固定等 150ms —— 只能证明「过了 150ms」，不能证明接管了）。
  const heightBeforeResume = await scrollerHeight(page);
  await page.waitForFunction(
    (prev: number) => {
      const element = document.querySelector(
        '[data-testid="chat-messages-scroller"]',
      );
      return !!element && element.scrollHeight > prev;
    },
    heightBeforeResume,
    { timeout: 5_000 },
  );
  await waitForScrollToBottom(page);

  await waitForStreamDone(page);
  await waitForScrollToBottom(page);
});

test("生成完成后的延迟布局增高仍自动对齐最新消息末尾", async ({ page }) => {
  await prepareScrollableSession(page, "s_e2e_scroll_late_layout");
  await installDelayedMockSse(page, buildLongSseEvents(20), 20);
  await sendMessage(page, "late layout scroll test");
  await waitForStreamDone(page);
  await waitForScrollToBottom(page);

  const heightBefore = await page.evaluate(() => {
    const scroller = document.querySelector(
      '[data-testid="chat-messages-scroller"]',
    );
    const content = document.querySelector(".messages-inner");
    if (!scroller || !content) return -1;
    const before = scroller.scrollHeight;
    const spacer = document.createElement("div");
    spacer.dataset.testid = "late-layout-spacer";
    spacer.style.height = "600px";
    spacer.style.flex = "0 0 600px";
    content.append(spacer);
    return before;
  });

  expect(heightBefore).toBeGreaterThan(0);
  await page.waitForFunction((previousHeight) => {
    const scroller = document.querySelector(
      '[data-testid="chat-messages-scroller"]',
    );
    if (!scroller || scroller.scrollHeight < previousHeight + 500) {
      return false;
    }
    const gap =
      scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
    return gap >= 0 && gap <= 4;
  }, heightBefore);
});

function buildToolHeavySseEvents(): string[] {
  const longToolBody = Array.from(
    { length: 40 },
    (_, i) =>
      `tool-out-line-${i.toString().padStart(2, "0")}: ${"x".repeat(80)}`,
  ).join("\n");
  const events = [
    'id: 1\ndata: {"type":"CUSTOM","customType":"assistant_answer_phase"}\n\n',
    `id: 2\ndata: ${JSON.stringify({
      type: "TEXT_MESSAGE_CONTENT",
      delta: "先说一句，随后调用工具。\n",
    })}\n\n`,
    'id: 3\ndata: {"type":"TOOL_CALL_START","toolCallId":"tc-scroll-1","name":"read_file","summary":"读取大文件"}\n\n',
    'id: 4\ndata: {"type":"CUSTOM","customType":"tool_running","data":{"running":true}}\n\n',
  ];
  // 多段 partial TOOL_CALL_RESULT → tool_output_chunks，触发工具 body 反复 ReplaceAll
  for (let i = 0; i < 12; i += 1) {
    const chunk = `chunk-${i} ${"y".repeat(120)}\n`;
    events.push(
      `id: ${5 + i}\ndata: ${JSON.stringify({
        type: "TOOL_CALL_RESULT",
        toolCallId: "tc-scroll-1",
        content: chunk,
        metadata: {
          name: "read_file",
          partial: true,
          seq: i,
        },
      })}\n\n`,
    );
  }
  events.push(
    `id: 20\ndata: ${JSON.stringify({
      type: "TOOL_CALL_RESULT",
      toolCallId: "tc-scroll-1",
      content: longToolBody,
      metadata: {
        name: "read_file",
        ok: true,
        summary: "读取成功",
      },
    })}\n\n`,
  );
  events.push(
    'id: 21\ndata: {"type":"CUSTOM","customType":"turn_tool_phase_end","data":{"phase":"tool_end"}}\n\n',
  );
  events.push(
    'id: 22\ndata: {"type":"CUSTOM","customType":"assistant_answer_phase"}\n\n',
  );
  for (let i = 0; i < 30; i += 1) {
    const suffix = i === 29 ? FINAL_MARKER : "";
    events.push(
      `id: ${23 + i}\ndata: ${JSON.stringify({
        type: "TEXT_MESSAGE_CONTENT",
        delta: `after-tool-${i}: 工具后继续流式增高。${suffix}\n`,
      })}\n\n`,
    );
  }
  events.push('id: 60\ndata: {"type":"RUN_FINISHED"}\n\n');
  return events;
}

test("含工具调用与输出 chunk 时仍保持跟底", async ({ page }) => {
  await prepareScrollableSession(page, "s_e2e_scroll_tool");
  await installDelayedMockSse(page, buildToolHeavySseEvents(), 40);
  await sendMessage(page, "tool streaming scroll test");
  await waitForText(page, "先说一句，随后调用工具");
  await waitForScrollToBottom(page);

  await expect(page.getByTestId("chat-tui-tool-process")).toBeVisible({
    timeout: 10_000,
  });
  // 工具过程更新期间 gap 不应长期偏离底部
  await expect
    .poll(async () => scrollGapPx(page), { timeout: 8_000 })
    .toBeLessThanOrEqual(24);

  await waitForText(page, FINAL_MARKER, 20_000);
  await waitForScrollToBottom(page);
  expect(await scrollGapPx(page)).toBeLessThanOrEqual(4);
});
