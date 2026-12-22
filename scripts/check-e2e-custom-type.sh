#!/usr/bin/env bash
# E2E spec 不许手写 `customType`（帧要走 `e2e/fixtures/sse.ts`）：棘轮预算在
# `scripts/e2e_custom_type_budget.txt`（只减不增，清零就删条目）。
# 判据与理由见 `scripts/e2e_custom_type_check.py` 头注（#776 P1）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_custom_type_check.py"
