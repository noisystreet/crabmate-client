/**
 * 复现 issue #715：**收尾后最后一轮的思考被丢掉**（会话里查不到）。
 *
 * 时序照 serve 实际发射（`agent_turn/turn_loop/outer_loop.rs::outer_loop_emit_answer_segment_transition`：
 * 非首轮只在模型调用前发 `turn_segment_end` + `turn_segment_start{kind:"answer"}`，
 * **不**发 `assistant_answer_phase`；该 phase 由 `cm_llm::api::sse_parser` 在本轮首个正文 delta 前补发）：
 *
 *   ① 工具前 reasoning → ② assistant_answer_phase → ③ 工具前旁白 →
 *   ④ parsing_tool_calls → ⑤ TOOL_CALL_START → ⑥ TOOL_CALL_RESULT → ⑦ turn_tool_phase_end →
 *   ⑧ turn_segment_end → ⑨ turn_segment_start{kind:"answer"} →
 *   ⑩ 末轮 reasoning ← 唯一没有工具边界接走的一段 → ⑪ assistant_answer_phase → ⑫ 终答 → ⑬ RUN_FINISHED
 *
 * 为什么不是 `mock-post-tool-thinking.spec.ts`：那条 mock 在工具后多插了一个
 * `assistant_answer_phase`，把 lane 推成 `AnsweringPendingFollowupBubble`，下一个正文 delta 前
 * 触发 `rotate_loading_segment` → `finalize_loading_segment`，顺手把 overlay 里的 reasoning
 * 合进了 stored 行 —— 于是它恰好绕过了这条 bug（现在绿，CI 也不跑它）。
 *
 * 断言（修复前应失败）：
 *   1. 收尾（就绪）后，末轮 reasoning 仍在思考段 `section.chat-tui-turn--think` 里；
 *   2. 落盘的会话里查得到它（任一 message 的 `reasoning_text` 含该串）；
 *   3. 工具前那段思考不得因修复而消失（旁证，钉住只有末轮丢）。
 *
 * 运行：
 *   ./scripts/e2e-playwright.sh specs/mock-last-round-thinking.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import {
  installDelayedMockSse,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";
import { fetchPersistedSession } from "../fixtures/session_assertions";

const STREAM_DELAY_MS = 60;
const CONV_ID = "e2e-last-round-thinking";
/** 工具前思维链（工具边界接走 → 收尾后应当还在）。 */
const PRE_TOOL_THINKING = "先确认 715 的现场：这轮得先调一次工具。";
/** 工具前旁白（正文相）。 */
const PRE_TOOL_COMMENTARY = "我先看一下 turn_layout 的收尾链路。";
const TOOL_CALL_ID = "tc_715";
const TOOL_NAME = "read_file";
const TOOL_SUMMARY = "读 turn_layout/mod.rs";
/** 末轮思维链：本用例核心，收尾后必须还在。 */
const LAST_ROUND_THINKING =
  "工具结果回来了；这是最后一轮的思考，收尾之后它必须还在会话里。";
const FINAL_ANSWER = "结论：末轮思考在收尾时被丢掉。";

function buildLastRoundThinkingSse(): string[] {
  let id = 1;
  const next = (payload: string) => {
    const line = `id: ${id}\ndata: ${payload}\n\n`;
    id += 1;
    return line;
  };
  return [
    // ① 工具前思维链（lane 默认 Reasoning）
    next(
      JSON.stringify({
        type: "REASONING_MESSAGE_CONTENT",
        messageId: "r-1",
        delta: PRE_TOOL_THINKING,
      }),
    ),
    // ② 首段正文前：进入正文相
    next(
      JSON.stringify({ type: "CUSTOM", customType: "assistant_answer_phase" }),
    ),
    // ③ 工具前旁白
    next(PRE_TOOL_COMMENTARY),
    // ④ 解析工具调用
    next(
      JSON.stringify({
        type: "CUSTOM",
        customType: "parsing_tool_calls",
        data: { parsing: true },
      }),
    ),
    // ⑤ 工具调用声明
    next(
      JSON.stringify({
        type: "TOOL_CALL_START",
        toolCallId: TOOL_CALL_ID,
        name: TOOL_NAME,
        summary: TOOL_SUMMARY,
      }),
    ),
    // ⑥ 工具结果
    next(
      JSON.stringify({
        type: "TOOL_CALL_RESULT",
        toolCallId: TOOL_CALL_ID,
        content: "（turn_layout/mod.rs 内容略）",
        metadata: { name: TOOL_NAME, ok: true, summary: TOOL_SUMMARY },
      }),
    ),
    // ⑦ 工具批结束
    next(
      JSON.stringify({
        type: "CUSTOM",
        customType: "turn_tool_phase_end",
        data: { phase: "tool_end" },
      }),
    ),
    // ⑧ 上一段结束
    next(
      JSON.stringify({
        type: "CUSTOM",
        customType: "turn_segment_end",
        data: { segmentId: "seg-model-round-1" },
      }),
    ),
    // ⑨ 新一轮 answer 段开始（outer loop 非首轮；**不**跟 assistant_answer_phase）
    next(
      JSON.stringify({
        type: "CUSTOM",
        customType: "turn_segment_start",
        data: { segmentId: "seg-model-round-2", kind: "answer" },
      }),
    ),
    // ⑩ 末轮思维链 ← 本用例的 bug 触发点
    next(
      JSON.stringify({
        type: "REASONING_MESSAGE_CONTENT",
        messageId: "r-2",
        delta: LAST_ROUND_THINKING,
      }),
    ),
    // ⑪ 本轮首段正文前：sse_parser 补发 answer_phase
    next(
      JSON.stringify({ type: "CUSTOM", customType: "assistant_answer_phase" }),
    ),
    // ⑫ 终答
    next(FINAL_ANSWER),
    // ⑬ 流结束
    next(JSON.stringify({ type: "RUN_FINISHED", threadId: "", runId: "1" })),
  ];
}

/** 所有思考段（含折叠内容）的 textContent。 */
async function readThinkTexts(
  page: import("@playwright/test").Page,
): Promise<string[]> {
  return page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>("section.chat-tui-turn--think")]
      .map((el) => el.textContent ?? "")
      .filter((t) => t.trim().length > 0),
  );
}

type PersistedRow = {
  role?: string;
  is_tool?: boolean;
  text?: string;
  reasoning_text?: string;
};

test("收尾后最后一轮的思考必须留在会话里", async ({ page }) => {
  const events = buildLastRoundThinkingSse();
  const sid = `s_e2e_last_round_think_${Date.now()}`;

  await seedSession(page, sid);
  await installDelayedMockSse(page, events, STREAM_DELAY_MS, CONV_ID);
  await sendMessage(page, "分析一下 issue 715 的末轮思考");

  const transcript = page.getByTestId("chat-tui-transcript");
  await expect(page.getByTestId("status-bar")).toContainText("就绪", {
    timeout: 45_000,
  });
  await expect(transcript).toContainText(FINAL_ANSWER, { timeout: 15_000 });

  const thinkTexts = await readThinkTexts(page);

  // 旁证：工具前那段思考（被工具边界接走的）必须还在。
  expect(
    thinkTexts.some((t) => t.includes(PRE_TOOL_THINKING)),
    `工具前思考也没了（不只是末轮）：thinkTexts=${JSON.stringify(thinkTexts)}`,
  ).toBe(true);

  // 核心：末轮 reasoning 仍应落在思考段里。
  expect(
    thinkTexts.some((t) => t.includes(LAST_ROUND_THINKING)),
    `收尾后末轮思考被丢掉（issue #715）。thinkTexts=${JSON.stringify(thinkTexts)}`,
  ).toBe(true);

  // 落盘侧：会话里任一 message 的 reasoning_text 应含末轮思考（对应 issue 的
  // 「整份 web_sessions.json 0 命中」）。
  await expect
    .poll(
      async () => {
        const session = await fetchPersistedSession(page, sid);
        const rows = (session?.messages ?? []) as PersistedRow[];
        return rows.some((m) =>
          (m.reasoning_text ?? "").includes(LAST_ROUND_THINKING),
        );
      },
      { timeout: 15_000 },
    )
    .toBe(true);
});
