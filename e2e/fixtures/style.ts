/**
 * 读计算样式 —— 断言颜色 / 尺寸只走这一个入口。
 *
 * 为什么需要它：`getComputedStyle` 返回的是**解析后**的值，而同一个视觉区块未必由你
 * 期望的那个属性画出来。典型陷阱是背景色：用 `radial-gradient(...)`、伪元素或覆盖层
 * 绘制的元素，其 `background-color` 恒为 `transparent`，拿它去比设计 token 永远不成立
 * （Issue #678 ① 就是卡在这里 —— 启动页 `#cm-boot-splash` 的底色是渐变）。
 *
 * 所以写断言前先回答：**这块像素是哪个 CSS 属性画的？** 拿不准就先打印
 * `background-color` 与 `background-image` 两个值看看。
 */
import { Page } from "@playwright/test";

/**
 * 读 `property`（CSS 属性名，kebab-case，如 `background-color` / `background-image`，
 * 也支持 `--bg` 这类自定义属性）的计算值；`id` 省略时读文档根 `<html>`。
 *
 * 元素不存在时返回空串 —— 让 `expect(...).toBe(...)` 直接失败，而不是抛 find 错误。
 */
export async function readComputed(
  page: Page,
  property: string,
  opts: { id?: string } = {},
): Promise<string> {
  const value = await page.evaluate(
    (args: { property: string; id?: string }) => {
      const el = args.id
        ? document.getElementById(args.id)
        : document.documentElement;
      if (!el) return "";
      return getComputedStyle(el).getPropertyValue(args.property);
    },
    { property, id: opts.id },
  );
  return value.trim();
}
