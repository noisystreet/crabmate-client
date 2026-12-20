#!/usr/bin/env bash
# Playwright E2E 一键脚本（Client 仓）
#
# 构建/定位 UI dist → 启动纯 API crabmate serve + crabmate-web（回环托管 UI）
# → 运行 Playwright → 停止前后端。
#
# 用法:
#   ./scripts/e2e-playwright.sh                          # 全部测试
#   ./scripts/e2e-playwright.sh specs/mock-tool-call-scenarios.spec.ts
#   ./scripts/e2e-playwright.sh --headed
#
# 环境变量:
#   CRABMATE_PORT          后端 API 端口（默认 8080）
#   CRABMATE_WEB_PORT      前端静态端口 crabmate-web（默认 4173）
#   CRABMATE_BIN           crabmate 二进制（优先）
#   CRABMATE_SERVER_DIR    Server 仓路径（默认同级 ../crabmate_agent 或 ../CrabMate）
#   CRABMATE_WEB_BIN       crabmate-web 二进制（优先；默认 PATH / 本仓 target / 自动构建）
#   CM_WEB_STATIC_DIR      UI dist（默认本仓 frontend/dist；经 --root 传给 crabmate-web）
#   CM_E2E_BUILD_FRONTEND  为 1 且 dist 缺失时执行 make frontend
#   E2E_DIR                Playwright 目录（默认 e2e/）
#   E2E_LOG_DIR            serve / crabmate-web 日志目录（默认 e2e-logs/；失败时打印尾部）
#   CM_E2E_DATA_DIR        e2e 的隔离域目录（默认 mktemp -d）；见下方「数据隔离」
#   CM_E2E_KEEP_DATA=1     跑完不删隔离域（默认跑完删掉，保留现场时用）
#
# 鉴权隔离：serve 在 TOML/env 未设置 bearer 时会回读系统钥匙串（与桌面端同源），
# 导致本机钥匙串残留 token 时 E2E 稳定 401。因此默认生成一次性
# `CM_WEB_API_BEARER_TOKEN`（env 优先于 keyring），serve 与 Playwright 同源继承；
# 已显式设置时尊重调用方值。helpers.ts 会读取同名 env 注入 Authorization。
#
# 说明：Server 默认纯 API（不传 --with-web）；SPA 由客户端自托管 `crabmate-web`
# 在回环上托管，经 `#cm_api_base=` 交接指向纯 API serve（跨 Origin，靠
# CM_WEB_CORS_ALLOWED_ORIGINS 放行 web Origin）。

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PORT="${CRABMATE_PORT:-8080}"
WEB_PORT="${CRABMATE_WEB_PORT:-4173}"
API_BASE="http://127.0.0.1:${PORT}"
E2E_DIR="${E2E_DIR:-$ROOT/e2e}"
LOG_DIR="${E2E_LOG_DIR:-$ROOT/e2e-logs}"
SERVE_LOG="$LOG_DIR/serve.log"
WEB_LOG="$LOG_DIR/crabmate-web.log"
BACKEND_PID=""
WEB_PID=""
EXIT_CODE=0

# 数据隔离（#793）：这一轮 e2e 的 serve 必须跑在自己的隔离域里。
#
# 不做隔离时它和「本机真实使用」共用同一批文件 —— `~/.local/share/crabmate`（prefs /
# 侧栏会话桶）与仓库根的 `.crabmate/conversations.db`：本机活着的 `crabmate serve`、
# desktop、tui 都在写它们。后果是双向的：
#   - 它们随手把 e2e 刚 seed 的会话桶盖回自己的列表 → `seedSession` 回读/轮询看不到
#     刚写的会话（#793 的两条症状）；
#   - 反过来 e2e 的 `seedSession` 是**整表 PUT**，每次本地跑都在把开发者真实的
#     prefs 与会话桶清掉。
# CI 是干净 runner 所以看不出来 —— 只有本地会踩，且是偶发。
#
# 隔离靠三个 XDG 变量（user data / config / state）+ `CM_CONVERSATION_STORE_SQLITE_PATH`
# （会话库默认按 cwd 解析，不隔离就会落在仓库根那个真实库上；长期记忆复用同一连接，跟着走）。
# **不**隔离 XDG_CACHE_HOME：Playwright 的浏览器就装在 `$XDG_CACHE_HOME/ms-playwright`，
# 一起改掉会变成 `browserType.launch: Executable doesn't exist`；`~/.cache/crabmate` 也只是
# 模型缓存，共享无状态。
# 不传 `--workspace`：工作区仍是仓库（只读查询类用例才不跑偏），写盘路径都已隔离。
E2E_DATA_IS_TMP=0
if [[ -z "${CM_E2E_DATA_DIR:-}" ]]; then
  E2E_DATA_IS_TMP=1
  CM_E2E_DATA_DIR="$(mktemp -d "${TMPDIR:-/tmp}/crabmate-e2e-XXXXXX")"
fi
E2E_DATA_DIR="$CM_E2E_DATA_DIR"
export XDG_DATA_HOME="$E2E_DATA_DIR/data"
export XDG_CONFIG_HOME="$E2E_DATA_DIR/config"
export XDG_STATE_HOME="$E2E_DATA_DIR/state"
export CM_CONVERSATION_STORE_SQLITE_PATH="$E2E_DATA_DIR/crabmate/conversations.db"
mkdir -p "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME" \
  "$(dirname "$CM_CONVERSATION_STORE_SQLITE_PATH")"
echo ">>> 隔离域: $E2E_DATA_DIR（XDG data/config/state + 会话库；不碰本机真实 prefs / 会话桶）"

# 失败取证（#776）：serve / crabmate-web 的输出落盘，别只留在终端上一闪而过。
mkdir -p "$LOG_DIR"
: > "$SERVE_LOG"
: > "$WEB_LOG"
echo ">>> 日志: $SERVE_LOG · $WEB_LOG"

resolve_server_dir() {
  if [[ -n "${CRABMATE_SERVER_DIR:-}" ]]; then
    echo "${CRABMATE_SERVER_DIR}"
    return
  fi
  for d in "${ROOT}/../crabmate_agent" "${ROOT}/../CrabMate"; do
    if [[ -f "${d}/Cargo.toml" ]]; then
      echo "$(cd "$d" && pwd)"
      return
    fi
  done
  echo ""
}

if [[ -z "${CM_WEB_STATIC_DIR:-}" ]]; then
  export CM_WEB_STATIC_DIR="${ROOT}/frontend/dist"
fi

if [[ ! -f "${CM_WEB_STATIC_DIR}/index.html" ]]; then
  if [[ "${CM_E2E_BUILD_FRONTEND:-0}" == "1" ]]; then
    echo ">>> 构建 frontend（CM_E2E_BUILD_FRONTEND=1）..."
    (cd "$ROOT" && make frontend)
  fi
fi

if [[ ! -f "${CM_WEB_STATIC_DIR}/index.html" ]]; then
  echo "错误: 未找到 UI dist：${CM_WEB_STATIC_DIR}/index.html" >&2
  echo "      请先: make frontend" >&2
  echo "      或: export CM_WEB_STATIC_DIR=/path/to/frontend/dist" >&2
  exit 1
fi
echo ">>> UI dist: ${CM_WEB_STATIC_DIR}"

dump_logs() {
  echo "!!! serve / crabmate-web 日志尾部（完整见 $LOG_DIR）:"
  for f in "$SERVE_LOG" "$WEB_LOG"; do
    echo "----- $f (tail 40) -----"
    tail -n 40 "$f" 2>/dev/null || echo "(无此文件)"
  done
}

cleanup() {
  if [[ -n "$WEB_PID" ]]; then
    echo ""
    echo ">>> 停止 crabmate-web (PID $WEB_PID)..."
    kill "$WEB_PID" 2>/dev/null || true
    wait "$WEB_PID" 2>/dev/null || true
  fi
  if [[ -n "$BACKEND_PID" ]]; then
    echo ">>> 停止后端 (PID $BACKEND_PID)..."
    kill "$BACKEND_PID" 2>/dev/null || true
    wait "$BACKEND_PID" 2>/dev/null || true
    echo ">>> 后端已停止"
  fi
}
on_exit() {
  local rc=$?
  if [[ $rc -ne 0 ]] && [[ -s "$SERVE_LOG" || -s "$WEB_LOG" ]]; then
    # 任何非零退出（起不来 / 端口占用 / 测试失败）都打日志尾部：serve 的输出已重定向，
    # 不主动打印就等于消失了（#776）。
    dump_logs
  fi
  cleanup
  drop_isolated_data
  exit $rc
}

# 隔离域是一次性的（#793）：默认跑完就删，`CM_E2E_KEEP_DATA=1` 保留现场。
# 只删我们自己 mktemp 出来的那个 —— 调用方用 CM_E2E_DATA_DIR 指定的目录不碰。
drop_isolated_data() {
  if [[ "$E2E_DATA_IS_TMP" != "1" ]]; then
    echo ">>> 隔离域（调用方指定）: $E2E_DATA_DIR"
    return
  fi
  if [[ "${CM_E2E_KEEP_DATA:-0}" == "1" ]]; then
    echo ">>> 隔离域保留: $E2E_DATA_DIR（CM_E2E_KEEP_DATA=1）"
    return
  fi
  rm -rf "$E2E_DATA_DIR"
}
trap on_exit EXIT

if command -v lsof &>/dev/null; then
  for p in "$PORT" "$WEB_PORT"; do
    if lsof -ti ":$p" >/dev/null 2>&1; then
      echo "!!! 端口 $p 已被占用，请先释放或设置 CRABMATE_PORT / CRABMATE_WEB_PORT"
      exit 1
    fi
  done
else
  echo ">>> lsof 不可用，跳过端口检查"
fi

export RUST_LOG="${CM_E2E_RUST_LOG:-warn}"
if [[ -z "${CM_WEB_API_BEARER_TOKEN:-}" ]]; then
  export CM_WEB_API_BEARER_TOKEN="e2e-$(head -c16 /dev/urandom | od -An -tx1 | tr -d ' \n')"
fi
echo ">>> Web API Bearer: 已注入（${CM_WEB_API_BEARER_TOKEN:0:8}…，env 优先于系统钥匙串）"
SERVER_DIR="$(resolve_server_dir)"

start_backend() {
  # Server 默认纯 API：E2E 不再依赖 --with-web。SPA 由客户端 crabmate-web 托管。
  local serve_args=(serve --port "$PORT")
  if [[ -n "${CRABMATE_BIN:-}" ]]; then
    echo ">>> 启动后端 (CRABMATE_BIN=$CRABMATE_BIN)..."
    "$CRABMATE_BIN" "${serve_args[@]}" > "$SERVE_LOG" 2>&1 &
    BACKEND_PID=$!
    return
  fi
  if command -v crabmate >/dev/null 2>&1; then
    echo ">>> 启动后端 (PATH crabmate)..."
    crabmate "${serve_args[@]}" > "$SERVE_LOG" 2>&1 &
    BACKEND_PID=$!
    return
  fi
  for cand in \
    "${SERVER_DIR:+$SERVER_DIR/target/debug/crabmate}" \
    "${SERVER_DIR:+$SERVER_DIR/target/release/crabmate}"; do
    if [[ -n "$cand" && -x "$cand" ]]; then
      echo ">>> 启动后端 ($cand)..."
      "$cand" "${serve_args[@]}" > "$SERVE_LOG" 2>&1 &
      BACKEND_PID=$!
      return
    fi
  done
  if [[ -n "$SERVER_DIR" && -f "$SERVER_DIR/Cargo.toml" ]]; then
    echo ">>> 启动后端 (cargo run @ $SERVER_DIR)..."
    (cd "$SERVER_DIR" && cargo run -- "${serve_args[@]}") > "$SERVE_LOG" 2>&1 &
    BACKEND_PID=$!
    return
  fi
  echo "错误: 未找到 crabmate serve。" >&2
  echo "      设置 CRABMATE_BIN=/path/to/crabmate，或将 crabmate 放入 PATH，" >&2
  echo "      或同级克隆 Server 仓（../crabmate_agent）并 cargo build -p crabmate --features web。" >&2
  exit 1
}

# 浏览器 Origin 须进 serve 的 CORS 白名单（跨 Origin API 调用）。
allow_web_origin_in_cors() {
  local origin="http://127.0.0.1:${WEB_PORT}"
  local current="${CM_WEB_CORS_ALLOWED_ORIGINS:-}"
  if [[ -z "$current" ]]; then
    export CM_WEB_CORS_ALLOWED_ORIGINS="$origin"
  elif [[ ",$current," != *",$origin,"* ]]; then
    export CM_WEB_CORS_ALLOWED_ORIGINS="$current,$origin"
  fi
  echo ">>> CORS 白名单: $CM_WEB_CORS_ALLOWED_ORIGINS"
}

resolve_web_bin() {
  if [[ -n "${CRABMATE_WEB_BIN:-}" ]]; then
    echo "${CRABMATE_WEB_BIN}"
    return
  fi
  if command -v crabmate-web >/dev/null 2>&1; then
    command -v crabmate-web
    return
  fi
  for cand in \
    "${ROOT}/web-host/target/debug/crabmate-web" \
    "${ROOT}/web-host/target/release/crabmate-web"; do
    if [[ -x "$cand" ]]; then
      echo "$cand"
      return
    fi
  done
  echo ""
}

build_web_bin() {
  local host_dir="${ROOT}/web-host"
  if [[ ! -f "$host_dir/Cargo.toml" ]]; then
    return 1
  fi
  echo ">>> 构建 crabmate-web（本仓 web-host/）..."
  (cd "$host_dir" && cargo build --bin crabmate-web)
}

start_web_host() {
  local bin
  bin="$(resolve_web_bin)"
  if [[ -z "$bin" ]]; then
    if ! build_web_bin; then
      echo "错误: 未找到 crabmate-web。" >&2
      echo "      设置 CRABMATE_WEB_BIN=/path/to/crabmate-web，或先构建本仓 web-host/。" >&2
      exit 1
    fi
    bin="$(resolve_web_bin)"
  fi
  echo ">>> 启动 crabmate-web ($bin) @ :$WEB_PORT (api-base $API_BASE)..."
  "$bin" --listen "127.0.0.1:${WEB_PORT}" \
    --root "$CM_WEB_STATIC_DIR" \
    --api-base "$API_BASE" \
    --no-open > "$WEB_LOG" 2>&1 &
  WEB_PID=$!
}

# 先设 CORS 再起 serve：serve 继承该 env（浏览器 Origin 须进白名单，跨 Origin API 调用）。
allow_web_origin_in_cors
start_backend
start_web_host

echo ">>> 等待后端就绪 (:$PORT)..."
for i in $(seq 1 60); do
  if curl -s --connect-timeout 2 "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then
    echo ">>> 后端就绪"
    break
  fi
  if [[ $i -eq 60 ]]; then
    echo "!!! 后端启动超时"
    exit 1
  fi
  sleep 1
done

echo ">>> 等待 crabmate-web 就绪 (:$WEB_PORT)..."
for i in $(seq 1 30); do
  if curl -s --connect-timeout 2 -o /dev/null "http://127.0.0.1:$WEB_PORT/" >/dev/null 2>&1; then
    echo ">>> crabmate-web 就绪"
    break
  fi
  if [[ $i -eq 30 ]]; then
    echo "!!! crabmate-web 启动超时"
    exit 1
  fi
  sleep 1
done

echo ">>> 运行 Playwright 测试..."
echo "    参数: $*"
echo ""

(
  cd "$E2E_DIR"
  if [[ ! -d node_modules ]]; then
    npm ci
  fi
  CRABMATE_PORT="$PORT" \
    CRABMATE_WEB_PORT="$WEB_PORT" \
    CRABMATE_API_BASE="$API_BASE" \
    no_proxy=127.0.0.1,localhost \
    npx playwright test "$@"
) || EXIT_CODE=$?

if [[ $EXIT_CODE -eq 0 ]]; then
  echo ""
  echo ">>> 全部测试通过"
else
  echo ""
  echo "!!! 测试失败 (exit=$EXIT_CODE)"
fi

exit $EXIT_CODE
