/**
 * 写盘工具卡的 diff 段渲染（#323 / Wave 2.2）—— **DOM 层**守卫。
 *
 * `coding_agent_client.md` §7 记着：diff 行着色与折叠只有 `diff_render.rs` 的 host 单测，
 * DOM 层没有 Playwright 守卫。这条把两块都钉在真实渲染路径上：
 *
 * 1. `detail_body_inner_html` 把围栏 diff 段切成逐行 `<span>`（增 / 删 / hunk / meta）；
 * 2. 超过 `crabmate-tool-card::DIFF_COLLAPSE_MAX_LINES`（40 行）的部分收进原生
 *    `<details class="chat-tui-diff-more">`，**默认折叠**，展开才看得到；
 * 3. 围栏标记本身不外泄到 DOM 文本。
 *
 * 数据走「播种会话 + 打开会话轨」（stored 工具行 → `tool_process_body_html`），不依赖 SSE 时序。
 *
 * 运行：
 *   cd e2e && no_proxy=127.0.0.1,localhost npx playwright test specs/mock-tool-diff-hunk.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import { openSessionInRail, seedSession } from "../fixtures/helpers";
import { TESTID } from "../fixtures/testids";

/** 与 `crabmate-tool-card` 的 `DIFF_COLLAPSE_MAX_LINES` 对齐（40）。 */
const COLLAPSE_MAX_LINES = 40;
const TAIL_LINES = 80;

/** diff 段正文（不含围栏）：2 行 meta + 1 行 hunk + `-old` + `+new` + 80 行增。 */
const DIFF_LINES: string[] = [
  "--- a/src/a.rs",
  "+++ b/src/a.rs",
  "@@ -1 +1,81 @@",
  "-old",
  "+new",
  ...Array.from({ length: TAIL_LINES }, (_, i) => `+line ${i}`),
];

/** 折叠块里应当藏着的行数（= 总行数 - 直出的 `COLLAPSE_MAX_LINES`）。 */
const HIDDEN_LINES = DIFF_LINES.length - COLLAPSE_MAX_LINES;

function longDiffDetail(): string {
  return [
    "变更预览（unified diff）",
    "",
    "`src/a.rs`",
    "```diff",
    ...DIFF_LINES,
    "```",
  ].join("\n");
}

function seededMessages() {
  return [
    {
      id: "u1",
      role: "user",
      text: "改一下 a.rs",
      reasoning_text: "",
      created_at: 1,
    },
    {
      id: "t1",
      role: "system",
      text: "✅ 写文件 完成",
      reasoning_text: longDiffDetail(),
      is_tool: true,
      tool_call_id: "tc_diff",
      tool_name: "apply_patch",
      created_at: 2,
    },
    {
      id: "a1",
      role: "assistant",
      text: "改好了。",
      reasoning_text: "",
      created_at: 3,
    },
  ];
}

async function expandToolDetail(page: Page) {
  const row = page.locator(".chat-tui-tool-details > summary").first();
  await expect(row).toBeVisible({ timeout: 15_000 });
  await row.click();
}

test("工具卡 diff：逐行着色 + 超出 40 行进原生 details 且默认折叠", async ({
  page,
}) => {
  const sid = `s_e2e_tool_diff_${Date.now()}`;
  await seedSession(page, sid, { session: { messages: seededMessages() } });
  await openSessionInRail(page, sid);

  const process = page.getByTestId(TESTID.chatTuiToolProcess).first();
  await expect(process).toBeAttached({ timeout: 15_000 });
  await expandToolDetail(page);

  // 1) 行类型：`-old` / `+new` / hunk / meta 各有着色类。
  const diff = page.locator(".chat-tui-diff").first();
  await expect(diff).toBeVisible();
  await expect(diff.locator(".chat-tui-diff-del")).toContainText("-old");
  await expect(diff.locator(".chat-tui-diff-add").first()).toContainText(
    "+new",
  );
  await expect(diff.locator(".chat-tui-diff-hunk")).toContainText("@@");
  await expect(diff.locator(".chat-tui-diff-meta").first()).toContainText(
    "--- a/src/a.rs",
  );

  // 2) 折叠：直出的 head + 一个默认关着的原生 <details>，两者行数加起来等于总行数。
  const more = diff.locator("details.chat-tui-diff-more");
  await expect(more).toHaveCount(1);
  await expect(more).toHaveJSProperty("open", false);
  await expect(more.locator("summary")).toContainText(
    `展开其余 ${HIDDEN_LINES} 行 diff`,
  );
  await expect(more.locator(".chat-tui-diff-line")).toHaveCount(HIDDEN_LINES);
  await expect(diff.locator(".chat-tui-diff-line")).toHaveCount(
    DIFF_LINES.length,
  );
  // 折叠块里的尾行在 DOM 里，但展开前**不可见**；head 里的首行无需展开就能读。
  await expect(more.locator(".chat-tui-diff-add").last()).not.toBeVisible();
  await expect(diff).toContainText("+line 0");

  // 3) 展开后尾行可见。
  await more.locator("summary").click();
  await expect(more).toHaveJSProperty("open", true);
  await expect(more.locator(".chat-tui-diff-add").last()).toBeVisible();
  await expect(more.locator(".chat-tui-diff-add").last()).toContainText(
    `+line ${TAIL_LINES - 1}`,
  );

  // 4) 围栏标记不外泄到 DOM 文本。
  await expect(page.getByTestId(TESTID.chatTuiTranscript)).not.toContainText(
    "```diff",
  );
});
