#!/usr/bin/env bash
# 真实 LLM 用例的模型端点（api_base + model）只允许一处默认值：`e2e/fixtures/real_llm.ts`
# 的 `resolveRealLlmEndpoint()`（读 `CRABMATE_E2E_LLM_API_BASE` / `CRABMATE_E2E_LLM_MODEL`）。
# spec 里写死 DeepSeek 默认值 = 「换模型跑整套 real-llm」只对一部分用例生效；
# 判据与理由见 `scripts/e2e_llm_endpoint_check.py`。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_llm_endpoint_check.py"
