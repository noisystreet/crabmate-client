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
 * 读数 / mock 装配 helper 在 `fixtures/statusbar_context.ts`（从本文件抽出，见 issue #776 P2）。
 *
 * 运行方式（前置：`cargo run -- serve` 在 127.0.0.1:8080 运行；无需 API_KEY）：
 *   cd e2e && npx playwright test specs/mock-statusbar-context.spec.ts
 */

import { test, expect } from "../fixtures/diagnostics";
import {
  PCT_TOLERANCE,
  installSequencedMockSse,
  pinStatusContextWindow,
  readChip,
  readMeter,
  runTurn,
  type ContextReading,
  type TurnTokens,
} from "../fixtures/statusbar_context";
import { TESTID } from "../fixtures/testids";

test.describe("Mock：状态栏上下文用量百分比", () => {
  test("1M 窗口下显示实测 used/max 百分比，且无 ~ 基线前缀", async ({
    page,
    seed,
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
    await seed("s_e2e_mock_ctx_1m", {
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

  test("缩小窗口后同一用量占比 >30%（证明无 30% 上限）", async ({
    page,
    seed,
  }) => {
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
    await seed("s_e2e_mock_ctx_small", {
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
    seed,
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
    await seed("s_e2e_mock_ctx_turns", {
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
    seed,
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
    await seed("s_e2e_mock_ctx_trim", {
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
    seed,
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
    await seed("s_e2e_mock_ctx_trim_card", {
      sidePanelView: "workspace",
      showTurnContextInject: true,
    });
    await prefsHydrated;
    await runTurn(page, "请压缩上下文", turn.answer);

    const card = page.locator(`[data-testid="${TESTID.chatTuiTrimCard}"]`);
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
