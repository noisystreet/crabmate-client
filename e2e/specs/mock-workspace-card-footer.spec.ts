/**
 * 右列工作区卡片：底部那条「刷新列表 / 变更预览」要贴住**卡片下沿**。
 *
 * 它本来就排在滚动区之后（`frontend/src/app/shell/side_column/mod.rs`），但要真的贴底，
 * `.side-card-body` 这个列向 flex 子项得**占满卡片高度** —— 少了 `flex: 1` 它只占内容高度，
 * 工作区树短的时候这行按钮就停在树下面、卡片下沿之上（看着像浮在中间）。纯视觉回归，
 * 没有别的门禁能拦住它，所以按几何钉一条。
 *
 * 视口调高是刻意的：默认 840 高时树有可能比卡片还高，「内容本来就顶到底」会让断言恒绿。
 * 前置那条「树装得下、没有滚动条」不成立就直接红，不允许静默退化。
 */

import type { Page } from "@playwright/test";
import { test, expect } from "../fixtures/diagnostics";
import { TESTID } from "../fixtures/testids";

test.use({ viewport: { width: 1280, height: 1400 } });

type CardFooterGeo = {
  cardBottom: number;
  rowBottom: number;
  scrollClientHeight: number;
  scrollScrollHeight: number;
};

/** 卡片下沿 / 底部那行 / 滚动区的量测（同一次 evaluate 里取，避免中途重排）。 */
async function measureCardFooter(page: Page): Promise<CardFooterGeo> {
  return page.evaluate(() => {
    const card = document
      .querySelector(".side-column .side-card")
      ?.getBoundingClientRect();
    const row = document
      .querySelector(".workspace-list-refresh-row")
      ?.getBoundingClientRect();
    const scroll = document.querySelector<HTMLElement>(
      ".workspace-side-card-scroll",
    );
    return {
      cardBottom: card?.bottom ?? 0,
      rowBottom: row?.bottom ?? 0,
      scrollClientHeight: scroll?.clientHeight ?? 0,
      scrollScrollHeight: scroll?.scrollHeight ?? 0,
    };
  });
}

test("工作区卡片的刷新 / 变更预览贴住卡片下沿（树短时也不浮在中间）", async ({
  page,
  seed,
}) => {
  await seed("s_e2e_ws_footer", { sidePanelView: "workspace", sideWidth: 320 });
  await expect(page.getByTestId(TESTID.workspacePanel)).toBeVisible();

  // 前置：树装得下（没有滚动条）。不成立的话下面那条断言证明不了任何事。
  await expect
    .poll(
      async () => {
        const g = await measureCardFooter(page);
        return (
          g.cardBottom > 0 && g.scrollScrollHeight <= g.scrollClientHeight + 1
        );
      },
      { message: "工作区树须比卡片矮：视口高度或树条目数变了要回头调这条用例" },
    )
    .toBe(true);

  // 贴着卡片下沿（容差 1px：边框 / 亚像素取整）。
  await expect
    .poll(async () => {
      const g = await measureCardFooter(page);
      return Math.abs(g.cardBottom - g.rowBottom);
    })
    .toBeLessThan(2);
});
