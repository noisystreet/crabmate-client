#!/usr/bin/env python3
"""`e2e/fixtures/**` 单文件行数上限（issue #776 P1 遗留）。

上次那个 `helpers.ts` 长到 **793 行** 才被按域拆开 —— 拆完之后没有任何东西拦着下一个文件
长回那个体量。这条门禁补上：**每个 fixture 文件 ≤ 400 行**。

判据：`e2e/fixtures/**/*.ts` 每个文件行数 ≤ `MAX_LINES`；超了就在同一个 PR 里按域拆
（或真的该涨时在同 PR 正文里写清为什么）。与 Rust 侧 `fn-nloc-ratchet` 的「单文件 ≤ 920 行」
同形 —— 是**结构上限**，不是「只减不增」的债表（那种见 `e2e_no_sleep_budget.txt`）。

为什么是 400：拆完后最大的是 `sse.ts` 338 行、`real_llm.ts` 324 行（两份 `setupRealLLMSession*`
去重之后），留约 60 行余量。

已知盲点：只数行数，不看内容 —— 「一个大文件拆成两个 390 行的」照样能过；要更严就得分域
命名约定，那不该由脚本判。
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "e2e" / "fixtures"
MAX_LINES = 400


def main() -> int:
    over: list[str] = []
    sizes: list[tuple[int, str]] = []
    for path in sorted(FIXTURES.rglob("*.ts")):
        n = len(path.read_text(encoding="utf-8").splitlines())
        rel = path.relative_to(ROOT).as_posix()
        sizes.append((n, rel))
        if n > MAX_LINES:
            over.append(f"{rel}: {n} 行 > 上限 {MAX_LINES}")
    sizes.sort(reverse=True)
    if over:
        print("E2E fixture 行数门禁失败：", file=sys.stderr)
        for problem in over:
            print(f"  - {problem}", file=sys.stderr)
        print(
            f"\n提示：按域拆到新的模块（如 `session.ts` / `sse_mock.ts` 那样），"
            f"别把 `MAX_LINES` 调大就完事 —— 真要涨，在同 PR 正文写清原因。\n"
            f"当前最大的几个："
            + "、".join(f"{rel} {n}" for n, rel in sizes[:3]),
            file=sys.stderr,
        )
        return 1
    top = sizes[0] if sizes else (0, "(无)")
    print(
        f"e2e fixture 行数: {len(sizes)} 个文件全部 ≤ {MAX_LINES} 行"
        f"（最大 {top[1]} {top[0]} 行）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
