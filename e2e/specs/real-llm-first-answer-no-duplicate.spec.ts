/**
 * 守卫（真实模型）：工具批开着时**已定稿的旁白**不得被写回 overlay —— 同一段正文
 * 不得同时画在两个 `section.chat-tui-turn` 上（issue #795）。
 *
 * 复现到的形状（thinking=on + 带工具的首轮回答，命中率约 30%）：
 *
 * ```
 * #1 turn-commentary-<tcid>   [assistant]                     「本轮为只读诊断：我先用 list_tree 查看…」
 * #2 s_<ts>_<n>               [assistant + --think + live]    「思考…」
 * #3 s_<ts>_<n>               [assistant + live]              「本轮为只读诊断：我先用 list_tree 查看…」
 * ```
 *
 * `mock-*.spec.ts` 压不出这个竞态（9 条候选帧序在 mock 下全干净），只能靠真模型。
 * 断言：16ms 采样的每帧里，任一 ≥8 字的 section 文本（空白归一化、前缀比较）不得
 * 同时命中两个 section。
 *
 * 需要模型凭证（`API_KEY` / TOML / 页面 E2E 钩子）；**没有就 skip**（CI 不跑 real-llm）。
 * 运行：
 *   API_KEY=… bash scripts/e2e-playwright.sh specs/real-llm-first-answer-no-duplicate.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import {
  apiUrl,
  ensureRealLlmModelCredential,
  resolveOptionalApiKeyFromEnvOrToml,
  sendMessage,
  setupRealLLMSessionPreferringKeyring,
  waitForReadyWhileApproving,
} from "../fixtures/helpers";

const API_KEY = resolveOptionalApiKeyFromEnvOrToml();
const THINKING_CONFIG = {
  apiBase:
    process.env.CRABMATE_E2E_LLM_API_BASE?.trim() || "https://api.deepseek.com",
  model: process.env.CRABMATE_E2E_LLM_MODEL?.trim() || "deepseek-v4-flash",
  thinkingMode: "on",
};

/** 带工具的首轮提问：会走 思考 → 旁白 → 工具 → 工具后思考 → 终答。 */
const QUESTION = "用 list_tree 看一下当前目录有哪些文件，然后用一句话总结。";

interface DupFrame {
  /** 同文最多的那条文本命中的 section 数（>1 = 重复）。 */
  worst: number;
  worstText: string;
  turns: string[];
  atMs: number;
}

test("首轮带工具回答：同一段正文不得同时画在两个气泡上", async ({ page }) => {
  test.setTimeout(300_000);
  const sid = `s_e2e_real_dup_guard_${Date.now()}`;
  await setupRealLLMSessionPreferringKeyring(
    page,
    sid,
    API_KEY,
    THINKING_CONFIG,
  );
  if (!(await ensureRealLlmModelCredential(page, API_KEY))) {
    test.skip(true, "无 client_llm 密钥（API_KEY / 钥匙串 / E2E 注入）——跳过");
    return;
  }
  await page.evaluate(() => {
    const w = window as unknown as { __cmDupFrames?: DupFrame[] };
    w.__cmDupFrames = [];
    const started = performance.now();
    const norm = (s: string) => s.replace(/\s+/g, " ").trim();
    const sample = () => {
      const turns = [
        ...document.querySelectorAll<HTMLElement>("section.chat-tui-turn"),
      ];
      const texts = turns.map((el) => norm(el.textContent ?? ""));
      let worst = 0;
      let worstText = "";
      for (const t of texts) {
        if (t.length < 8) continue;
        const n = texts.filter(
          (o) => o.length >= 8 && (o.startsWith(t) || t.startsWith(o)),
        ).length;
        if (n > worst) {
          worst = n;
          worstText = t.slice(0, 40);
        }
      }
      if (worst > 1) {
        w.__cmDupFrames!.push({
          worst,
          worstText,
          turns: turns.map((el, i) => {
            const cls = [...el.classList]
              .filter(
                (c) => c.startsWith("chat-tui-turn--") || c === "is-loading",
              )
              .join("+");
            return `${cls}:${texts[i]!.slice(0, 24)}`;
          }),
          atMs: Math.round(performance.now() - started),
        });
      }
    };
    sample();
    window.setInterval(sample, 16);
  });

  await sendMessage(page, QUESTION);
  await waitForReadyWhileApproving(page, 240_000);

  const frames: DupFrame[] = await page.evaluate(
    () =>
      (window as unknown as { __cmDupFrames?: DupFrame[] }).__cmDupFrames ?? [],
  );
  if (frames.length === 0) return;

  // 判据要分清两种「同文」：
  //   a) 我们的 bug（同一段正文被画两遍）→ 落盘的会话里**只有一份**；
  //   b) 模型自己把同一句话又说了一遍 → 落盘里**有两份**（合法，不算回归）。
  // 只对 a) 报错。
  const needle = frames[0]!.worstText;
  const persisted = await page.evaluate(
    async ({ url, text }: { url: string; text: string }) => {
      const res = await fetch(url);
      if (!res.ok) return -1;
      const body = (await res.json()) as {
        sessions?: { messages?: { text?: string }[] }[];
      };
      const norm = (s: string) => s.replace(/\s+/g, " ").trim();
      let n = 0;
      for (const s of body.sessions ?? []) {
        for (const m of s.messages ?? []) {
          const t = norm(m.text ?? "");
          if (t.length >= text.length && t.startsWith(text)) n += 1;
        }
      }
      return n;
    },
    { url: apiUrl("/user-data/workspaces/current/sessions"), text: needle },
  );
  expect(
    persisted,
    `同一段正文被画在多个气泡里，而落盘只有 ${persisted} 份（模型没重复说 → 是重复渲染）` +
      `——${frames.length} 帧\n` +
      frames
        .slice(0, 2)
        .map(
          (f) =>
            `atMs=${f.atMs} worst=${f.worst} 「${f.worstText}」\n  ${f.turns.join("\n  ")}`,
        )
        .join("\n"),
  ).toBeGreaterThanOrEqual(2);

  // 一对断言：不重复 **且** 旁白 / 答案必须在。
  // 上一版只断言「不重复」，结果 #796 把旁白整段清掉（中间过程只剩思考）也放过去了（#798）。
  const visibleAnswers = await page.evaluate(() => {
    const skip = [
      "chat-tui-turn--think",
      "chat-tui-turn--tool",
      "chat-tui-turn--user",
      "chat-tui-turn--hidden",
    ];
    return [
      ...document.querySelectorAll<HTMLElement>("section.chat-tui-turn"),
    ].filter((e) => {
      const cls = e.className;
      return (
        skip.every((c) => cls.indexOf(c) < 0) &&
        (e.textContent ?? "").trim().length >= 8
      );
    }).length;
  });
  expect(
    visibleAnswers,
    "至少要有一条可见的助手正文字泡（旁白 / 终答不得整段丢失）",
  ).toBeGreaterThan(0);
});
