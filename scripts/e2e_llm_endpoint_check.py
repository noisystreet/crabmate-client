#!/usr/bin/env python3
r"""真实 LLM 用例的**模型端点**只能有一处默认值（`e2e/fixtures/real_llm.ts`）。

为什么：`real-llm-*` 用例跑的是真模型，端点（api_base + model）就是「拿哪个模型跑」的输入。
原先只有 2 个 spec 自己读 `CRABMATE_E2E_LLM_API_BASE` / `CRABMATE_E2E_LLM_MODEL`，另外
7 个把 DeepSeek 默认值写在 `setupRealLLMSession*(page, sid, API_KEY)` 的缺省调用里 ——
于是「换个模型跑整套 real-llm」只对一部分用例生效：换个网关跑，一半用例照旧打到
`api.deepseek.com`，看着像产品坏了（2026-12-29 用 `glm-5.4` 实测踩到）。

判据（硬零，无预算文件）：

1. `e2e/**/*.ts`（`node_modules` 与唯一来源 `e2e/fixtures/real_llm.ts` 除外）的**代码**里
   不得出现端点默认值字面量（`api.deepseek.com` / `deepseek-v4-flash`），也不得自己
   读那三个 env（`CRABMATE_E2E_LLM_API_BASE` / `CRABMATE_E2E_LLM_MODEL` /
   `CRABMATE_E2E_LLM_THINKING_MODE`）—— 口径走 `resolveRealLlmEndpoint()` 与
   `resolveRealLlmThinkingMode()`（`setupRealLLMSession*` 的缺省已经接上它们，所以任何
   「不传 llmConfig」的调用天然吃 env）。思考模式同样要能覆盖：`glm-5.4` 这类模型**不许
   关闭思考**，网关直接 400 `Model does not support disabling thinking`，默认 `off` 的
   用例只会干等到就绪超时（看着像卡住）。
2. 唯一来源不得**悄悄失效**：`e2e/fixtures/real_llm.ts` 必须仍有 `DEFAULT_LLM_ENDPOINT`
   的两个默认值，并导出 `resolveRealLlmEndpoint` / `resolveRealLlmThinkingMode`，
   否则这条门禁会退化成永远通过。

已知盲点（与其它文本门禁同款，只按文本判、不做 TS 解析）：把默认值换成拼字符串 / 间接
变量就数不到；注释靠 `e2e_no_sleep_check.strip_comments` 剥，spec 头部示例命令里的
`no_proxy=…,api.deepseek.com` 属注释、不算。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
E2E = ROOT / "e2e"
SOURCE = "e2e/fixtures/real_llm.ts"

# 复用 no-sleep 门禁的注释剥法（同一套判据，避免两份 tokenizer 漂移）。
sys.path.insert(0, str(Path(__file__).resolve().parent))
from e2e_no_sleep_check import strip_comments  # noqa: E402

# 端点默认值（api_base + model）：只允许出现在唯一来源里。
ENDPOINT_LITERALS = ("api.deepseek.com", "deepseek-v4-flash")
# 端点 env 的读取同样只允许在唯一来源里。
ENV_READ = re.compile(
    r"process\.env\.(CRABMATE_E2E_LLM_API_BASE|CRABMATE_E2E_LLM_MODEL"
    r"|CRABMATE_E2E_LLM_THINKING_MODE)"
)


def scan_source() -> list[str]:
    """唯一来源自身：默认值还在、解析函数还导出（否则门禁永远绿）。"""
    path = ROOT / SOURCE
    if not path.is_file():
        return [f"{SOURCE}: 唯一来源不见了 —— 门禁会退化成永远通过"]
    text = path.read_text(encoding="utf-8")
    problems: list[str] = []
    for literal in ENDPOINT_LITERALS:
        if literal not in text:
            problems.append(
                f"{SOURCE}: 缺默认值字面量 `{literal}`（`DEFAULT_LLM_ENDPOINT`）"
            )
    if "export function resolveRealLlmEndpoint" not in text:
        problems.append(f"{SOURCE}: 缺 `export function resolveRealLlmEndpoint`")
    if "export function resolveRealLlmThinkingMode" not in text:
        problems.append(
            f"{SOURCE}: 缺 `export function resolveRealLlmThinkingMode`"
        )
    if "CRABMATE_E2E_LLM_THINKING_MODE" not in text:
        problems.append(f"{SOURCE}: 缺思考模式 env `CRABMATE_E2E_LLM_THINKING_MODE`")
    return problems


def scan() -> list[str]:
    problems = scan_source()
    for path in sorted(E2E.rglob("*.ts")):
        if "node_modules" in path.parts:
            continue
        rel = path.relative_to(ROOT).as_posix()
        if rel == SOURCE:
            continue
        text = strip_comments(path.read_text(encoding="utf-8"))
        for literal in ENDPOINT_LITERALS:
            for match in re.finditer(re.escape(literal), text):
                line = text.count("\n", 0, match.start()) + 1
                problems.append(
                    f"{rel}:{line}: 写死了端点默认值 `{literal}` —— "
                    "改用 `resolveRealLlmEndpoint()`（e2e/fixtures/real_llm.ts）"
                )
        for match in ENV_READ.finditer(text):
            line = text.count("\n", 0, match.start()) + 1
            problems.append(
                f"{rel}:{line}: 自己读 `{match.group(1)}` —— "
                "端点口径只有一处：`resolveRealLlmEndpoint()`"
            )
    return problems


def main() -> int:
    problems = scan()
    if problems:
        print("E2E 真实 LLM 端点门禁失败：", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\n提示：端点（api_base + model）只有一处口径 ——  "
            "`e2e/fixtures/real_llm.ts` 的 `resolveRealLlmEndpoint()`，它读 "
            "`CRABMATE_E2E_LLM_API_BASE` / `CRABMATE_E2E_LLM_MODEL`（缺省 DeepSeek）。"
            "\n      spec 里不要传 llmConfig 的 apiBase / model，也不要自己读这两个 env；"
            "\n      要换模型就设 env 跑同一份用例。",
            file=sys.stderr,
        )
        return 1
    scanned = [
        path
        for path in E2E.rglob("*.ts")
        if "node_modules" not in path.parts
        and path.relative_to(ROOT).as_posix() != SOURCE
    ]
    print(
        f"e2e llm endpoint: {len(scanned)} 个文件的端点都走 "
        "`resolveRealLlmEndpoint()`（0 处默认值 / env 直读）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
