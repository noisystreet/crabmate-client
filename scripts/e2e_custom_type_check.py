#!/usr/bin/env python3
"""`e2e/specs/**` 不许再手写 `customType`（#776 P1）：帧要走 `e2e/fixtures/sse.ts`。

为什么：spec 里手写 `'id: N\\ndata: {"type":"CUSTOM","customType":"…"}\\n\\n'` 这种帧文本，
协议一改就得满仓改字符串（曾有 226 处 / 41 个文件）。帧的信封与帧体现在都在
`e2e/fixtures/sse.ts`，它的形状由 `e2e/specs/sse-fixture-shape.spec.ts` 对着
`fixtures/sse_ag_ui_golden.jsonl` 核对。

判据（棘轮，与 `scripts/e2e_no_sleep_budget.txt` 同形）：

1. `e2e/specs/**/*.ts` 里 `customType` 的**出现次数**必须 `<=` 它在
   `scripts/e2e_custom_type_budget.txt` 里的 `max=`；
2. 预算里没登记的文件，计数 > 0 即失败（新写一处没人拦）；
3. 预算里的条目已清零（或文件已删）也算失败 —— 清掉一处就把数字改小，棘轮只减不增。

扫描根只有 `e2e/specs/`：`e2e/fixtures/sse.ts` 就是源，天然不在范围内。

已知盲点（与其它门禁同款，只按文本判、不做 TS 解析）：

- 只数 `customType` 字样 —— 手写 `{"type":"CUSTOM"}` 而不带 `customType` 的帧漏得掉
  （那种帧本来就少，且 `CUSTOM` 的语义全靠 customType）。
- 注释靠一个小 tokenizer 剥（复用 `e2e_no_sleep_check.strip_comments`）；它在正则字面量
  含引号时会失准，方向是**误报**（被注释掉的也算），会当场变红，不会静默放过。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPECS = ROOT / "e2e" / "specs"
BUDGET = ROOT / "scripts" / "e2e_custom_type_budget.txt"

# 复用 no-sleep 门禁的注释剥法（同一套判据，避免两份 tokenizer 漂移）。
sys.path.insert(0, str(Path(__file__).resolve().parent))
from e2e_no_sleep_check import strip_comments  # noqa: E402

CUSTOM_TYPE = re.compile(r"customType")

# 金样形状核对器本身就要读 `customType`（它不产帧，是核对器），排除。
EXEMPT = {"e2e/specs/sse-fixture-shape.spec.ts"}


def scan_counts() -> dict[str, int]:
    counts: dict[str, int] = {}
    for path in sorted(SPECS.rglob("*.ts")):
        rel = path.relative_to(ROOT).as_posix()
        if rel in EXEMPT:
            continue
        n = len(CUSTOM_TYPE.findall(strip_comments(path.read_text(encoding="utf-8"))))
        if n:
            counts[rel] = n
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
                f"scripts/e2e_custom_type_budget.txt:{lineno}: "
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
                f"{path}: {actual} 处 `customType` 未登记（#776：帧要走 "
                f"e2e/fixtures/sse.ts 的构造器，不要再手写帧文本）"
            )
        elif actual > allowed:
            problems.append(f"{path}: `customType` {actual} 处 > 预算 max={allowed}")
        elif actual < allowed:
            problems.append(
                f"{path}: `customType` 已降到 {actual} 处，预算还写着 max={allowed} "
                f"—— 棘轮要跟着改小（清零就删掉这条）"
            )
    if problems:
        print("E2E customType 门禁失败：", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\n提示：帧用 `e2e/fixtures/sse.ts` 的 `custom()` / `numbered()` / "
            "`frame()`（帧体→`frame(id, body)`，剧本→`toolTurn()` 等）。",
            file=sys.stderr,
        )
        return 1
    print(
        f"e2e customType: 剩余 {sum(counts.values())} 处 `customType`"
        f"（{len(counts)} 个文件，均在预算内）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
