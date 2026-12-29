/**
 * 真实 LLM 端到端测试：思考回显复现（reasoning 被模型在正文中再次输出）
 *
 * 背景：部分思考型模型（本地 thinking model / DeepSeek 推理等）既通过
 * `reasoning_content` 流式返回推理，又会在 `content` 正文里以
 * 「### 思考过程 … --- …」章节**逐字回显**同一段推理。
 * 客户端把 `reasoning_text` 与正文分开保存/展示后，就会出现「思考过程显示两次」。
 *
 * 本用例在有真实模型凭证时**复现**该现象：
 *   - 断言 thinking 开启时 `reasoning_text` 非空（推理管线工作）；
 *   - 若模型在正文回显思考章节，断言该章节内容与 `reasoning_text` 重叠，
 *     证明重复来自**模型正文输出**而非客户端生成（客户端从不写「### 思考过程」文本）；
 *   - 模型未回显、或章节内容与 reasoning **不重叠**时，记录注解并跳过复现断言
 *     （都依赖模型行为，不算失败）。
 *
 * **盲区（2026-12-29 实测）**：`QUESTION_WATER_JUG` 本身**命令**模型把推理写进
 * 「### 思考过程」章节 —— 所以标题出现并不能证明「回显」。kimi-k3.2-flash / minimax-m4
 * 在 `reasoning_content` 里用英文推理、正文却写自己的中文转述（与 reasoning 无公共子串），
 * 这时展示层按保守口径**不剥**才是对的（`assistant_texts_fuzzy_duplicate` 同样为 false）；
 * 第 1 条把这一类记成「不重叠 → 不是回显」的注解并跳过，不判失败。
 *
 * **展示层口径（#882 修复后）**：`thinking_strip::strip_echoed_thinking_section` 认
 * `#{1,6}` 任意级别的「思考过程 / Thinking」标题与粗体 / 冒号形态，章节边界是 `---`
 * **或**下一个同级（更高级）标题 —— 不再强制 `---`。第 2 条用例断的就是「回显章节
 * 不该出现在正文气泡里」。
 *
 * 前置条件：
 *   1. `crabmate serve` 在 127.0.0.1:8080 运行
 *   2. 模型密钥：环境变量 `API_KEY` / 本地 TOML，**或**本机钥匙串/E2E 注入已有 `client_llm` 密钥
 *   3. 若服务端启用了 Web Bearer：`CM_WEB_API_BEARER_TOKEN`
 *
 * 运行方式：
 *   cd e2e && no_proxy=127.0.0.1,localhost,api.deepseek.com \
 *     npx playwright test specs/real-llm-thinking-echo.spec.ts
 */

import { test, expect } from "../fixtures/diagnostics";
import {
  ensureRealLlmModelCredential,
  resolveOptionalApiKeyFromEnvOrToml,
  resolveRealLlmEndpoint,
  sendMessage,
  setupRealLLMSessionPreferringKeyring,
  waitForReadyWhileApproving,
} from "../fixtures/helpers";
import {
  findSessionByQuestion,
  PersistedMessage,
} from "../fixtures/session_assertions";

const API_KEY = resolveOptionalApiKeyFromEnvOrToml();
const SID = "s_e2e_real_thinking_echo";

/**
 * 模型端点经 env 覆盖（`CRABMATE_E2E_LLM_API_BASE` / `CRABMATE_E2E_LLM_MODEL`，
 * 缺省 DeepSeek）—— 口径只有一处：`fixtures/real_llm.ts` 的 `resolveRealLlmEndpoint`。
 */
const LLM_ENDPOINT = resolveRealLlmEndpoint();

const THINKING_CONFIG = {
  apiBase: LLM_ENDPOINT.apiBase,
  model: LLM_ENDPOINT.model,
  thinkingMode: "on",
};

/** 触发多步推理、且显式要求把推理写进「### 思考过程」章节的问题（逼模型回显）。 */
const QUESTION_WATER_JUG =
  "请先仔细思考、不要急着给答案：一个 3 升瓶和一个 5 升瓶，如何恰好量出 4 升水？把推理过程写在「### 思考过程」章节里，再给最终答案。";
const QUESTION_ONE_PLUS_ONE = "请一步步推理：为什么 1+1 等于 2？";

type ThinkingMessage = PersistedMessage & {
  reasoning_text?: string;
  created_at?: number;
};

/**
 * 思考回显章节的标题形态 —— **与 `frontend/src/message_format/display/thinking_strip/filter.rs`
 * 的 `echo_heading_level` 同源**：`#{1,6}` 任意级别 + `**粗体**` / `思考过程：` 两种无 `#` 写法，
 * 标题文字须整行就是「思考过程」/「Thinking」（ASCII 大小写不敏感）。
 *
 * 原来只列了 `### 思考过程` 等 5 个字面量，于是 `## 思考过程` 整类判成「未回显」、
 * 复现断言静默跳过（#882）。**改这里时对照 `echo_heading_level` 一起改。**
 */
const ECHO_HEADINGS = [
  ...[1, 2, 3, 4, 5, 6].map((n) => `${"#".repeat(n)} 思考过程`),
  ...[1, 2, 3, 4, 5, 6].map((n) => `${"#".repeat(n)} Thinking`),
  "**思考过程**",
  "**Thinking**",
  "思考过程：",
  "Thinking：",
];

function hasEchoHeading(text: string): boolean {
  return ECHO_HEADINGS.some((heading) => text.includes(heading));
}

/** 去掉空白后的归一化（比较回显与 reasoning 是否重叠）。 */
function normalized(s: string): string {
  return s.replace(/\s+/g, "");
}

/** 模糊重叠：归一化后互相包含，或存在 ≥ 12 字符公共子串。 */
function fuzzyOverlap(a: string, b: string): boolean {
  const na = normalized(a);
  const nb = normalized(b);
  if (na.length < 8 || nb.length < 8) {
    return false;
  }
  if (na.includes(nb) || nb.includes(na)) {
    return true;
  }
  const probe = 12;
  for (let i = 0; i + probe <= na.length; i++) {
    if (nb.includes(na.slice(i, i + probe))) {
      return true;
    }
  }
  return false;
}

/**
 * 按发送的问题文本定位本测试的会话，返回其中最新一条带正文的非工具 assistant。
 *
 * 「冷启动开新会话」会把聊天写入自动生成的会话 id（而非种子 SID），所以定位走
 * `findSessionByQuestion`（按问题文本扫全部会话）—— 不要退回按 SID 查。
 */
async function fetchAssistantForQuestion(
  page: import("@playwright/test").Page,
  question: string,
): Promise<ThinkingMessage | null> {
  const deadline = Date.now() + 60_000;
  // 记录「仅正文、无 reasoning」的兜底，超时后返回它让断言给出清晰失败。
  let textOnly: ThinkingMessage | null = null;
  while (Date.now() < deadline) {
    const session = await findSessionByQuestion(page, question);
    const messages = (session?.messages ?? []) as ThinkingMessage[];
    // reasoning 可能晚于 text 落盘：优先返回带 reasoning 的助手消息。
    const withReasoning = messages.find(
      (m) =>
        m.role === "assistant" &&
        !m.is_tool &&
        (m.text ?? "").trim().length > 0 &&
        (m.reasoning_text ?? "").trim().length > 10,
    );
    if (withReasoning) {
      return withReasoning;
    }
    const anyText = messages.find(
      (m) =>
        m.role === "assistant" &&
        !m.is_tool &&
        (m.text ?? "").trim().length > 0,
    );
    if (anyText) {
      textOnly = anyText;
    }
    await page.waitForTimeout(1_000);
  }
  return textOnly;
}

test.describe("真实 LLM：思考回显复现", () => {
  test("thinking 开启时 reasoning_text 与正文思考章节并存（模型回显）", async ({
    page,
  }) => {
    test.setTimeout(300_000);
    await setupRealLLMSessionPreferringKeyring(
      page,
      SID,
      API_KEY,
      THINKING_CONFIG,
    );
    if (!(await ensureRealLlmModelCredential(page, API_KEY))) {
      test.skip(
        true,
        "未设置 API_KEY 且无 client_llm 密钥（钥匙串/E2E），跳过真实 LLM 用例",
      );
      return;
    }

    // 触发多步推理的问题，逼出 reasoning_content。
    await sendMessage(page, QUESTION_WATER_JUG);

    await waitForReadyWhileApproving(page, 240_000);

    const assistant = await fetchAssistantForQuestion(page, QUESTION_WATER_JUG);
    expect(
      assistant,
      "流完成后应持久化一条带正文的 assistant 消息",
    ).not.toBeNull();

    const reasoning = (assistant?.reasoning_text ?? "").trim();
    const text = (assistant?.text ?? "").trim();

    // 1) 推理管线工作：thinking 开启时 reasoning_text 非空。
    expect(
      reasoning.length,
      `reasoning_text 应为非空（thinking=on）：${JSON.stringify(
        assistant,
      )?.slice(0, 200)}`,
    ).toBeGreaterThan(10);

    // 2) 复现：模型是否在正文回显了思考章节。
    const echo = hasEchoHeading(text);
    test.info().annotations.push({
      type: "repro",
      description: `reasoning_text(${reasoning.length}字符) 正文(${text.length}字符) 回显章节=${echo}`,
    });

    if (!echo) {
      test.info().annotations.push({
        type: "info",
        description:
          "本模型未在正文回显思考章节，未观察到重复；复现断言跳过（依赖模型行为）。正文开头：" +
          text.slice(0, 120),
      });
      return;
    }

    // 3) 章节内容与 reasoning_text 重叠 = 真回显（重复来自模型正文输出，客户端从不写
    //    「思考过程」文本）；不重叠 = 模型自己写的转述 —— 上面那句提问**命令**它把推理写在
    //    「### 思考过程」章节里，所以标题出现并不等于回显。展示层此时按保守口径不剥才对
    //    （`assistant_texts_fuzzy_duplicate` 同样为 false），因此只记注解、不算失败。
    //    实测（2026-12-29）：kimi-k3.2-flash / minimax-m4 用英文 reasoning + 中文转述正文，
    //    正落在「有章节、不重叠」这一类。
    const headingIdx = ECHO_HEADINGS.map((h) => text.indexOf(h))
      .filter((i) => i >= 0)
      .sort((a, b) => a - b)[0];
    const echoSection = headingIdx >= 0 ? text.slice(headingIdx) : text;
    const overlaps = fuzzyOverlap(reasoning, echoSection);
    test.info().annotations.push({
      type: "repro",
      description: `思考章节与 reasoning 重叠=${overlaps}（正文 ${text.length} 字符 / reasoning ${reasoning.length} 字符）`,
    });
    if (!overlaps) {
      test.info().annotations.push({
        type: "info",
        description:
          "正文的「思考过程」章节与 reasoning_text 不重叠 → 是模型自己写的转述，不是回显；" +
          "展示层不剥是对的，复现断言跳过。正文开头：" +
          text.slice(0, 120),
      });
      return;
    }
    // 重叠 = 确认是回显（后续的「UI 必须剥除」由下一条用例断言）。
    expect(
      overlaps,
      "正文思考章节与 reasoning_text 重叠 → 确认为模型回显（这里只做数据侧确认）",
    ).toBe(true);
  });

  test("UI：回显思考章节被展示层剥除，思考只出现一次", async ({ page }) => {
    test.setTimeout(300_000);
    await setupRealLLMSessionPreferringKeyring(
      page,
      SID + "_ui",
      API_KEY,
      THINKING_CONFIG,
    );
    if (!(await ensureRealLlmModelCredential(page, API_KEY))) {
      test.skip(
        true,
        "未设置 API_KEY 且无 client_llm 密钥（钥匙串/E2E），跳过真实 LLM 用例",
      );
      return;
    }

    await sendMessage(page, QUESTION_ONE_PLUS_ONE);
    await waitForReadyWhileApproving(page, 240_000);

    // 折叠思考块（summary 标签「思考」）应存在。
    const thinkSummary = page.locator(".chat-tui-think-summary");
    await expect(thinkSummary).toBeVisible({ timeout: 10_000 });

    // 正文是否回显思考章节：若持久化正文包含标题，展示层应已剥除回显——
    // 「思考」只出现在独立思考段一次，正文段不再含回显标题（修复后的行为）。
    const assistant = await fetchAssistantForQuestion(
      page,
      QUESTION_ONE_PLUS_ONE,
    );
    const text = (assistant?.text ?? "").trim();
    const reasoning = (assistant?.reasoning_text ?? "").trim();
    if (hasEchoHeading(text)) {
      const headingIdx = ECHO_HEADINGS.map((h) => text.indexOf(h))
        .filter((i) => i >= 0)
        .sort((a, b) => a - b)[0];
      const echoSection = headingIdx >= 0 ? text.slice(headingIdx) : text;
      // 只有「章节内容与 reasoning 重叠」才证明是回显、展示层必须剥；模型自己写的转述
      // （kimi-k3.2-flash / minimax-m4 / 某些 glm 轮次）展示层按保守口径**不剥**才是对的，
      // 那时这条断言不该跑 —— 否则是假红（#882 放宽标题认别后更容易撞上）。
      const overlaps = fuzzyOverlap(reasoning, echoSection);
      test.info().annotations.push({
        type: "repro",
        description: `UI 剥除断言前置：回显章节与 reasoning 重叠=${overlaps}`,
      });
      if (!overlaps) {
        test.info().annotations.push({
          type: "info",
          description:
            "正文有「思考过程」章节但与 reasoning 不重叠 → 模型自写的转述，展示层不剥是对的；" +
            "剥除断言跳过（只保留「折叠思考块可见」这条）。",
        });
        return;
      }
      const thinkSectionCount = await page.evaluate(
        () =>
          document.querySelectorAll<HTMLElement>("section.chat-tui-turn--think")
            .length,
      );
      expect(
        thinkSectionCount,
        `回显章节应被展示层剥除，「思考」只在折叠块出现一次（思考段数量应为 1）`,
      ).toBe(1);
      const echoedInAnswer = await page.evaluate(() =>
        [
          ...document.querySelectorAll<HTMLElement>(
            "section.chat-tui-turn--assistant",
          ),
        ]
          .filter((el) => !el.classList.contains("chat-tui-turn--think"))
          .some((el) => (el.innerText ?? "").includes("思考过程")),
      );
      expect(echoedInAnswer, "正文段不应再包含回显的「思考过程」标题").toBe(
        false,
      );
    } else {
      test.info().annotations.push({
        type: "info",
        description: "本模型未回显思考章节，仅断言折叠思考块可见。",
      });
    }
  });
});
