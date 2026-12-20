#!/usr/bin/env python3
"""E2E 里不许新增 `waitForTimeout`（#776）。

固定睡眠把「等某个信号」换成「猜多久够」：慢机器上不够（假红）、快机器上白等
（拖时长），而且 CI 是 `retries: 0`，一 flake 就红。要等的是**信号**：
`expect(...)` / `expect.poll(...)` / `page.waitForFunction(...)` / `waitForText(...)`。

判据（棘轮，与 `scripts/css_literals_budget.txt` 同形）：

1. `e2e/**/*.ts` 里 `.waitForTimeout(` **调用**的计数（注释里的不算）必须 `<=`
   它在 `scripts/e2e_no_sleep_budget.txt` 里的 `max=`；
2. 预算里没登记的文件，计数 > 0 即失败（新写的睡眠没人拦）；
3. 预算里的条目已清零（或文件已删）也算失败 —— 清掉一处就顺手把数字改小，
   预算只减不增，不留「已经清了但数字还很大」的假余量。

已知盲点（与其它门禁同款，只按文本判、不做 TS 解析）：注释靠一个手写小 tokenizer
剥（`strip_comments`），它**保留字符串内容** —— 正则字面量里出现引号（如 `/['"]/`）
会让引号配平失准，后续的 `//` / `/* */` 可能被当成代码（**误报**方向：被注释掉的调用
也被计入）。误报会当场变红，不会静默放过。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
E2E = ROOT / "e2e"
BUDGET = ROOT / "scripts" / "e2e_no_sleep_budget.txt"

CALL = re.compile(r"\.waitForTimeout\s*\(")


def strip_comments(text: str) -> str:
    """把 `//` 与 `/* */` 注释剥成空白（字符串 / 模板串里的内容保留）。

    只按文本数调用数，注释里提到 `waitForTimeout` 不该算 —— 本轮就有一处
    doc comment 在解释「为什么不用它」。
    """
    out: list[str] = []
    i = 0
    state: str | None = None
    while i < len(text):
        ch = text[i]
        nxt = text[i + 1] if i + 1 < len(text) else ""
        if state is None:
            if ch == "/" and nxt == "/":
                state = "//"
                i += 2
                continue
            if ch == "/" and nxt == "*":
                state = "/*"
                i += 2
                continue
            if ch in "'\"`":
                state = ch
            out.append(ch)
            i += 1
            continue
        if state == "//":
            if ch == "\n":
                state = None
                out.append(ch)
            i += 1
            continue
        if state == "/*":
            if ch == "*" and nxt == "/":
                state = None
                i += 2
                continue
            if ch == "\n":
                out.append(ch)
            i += 1
            continue
        # 字符串 / 模板串内部：转义跳两格，引号收尾
        if ch == "\\":
            out.append(text[i : i + 2])
            i += 2
            continue
        if ch == state:
            state = None
        out.append(ch)
        i += 1
    return "".join(out)


def scan_counts() -> dict[str, int]:
    counts: dict[str, int] = {}
    for path in sorted(E2E.rglob("*.ts")):
        if "node_modules" in path.parts:
            continue
        n = len(CALL.findall(strip_comments(path.read_text(encoding="utf-8"))))
        if n:
            counts[path.relative_to(ROOT).as_posix()] = n
    return counts


def read_budget() -> dict[str, int]:
    budget: dict[str, int] = {}
    for lineno, raw in enumerate(BUDGET.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        m = re.fullmatch(r"(\S+)\s+max=(\d+)", line)
        if not m:
            raise SystemExit(
                f"scripts/e2e_no_sleep_budget.txt:{lineno}: "
                f"行格式应为 `<path> max=<n>`，实际为 {line!r}"
            )
        budget[m.group(1)] = int(m.group(2))
    return budget


def main() -> int:
    counts = scan_counts()
    budget = read_budget()
    problems: list[str] = []
    for path in sorted(set(counts) | set(budget)):
        actual = counts.get(path, 0)
        allowed = budget.get(path)
        if allowed is None:
            problems.append(
                f"{path}: {actual} 处 `waitForTimeout` 未登记（#776：不许新增固定睡眠；"
                f"要等什么就等它的信号）"
            )
        elif actual > allowed:
            problems.append(
                f"{path}: `waitForTimeout` {actual} 处 > 预算 max={allowed}"
            )
        elif actual < allowed:
            problems.append(
                f"{path}: `waitForTimeout` 已降到 {actual} 处，预算还写着 "
                f"max={allowed} —— 棘轮要跟着改小（清零就删掉这条）"
            )
    if problems:
        print("E2E no-sleep 门禁失败：", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\n提示：要等用真信号 —— `expect(locator)` / `expect.poll(...)` / "
            "`page.waitForFunction(...)` / `waitForText(...)`。",
            file=sys.stderr,
        )
        return 1
    print(
        f"e2e no-sleep: 剩余 {sum(counts.values())} 处 `waitForTimeout`"
        f"（{len(counts)} 个文件，均在预算内）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
