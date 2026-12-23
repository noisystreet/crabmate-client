#!/usr/bin/env python3
"""`e2e/specs/**` 不许再手写 SSE 帧文本（issue #822，接 #776 P1 的收尾）。

为什么：批 0–3（#816 / #818 / #820 / #821）把 `customType` 清零了，但 spec 里还散着
**不含 customType** 的手写帧 —— 纯文本 delta（`` `id: 2\\ndata: Hello\\n\\n` ``）、
`TEXT_MESSAGE_CONTENT` / `RUN_FINISHED` / `RUN_ERROR` / `TOOL_CALL_*` 的 JSON 串
（实测 59 处 / 22 个文件）。它们同样是「协议一改就得满仓改字符串」，只是不在
`scripts/check-e2e-custom-type.sh` 的计数里。

帧的信封与帧体现在都在 `e2e/fixtures/sse.ts`（`frame()` / `delta()` /
`textMessageContent()` / `runFinished()` / `runError()` / `toolCall*()`），形状由
`e2e/specs/sse-fixture-shape.spec.ts` 对着 `fixtures/sse_ag_ui_golden.jsonl` 核对。

判据（棘轮，与 `scripts/e2e_no_sleep_check.py` / `e2e_custom_type_check.py` 同形）：

1. `e2e/specs/**/*.ts` 里 `\\ndata: ` 这个**手写帧信封**的出现次数必须 `<=` 它在
   `scripts/e2e_sse_literal_budget.txt` 里的 `max=`；
2. 预算里没登记的文件，计数 > 0 即失败（新写一处没人拦）；
3. 预算里的条目已清零（或文件已删）也算失败 —— 清掉一处就把数字改小，棘轮只减不增。

扫描根只有 `e2e/specs/`：`e2e/fixtures/sse.ts` 就是源，天然不在范围内。

已知盲点（与其它门禁同款，只按文本判、不做 TS 解析）：

- 只数 `\\ndata: ` 这个形状。把信封拆开拼（`"data: " + body`）或写成多 `data:` 行
  （`multiDataFrame` 的产出）就数不到 —— 前者本来就没人这么写，后者是构造器的活。
- 注释靠一个小 tokenizer 剥（复用 `e2e_no_sleep_check.strip_comments`）；它在正则字面量
  含引号时会失准，方向是**误报**（被注释掉的也算），会当场变红，不会静默放过。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPECS = ROOT / "e2e" / "specs"
BUDGET = ROOT / "scripts" / "e2e_sse_literal_budget.txt"

# 复用 no-sleep 门禁的注释剥法（同一套判据，避免两份 tokenizer 漂移）。
sys.path.insert(0, str(Path(__file__).resolve().parent))
from e2e_no_sleep_check import strip_comments  # noqa: E402

# `\ndata: ` —— spec 里的源码形态是「反斜杠 + n」紧跟 `data: `。
FRAME_LITERAL = re.compile(r"\\ndata: ")

# 金样形状核对器本身要拿帧文本当断言期望值（它不产帧，是核对器），排除。
EXEMPT = {"e2e/specs/sse-fixture-shape.spec.ts"}


def scan_counts() -> dict[str, int]:
    counts: dict[str, int] = {}
    for path in sorted(SPECS.rglob("*.ts")):
        rel = path.relative_to(ROOT).as_posix()
        if rel in EXEMPT:
            continue
        n = len(FRAME_LITERAL.findall(strip_comments(path.read_text(encoding="utf-8"))))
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
                f"scripts/e2e_sse_literal_budget.txt:{lineno}: "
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
                f"{path}: {actual} 处手写 `\\ndata: ` 帧文本未登记（#822：帧要走 "
                f"e2e/fixtures/sse.ts 的构造器，不要再手写帧文本）"
            )
        elif actual > allowed:
            problems.append(f"{path}: 手写帧 {actual} 处 > 预算 max={allowed}")
        elif actual < allowed:
            problems.append(
                f"{path}: 手写帧已降到 {actual} 处，预算还写着 max={allowed} "
                f"—— 棘轮要跟着改小（清零就删掉这条）"
            )
    if problems:
        print("E2E SSE 手写帧门禁失败：", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\n提示：帧用 `e2e/fixtures/sse.ts` 的构造器 —— `frame(id, body)`，帧体取 "
            "`delta(text)` / `textMessageContent(text)` / `json({...})` / `runFinished()` / "
            "`runError()` / `toolCall*()`。",
            file=sys.stderr,
        )
        return 1
    print(
        f"e2e sse literal: 剩余 {sum(counts.values())} 处手写 `\\ndata: ` 帧文本"
        f"（{len(counts)} 个文件，均在预算内）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
