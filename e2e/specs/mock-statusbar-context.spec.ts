/**
 * Mock SSE 端到端测试：状态栏「会话」上下文用量百分比
 *
 * 目的：用确定性 mock 数据验证底栏同口径展示，取代原真实 LLM 用例
 * （`real-llm-statusbar-context.spec.ts`，已删除）——
 *   1. 单轮快照后，状态栏芯片的**主读数**是实测占比（整数 `4%`）、**次读数**是
 *      `used / max`（`40.0k / 1000k`，见 `context_chip_readings`），
 *      used = used_input_tokens（含固定开销），max = **上下文窗口**（产品口径：本机设置上限
 *      优先 → `/status`；见 `pinStatusContextWindow`）；
 *   2. 同一用量下换小窗口，使占比 >30%，证明前端无 30% 上限；
 *   3. 20 轮会话（中途 message 回落）下显示值单调不减（用量水位），且百分比恒等于 used/max。
 *
 * 窗口在这里是**显式输入**：真实 `serve` 报的是它自己模型的窗口（1M），与本 spec 要验证的
 * 「同一用量换小窗口」无关，所以每个用例都先 pin `/status` 的 `llm_context_tokens`。
 *
 * 数据来源：RUN_FINISHED 帧携带的 `tiktokenPromptTokens`（与真实服务端同形）写入
 * `chat.conversation_prompt_tokens`；`x-conversation-id` 头先建立绑定会话的
 * `server_conversation_id`，快照才能挂到当前活动会话上。
 *
 * 运行方式（前置：`cargo run -- serve` 在 127.0.0.1:8080 运行；无需 API_KEY）：
 *   cd e2e && npx playwright test specs/mock-statusbar-context.spec.ts
 */

import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import { stubJson } from "../fixtures/http";
import {
  MOCK_SSE_CORS_EXPOSE,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";
import { numbered, sseBody } from "../fixtures/sse";

const CONTEXT_CHIP_SELECTOR = '[data-testid="status-bar"] .status-chip-context';
/** 主读数：整数占比（如 `62%`）；估算基线带 `~`，上限未知时改为 tokens 文本。 */
const CONTEXT_VALUE_SELECTOR = `${CONTEXT_CHIP_SELECTOR} .status-chip-value`;
/** 次读数：`[~]used / cap`（`context_tokens_text`）；上限未知时不渲染这个 span。 */
const CONTEXT_TOTAL_SELECTOR = `${CONTEXT_CHIP_SELECTOR} .status-context-total`;
const CONTEXT_METER_SELECTOR =
  '[data-testid="status-bar"] .status-context-meter';

/**
 * 显示比例允许的误差：主读数是**整数**百分比（`{:.0}%`，见 `context_axis_pct_text`），
 * 故 `pct` 与 `used / cap * 100` 之差最多 0.5；再留余量给 `N.Nk` 的千位舍入。
 */
const PCT_TOLERANCE = 0.6;

type ContextReading = {
  raw: string;
  estimate: boolean;
  /** used = used_input_tokens（含固定开销，已含用量水位）。 */
  used: number;
  /** max = 上下文窗口（状态栏分母；本机设置上限优先 → `/status`）。 */
  cap: number;
  /** used / max * 100。 */
  pct: number;
};

/** 单轮 mock 的 token 快照参数。 */
type TurnTokens = {
  /** used_input_tokens（含固定开销）。 */
  used: number;
  /** 服务端原始 max_input_tokens。 */
  maxInput: number;
  /** message_tokens（会话内容主体）。 */
  message: number;
  attachment?: number;
  /** 助手正文（非 JSON，按正文增量处理）。 */
  answer: string;
  /** 本轮中途注入的 `context_trim` 事件 `after_tokens`（服务端压缩 / 裁剪后的 used_input_tokens）。 */
  trimAfterTokens?: number;
};

/** 构造与真实服务端同形的 `tiktokenPromptTokens` 子对象。 */
function tiktokenObject(t: TurnTokens): Record<string, number | string> {
  return {
    prompt_tokens: t.used,
    tiktoken_model: "gpt-4o",
    used_input_tokens: t.used,
    max_input_tokens: t.maxInput,
    reserved_output_tokens: 4096,
    message_tokens: t.message,
    tool_schema_tokens: t.used - t.message,
    attachment_tokens: t.attachment ?? 0,
    counting_source: "heuristic",
  };
}

/** 单轮 SSE 正文：answer 相 → [可选 context_trim] → 正文 → RUN_FINISHED（携带 tiktoken 快照）。 */
function sseBodyForTurn(t: TurnTokens): string {
  const runFinished = {
    type: "RUN_FINISHED",
    threadId: "",
    runId: "1",
    tiktokenPromptTokens: tiktokenObject(t),
  };
  const frames: string[] = [
    '{"type":"CUSTOM","customType":"assistant_answer_phase"}',
  ];
  if (t.trimAfterTokens !== undefined) {
    // 与真实服务端同形：`kind=context_trim`，`detail` 为 JSON 字符串（after_tokens 供水位回落）。
    frames.push(
      JSON.stringify({
        type: "CUSTOM",
        customType: "timeline_log",
        data: {
          kind: "context_trim",
          title: "已裁剪历史",
          detail: JSON.stringify({ after_tokens: t.trimAfterTokens }),
        },
      }),
    );
  }
  frames.push(t.answer);
  frames.push(JSON.stringify(runFinished));
  return sseBody(numbered(frames));
}

/** 按调用次数逐轮返回不同 SSE 正文（不足则沿用最后一轮）。 */
function installSequencedMockSse(
  page: Page,
  turns: TurnTokens[],
  convId: string,
) {
  let callCount = 0;
  return page.route("**/chat/stream", (route) => {
    if (route.request().method() !== "POST") {
      return route.continue();
    }
    const idx = Math.min(callCount, turns.length - 1);
    callCount++;
    return route.fulfill({
      status: 200,
      headers: {
        "content-type": "text/event-stream; charset=utf-8",
        ...MOCK_SSE_CORS_EXPOSE,
        "x-conversation-id": convId,
        "x-stream-job-id": String(callCount),
      },
      body: sseBodyForTurn(turns[idx]),
    });
  });
}

/**
 * 把状态栏的分母（上下文窗口）钉成 `tokens`。
 *
 * 产品口径是「**本机设置上限优先 → `/status`**」，`tiktokenPromptTokens.max_input_tokens`
 * 只在窗口未知时作最后回退（`frontend/src/app/shell/status/context.rs` 的
 * `status_bar_context_cap_and_used`）。所以两处都得钉，少一处就把「隐式环境前提」带回来：
 *
 * - `/status` 的 `llm_context_tokens` → `tokens`；
 * - `/user-data/llm-overrides` 的 `client_llm.llm_context_tokens` → 置空 —— 否则这台 serve
 *   存过的本机上限会**盖掉**注入值（本机优先），spec 就只在干净数据目录下才绿。
 *
 * 必须在 `seedSession` 之前注册：两者都在首屏水合时就被拉取。
 */
const pinStatusContextWindow = async (
  page: Page,
  tokens: number,
): Promise<void> => {
  await stubJson<Record<string, unknown>>(
    page,
    /\/user-data\/llm-overrides(\?|$)/,
    (body) => {
      const clientLlm = {
        ...((body.client_llm as Record<string, unknown> | undefined) ?? {}),
      };
      clientLlm.llm_context_tokens = null;
      return { ...body, client_llm: clientLlm };
    },
  );
  await stubJson<Record<string, unknown>>(page, /\/status(\?|$)/, (body) => ({
    ...body,
    llm_context_tokens: tokens,
  }));
};

/** 解析紧凑 token：`21200` → 21200；`21.2k` → 21200。 */
function parseCompactTokens(token: string): number {
  return token.endsWith("k")
    ? Math.round(Number.parseFloat(token) * 1000)
    : Number.parseFloat(token);
}

/**
 * 解析芯片两段文本：主读数 `[~]62%`、次读数 `[~]used / max`（used/max 为整数或 `N.Nk`）。
 *
 * 上限未知时主读数是 tokens 文本（`— / 200k` 占位或 `116.9k`）且不渲染次读数 span，
 * 两者都解析不出来时返回 null —— 调用侧继续等实测快照。
 */
function parseContextText(text: {
  pct: string;
  total: string;
}): ContextReading | null {
  const pctText = text.pct.trim();
  const totalText = text.total.trim();
  const p = /^(~?)([\d.]+)%$/.exec(pctText);
  const t = /^(~?)([\d.]+k?)\s*\/\s*([\d.]+k?)$/.exec(totalText);
  if (!p || !t) return null;
  return {
    raw: `${pctText} ${totalText}`,
    estimate: p[1] === "~" || t[1] === "~",
    used: parseCompactTokens(t[2]),
    cap: parseCompactTokens(t[3]),
    pct: Number.parseFloat(p[2]),
  };
}

/** 读芯片两段文本：主读数 span 必在，次读数 span 只在有上限时渲染。 */
async function readChipText(
  page: Page,
): Promise<{ pct: string; total: string }> {
  const total = page.locator(CONTEXT_TOTAL_SELECTOR);
  const pct = (await page.locator(CONTEXT_VALUE_SELECTOR).textContent()) ?? "";
  const totalText =
    (await total.count()) > 0 ? ((await total.textContent()) ?? "") : "";
  return { pct, total: totalText };
}

/** 芯片文本是否已是「实测值」且 used 等于 `used`（`~` 基线估算不算）。 */
function isMeasuredAt(
  text: { pct: string; total: string },
  used: number,
): boolean {
  const reading = parseContextText(text);
  return reading !== null && !reading.estimate && reading.used === used;
}

/**
 * 读取状态栏会话芯片，轮询至「实测值」（非 `~` 基线估算）且 used 等于 `expectUsed`。
 *
 * 传 `expectUsed` 可把 `~` 基线（其 used = system 基线用量）与新到的实测快照区分开。
 */
async function readChip(
  page: Page,
  expectUsed: number,
): Promise<ContextReading> {
  await expect(page.locator(CONTEXT_VALUE_SELECTOR)).toBeVisible({
    timeout: 10_000,
  });
  // 轮询节拍交给 `expect.poll`（自带重试与 10s 上限），不再自己 `sleep 120ms` 拼 deadline。
  try {
    await expect
      .poll(async () => isMeasuredAt(await readChipText(page), expectUsed), {
        timeout: 10_000,
      })
      .toBe(true);
  } catch (err) {
    const now = await readChipText(page);
    throw new Error(
      `状态栏会话芯片未在 10s 内显示实测 used=${expectUsed}（当前 "${now.pct}" / "${now.total}"）` +
        `：${(err as Error).message}`,
    );
  }
  const reading = parseContextText(await readChipText(page));
  if (!reading) {
    throw new Error("状态栏会话芯片的读数解析不出来（轮询刚通过，DOM 又变了）");
  }
  return reading;
}

type MeterReading = {
  /** 会话内容段宽度百分比（raw_cap 刻度，= (used − F) / max）。 */
  contentPct: number;
  /** 固定开销段宽度百分比（raw_cap 刻度，= F / max）。 */
  fixedPct: number;
};

/** 读取用量条的内联刻度：`--status-context-pct` 与 `--status-context-fixed-pct`。
 *
 * 有实测用量时用量条必渲染，故此处硬断言其可见（自动等待），不返回 null——避免调用侧
 * 用 `if (meter !== null)` 把断言静默跳过。 */
async function readMeter(page: Page): Promise<MeterReading> {
  await expect(page.locator(CONTEXT_METER_SELECTOR)).toBeVisible();
  return page.evaluate((sel: string) => {
    const el = document.querySelector<HTMLElement>(sel);
    if (!el) throw new Error(`用量条未找到：${sel}`);
    const read = (name: string): number =>
      Number.parseFloat(el.style.getPropertyValue(name).trim());
    return {
      contentPct: read("--status-context-pct"),
      fixedPct: read("--status-context-fixed-pct"),
    };
  }, CONTEXT_METER_SELECTOR);
}

/** 发送一轮并等到该轮流结束（正文可见 + 状态栏回到就绪）。 */
async function runTurn(page: Page, prompt: string, answer: string) {
  await sendMessage(page, prompt);
  await expect(
    page.locator('[data-testid="chat-messages-scroller"]'),
  ).toContainText(answer, { timeout: 25_000 });
  await expect(page.locator('[data-testid="status-bar"]')).toContainText(
    "就绪",
    { timeout: 25_000 },
  );
}

test.describe("Mock：状态栏上下文用量百分比", () => {
  test("1M 窗口下显示实测 used/max 百分比，且无 ~ 基线前缀", async ({
    page,
  }) => {
    // used = 40000（含固定开销），F = used − message = 7000，窗口（分母）= 1M。
    const contextWindow = 1_000_000;
    const turn: TurnTokens = {
      used: 40_000,
      maxInput: contextWindow,
      message: 33_000,
      answer: "收到",
    };
    await pinStatusContextWindow(page, contextWindow);
    await installSequencedMockSse(page, [turn], "e2e-mock-ctx-1m");
    await seedSession(page, "s_e2e_mock_ctx_1m", {
      sidePanelView: "workspace",
    });
    await runTurn(page, "请只回复两个字：收到", turn.answer);

    const reading = await readChip(page, turn.used);
    const meter = await readMeter(page);
    console.log(
      `[mock-statusbar-context][1M] chip="${reading.raw}" estimate=${reading.estimate} ` +
        `used=${reading.used} max=${reading.cap} pct=${reading.pct} ` +
        `meterContent=${meter.contentPct} meterFixed=${meter.fixedPct}`,
    );

    // 实测值（非新会话基线估算）：readChip 已要求 !estimate，这里再显式确认无 `~` 前缀
    //（`~` 落在哪一段都算：估算基线时主读数与次读数都带它）。
    expect(reading.estimate, "实测轮不应是 ~ 基线估算").toBe(false);
    expect(
      reading.raw.includes("~"),
      `chip 不应带 ~ 前缀：${reading.raw}`,
    ).toBe(false);
    // 分子 = used（含固定开销），分母 = 注入的窗口（`pinStatusContextWindow`）。
    expect(reading.used).toBe(turn.used);
    expect(reading.cap, "分母 = 注入的窗口").toBe(contextWindow);
    const expectedPct = (turn.used / turn.maxInput) * 100;
    expect(
      Math.abs(reading.pct - expectedPct),
      `pct=${reading.pct} 应≈ used/max=${expectedPct}`,
    ).toBeLessThan(PCT_TOLERANCE);
    // 用量条：固定开销段 + 内容段各自在 [0,100]；两段均以 raw_cap 为刻度，
    // 故两段之和 (used/max) 与文本百分比同归一化。readMeter 已硬断言用量条可见。
    expect(meter.contentPct).toBeGreaterThanOrEqual(0);
    expect(meter.contentPct).toBeLessThanOrEqual(100);
    expect(meter.fixedPct).toBeGreaterThanOrEqual(0);
    expect(meter.fixedPct).toBeLessThanOrEqual(100);
    // 两段之和 ≈ 文本占比（文本是整数舍入，容差见 PCT_TOLERANCE）。
    expect(
      Math.abs(meter.contentPct + meter.fixedPct - reading.pct),
      `两段之和 ${meter.contentPct + meter.fixedPct} 应≈ 文本 pct=${reading.pct}`,
    ).toBeLessThan(PCT_TOLERANCE);
  });

  test("缩小窗口后同一用量占比 >30%（证明无 30% 上限）", async ({ page }) => {
    // used = 37000（含固定开销），窗口 = 60000 → pct ≈ 61.7%。
    const contextWindow = 60_000;
    const turn: TurnTokens = {
      used: 37_000,
      maxInput: contextWindow,
      message: 30_000,
      answer: "收到",
    };
    await pinStatusContextWindow(page, contextWindow);
    await installSequencedMockSse(page, [turn], "e2e-mock-ctx-small");
    await seedSession(page, "s_e2e_mock_ctx_small", {
      sidePanelView: "workspace",
    });
    await runTurn(page, "请只回复两个字：收到", turn.answer);

    const reading = await readChip(page, turn.used);
    console.log(
      `[mock-statusbar-context] 小窗口 chip="${reading.raw}" used=${reading.used} ` +
        `max=${reading.cap} pct=${reading.pct}`,
    );

    expect(reading.estimate).toBe(false);
    expect(reading.cap).toBe(turn.maxInput);
    // 核心断言：占比可超过 30%（若前端有 30% 上限则必失败）。
    expect(reading.pct).toBeGreaterThan(30);
  });

  test("20 轮会话：百分比恒等于 used/max，显示用量单调不减且峰值 >10%", async ({
    page,
  }) => {
    test.setTimeout(120_000);
    // 固定开销 F = 7000 恒定，窗口（分母）= 200000，由 `pinStatusContextWindow` 注入。
    const maxInput = 200_000;
    const fixed = 7_000;
    // message 序列中途回落（模拟 L5 Skills 重选导致的 used 回落），显示值应取用量水位。
    const messages = [
      15_000, 18_000, 21_000, 24_000, 12_000, 27_000, 30_000, 33_000, 9_000,
      36_000, 39_000, 42_000, 45_000, 48_000, 51_000, 54_000, 57_000, 60_000,
      63_000, 66_000,
    ];
    const turns: TurnTokens[] = messages.map((m, i) => ({
      used: m + fixed,
      maxInput,
      message: m,
      answer: `第 ${i + 1} 轮回答。`,
    }));
    await pinStatusContextWindow(page, maxInput);
    await installSequencedMockSse(page, turns, "e2e-mock-ctx-turns");
    await seedSession(page, "s_e2e_mock_ctx_turns", {
      sidePanelView: "workspace",
    });

    const readings: ContextReading[] = [];
    let runningMax = 0;
    for (let i = 0; i < turns.length; i++) {
      await runTurn(page, `第 ${i + 1} 轮问题`, turns[i].answer);
      runningMax = Math.max(runningMax, messages[i]);
      // 用量水位：显示 used 取历史最大值（回落轮沿用上轮显示值）。
      const r = await readChip(page, runningMax + fixed);
      readings.push(r);
      console.log(
        `[mock-statusbar-context][20turn] turn=${String(i + 1).padStart(2, "0")} ` +
          `chip="${r.raw}" used=${r.used} max=${r.cap} pct=${r.pct}`,
      );
    }

    // 每轮显示百分比都必须等于 used/max（无任何前端截断）。
    for (const r of readings) {
      expect(
        Math.abs(r.pct - (r.used / r.cap) * 100),
        `turn chip="${r.raw}" 百分比与 used/max 不一致`,
      ).toBeLessThan(PCT_TOLERANCE);
    }

    // 用量水位：显示 used 单调不减。
    for (let i = 1; i < readings.length; i++) {
      expect(
        readings[i].used,
        `turn ${i + 1} 显示 used ${readings[i].used} 低于上一轮 ${readings[i - 1].used}`,
      ).toBeGreaterThanOrEqual(readings[i - 1].used);
    }

    const first = readings[0];
    const last = readings[readings.length - 1];
    const maxPct = Math.max(...readings.map((r) => r.pct));
    console.log(
      `[mock-statusbar-context][20turn] 首轮=${first.pct}% 末轮=${last.pct}% 峰值=${maxPct}% ` +
        `(used ${first.used}→${last.used})`,
    );

    // 用量随轮次累积增长（水位保证不回落）。
    expect(last.used).toBeGreaterThan(first.used);
    // 峰值越过 10%（同口径含固定开销后占比显著）。
    expect(maxPct).toBeGreaterThan(10);
  });

  test("服务端压缩 / 裁剪后用量水位回落（context_trim.after_tokens）", async ({
    page,
  }) => {
    // 第 1 轮：used = 50000（峰值）。
    const before: TurnTokens = {
      used: 50_000,
      maxInput: 200_000,
      message: 48_000,
      answer: "收到",
    };
    // 第 2 轮中途发生压缩 / 裁剪：after_tokens = 18000，回合末快照 used = 20000。
    const after: TurnTokens = {
      used: 20_000,
      maxInput: 200_000,
      message: 18_000,
      answer: "已压缩历史",
      trimAfterTokens: 18_000,
    };
    await pinStatusContextWindow(page, before.maxInput);
    await installSequencedMockSse(page, [before, after], "e2e-mock-ctx-trim");
    await seedSession(page, "s_e2e_mock_ctx_trim", {
      sidePanelView: "workspace",
    });

    await runTurn(page, "第一轮问题", before.answer);
    const peak = await readChip(page, before.used);
    expect(peak.used).toBe(before.used);

    // 第二轮中途压缩 / 裁剪：水位应回落到压缩后的 used，而不是停留在峰值（若未实现回落，
    // readChip(after.used) 会因显示仍为 50000 而超时失败）。
    await runTurn(page, "第二轮问题", after.answer);
    const trimmed = await readChip(page, after.used);
    console.log(
      `[mock-statusbar-context][trim] peak="${peak.raw}" → trimmed="${trimmed.raw}" ` +
        `(used ${peak.used}→${trimmed.used})`,
    );

    expect(trimmed.used).toBe(after.used);
    expect(trimmed.used).toBeLessThan(peak.used);
  });

  test("context_trim 卡：detail 仅含 after_tokens 时折叠摘要与展开详情", async ({
    page,
  }) => {
    // 服务端事件 detail 只有 `after_tokens`（无 n_before / n_after），
    // 折叠层应退化为「已用 tokens」，展开层展示原始 JSON。
    const turn: TurnTokens = {
      used: 20_000,
      maxInput: 200_000,
      message: 18_000,
      answer: "已压缩历史",
      trimAfterTokens: 18_000,
    };
    // 旁注卡是否进 transcript 由 `show_turn_context_inject` 决定，取值来自首屏异步 hydrate 的
    // `GET /user-data/prefs`：若在它回来之前就发消息，流到 `context_trim` 时信号还是默认 false，
    // `timeline_log_dispatch_context_trim` 就不会落这条旁注 —— 之后信号变 true 也不会补
    //（消息压根没进列表）。故把开关真写进 prefs 并等 hydrate 完成再发。
    //
    // 走的是**真** `PUT /user-data/prefs`（`seedSession` 的 seed 路径）：Serve 侧 `UserPrefs`
    // 从 Server PR #1598 起带 `show_turn_context_inject: Option<bool>`（随 crates.io `0.10.0`
    // 发布）。此前该字段只存在于 Client 侧 DTO，PUT 被 serde 静默丢弃、GET 也不回显，
    // 才不得不用 `stubJson` 在响应上注入 —— 那段 workaround 与它的注释已随 Issue #680 删除。
    const prefsHydrated = page.waitForResponse(
      (res) =>
        res.request().method() === "GET" &&
        res.url().includes("/user-data/prefs"),
      { timeout: 20_000 },
    );
    await pinStatusContextWindow(page, turn.maxInput);
    await installSequencedMockSse(page, [turn], "e2e-mock-ctx-trim-card");
    await seedSession(page, "s_e2e_mock_ctx_trim_card", {
      sidePanelView: "workspace",
      showTurnContextInject: true,
    });
    await prefsHydrated;
    await runTurn(page, "请压缩上下文", turn.answer);

    const card = page.locator('[data-testid="chat-tui-trim-card"]');
    await expect(card).toBeVisible({ timeout: 10_000 });
    await expect(card).toContainText("已裁剪历史");
    await expect(card.locator(".chat-tui-trim-one-line")).toHaveText(
      "已用 18.0k tokens",
    );
    // 压缩不是「任务完成」：状态符用中性语义的自定义标签。
    // `role="img"` 让 `aria-label` 对裸 span 生效（generic role 不允许命名）。
    await expect(card.locator(".chat-tui-trim-status")).toHaveAttribute(
      "role",
      "img",
    );
    await expect(card.locator(".chat-tui-trim-status")).toHaveAttribute(
      "aria-label",
      "上下文压缩",
    );

    const details = card.locator("details.chat-tui-trim-details");
    await expect(details).not.toHaveAttribute("open", "");
    await expect(card.locator(".chat-tui-trim-raw")).toBeHidden();

    await card.locator("summary.chat-tui-trim-row").click();
    await expect(details).toHaveAttribute("open", "");
    const raw = card.locator(".chat-tui-trim-raw");
    await expect(raw).toBeVisible();
    await raw.locator("summary").click();
    await expect(card.locator(".chat-tui-trim-detail-body")).toBeVisible();
    await expect(card.locator(".chat-tui-trim-detail-body")).toContainText(
      "after_tokens",
    );
  });
});
