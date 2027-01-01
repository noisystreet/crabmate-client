# CrabMate Web（Leptos + WASM）

官方 Client 仓业务 UI（由 Server 主仓迁入，见 [`SOURCE.md`](./SOURCE.md)）。产物 **`frontend/dist`** 可供：

- 本仓 `make web-release` / `crabmate-web` 在回环上托管，并用系统浏览器打开（不是 Tauri，也不是 `crabmate serve`）
- 本仓桌面壳 `prepare-sidecar` 同步进 `desktop-tauri/dist`
- Playwright E2E 用**客户端自托管**：纯 API `serve` + 本仓 `crabmate-web` 回环托管（`./scripts/e2e-playwright.sh`；不依赖 `serve --with-web`，跨 Origin 靠 `CM_WEB_CORS_ALLOWED_ORIGINS` 放行）

契约 crate 钉 crates.io `crabmate` **`0.11.0`** + `protocol`，禁止 `path` 回本地 `crabmate_agent`（见 [`../docs/design/contract_pin.md`](../docs/design/contract_pin.md)）。

## 依赖

- Rust **`wasm32-unknown-unknown`**：`rustup target add wasm32-unknown-unknown`
- [Trunk](https://trunkrs.dev/)：本地开发 `cargo install trunk` 即可；CI 改用 `taiki-e/install-action` 装 GitHub
  Releases 上的预编译二进制，版本钉在 **0.22.2**（见 `.github/workflows/ci.yml`）。
- **IDE 编辑器（CodeMirror 6）**：`frontend/package.json`；首次或升级依赖后执行 `cd frontend && npm ci && npm run build:editor`（产出 `vendor/ide-codemirror.js`，Trunk `copy-file` 进 dist）。**进入编辑器视图时再动态加载**该脚本（`ide_codemirror.rs`），避免阻塞对话首屏。`trunk build` 前须保证 vendor 文件存在（仓库已提交副本；改 `scripts/ide-codemirror-entry.mjs` 后需重跑构建）。

构建时若环境变量 **`NO_COLOR=1`**，部分 Trunk 版本会报错，可先 `unset NO_COLOR` 再执行 `trunk build`。

样式源文件按模块拆在 **`frontend/styles/*.css`**，离散 **`data-theme`** 预设另放在 **`frontend/themes/*.css`**（见 **`themes/README.md`**）；**Trunk** 在 **`index.html`** 里对每条 CSS 使用 `<link data-trunk rel="css" href="…">` 打入 `dist`（单文件 `@import` 在打包后路径会失效，勿只靠根目录 `styles.css` 聚合）。修改后仍需 `trunk build` 生成 `dist`。发版前视觉手测清单见主仓 [VISUAL_REGRESSION_CHECKLIST.md](https://github.com/noisystreet/CrabMate/blob/main/docs/frontend/VISUAL_REGRESSION_CHECKLIST.md)。

**Web 字体自托管**：`frontend/fonts/*.woff2`（latin 子集的可变字体）由 `<link data-trunk rel="copy-dir" href="fonts" />` 进 `dist/fonts/`，`@font-face` 在 **`frontend/styles/fonts.css`**（`url("../fonts/…")` 解析成站点根，与 `brand-mark.svg` 同一手法）。**不再有 Google Fonts 外链** —— 离线 / 内网的桌面壳加载不到会让 `--font-sans` 整条落空。来源、许可与更新步骤见 **`frontend/fonts/README.md`**。

## 构建

- **日常调试**：`trunk build`（Trunk 在 dev 模式下不跑 `wasm-opt`，构建更快）。
- **发布 / 与生产体积一致**：`trunk build --release`（启用默认 `wasm-opt`，WASM 更小、冷启动通常更好）。

```bash
cd frontend
trunk build          # 开发
# 或
trunk build --release
```

产物在 **`frontend/dist/`**。

`index.html` 中 **`rel="rust"`** 未设置 **`data-wasm-opt`** 时即按上述规则区分；若要在 release 构建中也跳过优化，可给该标签加 **`data-wasm-opt="0"`**；更激进压体积可用 **`data-wasm-opt="z"`** 等（见 [Trunk](https://trunkrs.dev/) 文档）。

## 能力与现状

已覆盖当前 Web 端能力：顶栏、聊天列表 + 输入框、`POST /chat/stream` SSE、命令审批条、工作区列表、任务清单勾选、本地会话列表（弹窗内可重命名、删除、下载 **JSON** / **Markdown** 导出，JSON 为展示投影（`projection=display`；与 CLI `save-session` 的 `projection=raw` 完整会话区分））。助手流式阶段回答区 DOM 按最小间隔（约 72ms）与 **rAF** 合并刷新；结束流式后在同一段逻辑内同步写入终态 HTML，并用世代门禁避免尾随定时器盖住 Markdown。助手消息处于错误态（`state: error`）时气泡内提供 **「重试」**：去掉该条及之后消息并以同一条用户提问重新走流式对话。右列工具栏「**设置**」弹窗内可切换主题预设
**`system`（跟随系统明暗）/ `crabmate-dark` / `crabmate-light` / `material-dark` / `high-contrast-dark` / `shadcn-dark` / `shadcn-light`**（经 **`/user-data/prefs`** 的 **`theme`**，合法取值见 **`crabmate-client-api`** 的 **`theme_slug::THEME_SLUGS`**（`src/app_prefs.rs` re-export 它）；默认主题为 **`shadcn-light`**，`system` 写入 DOM 时解析为 `crabmate-dark`/`crabmate-light`）与是否显示页面背景光晕（`bg_decor` / prefs）。自定义主题：复制
**`themes/custom.example.css`** 并按 **`themes/README.md`** 接入。状态栏在 `GET /status` 失败时展示错误说明与「重试」按钮；「**连接**」不在右列 chip 里：左栏「连接」区每个窗口一行（名字 + 行尾读数：上下文占比 `62%`、在途耗时 `12s`、后台未读 `•`；完整 URL 在 `title`），多连接时点行切到那个窗口，单连接时点行进「设置 → 连接」——那是改基址的唯一入口。行尾两个读数由各自窗口自报（上下文与状态栏 `ctx` 段同一根轴线），秒数由桌面壳按开始时刻推进、只在有连接在跑时广播（#414）；空闲时两项都不画（不出现 `0s`，也不出现
`—`）。两处各画一份名单的旧版式已撤（读数迟早对不上）；同源（基址为空）时整块不渲染。动效：生成中/工具执行中状态点脉冲、右列宽度与显隐过渡、窄屏左栏抽屉滑动、工作区/任务列表加载后行级渐显；`prefers-reduced-motion: reduce` 下在 `styles/motion.css` 统一关闭相关动画与尺寸/transform 过渡，并显式落到终态以避免布局闪跳（主题切换仅变量换色，无 CSS 过渡）。
