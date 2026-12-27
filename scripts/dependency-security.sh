#!/usr/bin/env bash
# 各 Cargo workspace：cargo audit（RustSec）+ cargo deny licenses/bans/sources。
# 与 .github/workflows/dependency-security.yml 对齐；不进 pre-commit / check.sh。
# 安装：cargo install cargo-audit cargo-deny
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

need_bin() {
  local name="$1"
  if ! command -v "$name" >/dev/null 2>&1; then
    echo "$name 未安装。请执行: cargo install cargo-audit cargo-deny" >&2
    exit 1
  fi
}

need_bin cargo-audit
need_bin cargo-deny

# 与 scripts/check.sh 的 crate 根一致（各有独立 Cargo.lock）。
CARGO_DIRS=(
  desktop-tauri/src-tauri
  mobile-tauri/src-tauri
  crates/crabmate-client-api
  crates/crabmate-connect
  crates/crabmate-tool-card
  crates/crabmate-tui
  web-host
  frontend
)

for rel in "${CARGO_DIRS[@]}"; do
  echo "[dependency-security] $rel"
  (
    cd "$ROOT/$rel"
    # RUSTSEC-2026-0724：zbus 5.19.0（本地 DoS，CVSS 5.5）。修法只有 zbus >= 6.9.0，而上游还都钉
    # zbus ^5 —— tauri-plugin-notification 2.8.1 / tauri-plugin-opener 2.7.3 /
    # tauri-plugin-single-instance 2.5.5，以及 keyring 4.2.0 → zbus-secret-service-keyring-store
    # 1.0.1 → secret-service 5.2.0。稳定版没有能升的（tauri-plugin-* 只有 3.0.0-alpha），
    # 所以先忽略；上游放行 zbus 6 后升到 >= 6.9.0 并删掉这条（跟踪 issue #879）。
    # 同一条策略在仓库根 deny.toml 的 [advisories] ignore 里也写着，两处一起删。
    cargo audit --ignore RUSTSEC-2026-0724
    # 不含 advisories：避免与 cargo audit 重复；策略见仓库根 deny.toml。
    cargo deny check licenses bans sources
  )
done

echo "[dependency-security] ok"
