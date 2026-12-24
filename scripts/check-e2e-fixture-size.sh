#!/usr/bin/env bash
# `e2e/fixtures/**` 单文件 ≤ 400 行（#776 P1 遗留：别让下一个 `helpers.ts` 长回来）。
# 判据与理由见 `scripts/e2e_fixture_size_check.py`。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_fixture_size_check.py"
