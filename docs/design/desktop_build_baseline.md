# Desktop release 构建基线（#675 ④）

> **状态**：基线已记录（`main@85055b3`，2026-12-17）。数字只用于**同机回归对比**，不是 CI 数据。

## 为什么

#675 的 ③（把 Tauri 适配层搬出 `crabmate-connect`）以及任何「tauri feature 精简」都要回答
「这么改，构建与产物值多少」。在此之前仓库里没有任何数字，只有「lockfile 524 个 crate、
大头是 webkit2gtk / GTK」这类定性判断 —— 于是「精简之后变快了吗」只能靠感觉。本文件先钉一组
**实测**基线，后续任何构建 / 体积类改动拿它对照。

## 测量条件

| 项 | 值 |
|---|---|
| 提交 | `85055b3`（`origin/main`） |
| 日期 | 2026-12-17 |
| 机器 | 13th Gen Intel(R) Core(TM) i7-13620H，16 逻辑核，38 GiB RAM |
| 系统 / 工具链 | Linux 6.12.121+deb13-amd64 · rustc 1.100.0 · cargo 1.100.0 · trunk 0.22.1 |
| 命令 | `CARGO_TARGET_DIR=<隔离目录> make desktop-release` |
| 起点 | **空 target 目录**（构建后 2.3 GB；测完已删） |

`make desktop-release` 就是 `cargo tauri build`：`beforeBuildCommand` 里 `trunk build --release`
→ `prepare-sidecar.sh` → release 编译 → 打 `.deb`。`CARGO_TARGET_DIR` 指到隔离目录，所以测的是
**冷构建**，且不动本地原有的 `target/`。

## 结果

| 指标 | 数字 |
|---|---|
| 总墙钟 | **244 s**（4 m 04 s） |
| ├ `trunk build --release`（含 wasm-opt） | 119 s（日志 `Finished` 1m46s） |
| ├ release 编译（`crabmate-desktop`） | 123 s（日志 `Finished` 2m03s） |
| └ patch + 打 `.deb`（bundler） | 余下约 2 s |
| `crabmate-desktop` 二进制 | **33,339,872 B**（31.8 MiB） |
| `.deb` | **14,370,668 B**（13.7 MiB） |
| release wasm（`crabmate-web-*_bg.wasm`） | 7,341,738 B（7.0 MiB；`prepare-sidecar.sh` 硬上限 40 MiB） |
| `desktop-tauri/src-tauri/Cargo.lock` | 524 个 `[[package]]` |

## 这个数字能说明什么、不能说明什么

- **不能**横向比别的机器或 CI：`ubuntu-24.04` runner 是 4 核，数字会差一个量级。能用的信号是
  **同一台机器**两次构建的差。
- **能**回答「feature 精简值不值」：#675 ③ 拆分前后各量一次，若只差十几秒，那它省下的 tauri
  依赖在编译时间上就可以忽略 —— 那时收益只剩「connect 这一层结构上不含 Tauri」+ lockfile / audit 干净。
- 大头在 webkit2gtk / GTK（desktop 与 mobile 都要编），这部分换不掉（#675 非目标：不换壳）。
- `.deb` 跨次构建差 1–2 KB 是归档内时间戳的差异，不是内容变化（两次的二进制字节数一致）。
- wasm 已过 wasm-opt 仍 7.0 MiB，约是 `.deb` 的一半 —— 体积侧最值得盯的是它；但 #675 不含 UI 瘦身。

## 复现

```bash
CARGO_TARGET_DIR="$(mktemp -d)" /usr/bin/time -f 'wall %e s' make desktop-release
ls -l "$CARGO_TARGET_DIR/release/crabmate-desktop" \
      "$CARGO_TARGET_DIR"/release/bundle/deb/*.deb
```

需要 `trunk` / `wasm-opt` / `cargo-tauri`。`CM_PREPARE_SKIP_FRONTEND=1` 会跳过前端构建，那测的是
「只有 Rust 那一半」（约 123 s），别与上面这组数混着比。
