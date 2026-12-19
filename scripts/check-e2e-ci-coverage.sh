#!/usr/bin/env bash
# E2E spec ↔ CI 覆盖一致性（排除式）：CI 只写 `--project=chromium`，
# 选择权在 `e2e/playwright.config.ts` 的 `testIgnore`（排除 `real-llm-*`）。
#
# 理由：此前 CI 的 spec 名单是 workflow 里**手写**的 39 行，新增 spec 不会自动进去
# —— 曾有 21 个 spec 挂着「本机跑绿」而从进不了 CI（也就从不变红）。门禁现在反过来
# 盯：手写名单不许回来、排除式必须还在。详见 `scripts/e2e_ci_coverage_check.py` 头注。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_ci_coverage_check.py"
