/**
 * `mock-statusbar-context.spec.ts` 的**读数与 mock 装配**（状态栏「会话」上下文用量芯片）。
 *
 * 从 spec 里抽出来（issue #776 P2「拆 500+ 行的 spec」）：spec 原本 549 行，一半是这段
 * 读数/装配 helper。口径说明与规则层出处仍在 spec 头注 —— 纯规则（百分比口径、用量水位、
 * `context_trim` 回落）的 host 单测在 `crates/crabmate-client-api/src/context_axis.rs`。
 *
 * 只做两件事：把 `tiktokenPromptTokens` 快照拼成与真实服务端同形的 SSE 正文；
 * 从状态栏芯片的 DOM 文本里把读数**解析**回来（不做任何业务判断）。
 */
import { expect, type Page } from "@playwright/test";
import { stubJson } from "./http";
import { installChatStreamRoute, sendMessage } from "./helpers";
import {
  assistantAnswerPhase,
  json,
  numbered,
  sseBody,
  timelineLog,
} from "./sse";
import { TESTID } from "./testids";

const CONTEXT_CHIP_SELECTOR = `[data-testid="${TESTID.statusBar}"] .status-chip-context`;
/** 主读数：整数占比（如 `62%`）；估算基线带 `~`，上限未知时改为 tokens 文本。 */
const CONTEXT_VALUE_SELECTOR = `${CONTEXT_CHIP_SELECTOR} .status-chip-value`;
/** 次读数：`[~]used / cap`（`context_tokens_text`）；上限未知时不渲染这个 span。 */
const CONTEXT_TOTAL_SELECTOR = `${CONTEXT_CHIP_SELECTOR} .status-context-total`;
const CONTEXT_METER_SELECTOR = `[data-testid="${TESTID.statusBar}"] .status-context-meter`;

/**
 * 显示比例允许的误差：主读数是**整数**百分比（`{:.0}%`，见 `context_axis_pct_text`），
 * 故 `pct` 与 `used / cap * 100` 之差最多 0.5；再留余量给 `N.Nk` 的千位舍入。
 */
export const PCT_TOLERANCE = 0.6;

export type ContextReading = {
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
export type TurnTokens = {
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
  const frames: string[] = [assistantAnswerPhase()];
  if (t.trimAfterTokens !== undefined) {
    // 与真实服务端同形：`kind=context_trim`，`detail` 为 JSON 字符串（after_tokens 供水位回落）。
    frames.push(
      timelineLog({
        kind: "context_trim",
        title: "已裁剪历史",
        detail: json({ after_tokens: t.trimAfterTokens }),
      }),
    );
  }
  frames.push(t.answer);
  frames.push(JSON.stringify(runFinished));
  return sseBody(numbered(frames));
}

/** 按调用次数逐轮返回不同 SSE 正文（不足则沿用最后一轮）。 */
export function installSequencedMockSse(
  page: Page,
  turns: TurnTokens[],
  convId: string,
) {
  return installChatStreamRoute(
    page,
    (call) => sseBodyForTurn(turns[Math.min(call.index, turns.length - 1)]),
    { conversationId: convId },
  );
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
export const pinStatusContextWindow = async (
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
export async function readChip(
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

export type MeterReading = {
  /** 会话内容段宽度百分比（raw_cap 刻度，= (used − F) / max）。 */
  contentPct: number;
  /** 固定开销段宽度百分比（raw_cap 刻度，= F / max）。 */
  fixedPct: number;
};

/** 读取用量条的内联刻度：`--status-context-pct` 与 `--status-context-fixed-pct`。
 *
 * 有实测用量时用量条必渲染，故此处硬断言其可见（自动等待），不返回 null——避免调用侧
 * 用 `if (meter !== null)` 把断言静默跳过。 */
export async function readMeter(page: Page): Promise<MeterReading> {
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
export async function runTurn(page: Page, prompt: string, answer: string) {
  await sendMessage(page, prompt);
  await expect(
    page.locator(`[data-testid="${TESTID.chatMessagesScroller}"]`),
  ).toContainText(answer, { timeout: 25_000 });
  await expect(
    page.locator(`[data-testid="${TESTID.statusBar}"]`),
  ).toContainText("就绪", { timeout: 25_000 });
}
