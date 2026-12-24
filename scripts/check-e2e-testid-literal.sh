#!/usr/bin/env bash
# E2E 里不许再写 `data-testid` 字面量：走 `TESTID` 表（`e2e/fixtures/testids.ts`）。
# 判据与理由见 `scripts/e2e_testid_literal_check.py`（#776）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_testid_literal_check.py"
