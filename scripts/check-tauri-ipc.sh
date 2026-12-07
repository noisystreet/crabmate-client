#!/usr/bin/env bash
# Tauri IPC 契约门禁（#675 ②；扫描壳侧 #[tauri::command] 与前端调用点，两边必须集合相等）：
#   壳里有、前端从不调用 = 死命令（IPC 面越界，坏了也没人发现）；
#   前端调用、壳里没有 = 拼错或漏注册（运行期只表现为「点了没反应」）。
# 前端侧命令名必须是字面量：`tauriInvoke("cmd", …)`（唯一入口见 frontend/src/tauri_shell.rs）。
# 豁免：scripts/tauri_ipc_allowlist.txt（`<命令名>  # <理由>`，理由为空不算豁免，陈旧条目也失败）。
# 判定细节见 scripts/tauri_ipc_check.py。
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec python3 "$ROOT/scripts/tauri_ipc_check.py" "$@"
