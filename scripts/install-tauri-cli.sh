#!/usr/bin/env bash
# 装 tauri-cli：直接下 Tauri 官方 release 的预编译 `cargo-tauri`（tag `tauri-cli-v*`），
# 不走 `cargo install`。实测 `cargo install tauri-cli --locked` 在 CI 里编译 **4m48s**
# ——那是整个 desktop deb job（8m13s）的 58%，因为 Swatinem/rust-cache 的
# `cache-bin: false` 让编出来的 bin 跨 run 复用不上（bin 与 runner 镜像 glibc 绑定）。
# 换成 9.7 MB 的 tgz 之后这一步是秒级。
#
# 版本号钉死而不是 `--version "^2"` 浮动：浮动等于每次 CI 都可能拿到一个没测过的
# CLI，且失败时很难看出是哪次升级带来的。升 tauri 时顺手改这个常量
# （`desktop-tauri/src-tauri/Cargo.lock` 里 `tauri` 的版本是它的参照）。
#
# 上游的 Linux 资产在 ubuntu-22.04 上构建（glibc ≤ 2.35），拿到 ubuntu-24.04
# runner（glibc 2.39）上跑是前向兼容的，与 cache-bin 那次 `GLIBC_2.43 not found`
# 不是一回事（那是 26.04 的新 glibc 拿到 24.04 上跑，方向相反）。
set -euo pipefail

TAURI_CLI_VERSION="${TAURI_CLI_VERSION:-2.13.1}"
ASSET="cargo-tauri-x86_64-unknown-linux-gnu.tgz"
URL="https://github.com/tauri-apps/tauri/releases/download/tauri-cli-v${TAURI_CLI_VERSION}/${ASSET}"

DEST="${CARGO_HOME:-$HOME/.cargo}/bin"
mkdir -p "$DEST"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# 归档是扁平的（上游 .scripts/ci/pack-cli.sh 用 `tar cv *`），里面除了二进制还有
# README.md / LICENSE —— 只把 cargo-tauri 装进 bin，别往 ~/.cargo/bin 里撒文件。
curl -fsSL "$URL" | tar -xz -C "$TMP"
if [[ ! -f "$TMP/cargo-tauri" ]]; then
  echo "error: ${ASSET} 里没有 cargo-tauri（上游改了归档布局？）" >&2
  exit 1
fi
install -m 0755 "$TMP/cargo-tauri" "$DEST/cargo-tauri"

cargo tauri --version
