import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import {
  installDelayedMockSse,
  sendMessage,
  seedSession,
  waitForMockSseDone,
} from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  frame,
  json,
  textMessageContent,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

// 通道选择的回归守卫（#762；实现见 `frontend/src/frame_schedule`）。
//
// `raf-stall-repro.spec.ts` 覆盖的是「聚焦 + rAF 停摆」那一条。这里补上另两条 ——
// 「按窗口状态选通道」本身此前只靠读代码，没人断：
//
//   1. 失焦但可见 → `MessageChannel` 宏任务（**不**再排 rAF）；
//   2. hidden / 最小化 → 这次不画（挂起），`visibilitychange` 回来后补一次；
//
// 收尾 barrier（I6：`RUN_FINISHED` 的收尾点把收尾帧就地跑掉、不留挂起）的断言在
// `raf-stall-repro.spec.ts` 末尾（那条流本来就以 `RUN_FINISHED` 收尾）。
//
// 读数来自 `__CM_FRAME_STATS__()`（仅调试构建装配，见 `frame_schedule/web.rs`）。

const SID = "e2e-frame-channel-selection";

interface FrameLaneStats {
  runs: number;
  coalesced: number;
  stale_skipped: number;
  /** 还有挂起未跑的收尾帧（0 / 1）。 */
  pending: number;
  /** 收尾 barrier 真的消费掉挂起帧的次数。 */
  flush_now: number;
  channel_raf: number;
  channel_macro: number;
  channel_deferred: number;
}

type FrameStats = Record<string, FrameLaneStats>;

interface HiddenTestHook {
  set(hidden: boolean): void;
}

/** 读 `frame_schedule` 的每 lane 读数。 */
async function frameStats(page: Page): Promise<FrameStats> {
  return page.evaluate(() => {
    const provider = (
      window as unknown as { __CM_FRAME_STATS__?: () => FrameStats }
    ).__CM_FRAME_STATS__;
    return provider ? provider() : {};
  });
}

/** 取 transcript lane 的读数；没有这条 lane 说明装配出了问题，直接红。 */
function transcriptLane(stats: FrameStats): FrameLaneStats {
  const lane = stats.transcript;
  expect(
    lane,
    `读数里应有 transcript lane（实际 ${JSON.stringify(stats)}）`,
  ).toBeTruthy();
  return lane;
}

/** 4 帧 mock SSE：answer 相 → 两段正文 → `RUN_FINISHED`（与 `raf-stall-repro` 同形）。 */
const SSE_EVENTS = [
  frame(1, assistantAnswerPhase()),
  frame(2, textMessageContent("**第一段")),
  frame(3, textMessageContent("，第二段**")),
  frame(4, json({ type: "RUN_FINISHED" })),
];

test("失焦但可见时改走 MessageChannel 宏任务，不再排 rAF", async ({ page }) => {
  // 「失焦但可见」怎么造：CDP 的 `Emulation.setFocusEmulationEnabled(false)` 在本机实测
  // **不改** `document.hasFocus()`（Playwright 1.66 自带 Chromium，两种取值都还是 true），
  // 所以直接覆盖这个谓词，并补派一个真实的 `blur` 事件 —— 让**事件驱动**的读者
  // （`connection_report` 的 focused 信号）也一致地认为「窗口失焦」，而不是只有调度器
  // 那一处被说成失焦。
  await page.addInitScript(() => {
    Object.defineProperty(Document.prototype, "hasFocus", {
      configurable: true,
      value: () => false,
    });
    window.dispatchEvent(new Event("blur"));
  });

  await seedSession(page, SID);
  await expect(page.getByTestId(TESTID.chatTuiStreamView)).toBeVisible();
  expect(await page.evaluate(() => document.hasFocus())).toBe(false);
  expect(await page.evaluate(() => document.hidden)).toBe(false);

  const before = transcriptLane(await frameStats(page));

  await installDelayedMockSse(page, SSE_EVENTS, 120);
  await sendMessage(page, "失焦通道");

  // 等本轮的两段正文都渲染出来、且 mock 把 4 帧送完（`__cmMockSseDone`）再读
  // 通道读数，不再固定等 2.5s；通道计数取自 `__CM_FRAME_STATS__` 的累计值。
  await expect(page.getByTestId(TESTID.chatTuiTranscript)).toContainText(
    "第二段",
    { timeout: 15_000 },
  );
  await waitForMockSseDone(page);

  const after = transcriptLane(await frameStats(page));
  expect(
    after.channel_macro - before.channel_macro,
    "失焦时请求应走 MessageChannel 宏任务",
  ).toBeGreaterThan(0);
  expect(after.channel_raf - before.channel_raf, "失焦时不得再排 rAF").toBe(0);
});

test("hidden 期间不画（挂起），visibilitychange 回来后补一次", async ({
  page,
}) => {
  // `document.hidden` 没有 CDP 等价物 ⇒ 用 getter 覆盖。只骗应用代码，不影响浏览器自己的
  // 定时器（所以 mock SSE 在 hidden 期间照样送达）。**注意**：`visibility_resume` /
  // `connectivity_recovery` / `connection_report` 也读它 —— 本用例的会话不带活动流，
  // 那些路径只会走 no-op 分支。
  await page.addInitScript(() => {
    let forced: boolean | null = null;
    const original = Object.getOwnPropertyDescriptor(
      Document.prototype,
      "hidden",
    )?.get;
    Object.defineProperty(Document.prototype, "hidden", {
      configurable: true,
      get(this: Document) {
        if (forced === null) return original ? original.call(this) : false;
        return forced;
      },
    });
    (window as unknown as { __cmHiddenTest: HiddenTestHook }).__cmHiddenTest = {
      set(hidden: boolean) {
        forced = hidden;
        document.dispatchEvent(new Event("visibilitychange"));
      },
    };
  });

  await seedSession(page, SID);
  await expect(page.getByTestId(TESTID.chatTuiStreamView)).toBeVisible();

  const setHidden = (hidden: boolean) =>
    page.evaluate(
      (h: boolean) =>
        (
          window as unknown as { __cmHiddenTest: HiddenTestHook }
        ).__cmHiddenTest.set(h),
      hidden,
    );

  await setHidden(true);
  expect(await page.evaluate(() => document.hidden)).toBe(true);
  const before = transcriptLane(await frameStats(page));

  await installDelayedMockSse(page, SSE_EVENTS, 120);
  await sendMessage(page, "隐藏期不画");
  // 隐藏期不画 ⇒ 不能靠 DOM 文本判「流收尾」：等 mock 把 4 帧全送完
  //（`__cmMockSseDone`，与绘制无关）。这样下面「一帧都没跑」的断言覆盖的是
  // **整条流**，而不是「送第一帧之前」那段。
  await waitForMockSseDone(page);

  const hidden = transcriptLane(await frameStats(page));
  expect(
    hidden.runs - before.runs,
    "隐藏期不得画（挂起留给 visibilitychange）",
  ).toBe(0);
  expect(
    hidden.channel_deferred - before.channel_deferred,
    "隐藏期的请求应记在 defer 通道上",
  ).toBeGreaterThan(0);
  expect(hidden.pending, "挂起必须留着，等回到可见补上").toBe(1);
  await expect(page.getByTestId(TESTID.chatTuiTranscript)).not.toContainText(
    "第一段",
  );

  // 回到可见 → visibilitychange → 挂起的那一帧只补跑一次（I4）
  await setHidden(false);
  const transcript = page.getByTestId(TESTID.chatTuiTranscript);
  await expect(transcript).toContainText("第一段");
  // 等收尾 barrier 真的把挂起帧消费掉（`flush_now` 增加），不再固定等 300ms。
  await expect
    .poll(async () => transcriptLane(await frameStats(page)).flush_now, {
      timeout: 5_000,
    })
    .toBeGreaterThan(hidden.flush_now);

  const resumed = transcriptLane(await frameStats(page));
  expect(
    resumed.flush_now - hidden.flush_now,
    "恢复走的是收尾 barrier，且只补跑一次",
  ).toBe(1);
  expect(resumed.pending, "补跑之后不得再挂起").toBe(0);
});
