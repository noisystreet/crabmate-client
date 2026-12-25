/**
 * 复现 Tauri/Web TUI 流式过程中「正文先出现 → 短暂消失 → 再出现」的闪烁。
 *
 * 监控目标：
 * 1. 工具边界后已定稿的 MARKER_A（ready 段）DOM 节点不得消失/清空；
 * 2. 流式 MARKER_B 一旦首次出现，采样期内不得出现「可见→不可见→可见」回跳；
 * 3. on_done 后延迟 hydrate（故意换 id / 扁平消息）不应造成 MARKER_A/B 文本空窗。
 *
 * 选择器走默认主列 TUI transcript（与 Tauri 同源），不用旧气泡 chat-message-row。
 * 页面内监控 harness 在 `fixtures/flicker_harness.ts`（#776 P2 拆 spec 时抽出）。
 */
import { test, expect } from "../fixtures/diagnostics";
import {
  installFlickerHarnessScript,
  type FlickerMonitor,
} from "../fixtures/flicker_harness";
import { sendMessage, waitForDomQuiet } from "../fixtures/helpers";
import {
  assistantAnswerPhase,
  conversationSaved,
  delta,
  frame,
  runFinished,
  toolCallResult,
  toolCallStart,
  turnSegmentStart,
  turnToolPhaseEnd,
} from "../fixtures/sse";
import { TESTID } from "../fixtures/testids";

const STREAM_CHUNK_DELAY_MS = 280;
const HYDRATE_DELAY_MS = 450;
const SAMPLE_MS = 8;
const MARKER_A = "MARKER_A_READY_SEGMENT";
const MARKER_B_PREFIX = "MARKER_B_LIVE";
const MARKER_B_FULL = "MARKER_B_LIVE_FINAL";
const CONV_ID = "e2e-tui-stream-flicker";

const SSE_CHUNKS = [
  frame(1, assistantAnswerPhase()),
  frame(2, delta(MARKER_A)),
  frame(
    3,
    toolCallStart({ toolCallId: "t1", name: "list_tree", summary: "列出目录" }),
  ),
  frame(
    4,
    toolCallResult({
      toolCallId: "t1",
      content: "empty",
      metadata: { name: "list_tree", ok: true, summary: "列出目录" },
    }),
  ),
  frame(5, turnToolPhaseEnd()),
  frame(6, turnSegmentStart({ segmentId: "seg-2", kind: "answer" })),
  frame(7, assistantAnswerPhase()),
  frame(8, delta(MARKER_B_PREFIX)),
  frame(9, delta("_FINAL")),
  frame(10, runFinished()),
  frame(11, conversationSaved({ revision: 1 })),
];

test("TUI stream text must not disappear after first paint (incl. delayed hydrate)", async ({
  page,
  seed,
}) => {
  await page.addInitScript(installFlickerHarnessScript, {
    chunks: SSE_CHUNKS,
    delayMs: STREAM_CHUNK_DELAY_MS,
    hydrateDelayMs: HYDRATE_DELAY_MS,
    convId: CONV_ID,
    markerA: MARKER_A,
    markerBFull: MARKER_B_FULL,
    markerBPrefix: MARKER_B_PREFIX,
    sampleMs: SAMPLE_MS,
  });

  await seed(`s_e2e_tui_flicker_${Date.now()}`);
  await expect(page.getByTestId(TESTID.chatTuiStreamView)).toBeVisible();

  await page.evaluate(() => {
    const g = globalThis as typeof globalThis & {
      __cmInstallFlickerMonitor?: () => void;
    };
    g.__cmInstallFlickerMonitor?.();
  });

  await sendMessage(page, "复现流式闪烁");

  // MARKER_A 定稿后冻结 DOM id
  await page.waitForFunction(
    (marker) => {
      const sections = [
        ...document.querySelectorAll<HTMLElement>(
          "section.chat-tui-turn[data-tui-msg-id]",
        ),
      ];
      return sections.some(
        (s) =>
          (s.innerText ?? "").includes(marker) &&
          s.getAttribute("data-tui-live") !== "1",
      );
    },
    MARKER_A,
    { timeout: 20_000 },
  );
  await page.evaluate((marker) => {
    const state = globalThis as typeof globalThis & {
      __cmFlickerMonitor?: FlickerMonitor;
    };
    state.__cmFlickerMonitor?.freezeReady(marker);
  }, MARKER_A);

  await expect(page.getByTestId(TESTID.chatTuiTranscript)).toContainText(
    MARKER_B_FULL,
    { timeout: 25_000 },
  );
  await expect(page.getByTestId(TESTID.statusBar)).toContainText("就绪", {
    timeout: 20_000,
  });

  // 收尾等两个信号（此前是 `waitForTimeout(HYDRATE_DELAY_MS + 800)`，把「延迟 hydrate
  // 到底跑没跑完」交给猜时长）：hydrate 的响应已交回页面 → transcript 连续 8 帧没变，
  // 这时才停 monitor —— hydrate 引发的重绘正好落在这段采样窗口里。
  await page.waitForFunction(
    () =>
      (globalThis as typeof globalThis & { __cmHydrateResolved?: boolean })
        .__cmHydrateResolved === true,
    undefined,
    { timeout: 20_000 },
  );
  await waitForDomQuiet(page, `[data-testid="${TESTID.chatTuiTranscript}"]`);
  await page.evaluate(
    () =>
      new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      ),
  );

  const result = await page.evaluate(() => {
    const state = globalThis as typeof globalThis & {
      __cmFlickerMonitor?: FlickerMonitor;
    };
    const monitor = state.__cmFlickerMonitor;
    if (!monitor) throw new Error("flicker monitor not installed");
    return monitor.stop();
  });

  const visibilityTrace = result.samples
    .filter((s) => s.a || s.b || s.chunkIndex >= 1)
    .filter((_, i) => i % 5 === 0)
    .slice(0, 50)
    .map((s) => `${s.tMs}ms#${s.chunkIndex}:A=${s.a ? 1 : 0}/B=${s.b ? 1 : 0}`)
    .join(" | ");

  expect(
    result.disappears,
    `ready DOM disappeared: ${JSON.stringify(result.disappears)}; rebuilds=${result.fullRebuilds}; hydrateFetches=${result.hydrateFetches}; trace=${visibilityTrace}`,
  ).toEqual([]);

  expect(
    result.gaps,
    `text flickered off after first paint: ${JSON.stringify(result.gaps)}; rebuilds=${result.fullRebuilds}; hydrateFetches=${result.hydrateFetches}; trace=${visibilityTrace}`,
  ).toEqual([]);

  expect(result.frozen.length).toBeGreaterThanOrEqual(1);
  // 确认 conversation_saved 后确实拉了水合（否则 hydrate 竞态未被覆盖）
  expect(
    result.hydrateFetches,
    `expected hydrate GET; rebuilds=${result.fullRebuilds}; trace=${visibilityTrace}`,
  ).toBeGreaterThanOrEqual(1);

  // 最终仍应可见两段正文
  await expect(page.getByTestId(TESTID.chatTuiTranscript)).toContainText(
    MARKER_A,
  );
  await expect(page.getByTestId(TESTID.chatTuiTranscript)).toContainText(
    MARKER_B_FULL,
  );
});

test("harness detects forced transcript blanking (control)", async ({
  page,
  seed,
}) => {
  await page.addInitScript(() => {
    Object.defineProperty(globalThis, "__TAURI_INTERNALS__", {
      configurable: true,
      value: { invoke: () => Promise.resolve(null) },
    });
  });
  await seed(`s_e2e_flicker_ctrl_${Date.now()}`);
  await expect(page.getByTestId(TESTID.chatTuiTranscript)).toBeVisible();

  const forced = await page.evaluate(() => {
    const root = document.querySelector<HTMLElement>(
      '[data-testid="chat-tui-transcript"]',
    );
    if (!root) throw new Error("no transcript");
    const marker = "FORCED_MARKER_VISIBLE";
    root.innerHTML = `<section class="chat-tui-turn" data-tui-msg-id="x1">${marker}</section>`;
    const seen = root.innerText.includes(marker);
    root.innerHTML = `<section class="chat-tui-turn" data-tui-msg-id="x2"></section>`;
    const midMissing = !root.innerText.includes(marker);
    root.innerHTML = `<section class="chat-tui-turn" data-tui-msg-id="x3">${marker}</section>`;
    const back = root.innerText.includes(marker);
    return { seen, midMissing, back };
  });

  expect(forced.seen).toBe(true);
  expect(forced.midMissing).toBe(true);
  expect(forced.back).toBe(true);
});
