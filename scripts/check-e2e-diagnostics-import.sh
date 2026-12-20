#!/usr/bin/env bash
# E2E spec 的 `test` / `expect` 必须来自 `e2e/fixtures/diagnostics.ts`
# （失败取证 fixture 挂在那里，裸用 `@playwright/test` 就没有 console/pageerror）。
# 判据与理由见 `scripts/e2e_diagnostics_import_check.py` 头注（#776）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_diagnostics_import_check.py"
