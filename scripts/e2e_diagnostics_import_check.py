#!/usr/bin/env python3
"""E2E spec 的 `test` / `expect` 必须来自 `e2e/fixtures/diagnostics.ts`（#776）。

为什么要有这道看似多余的检查：失败取证（console / pageerror 落到 `test-results/`）
是挂在 `e2e/fixtures/diagnostics.ts` 里那个**自动 fixture** 上的。spec 只要还写

    import { test, expect } from "@playwright/test";

它的 `page` 上就没有监听器 —— console 静默丢掉，没有任何报错、没有任何红灯，
只有「下次真的失败时才发现 artifact 里什么都没有」。新 spec 复制粘贴旧样板就会
漂回这条路，所以按文本钉死（与 `check-e2e-no-sleep` / `check-e2e-skip-reason`
同一套判据：只按文本判，不做 TS 解析）。

判据（两条都对才算过）：

1. `e2e/specs/*.spec.ts` 必须从 `../fixtures/diagnostics` 导入 `test`；
2. `e2e/**/*.ts`（`node_modules` 除外）不得从 `@playwright/test` 导入 `test`。

`expect` 与类型导入（`import type { Page }`）照旧从 `@playwright/test` 拿 —— 会丢
console 的是 `test`（它才决定 `page` fixture 是谁建的），`expect` 与取证的挂载点无关。

已知盲点（与其它文本门禁同款，不做 TS 解析）：

- 只认**单行**的 `import { … } from "…";` —— 改写成多行 import 就看不见（漏报方向）；
- 规则 1 只看 `e2e/specs/` 的**直接**子文件（现在没有子目录）。真加了子目录，相对
  路径也不再是 `../fixtures/diagnostics`，这里会变红提醒改判据。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
E2E = ROOT / "e2e"
SPECS = E2E / "specs"
DIAGNOSTICS = "../fixtures/diagnostics"

# `import { a, b } from "x";` / `import type { T } from "x";`（e2e 里都是单行）。
IMPORT = re.compile(r'^import\s+(type\s+)?\{([^}]*)\}\s+from\s+"([^"]+)";')


def specifiers(items: str) -> list[str]:
    return [s.strip() for s in items.split(",") if s.strip()]


def check() -> list[str]:
    problems: list[str] = []
    for path in sorted(E2E.rglob("*.ts")):
        if "node_modules" in path.parts:
            continue
        rel = path.relative_to(ROOT).as_posix()
        has_diagnostics_test = False
        for lineno, line in enumerate(
            path.read_text(encoding="utf-8").splitlines(), 1
        ):
            m = IMPORT.match(line.strip())
            if not m:
                continue
            is_type_only, names, source = m.group(1), specifiers(m.group(2)), m.group(3)
            if source == DIAGNOSTICS and "test" in names and not is_type_only:
                has_diagnostics_test = True
                continue
            if source != "@playwright/test" or is_type_only:
                continue
            bad = [n for n in names if n == "test"]
            if bad:
                problems.append(
                    f"{rel}:{lineno}: 从 `@playwright/test` 导入了 "
                    f"{' / '.join(f'`{n}`' for n in bad)} —— 改从 "
                    f'`"{DIAGNOSTICS}"` 导入，否则失败时没有 console/pageerror'
                )
        if path.parent == SPECS and path.name.endswith(".spec.ts"):
            if not has_diagnostics_test:
                problems.append(
                    f"{rel}: 没有从 `{DIAGNOSTICS}` 导入 `test` "
                    f"（#776：失败取证 fixture 挂在那里）"
                )
    return problems


def main() -> int:
    problems = check()
    if problems:
        print("E2E diagnostics-import 门禁失败：", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\n提示：spec 顶部写成\n"
            '  import type { Page } from "@playwright/test";\n'
            '  import { test, expect } from "../fixtures/diagnostics";',
            file=sys.stderr,
        )
        return 1
    print(
        f"e2e diagnostics import: {len(list(SPECS.glob('*.spec.ts')))} 个 spec "
        "的 test 均来自 fixtures/diagnostics"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
