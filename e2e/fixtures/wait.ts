/**
 * 通用 DOM 等待原语（issue #776 P1：`helpers.ts` 按域拆出的 wait 域）。
 *
 * 只有两条、都与真实 LLM 无关：`waitForDomQuiet`（DOM 连续 N 帧不变）与 `waitForText`
 * （出现指定文本）。两者都是 `waitForFunction` 的信号等待，**不是**固定睡眠 ——
 * `scripts/check-e2e-no-sleep.sh` 禁的就是后者（#776）。
 *
 * 真实 LLM 特有的等待（状态栏「就绪」/ 审批框）在 `real_llm.ts`。
 */
import type { Page } from "@playwright/test";

/**
 * 等 `selector` 的 DOM 连续 `stableFrames` 帧没有变化（`waitForFunction` 的 rAF
 * 轮询，一帧采样一次）。
 *
 * 与 `mock-scroll-behavior` 里「高度连续 8 帧不变」同源：用**信号**表达稳定，
 * 不睡固定墙钟 —— 慢机器自动等更久、快机器立刻返回。判据取 `innerHTML`：
 * 正文被掏空这种回归也算变化，不会漏。
 */
export async function waitForDomQuiet(
  page: Page,
  selector: string,
  stableFrames = 8,
  timeoutMs = 10_000,
) {
  await page.waitForFunction(
    ({ sel, need }: { sel: string; need: number }) => {
      const w = window as unknown as {
        __cmDomQuiet?: { sel: string; html: string; n: number };
      };
      const el = document.querySelector(sel);
      if (!el) return false;
      const html = el.innerHTML;
      const prev = w.__cmDomQuiet;
      const next =
        prev && prev.sel === sel && prev.html === html
          ? { sel, html, n: prev.n + 1 }
          : { sel, html, n: 0 };
      w.__cmDomQuiet = next;
      return next.n >= need;
    },
    { sel: selector, need: stableFrames },
    { timeout: timeoutMs },
  );
}

/** 等待页面中出现指定文本（超时 ms）。*/
export async function waitForText(page: Page, text: string, timeoutMs = 20000) {
  await page.waitForFunction((t) => document.body.innerText.includes(t), text, {
    timeout: timeoutMs,
  });
}
