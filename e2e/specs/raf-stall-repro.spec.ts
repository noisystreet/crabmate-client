import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import {
  installDelayedMockSse,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  frame,
  json,
  textMessageContent,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

// 回归测试（合帧调度已统一到 frontend/src/frame_schedule.rs，#762）：
//
// 桌面壳失焦时 WebKitGTK 不派发 requestAnimationFrame。老实现把「一帧」和 rAF 绑死，
// 再补一个 200 ms 的自愈 Timeout：自愈每次复位去重标志并直接同步，却**不取消**挂起的
// rAF → 失焦期间每个 token 都多挂一个回调，聚焦瞬间同一帧里全部执行（补跑风暴）。
// 现在由 `frame_schedule` 按窗口状态选通道（失焦 / 隐藏走 MessageChannel 宏任务），
// 谁先跑谁把另一条 cancel 掉。此处用可挂起的 rAF 替身模拟失焦窗口，断言三条不变量：
//
//   1. I3 活性：停摆期间气泡照样由兜底路径出现；
//   2. I2 不滞留：停摆期间**不攒**回调（修复前每 200 ms 多挂一个）；
//   3. I4 恢复不放大：恢复后不再补跑。
//
// 替身换的是 `window.requestAnimationFrame` 这个全局函数本身 —— `frame_schedule` 走
// leptos_dom 的 `request_animation_frame_with_handle`，落到同一个函数上，所以仍可拦截。

const SID = "e2e-raf-stall-repro";

interface RafTestHook {
  suspend(): void;
  resume(): void;
  pendingCount(): number;
}

interface FrameLaneStats {
  runs: number;
  coalesced: number;
  stale_skipped: number;
  pending: number;
  flush_now: number;
  channel_raf: number;
  channel_macro: number;
  channel_deferred: number;
}

type FrameStats = Record<string, FrameLaneStats>;

/** 读 `frame_schedule` 的每 lane 读数（e2e 用 debug 构建，`__CM_FRAME_STATS__` 已装）。 */
async function frameStats(page: Page): Promise<FrameStats> {
  return page.evaluate(() => {
    const provider = (
      window as unknown as { __CM_FRAME_STATS__?: () => FrameStats }
    ).__CM_FRAME_STATS__;
    return provider ? provider() : {};
  });
}

/** 取 transcript lane 的读数；没有这条 lane 说明构建 / 装配出了问题，直接红。 */
function transcriptLane(stats: FrameStats): FrameLaneStats {
  const lane = stats.transcript;
  expect(
    lane,
    `读数里应有 transcript lane（实际 ${JSON.stringify(stats)}）`,
  ).toBeTruthy();
  return lane;
}

test("rAF 停摆期间气泡由兜底通道出现，且不攒回调、恢复后不补跑", async ({
  page,
}) => {
  // 1. 注入可挂起的 rAF 替身（页面加载前生效；初始放行，应用正常启动）
  await page.addInitScript(() => {
    const original = window.requestAnimationFrame.bind(window);
    const originalCancel = window.cancelAnimationFrame.bind(window);
    const pending: { id: number; cb: FrameRequestCallback }[] = [];
    let suspended = false;
    let nextId = 1;
    const w = window as unknown as {
      __cmRafTest: {
        suspend(): void;
        resume(): void;
        pendingCount(): number;
      };
    };
    w.__cmRafTest = {
      suspend() {
        suspended = true;
      },
      // 模拟重新聚焦：积压回调在下一真实帧按序补发，此后放行
      resume() {
        suspended = false;
        const queued = pending.splice(0, pending.length);
        for (const { cb } of queued) original(cb);
      },
      pendingCount() {
        return pending.length;
      },
    };
    window.requestAnimationFrame = ((cb: FrameRequestCallback): number => {
      if (suspended) {
        const id = nextId++;
        pending.push({ id, cb });
        return id;
      }
      return original(cb);
    }) as typeof window.requestAnimationFrame;
    window.cancelAnimationFrame = ((handle: number): void => {
      const idx = pending.findIndex((e) => e.id === handle);
      if (idx >= 0) {
        pending.splice(idx, 1);
        return;
      }
      originalCancel(handle);
    }) as typeof window.cancelAnimationFrame;
  });

  // 2. 正常启动 + seed
  await seedSession(page, SID);
  await expect(page.getByTestId(TESTID.chatTuiStreamView)).toBeVisible();

  // 3. mock SSE：4 个事件各延迟 120ms，数据会在停摆窗口内全部到达
  await installDelayedMockSse(
    page,
    [
      frame(1, assistantAnswerPhase()),
      frame(2, textMessageContent("**第一段")),
      frame(3, textMessageContent("，第二段**")),
      frame(4, json({ type: "RUN_FINISHED" })),
    ],
    120,
  );

  // 4. 挂起 rAF（模拟失焦），发送消息
  await page.evaluate(() =>
    (window as unknown as { __cmRafTest: RafTestHook }).__cmRafTest.suspend(),
  );
  await sendMessage(page, "raf 停摆复现");

  // 5. 停摆窗口：SSE 在停摆期间就全部到达（4×120ms≈0.5s），气泡必须由兜底通道出现
  // （回归断言：修复前会卡到 resume 才出现）。等的是「气泡出现」这个信号，不是睡固定时长。
  const transcriptStalled = page.getByTestId(TESTID.chatTuiTranscript);
  await expect(
    transcriptStalled,
    "rAF 停摆期间助手气泡应已由兜底通道出现（不得等到 resume）",
  ).toContainText("第一段", { timeout: 10_000 });

  // 停摆窗口的**前提**也要用真信号等齐（老实现靠睡 3 秒顺带等到）：两段 delta 都已渲染
  // 完毕。否则后到的 delta 会在 `runsBeforeResume` 之后多跑一次合法的兜底 flush，把 I4
  // 的「至多 +1」读成补跑风暴。
  // 别在这里用 `waitForMockSseDone`：它的 `waitForFunction` 默认按 rAF 轮询，而本用例
  // 正把 rAF 挂着（实测等到 20 s 超时）。`expect` 的断言轮询不依赖页面 rAF。
  await expect(transcriptStalled.locator("strong")).toHaveText(
    "第一段，第二段",
    { timeout: 10_000 },
  );

  // 机制证据（I2 不滞留）：兜底跑完会把那条挂起的 rAF 取消掉，队列不该攒一串回调。
  // 修复前：自愈每次复位标志却**不取消** rAF → 停摆期间攒下十几个，且不会自己降回 0。
  // 收紧到 0：一次性 rAF 站点（`scroll_to_bottom` 等）也迁进调度器后，停摆期间不该再
  // 留下任何挂起的合帧回调（兜底跑完会 cancel 掉那一条）。旧实现这里会攒到 3+。
  await expect
    .poll(
      () =>
        page.evaluate(() =>
          (
            window as unknown as { __cmRafTest: RafTestHook }
          ).__cmRafTest.pendingCount(),
        ),
      { timeout: 5_000, message: "停摆期间不得留下挂起的合帧回调" },
    )
    .toBe(0);

  const stalled = transcriptLane(await frameStats(page));
  expect(
    stalled.runs,
    "停摆期间 transcript 同步应由兜底通道跑过至少一次",
  ).toBeGreaterThan(0);
  expect(
    stalled.coalesced,
    "多个 token 应并进已排的那次（不是每帧跑一次）",
  ).toBeGreaterThan(0);

  // 6. 恢复 rAF（模拟重新聚焦）：没有积压回调要补跑（I4）—— 同步次数不再增长
  const runsBeforeResume = stalled.runs;
  await page.evaluate(() =>
    (window as unknown as { __cmRafTest: RafTestHook }).__cmRafTest.resume(),
  );
  const transcript = page.getByTestId(TESTID.chatTuiTranscript);
  await expect(transcript).toContainText("第一段", { timeout: 5000 });
  await expect(transcript).toContainText("raf 停摆复现");
  await expect(transcript.locator("strong")).toHaveText("第一段，第二段", {
    timeout: 10_000,
  });

  // 恢复后等两帧（不是睡 300 ms）：要看的正是「真实帧跑过之后」有没有补跑风暴。
  await page.evaluate(
    () =>
      new Promise<void>((resolve) => {
        requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
      }),
  );
  const resumed = transcriptLane(await frameStats(page));
  expect(
    resumed.runs - runsBeforeResume,
    "恢复后不得出现补跑风暴（I4：至多 1 次）",
  ).toBeLessThanOrEqual(1);

  // I6 收尾 barrier：`RUN_FINISHED` 的收尾点把收尾帧就地跑掉（`flush_now` 涨），
  // 收尾之后不留挂起帧 —— 否则最后一帧会停在通道回调里。
  expect(
    resumed.flush_now,
    "收尾 barrier 应把收尾帧就地跑掉至少一次",
  ).toBeGreaterThan(0);
  expect(resumed.pending, "收尾之后不得留下挂起的收尾帧").toBe(0);
});
