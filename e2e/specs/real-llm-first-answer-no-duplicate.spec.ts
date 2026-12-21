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
 * #801 起再加一条**点名旁白**的断言：本回合的 `turn-commentary-*` 行「出了就必须可见」。
 * 原因：「至少一条可见正文字泡」通常由 `turn-final-answer`（终答）满足，挡不住
 * 「旁白整段丢了、只剩终答」（正是 #796 那次丢的东西）。
 * 已知盲区：旁白行**整行不存在**（0 行 → 循环空转）时这条不咬人。
 * 另外「旁白 / 终答必须在」这几条**无条件跑**：只有 dup 帧那一段才看 `frames.length > 0`
 * —— #796 的形状恰恰不产出 dup 帧，早退会让守卫只在它已经失败时才生效。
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
  // 只有真采到「同文画在两个气泡」的帧时，才需要判断它是不是模型自己重复说。
  // **不能**在这里 early return：下面「旁白 / 终答必须在」那几条断言无条件跑，
  // 而 #796 那种形状（旁白整段丢、只剩终答）恰恰**不会**产出 dup 帧
  // （`frames.length === 0`）—— early return 会让守卫只在它已经失败时才生效。
  if (frames.length > 0) {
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
  }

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

  // #801：上一条通常由 `turn-final-answer`（终答）满足 → 挡不住「旁白整段丢了、只剩终答」。
  // 所以再**点名本回合的旁白行**（`turn-commentary-*`）：它的 answer 段不得是
  // `chat-tui-turn--hidden`（展示层去重藏气泡用的类；过程段折叠是 wrap 上的另一套类，
  // 不在此断言范围）且正文非空。
  // 诚实边界：模型不一定每轮都出旁白（数组为空 = 这条循环空转），所以只能断言
  // 「出了旁白就必须可见」，不能断言「必须有旁白」；**旁白行整行不存在时这条也不咬人**
  // （0 行 → 循环空转）。
  const commentary = await page.evaluate((scope) => {
    const root = document.querySelector<HTMLElement>(scope);
    if (root === null) return [];
    return [
      ...root.querySelectorAll<HTMLElement>(
        '[data-tui-wrap-id^="turn-commentary-"]',
      ),
    ].map((w) => {
      const ans = w.querySelector<HTMLElement>(".chat-tui-body--answer");
      // 按语义找外层回合段（隐藏类挂在它上面，见 `transcript_sync::answer_hidden_class` /
      // `body_dom::reconcile_answer_hidden`）：用 `closest` 而不是 `parentElement`，
      // 免得中间多一层 wrapper 就静默变成 `hidden=false`（假通过）。
      const section = ans
        ? ans.closest<HTMLElement>("section.chat-tui-turn")
        : null;
      return {
        id: w.getAttribute("data-tui-wrap-id") ?? "",
        hasAnswer: section !== null,
        hidden: section
          ? section.classList.contains("chat-tui-turn--hidden")
          : false,
        len: (ans?.textContent ?? "").trim().length,
      };
    });
  }, '[data-testid="chat-tui-transcript"]');
  for (const c of commentary) {
    expect(
      c.hasAnswer,
      `旁白行 ${c.id} 里找不到 answer 段（DOM 结构变了？）`,
    ).toBe(true);
    expect(c.hidden, `旁白行 ${c.id} 的 answer 段被藏了（= 丢气泡）`).toBe(
      false,
    );
    // 只判「非空」：旁白可以是短句（「好的。」），照搬上面那条的 ≥8 会造出假失败。
    expect(c.len, `旁白行 ${c.id} 的 answer 段是空的`).toBeGreaterThan(0);
  }
});
