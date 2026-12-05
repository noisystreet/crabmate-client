# crabmate-client

[English](./README.md) | **简体中文**

<p align="center">
  <a href="https://github.com/noisystreet/crabmate-client/actions/workflows/ci.yml"><img src="https://github.com/noisystreet/crabmate-client/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/actions/workflows/code-complexity.yml"><img src="https://github.com/noisystreet/crabmate-client/actions/workflows/code-complexity.yml/badge.svg?branch=main" alt="code-complexity" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/actions/workflows/dependency-security.yml"><img src="https://github.com/noisystreet/crabmate-client/actions/workflows/dependency-security.yml/badge.svg?branch=main" alt="Dependency security" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/actions/workflows/e2e-playwright.yml"><img src="https://github.com/noisystreet/crabmate-client/actions/workflows/e2e-playwright.yml/badge.svg?branch=main" alt="E2E Playwright" /></a>
  <br />
  <a href="https://github.com/noisystreet/crabmate-client/stargazers"><img src="https://img.shields.io/github/stars/noisystreet/crabmate-client?style=flat&logo=github" alt="GitHub stars" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/commits/main"><img src="https://img.shields.io/github/last-commit/noisystreet/crabmate-client?logo=github" alt="Last commit" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/issues"><img src="https://img.shields.io/github/issues/noisystreet/crabmate-client" alt="Issues" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/pulls"><img src="https://img.shields.io/github/issues-pr/noisystreet/crabmate-client" alt="Pull requests" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/blob/main/LICENSE"><img src="https://img.shields.io/github/license/noisystreet/crabmate-client" alt="License" /></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/rust-1.85%2B-orange?logo=rust" alt="Rust 1.85+" /></a>
</p>

官方 **Client** 仓（路径 A）：Desktop Linux / Android Tauri 壳 + 共用 `crabmate-connect` + 业务 UI `frontend/`。
连接兼容的 **`crabmate serve`**（本机或远程），**不** spawn / 内嵌 Agent 进程。

> **Server / 契约权威仓**：[noisystreet/CrabMate](https://github.com/noisystreet/CrabMate)（本机常见检出目录：`../crabmate_agent`）
> **决策**：[client_shell_split.md](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_shell_split.md)
> **契约钉版本**：[client_contract_versioning.md](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_contract_versioning.md)

## 目录

```text
.
├── crates/crabmate-client-api/ # 多端共用纯逻辑（URL / 鉴权 / 密钥槽 / 审批 / workspace / sessions / chat body / hash / health JSON；无 IO）
├── crates/crabmate-tool-card/  # 工具卡 compact/detail（W2 起本仓 path；勿再 git 钉 Server）
├── crates/crabmate-connect/   # 连接页逻辑（本仓 path；勿再 path 回主仓）
├── crates/crabmate-tui/       # 二进制 crabmate-tui（chat / repl / 全屏 tui；HTTP/SSE serve 客户端在 src/serve）
├── desktop-tauri/             # Desktop Linux（Tauri 2）
├── mobile-tauri/              # Android（Tauri 2）
├── web-host/                  # 二进制 crabmate-web（回环静态 UI 托管）
├── frontend/                  # 业务 UI（Leptos CSR + WASM；契约 crates.io crabmate）
├── e2e/                       # Playwright（浏览器 UI；mock SSE CI）
├── scripts/                   # check / connect 同步 / 壳冒烟 / Playwright
└── .github/workflows/         # CI（check + frontend 单测 + Playwright + desktop deb + dependency-security）
```

## 与主仓关系

| 项 | 现状 |
|----|------|
| 壳 + connect + 业务 UI | **本仓**维护 |
| 契约 crate | `crabmate` `e3f56e6e`（Server main rev + `protocol`）——过渡 git rev 钉法（见 [contract_pin.md](docs/design/contract_pin.md)） |
| Server `serve` | 主仓；本机或远程启动，壳不 spawn |
| 主仓 `frontend/` / Playwright | UI 与 Playwright **在本仓**；主仓 Phase C 后无 `frontend/` 源码 |

## 快速开始

各目标共同前置：已启动 **`crabmate serve`**（默认纯 API）。当前 Server 默认已放行官方壳 Origin（`tauri://localhost`、`http://tauri.localhost`），Desktop/Android **不必**再设 `CM_WEB_CORS_ALLOWED_ORIGINS`。

```bash
# 终端 A — Server（壳路径不必 --with-web）
crabmate serve --host 127.0.0.1 --port 8080
```

### Desktop

```bash
# 终端 B — 本仓
make frontend           # prepare-sidecar 会同步进 desktop-tauri/dist
make desktop-dev
```

连接页填写服务器地址与可选 Web Bearer（**不是**模型 `API_KEY`）。连接成功后加载**包内** `index.html`，API 指向该 `serve`。工作区文件上传 / 下载 / 重命名与聊天附图见 [docs/design/tauri_gui_mvp_design.md](./docs/design/tauri_gui_mvp_design.md)。

### 系统浏览器里的 Web UI

不是 Tauri：本机回环静态服务打开默认浏览器。仍然**不是** `crabmate serve` — API 要另开，并在 CORS 里放行页面 Origin。

```bash
# 终端 A — API（放行 web-host Origin；Server ≥ v0.2.0 默认只放行 Tauri Origin）
CM_WEB_CORS_ALLOWED_ORIGINS=http://127.0.0.1:4173 crabmate serve --host 127.0.0.1 --port 8080

# 终端 B — 本仓
make web-release
sudo dpkg -i web-host/target/debian/crabmate-web_*.deb
crabmate-web --api-base http://127.0.0.1:8080
# 不安装时：
#   cargo run --release --manifest-path web-host/Cargo.toml -- --root frontend/dist --api-base http://127.0.0.1:8080
```

默认监听 `127.0.0.1:4173`。`--no-open` 跳过 `xdg-open`。Bearer：`--bearer` / `CM_WEB_API_BEARER_TOKEN`（纯浏览器会弱持久化到 `localStorage`）。`.deb` 会安装 **CrabMate Web** 菜单项，图标与 Desktop 壳相同。同一端口上再次启动会打开已有实例，而不是报错退出。

### Playwright / 浏览器 E2E

Playwright 跑在**客户端自托管**的 Web UI 上：纯 API `serve` + `crabmate-web`（回环静态服务，默认 `127.0.0.1:4173`）。脚本自动起两者，并经 `CM_WEB_CORS_ALLOWED_ORIGINS` 放行 web Origin；不再依赖 `serve --with-web`（Server 保持纯 API）。

```bash
make frontend
./scripts/e2e-playwright.sh
# 或指定用例：./scripts/e2e-playwright.sh specs/mock-overlay-timing.spec.ts
```

### Android

```bash
make apk
# 或：./mobile-tauri/scripts/build-apk.sh
# 需要构建 UI 时：CM_MOBILE_BUILD_FRONTEND=1 make apk
```

应用内状态元素（运行指示、agent 角色、会话模式、上下文芯片）现为右列（工作区列）底部、面板主体之下的可折叠纵栈，取代原底部状态栏；右列收起时该栈保留 DOM 但视觉隐藏，由浮动 rail 迷你运行点（窄屏 / 移动端为顶栏迷你点）显示运行状态并点击重新展开右列。Android 壳默认隐藏该栈；仍可从侧栏工具条重新开启。`/chat/stream` 期间的前台保活与审批通知见 [ADR-0002](docs/adr/0002-android-approval-notification-foreground-keepalive.md)。

## 远程终端（crabmate-tui）

先启动 `crabmate serve`，再：

```bash
make tui
./crates/crabmate-tui/target/debug/crabmate-tui --api-base http://127.0.0.1:8080 --bearer "$CM_WEB_API_BEARER_TOKEN" chat "你好"
./crates/crabmate-tui/target/debug/crabmate-tui --api-base http://127.0.0.1:8080 repl   # 交互 REPL
./crates/crabmate-tui/target/debug/crabmate-tui --api-base http://127.0.0.1:8080 tui    # 全屏 TUI
./crates/crabmate-tui/target/debug/crabmate-tui tui --from-ctl                          # 不给 URL：取 ctl 里第一条可连实例
./crates/crabmate-tui/target/debug/crabmate-tui tui --lane work                         # 不给 URL：连名叫 work 的那条实例
./crates/crabmate-tui/target/debug/crabmate-tui tui --lane work --lane api              # 可重复：一次连多条声明实例
./crates/crabmate-tui/target/debug/crabmate-tui tui   # 不给 URL：取 tui-connections.toml 第一条 profile
./crates/crabmate-tui/target/debug/crabmate-tui caps   # 终端像素图 / 颜色深度探测（不需要 serve）
```

`tui` 是唯一**可以不连接就启动**的子命令：`crabmate-tui tui`（不带 `--api-base`）会进一块**未连接界面**——`/lane` 列出 `crabmatectl supervise --socket` 控制面声明的实例、`/lane attach <name>` 连上一条、`/lane attach-url <name>=<url>` 直接连某个地址（不需要声明，**也不需要控制面**，所以 VPS 上那台、临时起的那台都能连）。`--from-ctl` 则替你把这一步也省了：启动时取控制面里第一条 `ready` 实例当主连接，一条都没就绪就落进同一块未连接界面。`--lane <名字>` 是同一条查询的按名字版本：名字写错时会把控制面**现有的名字列出来**
（这才是「不用记东西」的意思）；没就绪 / 声明已关闭只说一句，两边都不阻塞启动，
就绪后 `/lane attach <名字>` 连上即可。**可以重复**：第一次成功解析的名字作主连接，其余作额外 lane，
某条失败只多一行提示、不影响别的。名字必须唯一（与 `--connect`、与 `--api-base` 反查出来的实例名
共用一个命名空间），重复会**直接报错**而不是悄悄丢掉一条。`--lane` / `--from-ctl` 压过环境变量 `CRABMATE_API_BASE`
（环境变量是这台机器的默认配置，不算这次的选择），命令行显式 `--api-base` 仍然优先。
`chat` / `repl` / `connect` 仍然必须有 `--api-base`。

连接清单也可以放在 `$XDG_CONFIG_HOME/crabmate/tui-connections.toml`（`CM_TUI_CONNECTIONS` 可覆盖路径）。每段
`[[server]]` 写 `name`、`api_base`，可选 `model` / `llm_api_base`；文件里出现 `bearer` 会直接报错——凭据仍只走
`--bearer` / 环境变量 / 系统钥匙串。没有显式主连接时，文件第一条作主连接、其余作额外 lane；显式
`--api-base` / `--lane` / `--from-ctl` 仍作主连接，所有 profile 变额外 lane。lane 名字与 serve 地址都必须唯一；
文件语法或校验错误会直接拒绝启动，而不是悄悄少连几台。启动时会对每条 profile 并发探测 `/health`（单条上限 5s）；某条
不可达只打一行警告，其余 lane 照常进入界面（`--no-probe` 关闭所有探测）。

bearer 鉴权但服务端未设模型 `API_KEY` 的 serve 会返回 `LLM_API_KEY_REQUIRED`；可用 `--llm-api-key` 自带模型密钥（或 `CM_API_KEY` / `CM_MODEL` / `CM_API_BASE`）。`--bearer` / `--llm-api-key` 缺省时会 **read-only 回退读取桌面壳已保存在同一系统钥匙串里的密钥**（`--no-keyring` 可关闭回退）。其中 Web Bearer 先读桌面主窗口的分槽条目（多窗口按窗口分槽），再退回旧版的不分槽条目。

`caps` 打印终端自报的颜色深度与像素图能力（`kitty` / `sixel` / `iterm2` / `halfblock` / `none`）。它只读环境变量——不做转义序列查询、不连 `serve`——并且**故意宁可漏报**：在 tmux / screen 里默认不选像素协议，除非用 `CM_TUI_IMAGE=kitty` 强制（也接受 `none` / `halfblock` / `sixel` / `iterm2`）。

全屏 `tui` 里用 `/background <图片路径>` 在记录**背后**铺一层背景，分两档。有 kitty 图形协议时（kitty / Ghostty / Konsole / Warp）在文字下方画真像素——`z-index < 0` 是「位于文字下方」的唯一途径——压暗到 35%。其余终端（sixel / iTerm2，以及整个 VTE 家族：xfce4-terminal、GNOME Terminal）退到**每格背景色**：图被缩到「列 × 行」，每格的 `bg` 取自己那一份。这是粗马赛克（一格 = 一个像素），但完全不依赖终端协议，任何 256 色终端都能用。默认关闭；空参显示当前图，`off` 关闭。记录里的 Markdown 图片仍降级为 `[图] alt`——目前只有背景是真的像素。

全屏 `tui` 里 **Ctrl+Y**（或 `/copy [assistant|user]`）把**最近一条**消息的原始 Markdown 正文送进剪贴板。路由此处自动选：SSH 会话（`SSH_CONNECTION` / `SSH_TTY` / `SSH_CLIENT`）走 **OSC52**——内容由你本地终端执行，客户端跑在远端时这是唯一能把正文送回手边的路；本地会话优先 `wl-copy` → `xclip` → `xsel`（能拿到退出码），工具跑不通（没有 `DISPLAY` / 没有 wl 服务）时再回落 OSC52 一次。**tmux 里需要 `set -g allow-passthrough on`**，否则序列会被复用器丢掉；**screen 不转发 OSC52**，在那里只能靠上面三个外部工具（`CM_TUI_CLIPBOARD=tool` 可强制）。OSC52 既不能分块也没有回执，单条内容超过约 64 KiB（base64
计）时结果行会明确提示「可能不完整」，而不是谎报成功。`CM_TUI_CLIPBOARD=off|osc52|tool` 可强制路径。鼠标默认开启，终端原生拖选已被占用；想要原生选区可 `CM_TUI_MOUSE=off`。粘贴一整段文本时内容**整段**落进输入框——括号粘贴（bracketed paste）默认开启，所以粘贴里的换行不会被当成提交、夹带的 `Tab` 也不会切走焦点（单次上限 32K 字符，截断时在 transcript 里写一行提示）；`CM_TUI_PASTE=off`
可关闭，回到逐字符按键的旧路径。重绘默认事件驱动（阻塞等输入，回合生成中按动画帧唤醒，静止时每秒只查一次终端尺寸），空闲时不往终端写字节；改造前的固定 50ms 轮询仍可用 `CM_TUI_LOOP=interval` 切回。

默认主题是**透明**的（`shadcn-transparent`）：沿用 `shadcn-dark` 的配色，但把两块底色（`bg` 与 `chrome_bg`）都设成 `Color::Reset`，于是正文区与各条带都画在终端自己铺的底色上——这是终端原生的观感，终端自身开了透明度时通常就能看到壁纸。终端单元格没有 alpha，所以只有「全透」与「不透」两态，没有半透明遮罩；终端没开透明时就只是终端默认底色，排版靠字符与边框分区而不是色带。serve 的 prefs 里设了主题时仍以它为准；本地可用 `CM_TUI_THEME` 覆盖（`crabmate-light` / `shadcn-light` / `shadcn-dark` / `material-dark` / `high-contrast-dark` / `shadcn-transparent` /
`default-dark`，未知名忽略），`CM_TUI_THEME=default-dark` 可恢复原来的实底深色。

发版包（仅二进制，无菜单图标、无配置文件）：

```bash
make tui-release
sudo dpkg -i crates/crabmate-tui/target/debian/crabmate-tui_*.deb
```

没有 Rust 工具链？同一个仅二进制的 `.deb` 也由 CI 构建并随每个 `v*` 的 GitHub Release 附上，可直接下载后 `dpkg -i` 安装。

键位、布局与设置面板见 [docs/design/remote_cli_tui.md](./docs/design/remote_cli_tui.md)。

宽屏（≥120 列）**没有底部状态栏**：运行指示与 `serve` / `model` / `role` / `mode` 等分项移到**右栏底部逐行排列**（与 Desktop 右列底部纵栈同构），底栏那一行还给正文；`F3` 折叠成只剩运行指示一行。会话 id 不显示（Desktop 也没有，左栏的 `*` 已经标出当前会话）。窄终端（<120 列）两栏隐藏、栈无处安置，仍用底部单行状态栏。

左侧会话列也支持鼠标：单击某行即选中并切换到该会话（与 `Enter` 同一条路径，所以回合进行中照样拒绝切换、未绑定的会话行仍会说明原因），点击列标题或底部提示行只切焦点，滚轮刻意不碰这个列表——它仍然滚对话区：列表窗口跟着选中行走，在那里滚动只能表现成「改选中」，而选中即切换。右侧工作区目录树也支持鼠标：点击目录行展开/收起，点击文件行只选中（插入路径仍用 Enter），树聚焦后在其上滚动滚轮可移动光标（在聊天区滚动滚轮则滚动对话），点击树外任意处把焦点收回输入框。鼠标捕获默认开启；设 `CM_TUI_MOUSE=off` 可关闭，改回纯键盘并保留终端原生拖选复制。

在 **GNOME Wayland** 会话下，`xfce4-terminal` 默认走 **XWayland**，在其中启动全屏 TUI 时 **fcitx5 不显示候选框**；
opencode 同样复现，因此不是本客户端的问题。kitty 与 GNOME Terminal（都是 Wayland 原生）不受影响，
`GDK_BACKEND=wayland xfce4-terminal` 也正常。这是终端侧 XWayland 与输入法的限制：
换用 Wayland 原生终端，或让 xfce4-terminal 走 Wayland。

## 个人云（远程纯 API）

公网只暴露 `api.…` → Caddy → 本机 `serve`（不要 `--with-web`）；壳用包内 UI 连接 `https://api.…/` + Bearer。步骤与勾选见 [`docs/design/personal_cloud_runbook.md`](docs/design/personal_cloud_runbook.md)。VPS/systemd/Caddy 见 Server [`个人VPS部署指南.md`](https://github.com/noisystreet/CrabMate/blob/main/docs/个人VPS部署指南.md)。

## 文档

| 文档 | 内容 |
|------|------|
| [AGENTS.md](./AGENTS.md) | Agent 约束、命令、文档同步规则（仅英文） |
| [CHANGELOG.md](./CHANGELOG.md) | 用户/维护者可见变更（Keep a Changelog；仅英文） |
| [docs/TESTING.md](./docs/TESTING.md) | pre-commit / 壳冒烟 / CI |
| [docs/design/tauri_gui_mvp_design.md](./docs/design/tauri_gui_mvp_design.md) | 壳架构（路径 A） |
| [docs/design/shell_smoke_runbook.md](./docs/design/shell_smoke_runbook.md) | Desktop/Android 人工冒烟 |
| [docs/design/remote_cli_tui.md](./docs/design/remote_cli_tui.md) | 远程终端 crabmate-tui |
| [docs/design/client_shared_logic.md](./docs/design/client_shared_logic.md) | 多端共用纯逻辑抽取规划 |
| [docs/design/client_capability_matrix.md](./docs/design/client_capability_matrix.md) | Desktop / Android / Web / TUI 能力对照 |
| [docs/design/coding_agent_client.md](./docs/design/coding_agent_client.md) | 编程 Agent 客户端规划（审查 / 还原；Wave 1–3） |
| [docs/design/contract_pin.md](./docs/design/contract_pin.md) | 契约 git tag / rev 钉法 |
| [docs/design/tui_usability.md](./docs/design/tui_usability.md) | TUI 易用性规划（对齐 Desktop 聊天） |
| [docs/design/tui_settings_panel.md](./docs/design/tui_settings_panel.md) | TUI 设置面板（对齐 Desktop 设置） |
| [docs/design/display_crate_sink.md](./docs/design/display_crate_sink.md) | 展示 crate 下沉本仓（消费侧清单） |
| [docs/design/icon_unification.md](./docs/design/icon_unification.md) | 图标统一样式（共享 `Icon` 组件 / `--icon-*` token） |
| [docs/design/markdown_render_todo.md](./docs/design/markdown_render_todo.md) | Markdown 渲染待办 |
| [docs/design/chat_ui_todo.md](./docs/design/chat_ui_todo.md) | 对话界面待办（composer / transcript / 可访问性） |
| [docs/design/ui_issue_todo.md](./docs/design/ui_issue_todo.md) | UI 问题待办清单（壳层通用） |
| [frontend/README.md](./frontend/README.md) | UI 构建（trunk） |

提交前：`pre-commit run --all-files` 或 `make check`。CI：`.github/workflows/ci.yml`（含 **frontend wasm**、**frontend/TUI 单测**、**desktop / web / tui release .deb**）；依赖审计：`.github/workflows/dependency-security.yml`（`make dependency-security`）；桌面壳冒烟：`./scripts/smoke-desktop-shell.sh`（本地跑，不进 CI）。

## 开发约定

- `crabmate-connect`：本仓 `path = "../../crates/crabmate-connect"`；壳须启用 `features = ["tauri"]`（默认 feature 不含 Tauri）
- `frontend` 契约：git tag / `rev`；勿 `path` 回主仓
- 密钥边界与主仓 ADR §2.3 一致：跨 Origin 只认 Web Bearer + CORS

## 许可证

Apache-2.0（见 [LICENSE](./LICENSE)）
