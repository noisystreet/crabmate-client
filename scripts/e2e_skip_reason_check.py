#!/usr/bin/env python3
"""E2E spec 的 `test.skip` / `test.fixme` 必须带原因。

裸 `test.skip()` 让用例无声消失；`test.skip(cond)` 只给条件、不给理由，CI 日志里同样
看不出为什么跳过。规则：每个 `test.skip(` / `test.fixme(` 调用至少两个参数，且第二个
参数是非空字符串字面量（`'…'` / `"…"` / 模板串）。

需要跨行解析（现有用例几乎都是 `test.skip(` 换行再写条件与理由），所以不能靠 grep。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPEC_DIR = ROOT / "e2e" / "specs"

CALL = re.compile(r"\btest\.(skip|fixme)\s*\(")
STRING_LITERAL = re.compile(r"^(?:'[^']*'|\"[^\"]*\"|`[^`]*`)$")


def _in_line_comment(text: str, index: int) -> bool:
    """`index` 是否位于同一行的 `//` 注释里（注释里提到 `test.skip(` 不该报错）。

    先把行前缀里的字符串 / 模板字面量剥掉再找 `//`：否则
    `const u = "http://x"; test.skip(` 会因为 URL 里的 `//` 被当成整行注释而**静默漏检**
    —— 漏报比误报更坏，门禁看不见违规就等于没有门禁。
    """
    line_start = text.rfind("\n", 0, index) + 1
    prefix = text[line_start:index]
    kept: list[str] = []
    state: str | None = None
    i = 0
    while i < len(prefix):
        ch = prefix[i]
        if state is None:
            if ch in "'\"`":
                state = ch
                kept.append(" ")
            else:
                kept.append(ch)
            i += 1
            continue
        if ch == "\\":
            i += 2
            continue
        if ch == state:
            state = None
        i += 1
    return "//" in "".join(kept)


def _extract_args(text: str, open_paren: int) -> str:
    """从 `(` 起做括号匹配，返回参数区文本；字符串与注释里的括号不计。"""
    depth = 0
    i = open_paren
    start = open_paren + 1
    state: str | None = None
    while i < len(text):
        ch = text[i]
        nxt = text[i + 1] if i + 1 < len(text) else ""
        if state is None:
            if ch == "/" and nxt == "/":
                state = "line"
                i += 2
                continue
            if ch == "/" and nxt == "*":
                state = "block"
                i += 2
                continue
            if ch in "'\"`":
                state = ch
                i += 1
                continue
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
                if depth == 0:
                    return text[start:i]
            i += 1
            continue
        if state == "line":
            if ch == "\n":
                state = None
            i += 1
            continue
        if state == "block":
            if ch == "*" and nxt == "/":
                state = None
                i += 2
                continue
            i += 1
            continue
        if ch == "\\":
            i += 2
            continue
        if state in "'\"`" and ch == state:
            state = None
        i += 1
    return text[start:]


def _split_top_level(args: str) -> list[str]:
    """按顶层逗号切参数；字符串与嵌套括号里的逗号不切。"""
    parts: list[str] = []
    buf: list[str] = []
    depth = 0
    i = 0
    state: str | None = None
    while i < len(args):
        ch = args[i]
        nxt = args[i + 1] if i + 1 < len(args) else ""
        if state is None:
            if ch == "/" and nxt == "/":
                state = "line"
                i += 2
                continue
            if ch == "/" and nxt == "*":
                state = "block"
                i += 2
                continue
            if ch in "'\"`":
                state = ch
                buf.append(ch)
                i += 1
                continue
            if ch in "([{":
                depth += 1
            elif ch in ")]}":
                depth -= 1
            elif ch == "," and depth == 0:
                parts.append("".join(buf))
                buf = []
                i += 1
                continue
            buf.append(ch)
            i += 1
            continue
        if state == "line":
            if ch == "\n":
                state = None
            buf.append(ch)
            i += 1
            continue
        if state == "block":
            if ch == "*" and nxt == "/":
                state = None
                buf.append("*/")
                i += 2
                continue
            buf.append(ch)
            i += 1
            continue
        if ch == "\\":
            buf.append(args[i : i + 2])
            i += 2
            continue
        if ch == state:
            state = None
        buf.append(ch)
        i += 1
    parts.append("".join(buf))
    result = [p.strip() for p in parts]
    # prettier 会给多行调用补尾随逗号，切出来会多一个空 part；只清尾部。
    while result and result[-1] == "":
        result.pop()
    return result


def main() -> int:
    problems: list[str] = []
    for path in sorted(SPEC_DIR.glob("*.spec.ts")):
        text = path.read_text(encoding="utf-8")
        for match in CALL.finditer(text):
            if _in_line_comment(text, match.start()):
                continue
            line = text.count("\n", 0, match.start()) + 1
            args = _split_top_level(_extract_args(text, match.end() - 1))
            rel = path.relative_to(ROOT)
            if len(args) < 2:
                problems.append(
                    f"{rel}:{line}: `test.{match.group(1)}` 需要第二个参数写明跳过原因"
                    f"（当前 {len(args)} 个参数）"
                )
                continue
            reason = args[1]
            if not STRING_LITERAL.match(reason) or reason[1:-1].strip() == "":
                problems.append(
                    f"{rel}:{line}: `test.{match.group(1)}` 的第二个参数必须是非空字符串"
                    f"字面量，实际为 `{reason}`"
                )
    if problems:
        print("E2E skip reason 检查失败：", file=sys.stderr)
        for problem in problems:
            print(f"  {problem}", file=sys.stderr)
        print(
            "\n提示：确实无法在本机跑的真实模型用例才 skip；环境差异请写进 expect 的失败信息，"
            "不要用 test.skip 掩盖。",
            file=sys.stderr,
        )
        return 1
    print("E2E skip reason：每个 test.skip / test.fixme 都带原因")
    return 0


if __name__ == "__main__":
    sys.exit(main())
