#!/usr/bin/env bash
# 目录规模上限（警戒线）+ 根级平铺冻结 + app 域目录名单（#597 引入，#748 精简）。
#   920 行单文件硬帽（fn-nloc）防巨型文件，不防「一个域整体膨胀」；#597 的逐目录等值预算已删
#   （141 个提交里 80 个改它、却找不到一次「因为被拦而改设计」—— 收费站），现在只留三条：
#
#   Rule A  上限：scripts/layout_budget.txt 的 `<dir> max=<n> scope=<..>` 实际 .rs 行数必须 <= max；
#           变小不失败；**超了才失败** → 同一 PR 把 max 改上去，并在 PR 描述写清为什么涨；
#           不许嵌套登记（recursive 条目不得是另一条目的祖先，否则重复计数）。
#   Rule B  根级冻结：scripts/layout_root_flat.txt 逐文件冻结 frontend/src/app/*.rs（双向 stale 检查）。
#   Rule C  域目录名单：frontend/src/app 的直接子目录必须逐个登记（裸路径行）；有上限条目的算已登记。
#
# 判定细节见 scripts/layout_budget_check.py 头注释；`--print-candidates` 挑上限、
# `--print-baseline` 按实测重列（数字永远实测，不要手拍）。
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec python3 "$ROOT/scripts/layout_budget_check.py" "$@"
