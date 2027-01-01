# TUI 设置面板（对齐 Desktop 设置）

> **状态**：**W1 / W2 / W3 / W4 已全部落地**（`/settings` + F6，七个分区）。**可写四栏**：外观 `theme`；模型 `model` / `api_base` / `temperature` / `llm_context_tokens` / `llm_thinking_mode` / API 密钥；会话 `role` / `session_mode` / 只读工具缓存开关 / 会话存储 SQLite 开关；MCP `global_enabled` / `tool_timeout_secs`。**只读三栏**：连接（本连接 `api_base` / lane 名与序号 / Web Bearer 来源 + serve 默认模型 + 生效权限档）、快捷键（由 `hotkey_docs.rs` 的键位表生成）、本地行为（`CM_TUI_*` 开关的当前生效值 + 三条行为事实）；值即事实，Enter 无动作。仍**不做**的：MCP
> 服务器行编辑、GitHub、字体/背景/IDE、`locale`。
> **范围**：`crabmate-tui`（`tui` 全屏为主，`repl` 仅入口引导）；设置**选项字段与语义尽量对齐 Desktop**（`frontend/` Settings），不追求 UI 像素一致。
> **关联**：[`remote_cli_tui.md`](./remote_cli_tui.md)（TUI 母方案）、[`client_capability_matrix.md`](./client_capability_matrix.md)（能力单元格，改动须同 PR 更新）、[`contract_pin.md`](./contract_pin.md)（契约钉点）、Server `docs/`（SSE / user-data / 配置权威）

---

## 1. 背景与现状

TUI 的「设置」能力目前分散在三个互不相通的载体里：

| 载体 | 能设什么 | 生命周期 |
|------|---------|---------|
| CLI / env（`main.rs` `Cli`：`--api-base` `--bearer` `--llm-api-key` `--llm-model` `--llm-api-base` `--no-keyring` `--yes`） | 连接地址、凭据、模型/密钥覆盖、自动审批 | 启动定死，进程内不可改 |
| 会话覆盖（`tui_mode/controls.rs` `/model` `/mode` `/role` → `main.rs` `SessionPrefs`；全屏状态行带 `*` 标记） | model / session_mode / agent_role | 进程级，重启即忘 |
| serve 默认偏好（`GET /status?view=shell` → `serve_defaults.rs`） | 只读展示 model / role / mode 默认 | 随 `/status` 拉取 |

Desktop（`frontend/` Settings）的设置不是这样：**字段实体与持久化由 serve 的 user-data 目录承担**（`/user-data/llm-overrides`、`/user-data/prefs`、`/user-data/mcp-servers`），密钥放本机钥匙串/Keystore（官方壳禁止明文 `localStorage`），每轮 `POST /chat/stream` 再按需携带 `client_llm.*`。连同一台 serve 的多个官方壳由此**设置同源、跨端共享**。

本方案的落点：给 `crabmate-tui tui` 加一个设置面板，让 TUI 的设置项**字段名、校验、持久化去向、随轮发送语义与 Desktop 对齐**——同一 serve 下 TUI 改完，Desktop/Web 设置页可见，反之亦然。

---

## 2. 目标与非目标

### 目标

1. 全屏 `tui` 新增 `/settings`（+ F6）设置面板：分区浏览 + 字段编辑 + 显式保存/放弃，取代「斜杠改 override」作为会话偏好主入口（斜杠保留兼容）。
2. 设置项清单与 Desktop Settings 对齐（§4 逐字段表），持久化尽量落到与 Desktop 相同的 serve user-data 与钥匙串槽位，而不是发明一套 TUI 私有格式。
3. 面板里能看到三层有效值，避免“看不见生效值”的困惑：本进程 override（`*`）＞ serve user-data 已存值 ＞ `/status?view=shell` server 默认（空 = 跟随 server）。

### 非目标

- **不**做 Desktop 的像素/导航样式复刻；终端内用现有 ratatui 组件体系。
- **不**实现 Desktop 中终端环境无意义的设置：CSS 主题/字体/背景光晕、IDE 编辑器（行号/换行/Tab/字体）、聊天字体排版、per-turn inject 旁注开关等——矩阵中 TUI 格已是 `no` 的项**不要反向“对齐”**（`client_capability_matrix.md` cell vocabulary）。
- **不**管理 `saved_models` 注册表与 `executor_llm`（Desktop 主/执行器拆分）；TUI 只对齐“当前主模型”的扁平字段，写回时对不管理的字段做**合并保真**（§6）。
- **不**在 TUI 里放明文配置文件存密钥；不把密钥 PUT 给 serve（同 AGENTS：官方壳密钥只走本机钥匙串）。
- 本次只写文档，不建新 ADR（无跨端策略冲突；§9 若实现期出现「改写 serve user-data 是否越界」的争议再单开 ADR-0004）。

---

## 3. 对齐原则

1. **语义对齐，不是 UI 对齐**：Desktop 每个字段对应「serve user-data 的哪个键 / 哪个钥匙串槽 / 随轮请求体哪个字段」，TUI 沿用同一套，用户迁移零成本。
2. **同源共享**：连同一 serve 时，非机密字段以 serve user-data 为准（设备无关）；密钥以本机钥匙串为准（设备相关）。TUI 写 serve 前先 GET 合并，避免覆盖 Desktop 独有字段。
3. **空 = 跟随 server**：与 Desktop 一致——override 字段为空就不写/不发送，回退 `/status` 默认（`settings_llm_open.rs` 的灌草稿语义同款）。
4. **三层显示，一层保存**：面板展示「override / user-data / server 默认」合成值；保存动作按字段归属写对应载体。
5. **密钥纪律不降级**：`api_key` 只进钥匙串（`com.crabmate.credentials`，`crabmate_client_api::SecretSlot`），不落盘明文、不进 serve user-data。

---

## 4. Desktop 分区 → TUI 对齐映射

### 4.1 分区级结论

Desktop 设置共 8 个分区（`settings_page`）。逐区对齐结论见下表 —— 面板实际分区是**七个**（`settings_panel_schema.rs::Section`）：可写的外观 / 模型 / 会话 / MCP，加只读的连接 / 快捷键 / 本地行为。

| Desktop 分区 | TUI 对齐结论 | 依据 / 理由 |
|---|---|---|
| **Connection**（Web Bearer + serve API 基址） | **partial（只读五行）**：本连接 `api_base` / lane 名与序号 / Web Bearer **来源**（`--bearer` / 本机钥匙串 / 未提供，绝不显示值）+ serve 默认模型 + **本会话生效权限档**；地址 / Bearer **仍不可在面板内改** | 前三行读 `ConnectionConfig`（`api_base` / `bearer_source`）与左栏的 lane 序号，后两行读 `/status` + `/permission`。「连错 serve」「以为带了 token 其实没带」是排障时最先要确认的两件事，而改它们要重建 client+worker，所以只读展示（#433） |
| **Appearance**（locale/theme/bg_decor/show_turn_context_inject） | **reduced：只有 `theme`**（W4 已落地） | TUI 一直在按 `prefs.theme` 上色（`palette.rs::from_theme`），W4 起面板新增「外观」分区，可切换并写回同一键；`locale` / `bg_decor` / `show_turn_context_inject` 仍 **no**——CSS/DOM/`matchMedia` 渲染，终端无对应（矩阵 TUI 格已是 `no`） |
| **Llm（模型配置）** | **reduced→主模型扁平字段**：对齐 `client_llm.{api_base,model,temperature,llm_context_tokens,llm_thinking_mode}` + 密钥 | Desktop 的“注册表 + 主/执行器套用”面向多预设管理；TUI 只管理当前主模型这一份（§4.2 / §4.3） |
| **Tools**（readonly tool TTL 缓存开关） | **reduced（已落地）**：对齐同名字段（§4.2），但**没有独立 Tools 分区**——开关落在面板「会话」分区第三行 | 开关 = serve prefs 布尔 + 随轮发送 `readonly_tool_ttl_cache_secs`，语义一致即可用 |
| **Session**（SQLite 会话存储 + 字体） | **reduced（已落地）**：`role` / `session_mode` / 只读工具缓存 / **SQLite 开关**在同一「会话」分区；字体 **no** | SQLite 开关是 serve 级动作（`POST /config/session/conversation-store`，当前值读 `/status`），与字体（CSS 渲染）本就是两回事 |
| **Shortcuts**（只读快捷键说明） | **landed（只读四行，按热键表生成）**：全局键 / 对话键 / 面板键 / 编辑器键 | 措辞的单一来源是 `tui_mode/hotkey_docs.rs`：顶层热键在 `TopHotkey::doc_index` 里**穷尽 match**，加一个变体不补措辞编译不过，面板与 `/help` 同时跟上（#433）。四行仍按「在哪儿按」分组；值列超宽时**折行**而不是截断（`wrap_note`：先按 ` · ` 分项装行，单项超宽再按显示列硬折）。表单独成文件还有一层原因：`lizard` 的 C 风格词法器把单引号当字符字面量开头、跨行吞花括号，而 `&'static` 这种写法会让 `fn-nloc` 门禁误报 |
| **Github** | **no** | 矩阵 L48 TUI=no（Device Flow 需外开浏览器/原生钥匙串/Cookie，终端都没有） |
| **Mcp** | **partial（已落地）**：全局开关 `global_enabled` + `tool_timeout_secs` 可读写；服务器清单是**只读**一行（数量 / 启用数），行编辑 **no** | MCP 实体在 serve user-data（`/user-data/mcp-servers` 全量 DTO）、stdio 在 serve 机拉起；条目带 `env` / `headers` / `bearer`，终端面板既不展示也不编辑，PUT 时原样回写。**代价**：保存是读-改-写（GET → 改两个标量 → 全量 PUT），GET 与 PUT 之间别处（Desktop/Web）的增删会被这次回写覆盖；前提是 GET 不脱敏那些机密字段，否则掩码会被写回去 —— 两点都要 Server 侧契约保证 |
| IDE 编辑器设置页（独立入口） | **no** | 内嵌 CodeMirror 才有；远程终端无 WebView |

### 4.2 TUI 设置面板的字段清单（对齐列）

按面板**实际分区**「外观 / 模型 / 会话 / MCP」（可写）与「连接 / 快捷键 / 本地行为」（只读）分组（`settings_panel_schema.rs::Section`）。校验区间、空值语义、键名对照 Desktop 同名字段（引用前端证据见后）。

**模型（写 `/user-data/llm-overrides` 的 `client_llm.*`，合并保真）**

| 字段 | Desktop 对照键 | 控件 | 空值 / 默认 | 校验（`crabmate_client_api::settings_input`，两端同一份） |
|---|---|---|---|---|
| 模型名 | `client_llm.model` | 文本 | 空 = 跟随 server | 自由文本 |
| 网关 / API Base | `client_llm.api_base` | 预设下拉（server/ollama/deepseek/minimax/zhipu/moonshot/custom）+ 自定义 URL 文本 | `server` = 空（沿用服务端）；其余填 URL | 需是绝对 `http(s)` 基址（判据 = `normalize_api_base`，与 Desktop 同一份；**大小写敏感**） |
| 温度 | `client_llm.temperature`（Desktop 随轮单独 `chat_temperature_override`） | 数值文本 | 空 = 跟随 server | `0.0..=2.0` |
| 上下文长度 | `client_llm.llm_context_tokens` | 数值文本 | 空 = 跟随 server | 正整数 ≤ 10_000_000（`settings_input::CONTEXT_TOKENS_MAX`） |
| 思考模式 | `client_llm.llm_thinking_mode` | 枚举 | `server` | `server / on / off` |
| API 密钥 | 钥匙串 `SecretSlot::ClientLlm`（不是 serve 字段） | password 编辑 + 清除 | 未设 = 跟随 server 服务端 `API_KEY` | 仅本机，不回显明文；有「已设」标记 |

**外观（写 `/user-data/prefs` 的 `theme`，合并保真）**

| 字段 | Desktop 对照键 | 控件 | 空值 / 默认 | 说明 |
|---|---|---|---|---|
| 主题 | `prefs.theme` | Enter 展开候选列表，↑/↓ 选择（**9 项**：首项「默认（透明）」+ `palette.rs::THEME_OPTIONS` 的 8 个名字，顺序见该表 —— 共享 slug 表去掉 `system` 再补两个终端独有名字，逐项钉在 `theme_names_cover_every_shared_css_slug`） | 空 = 清除键 = TUI 产品默认透明；保存后立即重解析配色 | 注 1（见文末） |

**会话（写 `/user-data/prefs`，合并保真）**

| 字段 | Desktop 对照键 | 控件 | 空值 / 默认 | 说明 |
|---|---|---|---|---|
| Agent role | `prefs.cm_role`（`/status` `default_agent_role_id`） | 文本 | 空 = serve 默认 | 可用 role 列表以 `/status` 为准，无独立枚举端点则文本输入 |
| 会话模式 | `prefs.session_mode` | 枚举 | 空 = serve 默认 | `ask / plan / act`（与 `/mode` 校验一致） |
| 只读工具缓存 | `prefs.disable_readonly_tool_ttl_cache`（取反） | 开关 | 开 = 跟随 server | 关时随轮发送 `readonly_tool_ttl_cache_secs: 0` |
| 会话存储（SQLite） | `POST /config/session/conversation-store` 的 `sqlite`（当前值读 `/status.conversation_store_sqlite_active`） | 开关（开 / 关） | 没有「跟随」档 | 服务端未配 SQLite 路径（`..._path_configured = false`）或老 serve 缺字段时**不给进编辑态** |

**MCP（写 `/user-data/mcp-servers` 的两个标量，`servers` / `schema_version` 原样回写）**

| 项 | 键 / 端点 | 类型 | 空值语义 | 备注 |
|---|---|---|---|---|
| MCP 全局开关 | `global_enabled` | 开关（开 / 关） | 没有「跟随」档 | 老 serve 404 → 显示「未提供」并拒绝编辑 |
| 工具超时 | `tool_timeout_secs` | 整数秒 1..=3600 | 留空提交 = 不改 | `0` 被拒（服务端读作「立刻超时」而不是「不限」） |
| 服务器（只读） | `servers[]` 的计数 / 启用数 | 只读信息行 | — | 条目含 `env` / `headers` / `bearer`，终端不展示不编辑；行编辑留给 Desktop/Web |

**连接（只读五行，`PanelCtx` 读本连接与 serve 事实）**

| 项 | 展示 |
|---|---|
| lane | 左栏那一行的名字 + 「第 i/n 条」（序号由外壳每帧交下来，见 `LanePos`） |
| 连接地址 | `ConnectionConfig.api_base`（已规范化）；空 → 「(api_base 未提供)」 |
| Web Bearer | **只报来源**：`启动参数或环境（--bearer / CM_WEB_API_BEARER_TOKEN）` / `本机钥匙串（桌面壳槽…）` / `未提供（serve 开了 Bearer 鉴权就会 401）`。值永不上屏 |
| serve 默认模型 | `/status` 的 `model`；缺失 → 「(该 serve 未提供)」 |
| 生效权限档 | `/permission` 投影的 `effective_level`（本会话 min 链结果）；缺失 → 「(该 serve 未提供)」 |

来源在解析的同一处定下来（`shell_keyring::bearer_source`：显式非空 → 启动参数；否则有值 → 钥匙串；都没有 → 未提供。
**显式给空值**算「未提供」而不是「钥匙串」，与 `--no-keyring` 同语义），值本身逆推不出来。

**本地（只读十一行：三条行为事实 + 八个 `CM_TUI_*` 开关的生效值）**

| 项 | 展示 |
|---|---|
| 密钥存储 | API 密钥只进本机钥匙串，不写 serve user-data |
| 保存语义 | 先 GET、再改自己的键、再全量 PUT（不覆盖 Desktop/Web 字段） |
| Markdown | `/editor` 打开 `.md` 走 markdown 预览（只读渲染） |
| 鼠标捕获 / 括号粘贴 | `开（捕获鼠标）` / `关（终端原生拖选）` 这类措辞，后接环境变量名 |
| 复制通道 | `terminal 剪贴板` / `wl-copy` / `不可用：<原因>`（与 `/copy` 共用 `clipboard::resolved_route`） |
| 事件循环 | `事件驱动` / `固定节流`（`CM_TUI_LOOP`） |
| 色深 / 背景图 | `TermImageCaps::probe()` 的 `depth()` / `pick()`（`CM_TUI_COLOR` / `CM_TUI_IMAGE`） |
| 动效 / `~` 展开 | `status::reduced_motion()` / `workspace_path::expand_tilde_enabled()` |

每行都是 `<生效值> · <环境变量名>`：只说「关」而不说关的是哪一个，对排障没用。「改需重启」由分区说明行**统一交代一次**。
判定一律调用运行时那**一个**函数（面板不重新 `env::var`），且进程内只探一次（`settings_panel_env::cached`）——
`CM_TUI_CLIPBOARD` 的选路要扫 PATH，每帧一次是浪费。**不能改**：环境变量在 exec 时定型。

### 4.3 明确不做的字段（避免误配）

- `saved_models[]` 注册表增删改、`executor_llm.*`、`execution_mode`：TUI 写 `llm-overrides` 时**原样合并保留**，不展示、不编辑。
- 每台 MCP 服务器的 command/args/env/cwd/url/Bearer、GitHub 全部字段、字体/背景装饰、`locale`、IDE 全字段、`show_turn_context_inject`。
- 会话「切换会话存储 SQLite」已落地（`POST /config/session/conversation-store`）；MCP 服务器**行**（command/args/env/cwd/url/bearer）仍不做，只做两个标量 + 只读计数。

---

## 5. 交互与入口设计（已落地；入口与按键以 §5.2 为准）

### 5.1 入口

- `tui` 全屏：输入 `/settings`（加入 `controls.rs` `Control` 枚举解析）；同时绑全局键 **F6**。Esc 逐层关闭（编辑态→面板→输入态）。

  **键位分工（2026-04 调整）**：`F6` 开关面板、`F2` 在面板内**保存**（与 `s` 并列）。`F2` 不再是开关别名——它原先既开又关，导致「刚改完字段想按 F2 保存」按到的却是关闭；拆开后与既有的 `F3`（状态栈）连成一组功能键，保存也有一个不受输入缓冲影响的功能键。

  **为什么不用 VS Code 的 `Ctrl+,`**：终端只有开键盘增强协议（CSI u / kitty）才分辨得出「Ctrl+逗号」与裸 `,`，而 VTE 系终端（gnome-terminal / xfce4-terminal / tilix）把两者发成同一个 `0x2C`——上游 `GNOME/vte#2601` 至今仍是 open（里程碑挂在 vte 0.86）。在那些终端里绑 `Ctrl+,` 的结果是：面板打不开，且光标在输入框时还会插入一个逗号。`F2`–`F9` 由 VTE 按 terminfo 原样透传（`F1`/`F10`/`F11` 常被终端或桌面占用），因此选 `F6`；`/settings` 仍是无条件可用的入口。
- `repl`：不加面板；`/model /mode /role` 已覆盖。仅 `/help` 文案里提示“设置面板见 `crabmate-tui tui` /settings”。

### 5.2 面板形态（已落地：全屏页面，**不是**浮层）

实现形态与最初草案不同：草案设想「复用审批浮层管线做居中/右侧覆盖的大浮层」，落地时改为**全屏页面**（`overlay.rs::render_settings_overlay`）——整屏清底后重绘，骨架对齐 Desktop 的 `.settings-page`：**顶栏**（`设置 · <分区>` + `[未保存]` / `[保存中…]` / `[只读]` / `[确认放弃？]` 徽标）× **左侧分区导航轨** × **内容区** × **贴底底栏**。原因：字段行要按宽度对齐值列并截尾（`SettingsPanel::content(ctx, width)`），浮层宽度随终端变化会让整页字段错位；页面形态下 `settings_panel_content_width` 是「绘制内宽」与「内容排版宽」的唯一来源（有单测守住两者相等）。

```text
设置 · 模型                                     [未保存]
标记：* = override · ~ = 未保存 · 留空保存 = 跟随 server
┌────────┐
│ 外观   │  模型名            deepseek-chat*
│ 模型 ▍ │  API Base          server
│ 会话   │  温度              0.7
│        │  上下文长度         (跟随 server)
│        │  思考模式          server
│        │  API 密钥          已设置
└────────┘
[↑↓] 移动  [Enter] 编辑  [Tab] 分区  [F2] 保存  [Esc] 关闭
```

（示意，不是逐格复刻；配色走 `Palette`，`NO_COLOR` 下靠反色/加粗区分。）

- 左列分区导航（仿 Desktop NavRail，顺序同 Desktop：外观 → 模型 → 会话），右列当前分区字段行；每行展示合成生效值与 override 来源（`*` = override · `~` = 未保存 · 留空保存 = 跟随 server）。
- 行级 Enter → 该字段编辑行（复用现有输入缓冲编辑原语：文本直输、数值过滤、枚举 ←→ 循环、开关回车翻转；主题行 Enter 展开候选列表、↑/↓ 选）。编辑时给出硬件光标位。
- 底栏随状态切文案（`settings_panel_draw.rs`）：常态 `[↑↓] 移动  [Enter] 编辑  [←→] 分区  [F2] 保存  [Esc] 关闭`；有脏字段 `[y] 放弃并关闭  [Esc] 返回`（对齐 Desktop close-guard，避免“改了以为存了”）；回合进行中只读 `[↑↓] 浏览  [←→] 分区  [Esc] 关闭`。`F2`（或 `S`）按字段归属分写：`client_llm.*` / prefs → 合并 PUT，API 密钥 → 本机钥匙串。
- **浏览态方向键**：`↑↓` 走字段行，`←→` 切分区（`Tab` / `Shift+Tab` 保留为同义别名）。两栏布局里横着走一栏是直觉，而 `Tab` 只是终端习惯。编辑态不受影响：`handle_key` 在 `editing.is_some()` 时提前返回，那里的 `←→` 归文本光标与枚举循环。
- **鼠标（点选，无悬停）**：左键点左导航轨切分区；点字段行标签列只落光标、点值列直接进该字段编辑（对齐 Desktop「点输入框就能改」）；主题候选列表展开时点某一项即选定并提交；滚轮在浏览态等同 `↑↓`（一步一行，不环绕），在主题候选列表展开时移动候选（与键盘 ↑↓ 走的 `pick_step` 共用同一个 `move_pick` clamp）。门禁与键盘同源：确认关闭 / 保存在途时点击不动状态；正在编辑时点别处**不换目标**（键盘也要先 Enter，放宽会丢掉未提交的缓冲），但会写一句「正在编辑：先 Enter 确定或 Esc 取消」；只读态点值列只写一句「回合进行中」。`Esc` 关闭与 `F2` 保存仍只走键盘（底栏不是按钮，`click` 因此不返回 `PanelEffect`）。
  - **行归属随帧产出**：`content()` 在拼 `lines` 时同步产出 `row_owner`（`RowOwner`：说明行 / 字段第几段 / 主题第几个候选），绘制那一瞬存进面板。鼠标不重算排版——字段值折行、主题下拉插行都取决于当帧的 `PanelCtx` 与宽度，重算会「点一行、选中相邻那行」；排版宽度一变（resize）这份映射即作废，等下一帧重建。
  - **没有悬停高亮**：终端只开 `1000/1002/1006`，不含 any-event(1003)（见 `shell.rs` 的 `MOUSE_ON` 与 §4.2 本地行为栏），指针移动根本不上报。这不是漏做，是 kitty 把 mouse tracking 存成单值、补发 `?1003l` 会连 `1000/1002` 一起清掉。
  - **内容区不滚动**：滚轮改的是行光标而不是 viewport。加一套内容偏移要同时改 `render_settings_body` 与 `dropdown_window`，而且「滚了没反应」与「到头了」在屏幕上长得一样；字段被 `take(inner.height)` 裁掉是既有约束（主题下拉已用窗口化兜住）。
- 回合进行中打开：只读展示，保存禁用并提示（与审批浮层优先级一致的防叠原则）。

### 5.3 三层显示规则

| 情形 | 面板行显示 |
|---|---|
| `SessionPrefs` override 非空（含 `*`，来自斜杠/CLI） | override 值 + `*` |
| 无 override，serve user-data 有值 | user-data 值 |
| 都无 | `(跟随 server)`——附 `/status?view=shell` 取到的默认值（可读） |

顺序判定不在 TUI 本地：`crabmate_client_api::setting_layer::resolve_layer`（#896 下沉，见
[client_shared_logic.md](./client_shared_logic.md) §4.32）—— 本表只是它的显示层投影，
要改「谁赢」只改共享层一处。

保存后：override 清空（值已落到 user-data 层），行回到「user-data 值」显示；仅**本地行为**类字段留在进程内（当前面板没有这类字段——本地行为分区未落地）。

---

## 6. 数据与持久化语义

### 6.1 三层来源

1. **本进程 override**：`SessionPrefs`（现由 CLI/env/斜杠写入）。
2. **serve user-data**（设备无关，Desktop/Web/TUI 共享）：
   - `client_llm.{api_base,model,temperature,llm_context_tokens,llm_thinking_mode}`、`executor_llm.*`、`saved_models[]`、`execution_mode` → `PUT /user-data/llm-overrides`（前端 `api/user_data.rs` L219-226 已在用）。
   - `cm_role`、`session_mode`、`disable_readonly_tool_ttl_cache` → `PUT /user-data/prefs`（前端 `user_data.rs` L210-217；防抖 PUT 在 `user_prefs_sync.rs`）。
3. **/status server 默认**：`GET /status?view=shell`（`serve_defaults.rs` 已解析 model/role/mode）。

### 6.2 合并保真（关键）

两个 PUT 端点都是**全量 DTO**。TUI 保存前必须先 GET 现值，**只改自己管理的键，其余原样回写**：

- `llm-overrides`：改 `client_llm.*`；`executor_llm` / `saved_models` / `execution_mode` 原样保留 → Desktop 的模型注册表不会被 TUI 覆盖。
- `prefs`：改 `cm_role` / `session_mode` / `disable_readonly_tool_ttl_cache`；`locale` / `theme` / 布局 / IDE 字段等原样保留。
- 保存窗口冲突：Desktop 同时开着保存时存在最后写入者覆盖窗口；缓解 = 保存前逐字段重读再 PUT（先做简单版：整表单保存前读一次合并）。

### 6.3 密钥

`client_llm.api_key` 不进 serve：写本机钥匙串 `SecretSlot::ClientLlm.keyring_account()`（与现状回退读取**同一**槽位 → 天然读写闭环），复用已有 `keyring` 依赖（`crabmate-tui/Cargo.toml` 已带 `keyring 4.1.5`）。无钥匙串可用时退回“仅本会话内存”，并在面板提示不持久。

> 现状 `client_capability_matrix.md` L47 写 TUI “no TUI-side keyring writes”——本方案**改变这一格**：实现 PR 须把 L46/L47 两格 Notes 同步改为“面板可写（会话设置/保存到同一槽位）”，行内降级仍标 `reduced`（TUI 无系统 GUI 钥匙串弹窗等体验）。**（已随实现落地：auth Notes 已改为“面板可写/清同一 `tauri_client_llm_api_key` 槽位，`--no-keyring` 同时禁读禁写”。）**

### 6.4 随轮发送

保存到 user-data 后，新一轮回合仍按 Desktop 同规则随 body 发送（空值不发送）：`client_llm.{api_key?,api_base,model,llm_context_tokens?,llm_thinking_mode?}`、顶层 `temperature?`、`readonly_tool_ttl_cache_secs?`。**已实现**：顶层 `temperature`（f64，仅 0.0..=2.0）、`client_llm.llm_thinking_mode`（仅 on/off）与 `client_llm.llm_context_tokens`（仅 >0 的 JSON 数值）、顶层 `readonly_tool_ttl_cache_secs`（缓存开关关时 = 0）均已随 W2 落地；字段名与校验区间以**契约 crate**（当前钉点见 [`contract_pin.md`](./contract_pin.md)；此处不写死版本号，随钉点演进）与前端 `http_request.rs` L77-86 /
`client_llm_storage.rs`（`client_llm_json_for_chat_body`、`readonly_tool_ttl_cache_secs_for_chat_body`）为准。

---

## 7. 分期（逐波小步 PR）

状态以行内标注为准：**W1 / W2 / W3 / W4 均已落地**，另加只读三栏（连接 / 快捷键 / 本地行为）。

| Wave | 交付 | 验收 |
|---|---|---|
| **W1 面板骨架 + 模型/会话扁平字段**（**已落地**） | `/settings` + F6 页面；分区导航；三层显示；字段编辑：模型名、网关/api_base（预设表随 §6.4 对齐）、role、mode；`F2`（或 `S`）保存（`llm-overrides` / `prefs` 合并 PUT）；`Esc`/脏确认；回合中只读；`F6` 开关与 `F2` 保存已加入 `/help`（「快捷键」面板分区在后续波次落地，见只读三栏）；斜杠 `/model /mode /role` 保留 | 连本地 serve 冒烟：面板改 model/role/mode → 保存 → `/status` 与 Desktop 设置页可见 → 下一轮请求体带 `client_llm.model`；重启 TUI 后值仍在（user-data 层） |
| **W2 完整 LLM 字段 + 密钥 + 工具开关**（**已落地**） | 温度/思考模式字段与 API 密钥写钥匙串槽 **已随面板一并落地**（校验区间对齐；密钥重启后从同一槽位回读；矩阵 auth Notes 已同步）；上下文长度、只读工具缓存开关、网关预设下拉（与 `client_llm_presets.rs` 同名表，双端同步注释已加；跨仓同步纪律见 §8）**已随收尾落地** | 校验区间对齐；密钥保存后重启可回读；上下文长度 >0 随轮 `client_llm.llm_context_tokens`；关缓存开关后请求体出现 `readonly_tool_ttl_cache_secs: 0` |
| **W3 后置项**（**已落地**） | MCP 全局开关 + `tool_timeout_secs`（`GET`/`PUT /user-data/mcp-servers`，只改这两个标量，`servers` / `schema_version` 原样回写）；Session SQLite 开关（`POST /config/session/conversation-store`，当前值读 `/status`）；两栏都是**独立保存组**（失败各自保留 staged 供重试） | 开关读/写与 Desktop 设置页同源一致；MCP 不实现服务器行管理（清单只显示数量）；老 serve 缺端点/字段时显示「未提供」并拒绝编辑 |
| **W4 外观分区（主题）**（**已落地**） | 面板新增「外观」分区（导航首位，与 Desktop 同序）：`prefs.theme` 的 ←/→ 切换 + 合并写回；保存成功即用新值重解析配色；`palette.rs` 增 `THEME_OPTIONS`，并把 `crabmate-dark` 补进 `THEME_NAMES`（此前 `CM_TUI_THEME` 不认它） | 单测：选项→slug 映射、未知 slug（`system`）读透不改写、Esc 不落 staged、保存只进 prefs 组；冒烟：F6 → Tab 到「外观」→ 选 `crabmate-light` → `F2` → 配色立刻变化、`/user-data/prefs` 的 `theme` 同步、Desktop 设置页看到同值 |

各 Wave 内**一项用户可见行为一个 PR**（引用 `coding_agent_client.md` 约束第 5 条的小步纪律）。

---

## 8. 落地纪律（文档同步，同一 PR）

| 变更 | 更新位置 |
|---|---|
| 新增面板 / W1-W3 能力落地 | `client_capability_matrix.md`：新增「Settings panel（对齐 Desktop）」行或扩展现有行；改 L46/L47 钥匙串 Notes；单元格不得留空 |
| TUI 母方案进度 | `remote_cli_tui.md`：阶段表 P4/P5 行注明「设置面板 Wx 已落地」或追加行 |
| 用户可见 shell 行为 / 启动项变化 | `README.md` ↔ `README.zh-CN.md` **双语同改**（若新增默认持久化行为/新命令） |
| 发布记录 | `CHANGELOG.md` `[Unreleased]`（英文） |
| 网关预设常量跨仓重复 | `frontend/src/client_llm_presets.rs` 与 TUI 同名表需在 W2 PR 内加同步注释（两侧引用同一 doc），避免漂移 |
| 契约字段扩展（温度/上下文/思考/ttl） | 属本仓 tui `serve/` 模块（原 `tui-core`）请求体装配，不改钉点 tag；字段名以契约 crate + 前端 `http_request.rs` 为准 |

---

## 9. 风险与开放问题

| 项 | 说明 / 缓解 |
|---|---|
| `/user-data/prefs`、`/user-data/llm-overrides` 的 **GET 回灌**端点在契约里的形态 | 前端已 PUT；GET 路径（`user_prefs_sync.rs` 加载）实现期核对；个人云 API-only 场景需确认可用 |
| 保存覆盖窗口（Desktop/TUI 同时保存） | 先读后写合并；文档注明单写者优先，不引入锁 |
| 钥匙串写路径改变矩阵格 | 实现 PR 同改矩阵 Notes（§6.3）；`--no-keyring` 语义保持不变（显式不读不写） |
| 面板打开时机与现有浮层（审批）冲突 | 审批浮层打开时禁开面板（已有 overlay 优先级先例）；回合运行中只读 |
| temperature/context/thinking 是否被契约 0.8.0 serve 接受 | 前端已在发同名键；实现期以契约 crate 为准，不被接受就回退「存 user-data 但不随轮发」，字段仍对齐 |
| 可用 role/model 清单无枚举端点 | W1 先用文本 + `/status` 默认值提示；若后续 serve 提供列表再加下拉 |

---

## 10. 验证

- 单测：字段校验（温度区间/上下文上限/思考枚举，对齐 Desktop）、合并 PUT 构造（不丢 `saved_models`/非管理 prefs 键）、三层显示合成、`/settings` 解析与脏确认逻辑。沿用现有 CCN/行数门禁（大逻辑拆 `settings_panel.rs`，避免 `mod.rs` 超限）。
- 只读三栏（#433）：快捷键栏的每个条目都来自热键表（`shortcut_rows_come_from_the_hotkey_table`）、80 列不截断、`CM_TUI_*` 生效值与环境变量名同行、连接栏三种 Bearer 来源各自成句、`EnvSwitch::ALL` 与 `Section::Local` 同序。
- 冒烟（`docs/design/shell_smoke_runbook.md` 同风格）：连本地 serve → F6 开面板 → 改模型 → F2 保存 → `/status` 变化 + 请求体含 `client_llm`；改 role/mode 同验；重启 TUI 仍在；Desktop 设置页可见同值；密钥保存后 `--no-keyring` 不读。

## 表格长备注
### 注 1 · 主题

选项全部来自 `palette.rs` 的 `THEME_OPTIONS`（与 `THEME_NAMES` 同源，有 `theme_options_and_theme_names_stay_in_lockstep` 守着），因此选中即有可见变化。候选多于 7 项时开窗滚动（窗口跟着选中项走，首尾用 `⋯ 还有 N 项` 示意），避免小终端里被内容区高度裁掉。**不含 `system`**：终端拿不到 Desktop 的 `matchMedia` / Tauri 明暗提示，选它只会退成实底深色，与浅色系统下的 Desktop 表现相反；读到 Desktop 写的 `system` 时按原值展示、编辑起点回落「默认」，不主动改写该键
