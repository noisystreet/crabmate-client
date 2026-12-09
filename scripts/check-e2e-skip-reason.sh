#!/usr/bin/env bash
# E2E spec 的 `test.skip` / `test.fixme` 必须带原因（见 scripts/e2e_skip_reason_check.py）。
#
# 理由：#678 复盘的结论之一是「mock spec 失败要修，不要 skip 掩盖」—— 一旦允许裸
# `test.skip()`，脱管 spec 就会以「跳过」的形式重新消失，而 check-e2e-ci-coverage.sh
# 看不见它（那条门禁只管「spec 有没有进 CI 列表」）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_skip_reason_check.py"
