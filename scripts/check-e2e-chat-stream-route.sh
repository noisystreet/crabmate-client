#!/usr/bin/env bash
# E2E spec 不许自己写 `page.route("**/chat/stream")`：走 `installChatStreamRoute`
# （`e2e/fixtures/sse_mock.ts`）。判据与理由见 `scripts/e2e_chat_stream_route_check.py`（#776）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 "$ROOT/scripts/e2e_chat_stream_route_check.py"
