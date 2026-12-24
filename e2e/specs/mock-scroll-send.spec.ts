/**
 * 发送消息后的自动滚底与「跟读」语义。
 *
 * 由 `victauri_scroll_send.rs`(4) 迁入（#152 Wave 3）。
 *
 * 原用例用 V1 帧造流；这里改用 V2。流式增长的用例走 `installDelayedMockSse`
 * （按 delay 逐帧喂），才能真的观察「流中是否保持贴底」。
 */

import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import {
  seedSession,
  openSessionInRail,
  sendMessage,
  installMockSse,
  installDelayedMockSse,
} from "../fixtures/helpers";
import { assistantAnswerPhase, delta, frame, json } from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

/** 与前端 `STICKY_BOTTOM_THRESHOLD_PX` 对齐（留 4px 容差）。 */
const FOLLOW_GAP_MAX_PX = 84;
const SCROLLER = `[data-testid="${TESTID.chatMessagesScroller}"]`;

function scrollGap(page: Page) {
  return page.evaluate((sel) => {
    const el = document.querySelector(sel) as HTMLElement | null;
    if (!el) return -1;
    return el.scrollHeight - el.scrollTop - el.clientHeight;
  }, SCROLLER);
}

function atBottom(page: Page) {
  return page.evaluate((sel) => {
    const el = document.querySelector(sel) as HTMLElement | null;
    if (!el) return false;
    const max = el.scrollHeight - el.clientHeight;
    // 内容不足以滚动时（max <= 0）本就「在底部」，不能判 false
    return max <= 0 || el.scrollTop >= max - 4;
  }, SCROLLER);
}

/**
 * 在页面里装「跟读」监视器：每帧（rAF）采一次距底 gap，只统计流式期间（最后一段
 * `STREAM-E2E-LINE-27` 还没进 DOM 之前）的样本，`stop()` 返回 `{ maxGap, samples }`。
 *
 * 为什么在页面里采、而不是从 Node 逐次 `evaluate`：CI 慢机上主线程一次往返要排
 * 0.3–5 s（#776 的 trace 实测 `scrollGap` 2.2 s、读 `innerText` 4.9 s），采样循环
 * 追不上 35 ms/帧的 mock 流 —— 越落后越读不到新文本，最后 5 s 的 poll 预算被单次
 * 读数吃光就假红。页面内采样一帧一次，与 Node 快慢无关。
 */
async function installFollowMonitor(page: Page) {
  await page.evaluate(() => {
    const state = globalThis as typeof globalThis & {
      __cmFollowStop?: () => { maxGap: number; samples: number };
    };
    const scroller = () =>
      document.querySelector<HTMLElement>(
        '[data-testid="chat-messages-scroller"]',
      );
    let maxGap = -1;
    let samples = 0;
    let running = true;
    const tick = () => {
      if (!running) return;
      const el = scroller();
      if (el) {
        const gap = el.scrollHeight - el.scrollTop - el.clientHeight;
        samples += 1;
        if (gap > maxGap) maxGap = gap;
        // 最后一段到了：之后再采就不再是「流式跟读」了。
        if ((document.body.textContent ?? "").includes("STREAM-E2E-LINE-27")) {
          running = false;
          return;
        }
      }
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    state.__cmFollowStop = () => {
      running = false;
      return { maxGap, samples };
    };
  });
}

/** 播种 N 条消息，撑出可滚动区域。 */
async function seedScrollable(page: Page, sid: string, count: number) {
  const messages = Array.from({ length: count }, (_, i) => ({
    id: `m_${i}`,
    role: "user",
    text: `scroll-test-line-${i}`,
  }));
  await seedSession(page, sid, { session: { messages } });
  await openSessionInRail(page, sid);
}

/** 多段 delta 的帧序列（每帧一条，交给 delay 版 mock 逐帧喂）。 */
function multiChunkFrames(count: number): string[] {
  const frames = [frame(null, assistantAnswerPhase())];
  for (let i = 0; i < count; i += 1) {
    const n = String(i).padStart(2, "0");
    // 每帧都写得足够长：内容撑不满视口时根本没有可滚动距离，
    // 「是否贴底」「是否滚离」都失去意义（那会让断言假绿/假红）。
    const filler = "padding for scroll follow growth ".repeat(6);
    frames.push(`data: STREAM-E2E-LINE-${n} ${filler}\n\n`);
  }
  frames.push(`data: {"type":"RUN_FINISHED"}\n\n`);
  return frames;
}

test("已有消息的会话里发送新消息会滚到底", async ({ page }) => {
  await seedScrollable(page, "s_e2e_scroll_send", 60);

  await installMockSse(
    page,
    [
      frame(1, assistantAnswerPhase()),
      frame(2, delta("Hello from E2E scroll test.")),
      frame(3, json({ type: "RUN_FINISHED" })),
    ].join(""),
  );

  // 先滚离底部。**必须用真实滚轮**：产品刻意不用「scrollTop 下降」判上滑
  // （见 `scroll_shell::on_messages_stick_scroll_event` 的注释 —— DOM 重写会误关跟底），
  // 解除贴底只有「向上滚轮」与「指针拖离」两条路。所以程序化 `scrollTo(0, 0)` 并不解除
  // 贴底：水合稍慢时下一次 rAF 就把视图 snap 回底部，断言 `scrollTop === 0` 会一直读到底部
  // 位置（CI 曾因此偶发红，15s 轮询恒为非零）。
  const box = await page.locator(SCROLLER).boundingBox();
  expect(box).not.toBeNull();
  await page.mouse.move(box!.x + box!.width / 2, box!.y + box!.height / 2);
  await page.mouse.wheel(0, -600);
  // 断言「已脱离底部」而不是「滚到顶」：滚轮的滚动量取决于内容高度，钉死 scrollTop
  // 等于把视口高度也钉死，换个字体/行高就假红。语义要的正是「离底超过阈值」。
  await expect.poll(() => scrollGap(page)).toBeGreaterThan(FOLLOW_GAP_MAX_PX);

  await sendMessage(page, "e2e scroll send test");

  await expect(
    page.getByText("Hello from E2E scroll test.").first(),
  ).toBeVisible();
  await expect.poll(() => atBottom(page)).toBe(true);
});

test("空会话发送首条消息也会滚到底", async ({ page }) => {
  await seedSession(page, "s_e2e_empty");

  await installMockSse(
    page,
    [
      frame(1, assistantAnswerPhase()),
      frame(2, delta("First message reply.")),
      frame(3, json({ type: "RUN_FINISHED" })),
    ].join(""),
  );

  await sendMessage(page, "first message");

  await expect(page.getByText("First message reply.").first()).toBeVisible();
  await expect.poll(() => atBottom(page)).toBe(true);
});

test("流式增长时始终保持在跟读阈值内", async ({ page }) => {
  await seedSession(page, "s_e2e_stream_follow");

  await installDelayedMockSse(page, multiChunkFrames(28), 35);

  await sendMessage(page, "stream follow e2e");

  await expect(page.getByText(/STREAM-E2E-LINE-00/).first()).toBeVisible();

  // 流式过程中反复采样：距底不得超过跟读阈值。采样在**页面里**每帧一次
  // （`installFollowMonitor`），不再从 Node 一轮一轮读文本 —— 那是上一版的写法，
  // CI 慢机上就撞上了（#776）。
  // 收尾等「最后一段进了 DOM」这一个信号，给足预算：CI 上每渲染一帧约 0.5 s，
  // mock 的 35 ms 定时器链会被主线程拖到十几秒（绿的那轮同一用例也要 14.7 s）。
  await installFollowMonitor(page);
  await expect(page.locator(SCROLLER)).toContainText("STREAM-E2E-LINE-27", {
    timeout: 60_000,
  });

  const follow = await page.evaluate(() =>
    (
      globalThis as typeof globalThis & {
        __cmFollowStop?: () => { maxGap: number; samples: number };
      }
    ).__cmFollowStop?.(),
  );
  expect(follow, "follow monitor must be installed").toBeDefined();
  expect(follow!.samples, "应采到足够多帧").toBeGreaterThan(4);
  expect(
    follow!.maxGap,
    `流式期间距底不得超过 ${FOLLOW_GAP_MAX_PX}px（maxGap=${follow!.maxGap}，samples=${follow!.samples}）`,
  ).toBeLessThanOrEqual(FOLLOW_GAP_MAX_PX);

  await expect.poll(() => atBottom(page), { timeout: 20_000 }).toBe(true);
});

test("流式中上滚后不再强制跟底", async ({ page }) => {
  await seedSession(page, "s_e2e_stream_wheel");

  // 放慢每帧，留出「上滚 → 后续 delta 继续来」的时间窗
  await installDelayedMockSse(page, multiChunkFrames(28), 120);

  await sendMessage(page, "wheel disengage e2e");

  await expect(page.getByText(/STREAM-E2E-LINE-05/).first()).toBeVisible();

  // 流式中上滚
  await page.evaluate((sel) => {
    (document.querySelector(sel) as HTMLElement | null)?.dispatchEvent(
      new WheelEvent("wheel", {
        deltaY: -160,
        bubbles: true,
        cancelable: true,
      }),
    );
  }, SCROLLER);
  // 不睡固定时长：下面等 `STREAM-E2E-LINE-20` 可见，本身就是「后续 delta 继续到达」的信号。
  await expect(page.getByText(/STREAM-E2E-LINE-20/).first()).toBeVisible();

  const gap = await scrollGap(page);
  expect(gap, "上滚后应与 live edge 脱开（不再强制跟底）").toBeGreaterThan(
    FOLLOW_GAP_MAX_PX,
  );
});
