#!/usr/bin/env bash
# 无 pre-commit 时的最小检查；与 .pre-commit-config.yaml 本地钩子对齐（不含 commit-msg / typos / e2e）。
# 含 ktlint-android（需 java）。
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# 全仓 Rust 包单一列表（与 Makefile fmt/clippy/clean、check-boundaries.sh 共用）
RUST_PKG_DIRS="$(grep -v -e '^#' -e '^$' "$ROOT/scripts/rust-pkg-dirs.txt")"

echo "[check] forbid path deps back to Server monorepo"
bash "$ROOT/scripts/check-no-main-path.sh"

echo "[check] dependency boundary rules (client-api purity / connect default / contract pin / version sync)"
bash "$ROOT/scripts/check-boundaries.sh"

echo "[check] responsive breakpoints single source (matches MOBILE_LAYOUT_BREAKPOINT_PX)"
bash "$ROOT/scripts/check-css-breakpoints.sh"

echo "[check] class-name contract (consumer classes must have CSS rules or be allowlisted)"
bash "$ROOT/scripts/check-css-contract.sh"

echo "[check] design tokens (referenced tokens must be defined; no color literal in var() fallback; themes must cover the same tokens)"
bash "$ROOT/scripts/check-css-tokens.sh"

echo "[check] css literals budget (per-file font-size / color / border-radius literals in frontend/styles must match css_literals_budget.txt)"
bash "$ROOT/scripts/check-css-literals.sh"

echo "[check] design token mirrors (Android res / boot pages / desktop window / TUI palette must mirror tokens.css)"
bash "$ROOT/scripts/check-token-mirrors.sh"

echo "[check] tui palette usage (no named / literal colors outside palette.rs)"
bash "$ROOT/scripts/check-tui-palette-usage.sh"

echo "[check] storage scope (connection-scoped localStorage keys have one source)"
bash "$ROOT/scripts/check-storage-scope.sh"

echo "[check] active scope (readers of ACTIVE are registered; zero-arg wrapper call budget matches)"
bash "$ROOT/scripts/check-active-scope.sh"

echo "[check] domain purity (frontend/src/domain must stay free of DOM / signals / clock / ids)"
bash "$ROOT/scripts/check-domain-purity.sh"

echo "[check] icons (no literal <svg> outside icon.rs; svg rule sizes must be var(--icon-*))"
bash "$ROOT/scripts/check-icons.sh"

echo "[check] modal shell (role / aria-modal only emitted by focusable_menu.rs)"
bash "$ROOT/scripts/check-modal-shell.sh"

echo "[check] xml comments (no double-dash inside XML comments)"
bash "$ROOT/scripts/check-xml-comments.sh"

echo "[check] markdown line length (every line <= MAX_COLS display cols)"
bash "$ROOT/scripts/check-md-line-length.sh"

echo "[check] changelog entry style ([Unreleased] entries stay short; released sections are frozen)"
bash "$ROOT/scripts/check-changelog-style.sh"

echo "[check] toolchain pin (rust-toolchain.toml channel == every workflow's dtolnay/rust-toolchain)"
bash "$ROOT/scripts/check-toolchain-pin.sh"

echo "[check] dependency lockstep (direct deps share one version req across the 8 packages)"
bash "$ROOT/scripts/check-dep-lockstep.sh"

echo "[check] tauri ipc contract (shell #[tauri::command] set == frontend call sites)"
bash "$ROOT/scripts/check-tauri-ipc.sh"

echo "[check] cargo fmt (all packages in scripts/rust-pkg-dirs.txt)"
while IFS= read -r dir; do
  echo "[check] cargo fmt $dir"
  (cd "$dir" && cargo fmt --all -- --check)
done <<< "$RUST_PKG_DIRS"

echo "[check] ensure desktop/mobile dist stubs for tauri codegen"
bash "$ROOT/scripts/ensure-tauri-dist-stubs.sh"

echo "[check] cargo clippy (all packages except frontend; frontend uses wasm32 toolchain)"
while IFS= read -r dir; do
  if [ "$dir" = "frontend" ]; then continue; fi
  echo "[check] cargo clippy $dir"
  (cd "$dir" && cargo clippy --all-targets -- -D warnings)
done <<< "$RUST_PKG_DIRS"

echo "[check] cargo clippy frontend (wasm32)"
rustup target add wasm32-unknown-unknown 2>/dev/null || true
(cd frontend && cargo clippy --target wasm32-unknown-unknown --all-targets --all-features -- -D warnings)

echo "[check] lizard / fn-param / fn-nloc"
bash "$ROOT/scripts/lizard-rust.sh"
bash "$ROOT/scripts/fn-param-ratchet.sh"
bash "$ROOT/scripts/fn-nloc-ratchet.sh"

echo "[check] layout budget (size ceilings <= max; app/ domain list + flat files frozen)"
bash "$ROOT/scripts/check-layout-budget.sh"

echo "[check] e2e ci coverage (exclusion-based: CI runs every spec but real-llm-*)"
bash "$ROOT/scripts/check-e2e-ci-coverage.sh"

echo "[check] e2e skip reason (test.skip / test.fixme must carry a reason)"
bash "$ROOT/scripts/check-e2e-skip-reason.sh"

echo "[check] e2e no sleep (waitForTimeout ratchet; wait for a signal instead)"
bash "$ROOT/scripts/check-e2e-no-sleep.sh"

echo "[check] e2e customType budget (frames go through fixtures/sse.ts)"
bash "$ROOT/scripts/check-e2e-custom-type.sh"

echo "[check] e2e sse literal budget (no hand-written \\ndata: frames)"
bash "$ROOT/scripts/check-e2e-sse-literal.sh"

echo "[check] e2e chat-stream route (use installChatStreamRoute, not page.route)"
bash "$ROOT/scripts/check-e2e-chat-stream-route.sh"

echo "[check] e2e testid literal (use TESTID table, not string literals)"
bash "$ROOT/scripts/check-e2e-testid-literal.sh"

echo "[check] e2e fixture size (<= 400 lines per fixture file)"
bash "$ROOT/scripts/check-e2e-fixture-size.sh"

echo "[check] e2e diagnostics import (spec test/expect come from fixtures/diagnostics)"
bash "$ROOT/scripts/check-e2e-diagnostics-import.sh"

echo "[check] e2e llm endpoint (one default in fixtures/real_llm.ts; env-overridable)"
bash "$ROOT/scripts/check-e2e-llm-endpoint.sh"

if command -v taplo >/dev/null 2>&1; then
  echo "[check] taplo format + lint"
  taplo format --check .
  taplo lint .
else
  echo "[check] taplo 未安装，跳过"
fi

echo "[check] ktlint Android (edu/crabmate)"
bash "$ROOT/scripts/ktlint-android.sh"

echo "[check] ok"
