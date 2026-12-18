#!/usr/bin/env python3
"""目录规模上限（警戒线）+ 根级平铺冻结（#597 引入，#748 精简）。

## 为什么需要它

`scripts/fn-nloc-ratchet.sh` 的 920 行单文件硬帽防的是巨型文件，不防「一个域整体膨胀」——
`#597` 为此加过逐目录**等值**预算（涨落都要改数字）。2026-12-18 复盘（#748）：

- 自 `#597` 以来 141 个提交里 80 个（57%）改过 `layout_budget.txt`；
- 提交历史里没有一次「因为它拦下来而改设计」—— 等值预算退化成了收费站；
- 等值语义让删代码也要改文件；同域并发 PR 必撞同一行；
- 理由列平均 891 字符、最长 5116 —— 已经是一份按域的增长日志（与 CHANGELOG / PR body 重复）。

所以精简为三条规则（增长理由归 PR body 与 `CHANGELOG.md`）：

- **Rule A · 上限警戒线**（`scripts/layout_budget.txt`）：登记的目录实际 `.rs` 行数必须 **≤** `max=`。
  变小不失败（不用动文件）；**超了才失败** → 同一 PR 把 `max` 改上去并在 PR 描述写清为什么涨。
  `scope=recursive` 递归统计、`scope=direct` 只统计直接子文件；`recursive` 条目不得是另一条目的祖先
  （嵌套登记会重复计数）。
- **Rule B · 根级平铺冻结**（`scripts/layout_root_flat.txt`）：逐文件冻结 `frontend/src/app/*.rs` ——
  新增根级文件 fail，清单里的文件消失也 fail（双向 = stale 检查）。
- **Rule C · 域目录登记**（`scripts/layout_budget.txt` 的**裸路径**行）：`frontend/src/app` 的
  **直接子目录**必须逐个登记 —— 新增域目录是一次决策，删掉 / 改名也要同步（stale 检查）。

## 用法

- 默认：跑三条规则，全绿退出 0；
- `--print-baseline`：按实测值重列 `max=`（沿用文件里已选的上限条目）+ app 域名单 + 冻结清单；
  可以拿来刷新数字，**不是**给你挑条目的；
- `--print-candidates`：列出 ≥ `MIN_DOMAIN_LINES` 的目录（含嵌套）—— 挑警戒线用这张；
- `--print-flat`：重列根级冻结清单。
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUDGET_FILE = ROOT / "scripts" / "layout_budget.txt"
FLAT_FILE = ROOT / "scripts" / "layout_root_flat.txt"

# 与 fn_nloc_rust_metrics.py 同一组扫描根（排除 target/），--print-candidates 用
SCAN_ROOTS = (
    ROOT / "crates",
    ROOT / "desktop-tauri" / "src-tauri" / "src",
    ROOT / "mobile-tauri" / "src-tauri" / "src",
    ROOT / "frontend" / "src",
)

# Rule C 的域根：它的**直接**子目录必须逐个登记（只有名字，不设数字）
DOMAIN_ROOT = "frontend/src/app"

# 「值得单设一条上限」的规模下限：--print-candidates 的阈值
MIN_DOMAIN_LINES = 3000

# Rule B 冻结的是这个目录下**直接**的 .rs
FLAT_DIR = ROOT / "frontend" / "src" / "app"


def _lines(path: Path) -> int:
    with path.open("r", encoding="utf-8", errors="replace") as f:
        return sum(1 for _ in f)


def _rust_files(base: Path) -> list[Path]:
    return [p for p in base.rglob("*.rs") if "target" not in p.parts]


def _recursive_lines(base: Path) -> int:
    return sum(_lines(p) for p in _rust_files(base))


def _direct_lines(base: Path) -> int:
    return sum(_lines(p) for p in base.glob("*.rs"))


def _actual_lines(rel: str, scope: str) -> int | None:
    """相对路径的实际行数；目录不存在返回 None。"""
    base = ROOT / rel
    if not base.is_dir():
        return None
    return _direct_lines(base) if scope == "direct" else _recursive_lines(base)


class Ceiling:
    __slots__ = ("rel", "max_lines", "scope")

    def __init__(self, rel: str, max_lines: int, scope: str) -> None:
        self.rel = rel
        self.max_lines = max_lines
        self.scope = scope


def _parse_budget(path: Path) -> tuple[list[Ceiling], set[str], list[str]]:
    """两种行：`<dir> max=<n> scope=<recursive|direct>`（上限）/ `<dir>`（app 域目录名单）。"""
    ceilings: list[Ceiling] = []
    domains: set[str] = set()
    errors: list[str] = []
    seen: dict[str, int] = {}
    if not path.is_file():
        return ceilings, domains, [f"预算文件不存在：{path.relative_to(ROOT)}"]
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        body = raw.split("#", 1)[0].strip()
        if not body:
            continue
        fields = body.split()
        rel = fields[0]
        if rel in seen:
            errors.append(f"{path.name}:{lineno} `{rel}` 重复登记（首次在第 {seen[rel]} 行）")
            continue
        if len(fields) == 1:
            rest = rel[len(DOMAIN_ROOT) + 1 :] if rel.startswith(DOMAIN_ROOT + "/") else ""
            if not rest or "/" in rest:
                errors.append(
                    f"{path.name}:{lineno} 只有一列的条目是 Rule C 的域名单，"
                    f"必须形如 `{DOMAIN_ROOT}/<domain>`（直接子目录）"
                )
                continue
            seen[rel] = lineno
            domains.add(rel)
            continue
        if len(fields) != 3 or not fields[1].startswith("max=") or not fields[2].startswith("scope="):
            errors.append(
                f"{path.name}:{lineno} 格式应为 `<dir> max=<n> scope=<recursive|direct>`"
                "（上限）或 `<dir>`（域名单）"
            )
            continue
        try:
            max_lines = int(fields[1][len("max=") :])
        except ValueError:
            errors.append(f"{path.name}:{lineno} `max=` 不是整数")
            continue
        scope = fields[2][len("scope=") :]
        if scope not in ("recursive", "direct"):
            errors.append(f"{path.name}:{lineno} `scope=` 只能是 recursive / direct")
            continue
        seen[rel] = lineno
        ceilings.append(Ceiling(rel, max_lines, scope))
    return ceilings, domains, errors


def _parse_flat(path: Path) -> tuple[set[str], list[str]]:
    if not path.is_file():
        return set(), [f"冻结清单不存在：{path.relative_to(ROOT)}"]
    files: set[str] = set()
    errors: list[str] = []
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        if line in files:
            errors.append(f"{path.name}:{lineno} `{line}` 重复")
            continue
        files.add(line)
    return files, errors


def _check_ceilings(ceilings: list[Ceiling]) -> list[str]:
    """Rule A：实际 ≤ `max=`；变小不报（上限语义），超了才报。"""
    problems: list[str] = []
    for c in ceilings:
        actual = _actual_lines(c.rel, c.scope)
        if actual is None:
            problems.append(f"{c.rel} 已不存在（陈旧条目，请删除）")
            continue
        if actual == 0:
            problems.append(f"{c.rel} 已无 .rs 文件（陈旧条目，请删除）")
            continue
        if actual > c.max_lines:
            problems.append(
                f"{c.rel} 超出上限 {c.max_lines} → 实际 {actual}（+{actual - c.max_lines}）："
                "确认该增长后在同一 PR 把 max 改上去，并在 PR 描述写清为什么涨"
            )
    for a in ceilings:
        if a.scope != "recursive":
            continue
        for b in ceilings:
            if a.rel != b.rel and b.rel.startswith(a.rel + "/"):
                problems.append(f"{a.rel}（recursive）同时登记了 {b.rel} —— 嵌套登记会重复计数")
    return problems


def _check_flat(frozen: set[str]) -> list[str]:
    """Rule B：`frontend/src/app/*.rs` 逐文件冻结（新增 / 消失都是问题）。"""
    actual = {str(p.relative_to(ROOT)) for p in FLAT_DIR.glob("*.rs")}
    problems = [
        f"新增根级文件 {rel} —— 新文件必须落在域目录（#597），或先登记预算再冻结"
        for rel in sorted(actual - frozen)
    ]
    problems += [
        f"清单里的 {rel} 已不存在（陈旧条目，请删除）" for rel in sorted(frozen - actual)
    ]
    return problems


def _app_direct_child(rel: str) -> str | None:
    """`<DOMAIN_ROOT>/<name>` 且只有一层 → 返回 `<name>`，否则 None。"""
    if not rel.startswith(DOMAIN_ROOT + "/"):
        return None
    rest = rel[len(DOMAIN_ROOT) + 1 :]
    return rest if rest and "/" not in rest else None


def _check_domains(domains: set[str], ceilings: list[Ceiling]) -> list[str]:
    """Rule C：`frontend/src/app` 的直接子目录必须逐个登记（只查名字，不查数字）。

    「已登记」= 域名单里的裸路径行 ∪ 该目录自己的上限条目（同一目录只写一处）。
    """
    domain = ROOT / DOMAIN_ROOT
    if not domain.is_dir():
        return [f"域根不存在：{DOMAIN_ROOT}（改名了？请同步本脚本与预算文件）"]
    from_domains = {n for n in (_app_direct_child(d) for d in domains) if n}
    from_ceilings = {n for n in (_app_direct_child(c.rel) for c in ceilings) if n}
    registered = from_domains | from_ceilings
    actual_names = {p.name for p in domain.iterdir() if p.is_dir()}
    problems = [
        f"{DOMAIN_ROOT}/{name} 未登记 —— 新域目录是一次决策："
        f"在 {BUDGET_FILE.name} 里加一行 `{DOMAIN_ROOT}/{name}`"
        for name in sorted(actual_names - registered)
    ]
    problems += [
        f"域名单里的 {DOMAIN_ROOT}/{name} 已不存在（请从 {BUDGET_FILE.name} 删除该行）"
        for name in sorted(registered - actual_names)
    ]
    problems += [
        f"{DOMAIN_ROOT}/{name} 既在域名单又有上限条目 —— 同一目录只写一处（上限条目已算登记）"
        for name in sorted(from_domains & from_ceilings)
    ]
    return problems


def _print_baseline() -> None:
    ceilings, _domains, errors = _parse_budget(BUDGET_FILE)
    if errors:
        print(f"# 现有 {BUDGET_FILE.name} 解析报错（先修）：", file=sys.stderr)
        for e in errors:
            print(f"#   {e}", file=sys.stderr)
    print(
        f"# ===== {BUDGET_FILE.name}（实测基线：max 按实际重列；沿用已选的上限条目与域名单）====="
    )
    print(
        "# 格式：`<dir>  max=<n>  scope=<recursive|direct>`（上限）"
        " 或 `<dir>`（frontend/src/app 的直接子目录）"
    )
    for c in ceilings:
        actual = _actual_lines(c.rel, c.scope) or 0
        print(f"{c.rel}  max={actual}  scope={c.scope}")
    if not ceilings:
        print("# （还没有上限条目：用 `--print-candidates` 挑最大的非嵌套域，写成上面的第一行格式）")
    print()
    covered = {n for n in (_app_direct_child(c.rel) for c in ceilings) if n}
    app_dir = ROOT / DOMAIN_ROOT
    if app_dir.is_dir():
        for name in sorted(p.name for p in app_dir.iterdir() if p.is_dir()):
            if name not in covered:
                print(f"{DOMAIN_ROOT}/{name}")
    print()
    print(f"# ===== {FLAT_FILE.name}（当前根级 .rs；只减不增）=====")
    _print_flat()


def _print_candidates() -> int:
    """列出扫描根下所有 ≥ MIN_DOMAIN_LINES 的目录（含嵌套），供人工挑上限条目。"""
    rows: list[tuple[int, str]] = []
    for root in SCAN_ROOTS:
        if not root.is_dir():
            continue
        dirs = {d for d in root.rglob("*") if d.is_dir() and "target" not in d.parts}
        dirs.add(root)
        for d in dirs:
            total = _recursive_lines(d)
            if total >= MIN_DOMAIN_LINES:
                rows.append((total, str(d.relative_to(ROOT))))
    if not rows:
        print("没有 ≥ %d 行的目录" % MIN_DOMAIN_LINES, file=sys.stderr)
        return 1
    print(f"# ≥ {MIN_DOMAIN_LINES} 行的目录（嵌套关系会同时列出，挑上限时自己去重）")
    for total, rel in sorted(rows, key=lambda r: -r[0]):
        inside = "  <= 本项已覆盖子目录" if any(
            other != rel and other.startswith(rel + "/") for _, other in rows
        ) else ""
        print(f"{rel:45s} {total:7d}{inside}")
    return 0


def _print_flat() -> None:
    for p in sorted(FLAT_DIR.glob("*.rs")):
        print(str(p.relative_to(ROOT)))


def main(argv: list[str]) -> int:
    if "--print-baseline" in argv:
        _print_baseline()
        return 0
    if "--print-flat" in argv:
        _print_flat()
        return 0
    if "--print-candidates" in argv:
        return _print_candidates()

    ceilings, domains, errors = _parse_budget(BUDGET_FILE)
    frozen, flat_errors = _parse_flat(FLAT_FILE)
    problems = errors + flat_errors
    if not problems:
        problems = (
            _check_ceilings(ceilings)
            + _check_flat(frozen)
            + _check_domains(domains, ceilings)
        )

    if problems:
        print("[layout-budget] 目录上限警戒线 / 根级冻结 / 域名单（#597 → #748）：", file=sys.stderr)
        for p in problems:
            print(f"  {p}", file=sys.stderr)
        print(
            "  用法：`python3 scripts/layout_budget_check.py --print-baseline` 重列实测基线"
            f"（{BUDGET_FILE.name} / {FLAT_FILE.name}）。",
            file=sys.stderr,
        )
        return 1

    print(
        f"layout-budget: {len(ceilings)} 条上限 / {len(domains)} 个 app 域目录；"
        f"根级冻结 {len(frozen)} 个文件"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
