#!/usr/bin/env python3
"""E2E spec ↔ CI 覆盖一致性门禁（**排除式**，见 #776）。

背景：此前 CI 的 spec 名单是 workflow 里**手写**的 39 行，加一个 spec 得回头改 yml，
漏了就静默不跑 —— 曾有 21 个 spec 挂着「本机跑绿、尚未进 CI」而从不进 CI（也就从不变红）。
现在选择权在 `e2e/playwright.config.ts`：`chromium` project 用 `testIgnore` 排除
`real-llm-*`（要真模型密钥，按设计只本机），CI 只写 `--project=chromium`。

判据四条（都是精确相等，无白名单）：

1. CI（`e2e-playwright.yml`）的**非注释行**里不得再出现 `specs/<x>.spec.ts` ——
   手写名单一旦回来，本门禁就失去意义。
2. CI 的 Playwright 命令必须带 `--project=chromium`（排除式选择的入口）。
3. `e2e/playwright.config.ts` 必须：`chromium` project 带 `testIgnore: /real-llm-…/`，
   且存在 `real-llm` project 带 `testMatch: /real-llm-…/` —— 否则「排除了谁」无从判断。
4. `scripts/e2e_ci_pending.txt` 不得再登记任何 spec：该表已随 #776 删除，
   文件回来且有条目即失败（防止「待纳入 CI」的口子悄悄复生）。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github" / "workflows" / "e2e-playwright.yml"
CONFIG = ROOT / "e2e" / "playwright.config.ts"
PENDING = ROOT / "scripts" / "e2e_ci_pending.txt"
SPECS_DIR = ROOT / "e2e" / "specs"

LOCAL_ONLY_PREFIX = "real-llm-"
SPEC_REF_RE = re.compile(r"specs/[A-Za-z0-9_.\-]+\.spec\.ts")
# 配置里的两处判据（对源码文本做正则，不做 TS 解析）。
CHROMIUM_IGNORE_RE = re.compile(
    r'name:\s*"chromium"[\s\S]{0,400}?testIgnore:\s*/[^/]*real-llm-[^/]*/'
)
REAL_LLM_PROJECT_RE = re.compile(
    r'name:\s*"real-llm"[\s\S]{0,400}?testMatch:\s*/[^/]*real-llm-[^/]*/'
)


def ci_non_comment_lines() -> list[str]:
    return [
        raw
        for raw in WORKFLOW.read_text(encoding="utf-8").splitlines()
        if not raw.lstrip().startswith("#")
    ]


def pending_entries() -> list[tuple[str, int]]:
    if not PENDING.exists():
        return []
    out: list[tuple[str, int]] = []
    for lineno, raw in enumerate(PENDING.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        out.append((line.split()[0], lineno))
    return out


def main() -> int:
    problems: list[str] = []

    # 判据 1 + 2
    for lineno, raw in enumerate(
        WORKFLOW.read_text(encoding="utf-8").splitlines(), 1
    ):
        if raw.lstrip().startswith("#"):
            continue
        for m in SPEC_REF_RE.finditer(raw):
            problems.append(
                f".github/workflows/e2e-playwright.yml:{lineno} 又出现了手写 spec 名单 "
                f"`{m.group(0)}`（选择权应留在 e2e/playwright.config.ts 的排除式里）"
            )
    ci_text = "\n".join(ci_non_comment_lines())
    if "--project=chromium" not in ci_text:
        problems.append(
            "CI 的 Playwright 命令里没有 `--project=chromium`"
            "（排除式选择的入口；没有它就跑不到 chromium project 的 testIgnore）"
        )

    # 判据 3
    cfg = CONFIG.read_text(encoding="utf-8")
    if not CHROMIUM_IGNORE_RE.search(cfg):
        problems.append(
            "e2e/playwright.config.ts 的 `chromium` project 缺 "
            "`testIgnore: /…real-llm-…/`（排除式的前提）"
        )
    if not REAL_LLM_PROJECT_RE.search(cfg):
        problems.append(
            "e2e/playwright.config.ts 缺带 `testMatch: /…real-llm-…/` 的 "
            "`real-llm` project（真模型用例的落点）"
        )

    # 判据 4
    for name, lineno in pending_entries():
        problems.append(
            f"scripts/e2e_ci_pending.txt:{lineno} 又登记了 `{name}`"
            "（排除式之后没有「待纳入 CI」这回事，应删除）"
        )

    on_disk = sorted(p.name for p in SPECS_DIR.glob("*.spec.ts"))
    real_llm = [n for n in on_disk if n.startswith(LOCAL_ONLY_PREFIX)]

    if problems:
        print("E2E CI 覆盖门禁失败：", file=sys.stderr)
        for p in problems:
            print(f"  - {p}", file=sys.stderr)
        return 1

    print(
        f"e2e-ci-coverage: 排除式生效 —— CI 跑 {len(on_disk) - len(real_llm)} 个 spec"
        f"（磁盘共 {len(on_disk)}，其中 {len(real_llm)} 个 real-llm-* 只本机）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
