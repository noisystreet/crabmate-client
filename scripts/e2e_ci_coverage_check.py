#!/usr/bin/env python3
"""E2E spec ↔ CI 覆盖一致性门禁。

判据三条（都是精确相等，没有白名单）：

1. `e2e/specs/*.spec.ts` 里每个 spec，要么出现在
   `.github/workflows/e2e-playwright.yml` 的显式列表里，要么登记在
   `scripts/e2e_ci_pending.txt` 并写明理由。`real-llm-*` 除外 —— 它们按设计
   只在本机跑（需要 `API_KEY`），CI 不跑是对的。
2. `scripts/e2e_ci_pending.txt` 的每条都必须：文件真实存在、当前**不在** CI 列表、
   且带非空理由。登记了却不说明为什么，等于没有登记；已经在 CI 里还登记着，
   说明这张表在撒谎。
3. CI 列表里的每个路径都必须真实存在（拼错路径会让 CI 静默少跑一个文件）。

为什么要这道门禁：CI 的 spec 列表是按「Victauri 批次迁入」逐次**手写**的
（workflow 的 git 历史可见），新增 spec 没人回头补，于是仓库里躺着 25 个
从不进 CI 的 spec —— 其中 `mock-workspace-git-badge` 还被
`docs/design/client_capability_matrix.md` 当作「DOM 层守卫」写进文档。
文件存在 ≠ 有守卫：不进 CI 的 spec 在合并前不会变红。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github" / "workflows" / "e2e-playwright.yml"
SPECS_DIR = ROOT / "e2e" / "specs"
PENDING = ROOT / "scripts" / "e2e_ci_pending.txt"

CI_RE = re.compile(r"specs/([A-Za-z0-9_.-]+\.spec\.ts)")
PENDING_RE = re.compile(r"^([A-Za-z0-9_.-]+\.spec\.ts)\s*#\s*(\S.*)$")

# 只本机跑（需要真实模型密钥），CI 不跑且**不**要求登记。
LOCAL_ONLY_PREFIX = "real-llm-"


def ci_specs() -> set[str]:
    """workflow 里显式列出的 spec 文件名（跳过注释行）。"""
    names: set[str] = set()
    for raw in WORKFLOW.read_text(encoding="utf-8").splitlines():
        if raw.lstrip().startswith("#"):
            continue
        for m in CI_RE.finditer(raw):
            names.add(m.group(1))
    return names


def pending_entries() -> list[tuple[str, str, int]]:
    """(文件名, 理由, 行号)；格式不合法直接失败。"""
    entries: list[tuple[str, str, int]] = []
    for lineno, raw in enumerate(PENDING.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        m = PENDING_RE.match(line)
        if not m:
            raise SystemExit(
                f"错误: {PENDING.relative_to(ROOT)}:{lineno} 格式不合法（应为 "
                f"`<name>.spec.ts  # <理由>`）：{line}"
            )
        entries.append((m.group(1), m.group(2).strip(), lineno))
    return entries


def main() -> int:
    problems: list[str] = []

    on_disk = {p.name for p in SPECS_DIR.glob("*.spec.ts")}
    in_ci = ci_specs()
    pending = pending_entries()
    pending_names = {name for name, _, _ in pending}

    # 判据 3：CI 列表不得指向不存在的文件。
    for name in sorted(in_ci - on_disk):
        problems.append(
            f"CI 列表里的 `specs/{name}` 不存在（路径拼错会让 CI 静默少跑一个文件）"
        )

    # 判据 1：磁盘上的每个 spec 都要有归属。
    for name in sorted(on_disk):
        if name.startswith(LOCAL_ONLY_PREFIX):
            continue
        if name in in_ci:
            continue
        if name in pending_names:
            continue
        problems.append(
            f"`e2e/specs/{name}` 既不在 CI 列表里，也没登记到 "
            f"scripts/e2e_ci_pending.txt（不进 CI 的 spec 在合并前不会变红）"
        )

    # 判据 2：登记表的每条都要有效。
    for name, reason, lineno in pending:
        if name not in on_disk:
            problems.append(
                f"scripts/e2e_ci_pending.txt:{lineno} 登记的 `{name}` 不存在（陈旧条目）"
            )
        if name in in_ci:
            problems.append(
                f"scripts/e2e_ci_pending.txt:{lineno} 的 `{name}` 已经在 CI 列表里"
                f"（陈旧条目，应删除）"
            )
        if not reason:
            problems.append(
                f"scripts/e2e_ci_pending.txt:{lineno} 的 `{name}` 没有理由"
            )
        if name.startswith(LOCAL_ONLY_PREFIX):
            problems.append(
                f"scripts/e2e_ci_pending.txt:{lineno} 不该登记 `{name}`"
                f"（`real-llm-*` 按设计只本机跑）"
            )

    if problems:
        print("E2E CI 覆盖门禁失败：", file=sys.stderr)
        for p in problems:
            print(f"  - {p}", file=sys.stderr)
        return 1

    print(
        f"e2e-ci-coverage: {len(in_ci)} 个 spec 在 CI，"
        f"{len(pending)} 个登记待纳入，"
        f"{sum(1 for n in on_disk if n.startswith(LOCAL_ONLY_PREFIX))} 个 real-llm 只本机跑"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
