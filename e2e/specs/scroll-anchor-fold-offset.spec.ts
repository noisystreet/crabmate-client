/**
 * 折叠发生在**视口上方**时，浏览器原生 scroll anchoring 必须把 `scrollTop` 补上 ——
 * 这是 issue #691 ② 决定不引入 TUI 那套 `reanchor_log` / `remap_after_fold` 的依据。
 *
 * 本 spec 不依赖 app / serve：直接 `setContent` 复刻 `frontend/styles/layout-chat.css` 的
 * 两层结构（`.messages` 滚动容器 + `.messages-inner` 内容根，`overflow-anchor: auto` 在
 * 内容根上），折叠动作与 `transcript/fold_sync.rs` 同形（成员 `display:none` + 段首插摘要）。
 *
 * 断言的是**性质**而不是像素值：
 *   - 场景前提成立（折叠确实让内容变矮了）；
 *   - 浏览器确实动了 `scrollTop`；
 *   - 正在读的那一块在视口里的位置没变（<2px）。
 *
 * 反例（会红的情形）：给某个容器加 `overflow: hidden` / `overflow-anchor: none`，
 * 或者把内容根换成 `position: absolute` —— 那时折叠会让正在读的内容整体上移。
 */
import { test, expect } from "../fixtures/diagnostics";

const ROW_H = 72;
const N_PROC = 12;
const N_HIST = 20;
const SCROLLER_H = 300;
/** 过程段（0..864）之后的区间；1200 让视口完全落在「后面那些轮」上。 */
const START_SCROLL_TOP = 1200;

const HTML = `<!doctype html><html><head><style>
  html,body{margin:0}
  #scroller{height:${SCROLLER_H}px;overflow-y:auto;overflow-x:hidden;display:flex;flex-direction:column}
  #inner{display:flex;flex-direction:column;align-items:stretch;gap:12px;min-height:min-content;
         overflow-anchor:auto;flex:0 0 auto;width:100%}
  .row,.hist{height:${ROW_H - 12}px;margin-bottom:12px;background:#eee}
</style></head><body>
<div id="scroller"><div id="inner">
  <div id="proc"></div><div id="hist"></div>
  <div id="anchor" style="height:120px;background:#cde">正在阅读的后续回合</div>
</div></div>
<script>
  const proc = document.getElementById('proc');
  for (let i = 0; i < ${N_PROC}; i++) {
    const d = document.createElement('div');
    d.className = 'row';
    d.textContent = 'process ' + i;
    proc.appendChild(d);
  }
  const hist = document.getElementById('hist');
  for (let i = 0; i < ${N_HIST}; i++) {
    const d = document.createElement('div');
    d.className = 'hist';
    d.textContent = 'later turn ' + i;
    hist.appendChild(d);
  }
</script></body></html>`;

type Snapshot = { scrollTop: number; scrollHeight: number; anchorTop: number };

async function snapshot(
  page: import("@playwright/test").Page,
): Promise<Snapshot> {
  return page.evaluate(() => {
    const scroller = document.getElementById("scroller") as HTMLElement;
    const anchor = document.getElementById("anchor") as HTMLElement;
    return {
      scrollTop: scroller.scrollTop,
      scrollHeight: scroller.scrollHeight,
      anchorTop: anchor.getBoundingClientRect().top,
    };
  });
}

test("折叠在视口上方时，正在阅读的内容不位移", async ({ page }) => {
  await page.setContent(HTML);
  await page.evaluate((top) => {
    (document.getElementById("scroller") as HTMLElement).scrollTop = top;
  }, START_SCROLL_TOP);

  const before = await snapshot(page);
  expect(before.scrollTop).toBe(START_SCROLL_TOP);

  // 折叠：成员 display:none + 段首摘要（与 fold_sync 的 DOM 动作同形）。
  await page.evaluate((summaryH) => {
    const proc = document.getElementById("proc") as HTMLElement;
    const summary = document.createElement("div");
    summary.className = "chat-tui-fold-summary";
    summary.style.height = `${summaryH}px`;
    summary.style.marginBottom = "12px";
    summary.textContent = "▸ 12 步 · 12 个工具 · 完成";
    proc.parentElement?.insertBefore(summary, proc);
    document.querySelectorAll(".row").forEach((row) => {
      (row as HTMLElement).style.display = "none";
    });
  }, ROW_H - 12);
  // 原生 scroll anchoring 在同一次布局里补 `scrollTop`，走两帧足够 ——
  // 用「一帧」排拍而不是 `waitForTimeout(120)` 猜墙钟（与 mock-scroll-behavior 同口径）。
  await page.evaluate(
    () =>
      new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      ),
  );

  const after = await snapshot(page);
  const shrunk = before.scrollHeight - after.scrollHeight;
  const compensated = before.scrollTop - after.scrollTop;
  const jump = Math.abs(after.anchorTop - before.anchorTop);

  // 前提：真的变矮了（否则下面的断言没有意义）。
  expect(shrunk, "折叠应让内容明显变矮").toBeGreaterThan(300);
  // 浏览器确实动过 scrollTop（不是靠「内容刚好没变」蒙过去的）。
  expect(compensated, "scrollTop 应随内容变矮而减少").toBeGreaterThan(0);
  // 结论：正在读的内容留在原地。
  expect(jump, "正在阅读的内容不该位移").toBeLessThan(2);
});
