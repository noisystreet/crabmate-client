#!/usr/bin/env bash
# E2E spec 不许手写 SSE 帧文本（`\ndata: ` 形状；帧要走 `e2e/fixtures/sse.ts`）：
# 棘轮预算在 `scripts/e2e_sse_literal_budget.txt`（只减不增，清零就删条目）。
# 判据与理由见 `scripts/e2e_sse_literal_check.py` 头注（#822）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_sse_literal_check.py"
