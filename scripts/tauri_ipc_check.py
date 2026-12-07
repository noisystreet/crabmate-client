#!/usr/bin/env python3
"""Tauri IPC 契约门禁（#675 ②）。

壳侧声明了哪些命令（`#[tauri::command]`）与前端真正调用了哪些，两边必须**集合相等**：

- 壳里有、前端从不调用 → 死命令。IPC 面越界，且没人会注意到它坏掉；
- 前端调用、壳里没有 → 拼错或壳侧漏注册，运行期只表现为「点了没反应」。

前端侧的命令名必须是**字面量**（`tauriInvoke("cmd", args)`；连接页是 `invoke("cmd", …)`）。
唯一的探测与 `invoke` 入口在 `frontend/src/tauri_shell.rs`（#675 ①），所以这条规则可以机械校验。

豁免写 `scripts/tauri_ipc_allowlist.txt`（`<命令名>  # <理由>`，理由为空不算豁免；条目陈旧也失败）。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SHELL_SRC = [
    "desktop-tauri/src-tauri/src",
    "mobile-tauri/src-tauri/src",
    "crates/crabmate-connect/src",
]
FRONTEND_RS = "frontend/src"
CONNECT_ASSETS = "crates/crabmate-connect/assets"
ALLOWLIST = ROOT / "scripts/tauri_ipc_allowlist.txt"

# 壳侧：属性下一行起可能是 `pub(crate) fn` / `async fn` / `fn`。
SHELL_CMD_RE = re.compile(
    r"#\[tauri::command[^\]]*\]\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([a-z0-9_]+)"
)
# 前端 Rust：唯一入口是 `tauriInvoke("cmd", …)`（见 tauri_shell.rs 的注释）。
FRONTEND_RS_RE = re.compile(r'tauriInvoke\(\s*"([a-z0-9_]+)"')
# 连接页（纯 JS）：`invoke("cmd", …)`。
CONNECT_ASSET_RE = re.compile(r"""invoke\(\s*["']([a-z0-9_]+)["']""")


def rel(path: Path) -> str:
    return str(path.relative_to(ROOT))


def collect(paths: list[str], pattern: re.Pattern[str], suffix: str) -> dict[str, set[str]]:
    found: dict[str, set[str]] = {}
    for root in paths:
        base = ROOT / root
        if not base.exists():
            continue
        for path in sorted(base.rglob(suffix)):
            text = path.read_text(encoding="utf-8", errors="replace")
            for match in pattern.finditer(text):
                found.setdefault(match.group(1), set()).add(rel(path))
    return found


def load_allowlist() -> tuple[dict[str, str], list[str]]:
    allowed: dict[str, str] = {}
    problems: list[str] = []
    if not ALLOWLIST.exists():
        return allowed, problems
    for lineno, raw in enumerate(ALLOWLIST.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        name, _, reason = line.partition("#")
        name = name.strip()
        reason = reason.strip()
        if not name or not reason:
            problems.append(f"{rel(ALLOWLIST)}:{lineno} 需要 `<命令名>  # <理由>`（理由不能为空）")
            continue
        if name in allowed:
            problems.append(f"{rel(ALLOWLIST)}:{lineno} 重复登记：{name}")
            continue
        allowed[name] = reason
    return allowed, problems


def main() -> int:
    shell = collect(SHELL_SRC, SHELL_CMD_RE, "*.rs")
    frontend: dict[str, set[str]] = {}
    for name, where in collect([FRONTEND_RS], FRONTEND_RS_RE, "*.rs").items():
        frontend.setdefault(name, set()).update(where)
    for name, where in collect([CONNECT_ASSETS], CONNECT_ASSET_RE, "*.html").items():
        frontend.setdefault(name, set()).update(where)

    allowed, problems = load_allowlist()
    failures: list[str] = list(problems)

    if not shell:
        failures.append("壳侧一条 #[tauri::command] 都没解析到 —— 提取规则或目录结构变了？")
    if not frontend:
        failures.append(
            "前端侧一条命令名都没解析到 —— `tauriInvoke(\"cmd\"` 这个唯一入口的写法变了？"
        )

    dead = sorted(set(shell) - set(frontend) - set(allowed))
    unknown = sorted(set(frontend) - set(shell))
    # 豁免的前提是「壳里有、前端不调用」；任一条不再成立（命令从壳里消失 / 前端开始调用
    # 它）就该把这行删掉，否则它会掩盖下一条真正需要判断的死命令。
    stale = sorted(set(allowed) - (set(shell) - set(frontend)))

    if dead:
        failures.append("壳里声明、前端从不调用（死命令，删标注或补调用点）：")
        failures.extend(f"  - {name}  （{', '.join(sorted(shell[name]))}）" for name in dead)
    if unknown:
        failures.append("前端调用、壳里没有（拼错或漏注册）：")
        failures.extend(f"  - {name}  （{', '.join(sorted(frontend[name]))}）" for name in unknown)
    if stale:
        failures.append("allowlist 陈旧（该命令已经两边都有 / 已消失，请删掉该行）：")
        failures.extend(f"  - {name}" for name in stale)

    if failures:
        print("[check-tauri-ipc] 失败：", file=sys.stderr)
        for line in failures:
            print(line, file=sys.stderr)
        print(
            "[check-tauri-ipc] 豁免写 scripts/tauri_ipc_allowlist.txt（`<命令名>  # <理由>`）",
            file=sys.stderr,
        )
        return 1

    print(
        f"[check-tauri-ipc] ok（壳侧 {len(shell)} 条命令 / 前端 {len(frontend)} 条调用 / "
        f"白名单 {len(allowed)} 条）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
