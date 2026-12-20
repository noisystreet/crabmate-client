#!/usr/bin/env bash
# E2E spec 不许新增 `waitForTimeout`（固定睡眠）：棘轮预算在
# `scripts/e2e_no_sleep_budget.txt`（只减不增，清零就删条目）。
# 判据与理由见 `scripts/e2e_no_sleep_check.py` 头注（#776）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_no_sleep_check.py"
