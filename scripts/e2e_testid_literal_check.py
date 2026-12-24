#!/usr/bin/env python3
r"""`e2e/**` 不许再写 `data-testid` 字面量（issue #776 P1「选择器常量表」）。

为什么：`getByTestId("status-bar")` 与 `'[data-testid="status-bar"]'` 这种字面量曾散在 43 个
spec / 3 个 fixture 里（199 + 163 处、76 个名字）—— 前端改一个 testid 就得满仓 grep 字符串，
拼错一个只是在运行时「元素找不到」。现在它们只有一处来源：`e2e/fixtures/testids.ts` 的
`TESTID` 表（`camelCase(testid)` 为键）。

判据（硬零，无预算文件）：

1. `e2e/**/*.ts`（`node_modules` 与表本身 `e2e/fixtures/testids.ts` 除外）里不得出现
   `getByTestId("…")` / `getByTestId('…')` / ``getByTestId(`…`)`` 这种**写死的字面量**参数：
   改写成 `getByTestId(TESTID.statusBar)`；带插值的模板
   （`` getByTestId(`nav-session-${sid}`) ``）合规 —— 那种拼不出常量。
2. 表自身不得有**两个 key 指向同一个 testid**（重复值 = 迟早改一个忘一个）。

**为什么不门禁 `[data-testid="…"]` 字符串**：`page.evaluate` / `waitForFunction` /
`addInitScript` 的闭包在**浏览器**里跑，Playwright 只序列化函数源码、**不带模块 import** ——
在那里写 `TESTID.x` 会在页内抛 `ReferenceError: _testids is not defined`（实测：全套件
76 例红）。所以页面内可以留字面量字符串（或把值当参数传进去）；Node 侧的
`page.locator(`[data-testid="${TESTID.x}"]`)` 用常量没问题，但这条门禁不管它。

**优先 `getByRole`**：能按 role + 可访问名定位的（按钮 / 对话框 / 输入框）先用 `getByRole`；
testid 只在没有稳定 role 时用（见 `e2e/README.md`「添加新测试」）。

已知盲点（与其它文本门禁同款，只按文本判、不做 TS 解析）：

- 换个写法就数不到：`page.locator("[data-testid=" + x + "]")`、把 testid 拼进变量再传。
- 注释靠 `e2e_no_sleep_check.strip_comments` 剥；它在正则字面量含引号时会失准，方向是**误报**。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
E2E = ROOT / "e2e"
TABLE = "e2e/fixtures/testids.ts"

# 复用 no-sleep 门禁的注释剥法（同一套判据，避免两份 tokenizer 漂移）。
sys.path.insert(0, str(Path(__file__).resolve().parent))
from e2e_no_sleep_check import strip_comments  # noqa: E402

# `getByTestId("x")` / `getByTestId('x')` / ``getByTestId(`x`)`` —— 写死的字面量参数。
# 引号串没有插值一说；模板串只在**不含 `${`** 时才算字面量（`` `nav-session-${sid}` `` 合规）。
GET_BY_TESTID = re.compile(
    r"getByTestId\(\s*(?:[\"'][^\"']*[\"']|`[^`$]*`)"
)
# 表本身的自检：两个 key 指向同一个 testid 迟早会漂（改一个忘一个）。
TABLE_ENTRY = re.compile(r'^\s+([A-Za-z0-9_]+): "([a-z0-9-]+)",$', re.M)


def scan_table() -> list[str]:
    """表自身的一致性：`TESTID` 的值不许重复（重复 = 迟早改一个忘一个）。"""
    table = (ROOT / TABLE).read_text(encoding="utf-8")
    entries = TABLE_ENTRY.findall(table)
    problems: list[str] = []
    if not entries:
        problems.append(f"{TABLE}: 解析不出任何 `key: \"testid\"` 条目")
    seen: dict[str, str] = {}
    for key, value in entries:
        if value in seen:
            problems.append(
                f"{TABLE}: `{key}` 与 `{seen[value]}` 指向同一个 testid `{value}`"
            )
        seen.setdefault(value, key)
    return problems


def scan() -> list[str]:
    problems: list[str] = scan_table()
    for path in sorted(E2E.rglob("*.ts")):
        if "node_modules" in path.parts:
            continue
        rel = path.relative_to(ROOT).as_posix()
        if rel == TABLE:
            continue
        text = strip_comments(path.read_text(encoding="utf-8"))
        for pattern, what in ((GET_BY_TESTID, "getByTestId(…) 写死的字面量"),):
            for match in pattern.finditer(text):
                line = text.count("\n", 0, match.start()) + 1
                problems.append(
                    f"{rel}:{line}: {what} —— 改用 `TESTID.<name>` "
                    f"（e2e/fixtures/testids.ts）"
                )
    return problems


def main() -> int:
    problems = scan()
    if problems:
        print("E2E data-testid 字面量门禁失败：", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\n提示：`page.getByTestId(TESTID.statusBar)`。表里没有的名字就加到 "
            "`e2e/fixtures/testids.ts`；"
            "\n      能用 role + 可访问名定位的优先 `getByRole`。"
            "\n      注意：`page.evaluate`/`waitForFunction`/`addInitScript` 的闭包在浏览器里跑，"
            "不能引 `TESTID`（那会 ReferenceError）—— 那里写字符串，或把值当参数传进去。",
            file=sys.stderr,
        )
        return 1
    scanned = [
        path
        for path in E2E.rglob("*.ts")
        if "node_modules" not in path.parts
        and path.relative_to(ROOT).as_posix() != TABLE
    ]
    print(
        f"e2e testid literal: {len(scanned)} 个文件的 testid 都走 TESTID 表（0 处字面量）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
