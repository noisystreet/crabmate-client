/**
 * 回合结束把过程行折成一条摘要（issue #691 ②）：DOM 应用层的回归守卫。
 *
 * 规则层（哪些行算过程段、`MIN_RUN`、收尾词、复合段键）由 host 单测覆盖
 * （`frontend/src/domain/transcript_fold.rs`）；计划差量与文案在
 * `frontend/src/app/chat/transcript/fold_sync.rs` 的 tests。这里只钉三条 **DOM 事实**，
 * 任何一条挂了都说明接线错了：
 *   1. 两个连续工具行折成一条摘要，两个成员 wrap 拿到 `--folded` 且不可见；
 *   2. 点摘要展开：成员可见、摘要行仍在（`▾` + `aria-expanded=true`）、内容逐字还原；
 *   3. 再点折回；
 *   4. 查找跳到被折成员时该段自动展开、命中 wrap 带高亮（#704），用户随后手动折回不被抢回。
 *
 * 滚动补偿**不在**本 spec：折叠发生在视口上方时由浏览器原生 scroll anchoring 兜住，
 * 已用 playwright 探针在 chromium / webkit 上实测（`scrollTop` 随内容变矮精确补偿）。
 *
 * 运行：
 *   cd e2e && no_proxy=127.0.0.1,localhost npx playwright test specs/mock-turn-process-fold.spec.ts
 */
import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import { openSessionInRail, seedSession } from "../fixtures/helpers";
import { TESTID } from "../fixtures/testids";

const SID = "e2e-fold-session";
const TOOL_A = "read_file";
const TOOL_B = "list_dir";
// 断言语料用**正文**而不是工具名：工具名会按 locale 换成显示名（`read_file` → 「读取文件」），
// 拿原始 id 断言会在中文界面下假红。
const BODY_A = "A 的结果正文";
const BODY_B = "B 的结果正文";
const FINAL_ANSWER = "两个工具都跑完了。";

function toolRow(id: string, name: string, body: string) {
  return {
    id,
    role: "system",
    text: name,
    reasoning_text: body,
    is_tool: true,
    tool_call_id: id,
    tool_name: name,
    created_at: 2,
  };
}

/** 两条连续工具行 + 前后各一条消息：收口后中间那段折成一条摘要。 */
function foldMessages() {
  return [
    {
      id: "u-1",
      role: "user",
      text: "跑两个工具",
      reasoning_text: "",
      created_at: 1,
    },
    toolRow("tc-a", TOOL_A, "A 的结果正文"),
    toolRow("tc-b", TOOL_B, "B 的结果正文"),
    {
      id: "a-1",
      role: "assistant",
      text: FINAL_ANSWER,
      reasoning_text: "",
      created_at: 3,
    },
  ];
}

async function seedFoldedSession(page: Page) {
  await seedSession(page, SID, { session: { messages: foldMessages() } });
  await openSessionInRail(page, SID);
}

test("回合结束折过程行：一条摘要、点开逐字还原、再点折回", async ({ page }) => {
  await seedFoldedSession(page);

  const transcript = page.getByTestId(TESTID.chatTuiTranscript);
  const summary = transcript.locator(".chat-tui-fold-summary");
  // 摘要不重复：全列只有一条（成员 wrap 里不得再出现）。
  await expect(summary).toHaveCount(1);
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  await expect(summary.locator(".chat-tui-fold-text")).toContainText(
    "2 个工具",
  );

  const folded = transcript.locator(".chat-tui-turn-wrap--folded");
  await expect(folded).toHaveCount(2);
  await expect(folded.first()).toBeHidden();

  // 展开：成员回到可见，摘要行仍在（▾），内容逐字还原（不是重新渲染的新内容）。
  await summary.click();
  await expect(summary).toHaveAttribute("aria-expanded", "true");
  await expect(transcript.locator(".chat-tui-turn-wrap--folded")).toHaveCount(
    0,
  );
  await expect(transcript.locator('[data-tui-wrap-id="tc-a"]')).toBeVisible();
  await expect(transcript.locator('[data-tui-wrap-id="tc-b"]')).toBeVisible();
  await expect(transcript).toContainText(BODY_A);
  await expect(transcript).toContainText(BODY_B);

  // 折回：成员重新隐藏，摘要回到 ▸。
  await summary.click();
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  await expect(folded).toHaveCount(2);
});

test("查找跳到被折成员：该段自动展开，命中可见且不被抢回", async ({ page }) => {
  await seedFoldedSession(page);

  const transcript = page.getByTestId(TESTID.chatTuiTranscript);
  const summary = transcript.locator(".chat-tui-fold-summary");
  await expect(summary).toHaveAttribute("aria-expanded", "false");

  // 查找条目前只能从侧栏空白处右键打开（没有快捷键直达）。
  await page.locator(".nav-rail-scroll").click({ button: "right" });
  await page.getByText("当前会话内查找").click();
  await page.locator("#chat-find-input").fill(TOOL_A);

  // 命中被折成员仍计数（#704 非目标：匹配口径与计数不变）。
  await expect(page.locator(".chat-find-meta")).toHaveText("1 / 1");
  // 自动展开：摘要翻成 ▾，成员回到可见，命中 wrap 带高亮类。
  await expect(summary).toHaveAttribute("aria-expanded", "true");
  await expect(transcript.locator(".chat-tui-turn-wrap--folded")).toHaveCount(
    0,
  );
  const hit = transcript.locator('[data-tui-wrap-id="tc-a"]');
  await expect(hit).toBeVisible();
  await expect(hit).toHaveClass(/chat-tui-turn-wrap--find-hit/);
  await expect(hit).toHaveClass(/chat-tui-turn-wrap--find-current/);

  // 用户手动折回不被抢回：自动展开是「这一跳」的事件响应，不是持续守卫。
  await summary.click();
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  await expect(transcript.locator(".chat-tui-turn-wrap--folded")).toHaveCount(
    2,
  );
});
