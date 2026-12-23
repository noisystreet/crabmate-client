#!/usr/bin/env python3
r"""`e2e/specs/**` 不许再自己写 `page.route("**/chat/stream")`（issue #776 P1「统一 mock 入口」）。

为什么：`/chat/stream` 的 mock 曾经有两种入口 —— `installMockSse`（`fixtures/sse_mock.ts`）与
8 个 spec 各自手写的一份 `page.route("**/chat/stream", …)`。手写那份的差异其实全是**参数**
（固定正文 / 正文序列 / 按调用序号算正文、`x-stream-job-id` 固定或自增、额外响应头、
要不要 POST 计数），机制一模一样：跳过非 POST → `route.fulfill` 200 + SSE 头 + 正文。
于是收成 `installChatStreamRoute(page, script, opts)`（同文件），`installMockSse` 变成它的
老签名包装；8 个 spec 都已迁完（现为硬零）。

判据（硬零，无预算文件，与 `check-e2e-diagnostics-import` 同形）：

`e2e/**/*.ts`（`node_modules` 与**实现本身** `e2e/fixtures/sse_mock.ts` 除外）里 `\.route(` 紧跟
`**/chat/stream` 字面量的**出现次数必须为 0**。扫描面不止 `e2e/specs/`：写手写路由的样板在
fixture 里同样不该复活（`sse_mock.ts` 是唯一例外 —— `installChatStreamRoute` 的实现就在那儿）。

只盯 `page.route` + 那个 glob：spec 里 `/chat/stream` 这个字符串还有别的合法用法
（fetch 层流式 mock 的 `url.includes("/chat/stream")`、断言里的注释/措辞），那些不算。

已知盲点（与其它文本门禁同款，只按文本判、不做 TS 解析）：

- 换个写法就数不到：`page.route(/\\/chat\\/stream$/, …)`、经由变量传 glob（`const G = "**/chat/stream"`）。
  真要绕总能绕 —— 这条门禁防的是「复制粘贴旧样板」，不是恶意。
- 注释靠 `e2e_no_sleep_check.strip_comments` 剥；它在正则字面量含引号时会失准，方向是**误报**。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
E2E = ROOT / "e2e"

# 唯一允许出现这条 route 的地方 —— 共享实现本身。
ALLOWED = {"e2e/fixtures/sse_mock.ts"}

# 复用 no-sleep 门禁的注释剥法（同一套判据，避免两份 tokenizer 漂移）。
sys.path.insert(0, str(Path(__file__).resolve().parent))
from e2e_no_sleep_check import strip_comments  # noqa: E402

# `.route(` 后面紧跟（可跨行）`**/chat/stream` 的引号字面量。
ROUTE_GLOB = re.compile(r"\.route\(\s*[\"'`]\*\*/chat/stream[\"'`]")


def scan() -> list[str]:
    problems: list[str] = []
    for path in sorted(E2E.rglob("*.ts")):
        if "node_modules" in path.parts:
            continue
        rel = path.relative_to(ROOT).as_posix()
        if rel in ALLOWED:
            continue
        text = strip_comments(path.read_text(encoding="utf-8"))
        for match in ROUTE_GLOB.finditer(text):
            line = text.count("\n", 0, match.start()) + 1
            problems.append(
                f"{rel}:{line}: 手写 `page.route(\"**/chat/stream\")` —— 改用 "
                f"`installChatStreamRoute(page, script, opts)`（e2e/fixtures/sse_mock.ts）"
            )
    return problems


def main() -> int:
    problems = scan()
    if problems:
        print("E2E chat/stream 路由门禁失败：", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\n提示：`installChatStreamRoute(page, 正文 | 正文字符串[] | (call) => 正文, "
            "{ conversationId?, streamJobId?, headers? })` —— 它自带头（content-type / "
            "expose / x-conversation-id / x-stream-job-id）与 `{ posts }` 计数读口。",
            file=sys.stderr,
        )
        return 1
    scanned = sum(
        1
        for x in E2E.rglob("*.ts")
        if "node_modules" not in x.parts
        and x.relative_to(ROOT).as_posix() not in ALLOWED
    )
    print(
        f"e2e chat-stream route: {scanned} 个 e2e/**.ts（除 sse_mock.ts）里 0 处手写 page.route"
        " —— 都走 installChatStreamRoute"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
