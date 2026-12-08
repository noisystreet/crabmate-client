#!/usr/bin/env bash
# E2E spec ↔ CI 覆盖一致性：每个 spec 要么进 `.github/workflows/e2e-playwright.yml`
# 的列表，要么在 `scripts/e2e_ci_pending.txt` 登记理由（`real-llm-*` 除外）。
#
# 理由：CI 的 spec 列表是按批次手写的，新增 spec 不会自动进去 —— 文件存在不等于有守卫，
# 不进 CI 的 spec 在合并前不会变红。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_ci_coverage_check.py"
