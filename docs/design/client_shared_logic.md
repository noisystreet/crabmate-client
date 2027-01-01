# 多端 Client 共用逻辑抽取（规划）

> **状态**：S1–S4 **已落地**；hash 交接键名、S5 health JSON 子集、**斜杠名字表**、**端点路径常量（`paths`）**、**通用 HTTP 错误文案（`messages`）** 均已落地；**S6（SSE / AG-UI 纯解析下沉）S6a–S6e 已落地**（S6a `prompt_tokens`、S6b `sse_dispatch`、S6c `ag_ui_parser`、S6d TUI 分类器适配器、S6e 帧切分，见 §4.11 / §6）；**S7a（chat body 可选块取值规则）已落地**（见 §4.12 / §6）；**S11（上下文用量口径）已落地**（见 §4.15）；**S12（权限等级词表）已落地**（仅词表与路径构造，见 §4.9 / §4.16）；**跨端键位表 `keymap`（#649）已落地**（意图 / 分组 / 端 / 键位，见 §3 与 §12）  
> **消息卡片内容口径 `message_card`（#727 P0+P1）已落地**（工具结局词表 / 过程段读数，见 §4.21）；**P3 详情同源（#733）已落地**（`tool_detail_text` 出口 + diff 段着色 + 回放 `/detail`）  
> **变更集解析（`changelist`）与工具卡路径（`primary_path` / `args_path`）已共享**（issue #845）：`crabmate_client_api::changelist::parse_changelist_markdown`（Web 的变更集弹窗 + TUI 的 `/changelog` 同一份，原先住 `frontend/src/domain/changelist.rs`）。
> 工具卡路径是**两条互补规则**，都在 `crabmate-tool-card`：`primary_path` 读**结果**信封（`structured_preview.files[0].path`，否则 `output` 首行 `crabmate_tool_output` 头里的 `path`），`args_path` 读**调用参数**（`path` / `to` / `apply_patch` 的 diff 头，原先住 `frontend/.../helpers/write_file_path.rs`）。消费者：Desktop 的 *Open this file* 走 `args_path`（`on_tool_call` 期捕获），TUI `/detail` 的 `o` 两处都用 —— 起点先记 `args_path`（工具还在跑就能开），结果那帧再以 `primary_path` 覆写。
> **裸 URL 边界判定 `autolink`（#737 ①）已落地**：Desktop 的 pulldown 事件改写 / 流式行内渲染与 TUI 的 md 行内字符流接同一份扫描（见 §4.23）  
> **过程段折叠（#737 ②）P0 对照表已落**（§4.24；P1 只抽阈值与形状）；**思考模式 S7b（#737 ⑤）已定权威口径**（契约三态，共享 `llm_thinking_mode_for_chat_body`）  
> **工具卡输入搬运（#737 ③）已落地**：`crabmate_client_api::tool_card_input`（方向 `client-api → tool-card`，见 §4.25）  
> **请求错误带结构化 status（`ApiHttpError`，#746）已落地**：`http_error_status_code` 括号反解删除，dir/file 回退链读字段（前端内部，未共享，见 §4.26）  
> **设置输入的校验边界 `settings_input`（#892）与工作区 409 的「复位 → 再设」编排 `workspace_switch_step`（#893）已落地**（见 §4.27 / §4.28）；TUI ↔ Desktop 的盘点索引是 #900（子 issue #892–#899）  
> **权限意图的写入守卫 `permission_intent`（#894）已落地**（见 §4.29）：TUI 那份手写的 `status_values` 删掉，`perm` 段显示文本由 `permission::perm_display_with` 一次合成  
> **主题 slug 名字表 `theme_slug`（#897）已落地**（见 §4.30）：Web 的 `THEME_SLUGS` / `THEME_CSS_SLUGS` 改 re-export，TUI 加「共享表全覆盖」守卫  
> **`/status?view=shell` 的客户端投影 `status_shell`（#895）已落地**（见 §4.31）：TUI 两处手写 JSON key 删掉 —— 一处吃共享投影，一处直接吃契约 `StatusShellView`  
> **设置的层次取值 `setting_layer`（#896）已落地**（见 §4.32）：`Layer` / `Effective<T>` / `resolve_layer` 下沉；TUI 的 `effective_value` 与 Desktop 状态栏两个 `status_bar_effective_*` 用同一个「谁赢」  
> **TUI 接入 `turn_lifecycle`（#898）已落地**（见 §4.19）：`UiState::turn` 取代布尔 `st.running`，代际随 `TurnRequest` → `UiEvent::Turn` 回传、旧代际事件丢弃  
> **外链 scheme 判定收回共享解析（`external_link_scheme_in`，#899）已落地**（见 §4.33）：TUI 删掉自写的 `has_web_scheme`；放行集仍归本端且**有意**更窄，只开 http / https  
> **范围**：`frontend`（WASM）、`crabmate-connect`（Desktop/Android 壳）、`crabmate-tui`（远程终端）之间的重复逻辑（原 `crabmate-tui-core` 已并入 `crabmate-tui` `src/serve/`，见 §2 注记）  
> **关联**：[remote_cli_tui.md](./remote_cli_tui.md)、[tauri_gui_mvp_design.md](./tauri_gui_mvp_design.md)、[contract_pin.md](./contract_pin.md)、产品面对照 [client_capability_matrix.md](./client_capability_matrix.md)；Server [`client_shell_split.md`](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_shell_split.md)

---

## 1. 目标与非目标

### 目标

1. 把**无平台依赖**的契约对齐逻辑抽到单一 crate，供 WASM / tui-core /（可选）connect 共用，减少三份拷贝漂移。
2. 保持路径 A/B：**执行权威仍在 `serve`**；共享层只做 URL、鉴权形状、DTO 解析、决策枚举等。
3. 依赖方向安全：共享层**不得**引入 Tauri、`web-sys`、`reqwest`/`tokio`（WASM 友好；tui/connect 各自做 IO 适配）。

### 非目标

- **不**统一 SSE 全量 UI 分发（工具卡、时间线、澄清问卷）——但 **AG-UI 纯解析与 DTO** 属共享范围（见 §4.11 / S6）；「解析」与「钩子实现」分界见该节。
- **不**统一 HTTP 客户端实现（WASM `fetch` vs `reqwest`）。
- **不**把钥匙串 / Keystore / `localStorage` 读写抽进共享层（只共享**槽名常量**）。
- **不**让 `frontend` 依赖 `crabmate-tui-core`，或让 `tui`/`frontend` 依赖 `crabmate-connect`。
- **不**阻塞功能交付：可与 `remote_cli_tui` P4/钥匙串等并行；小步 PR。

---

## 2. 现状端与已共享

```text
desktop/mobile ──path──► crabmate-connect ──reqwest──► serve (/health, prefs, …)
       │
       └──── WebView ──► frontend (WASM fetch) ──► serve (全 API / SSE)

crabmate-tui (serve/) ──reqwest──► serve (/health, /chat/stream, …)
        │
frontend & tui (serve/) ──┴── crabmate（protocol feature；crates.io 0.9.1）
                            展示 crate：tool-card 已本仓 path（W2）；turn-layout 仍计划改本仓 path
                            见 display_crate_sink.md
```

| 已共享 | 谁用 | 覆盖 |
|--------|------|------|
| `crabmate-connect` | Desktop / Android | 探测、hash 交接、钥匙串 Bearer/LLM 槽、导航白名单（导航钩子 / invoke 需 feature `tauri`） |
| `frontend/` | 两壳包内 UI | 业务 HTTP/SSE、设置、会话、审批 UI |
| `crabmate-tui` `serve/` 模块 | 仅 `crabmate-tui` | 远程终端 HTTP/SSE 核心（原 `crabmate-tui-core`） |
| Server 契约 git tag | frontend（多 crate）；tui `serve/`（protocol） | SSE 分类等 |

设计 [`remote_cli_tui.md`](./remote_cli_tui.md) §3 已允许：connect 与 tui 重叠的「纯 HTTP 探测」可逐步上收；**不**阻塞终端分期。

**2026-09**：`crabmate-tui-core` 已整体并入 `crabmate-tui`（`crates/crabmate-tui/src/serve/`，模块名 `serve`；依赖与 `Cargo.lock` 同步吸收）；下文 §1/§3/§6/§8 为历史规划叙述保留原文，涉及 tui-core 的现状路径均按 `serve/` 新位置理解。

**2026-09**：Markdown 渲染前的文本规范化（原 `frontend/src/markdown.rs::normalize_markdown_for_render` 及全部 CJK/围栏/标题/列表补丁）下沉为 `crabmate-client-api::markdown_normalize`（纯逻辑、零新依赖），`frontend` 改为消费共享实现（行为不变）；TUI `tui_mode/md.rs::assistant_styled_text` 已接入同一入口（先 normalize 再逐行轻渲染，渲染文本与 normalize 输出逐字一致）。

  **2026-10**：会话 / 消息的**本地**数据模型下沉为 `crabmate-client-api::session_model`（原 `frontend/src/storage.rs` 的 `ChatSession` / `StoredMessage` / `StoredMessageState`、7 个常量，以及 `session_workspace_partition.rs` / `session_ops.rs` 里的会话判定）。它不是契约类型——服务端把这个数组当 JSON 透传存储——所以不受 `contract_pin.md` 约束。时间与熵源改为注入（`new_session_id(now_ms, entropy)` / `new_empty_session(..., now_ms, ...)`），共享层保持纯函数；`frontend` 侧 `make_session_id` / `ensure_at_least_one` / `insert_empty_session` / `prefer_or_create_empty_session` 只注入 `js_sys`
  的时钟与随机数。`frontend/src/storage.rs` 改为 `pub use` 共享类型，`crate::storage::X` 的既有引用（59 个文件）零改动；`session_is_blank_chat` / `session_is_unbound_empty_chat` / `is_disposable_blank_session` / `reclaim_disposable_blank_session` 改为调用同一份实现。**动机**：TUI 的 `/conv new` 与 Desktop 各写过一份「空白会话 / 可丢弃空白行 / 复用或新建」判定，已经漂移过（TUI 曾把缺失标题当作默认标题，而 Web
  的
`is_default_session_title("")` 返回 `false`）。TUI 侧现已接入同一批类型：会话索引行的判定改为把该行反序列化成 `ChatSession` 后调共享判定，**写回仍走原始 JSON**（不按瘦行重建，保住别的端写入的 `messages`），解析失败的行一律不认作空白行（不误复用、不误删）。标题规则也一并下沉：`is_default_session_title` 移入共享层，`title_from_user_prompt` 由调用方提供本地化默认值（Web 传 `New chat`、TUI 传 `新会话`）。

**2026-11**：桌面壳 Web Bearer 的**分槽账户名**拼接下沉为 `crabmate-client-api::secrets::scoped_bearer_account`（配 `DESKTOP_MAIN_WINDOW_LABEL` 常量）。此前 `crabmate-connect` 自己 `format!` 一份（`<account>:<label>`，多窗口按窗口分槽），TUI 的钥匙串回退读的却是不分槽的旧槽——而 connect 的迁移逻辑会把旧槽搬进分槽槽后删掉它，于是桌面跑过一次之后 TUI 永远读到 `None`，请求不带 `Authorization`，`serve` 回 401（失败静默，症状指向服务端配置而非客户端槽名）。现在写方与读方共用同一份拼接；TUI 按「分槽主窗口槽 → 不分槽旧槽」探测、首个命中即停，并在 stderr 说明取自哪个槽。仍属「只共享名字常量 +
纯拼接」这一档：读写 IO 各端自实现（见 §1 非目标）。窗口 label 本身也是同一份来源：`desktop-tauri` 的 `desktop_main_window` / `desktop_lifecycle` 与两处 `get_webview_window` 都引用 `DESKTOP_MAIN_WINDOW_LABEL`，不再各写一遍 `"main"`——否则改名时桌面照常编译，而 TUI 的钥匙串回退会静默 miss。

**2026-11**：首轮结束「这一轮的会话必须出现在侧栏」的判定下沉为 `crabmate-client-api::session_ensure`
（`plan_session_ensure` → `NoConversationId` / `PendingLocalRow` / `AlreadyListed { row_id }` / `InsertAndBind`）。
成因是侧栏索引只由客户端维护、服务端对它透传存储：新工作区空桶 + 用户没按「新建会话」直接发消息时，
会话在 serve 里真实存在、左栏却一直空着——TUI 首轮结束只对「已存在的行」做绑定与起名，从不建行。
共享层只回答「该不该写」，落盘与幂等在各端写入层（TUI 为 `SessionIndexOp::EnsureListed`：`GET` 之后
已有行带着该 cid 就原样返回，否则插一行并绑定，所以每轮都可以无脑触发）。Web 侧的 `ensure_at_least_one`
属同一族但时机不同（加载空桶时补一条空白行），本次未合并。

**2026-12**：跨端快捷键的**键位**下沉为 `crabmate-client-api::keymap`（#649）。此前本文 §12 把
「键位」列为「各端自有」，代价是 Desktop 设置页的「快捷键」段落到 2026-12 仍只写着
`Esc` / `End` / `Tab` 三条 —— 它是一段手写 i18n 文案，与 `app/lane_hotkeys.rs` /
`app/layout_toggle_hotkey.rs`（这两个已并入 `app/shell/hotkeys/`，见下文「接入进度」）/
`app_shell_effects/ide_hotkeys.rs` 里的真实绑定早已脱钩，
而 TUI 一侧有 `hotkey_docs.rs` 的穷尽 match 守着（加变体不补措辞编译不过）。共享层只收
「意图 + 键位 + 分组 + 端」四件事：**事件类型**（crossterm / `web_sys`）与**措辞**
（TUI 中文常量 / Desktop `i18n`）仍留端 —— 收事件类型会把 crossterm 拖进 WASM 依赖图，
而 `web_sys` 被 `check-boundaries.sh` 明令禁止；措辞一端一个语言环境，且终端有独占条目
（滚轮、退格关预览），根本没有 Web 对应物。
同键不同义靠 `Scope` 区分（`Ctrl+W` 在 Chat 是「进工作区树」、在 Editor 是「关标签」），
同义不同键落在同一 `Intent` 的两行上（换行：TUI `Alt+Enter`、Desktop `Shift+Enter`，
因为终端收不到 `Shift+Enter`）。
分组名同源但**不等数**：`Scope` 比 TUI 的 `HotkeyGroup` 多一组 `SessionList` —— 删会话要求
「焦点在列表」而不是「焦点在对话区」（塞进 `Chat` 会让输入框里按 `Delete` 变成删会话），
说明页把它并进「对话」显示即可，分发不能合并。

**接入进度（#649）**：TUI 的顶层热键已改查表 —— `tui_mode/hotkeys.rs::of()` 现在只做
「crossterm 事件 → `Chord`」的归一，再 `keymap::lookup(chord, Scope::Global, Surface::Tui)`，
最后经 `Intent → TopHotkey` 映射落到具体热键（原来的 10 臂 `match` 链已删，键位选择的
理由随条目搬进表）。四条守卫钉住覆盖：表里 Global+TUI 的每条键都要有 `TopHotkey`、
**每条 chord（含别名 `Ctrl+N`）都要能按出自己的热键**、每个 `TopHotkey` 都要能按出来，
外加一条专门钉 `F6 → 设置面板` —— `F6` 是唯一走 `is_settings_open_key` 特例的条目（表的
精确匹配表达不了「含 F6 但不含 Ctrl」），所以它必须单独守，否则遍历用例即使在也证明不了
「表里还有 F6」。`is_ctrl_*` / `is_alt_enter` 那批**仍是 `contains`
语义的宽松判定**（`Ctrl+Shift+C` 也算取消回合），与表的精确匹配不同源 —— 合并它们会改变
行为，留给后续一并评估（仍在 #649 记账）。`TOP_DOCS` 的键位列**已改为从表渲染**，见下段。

**Desktop 侧（PR-3）**：`app/shell/hotkeys/` 是窗口级快捷键的单一入口 —— 原先 `lane_hotkeys` 与
`layout_toggle_hotkey` 各自 `add_event_listener("keydown")`，现在只有一个监听，内部按 scope 顺序
问「谁认领」（认领才 `preventDefault`）。键位同样来自 `BINDINGS`；`chord.rs` 只做
`KeyboardEvent → Chord` 的归一，且**把 `metaKey` 如实映射成 `Mods::META`**（表里没有 META 条目，
所以 `Cmd+N` 落空、仍是系统「新窗口」—— 与迁移前的 `!meta` 口径一致）。IDE / 删会话 / Esc 分层
三个监听仍在 `app_shell_effects` 里，各自带前置条件（IDE 布局、非文本焦点、按层 dismiss），
留给 PR-3b。

**呈现同源（PR-4a，L3）**：两端的人读说明现在**由表渲染**，不再各写一份键位。

- 渲染层是 `crabmate-client-api::keymap_label`（`chord_label` 单条、`intent_label` 按 `IntentKind`
  + 端取写法）。它与判定表**分文件**：判定比 `(Key, Mods)`，呈现要处理大写、方向箭头、`1..8`
  连号合并，混在一起改一个箭头符号就会动到判定表所在的文件。
- TUI 的 `hotkey_docs::TOP_DOCS` 从 `(键位, 措辞, 分组)` 改成 `(Intent, 措辞, 分组)`，键位由
  `intent_label(kind, Surface::Tui)` 现算；渲染结果与迁移前的硬编码字符串**逐字一致**
  （`doc_keys_match_the_actual_bindings` 断言的就是这件事）。`FIXED_DOCS`（滚轮 / `↑↓` /
  `Tab` 这类端内专属条目）保持手写 —— 它们在表里没有对应项。
- Desktop 设置页的「快捷键」栏从一段手写 i18n 文案换成 `app/settings/shortcuts_block.rs`：
  遍历表 → 只留 `hotkeys::implemented(kind)` 为真的动作 → 键位由 `intent_label` 渲染、动作名
  由 `i18n::shortcut_action` 提供。**列一个按了没反应的键比不列更糟**，所以未接线的
  （`F6` / `F3` / `Ctrl+Y`）不出现，`pending_actions_are_not_advertised` 守着这条。
- 两条边界仍成立：**措辞留端**（一端一个语言环境），**端内专属行为留端**（`Esc` 按层关闭、
  输入框外的 `End` 滚底、对话框内的 `Tab` 循环不在共享表里，仍由 `settings_shortcuts_body`
  那段文字说明）。

---

## 3. 拟建布局

```text
crates/
  crabmate-client-api/   # S1–S4 + handoff + health JSON：纯逻辑（无 IO）
  crabmate-tool-card/    # W2：工具卡 compact/detail（frontend path；不进 tui-core）
  crabmate-connect/      # 默认无 Tauri（probe / keyring）；壳 `features = ["tauri"]`；hash 拼装委托 client-api
  crabmate-tui-core/     # 变薄：reqwest ServeClient 调用 client-api
  crabmate-tui/          # CLI / TTY / slash 宿主
frontend/                # wasm fetch 适配器 + UI；S1–S4 已用 client-api 核心字段/解析
```

拟定模块（实现时可拆文件，名称可微调）：

| 模块 | 内容 |
|------|------|
| `url` | 严格绝对基址规范化 + path join（去尾 `/`、拒相对 URL） |
| `auth` | Bearer / `X-API-Key` 头名与值格式；可选 GitHub 头名常量 |
| `approval` | `deny` / `allow_once` / `allow_always`；`command_approval` data 解析；approval POST body 形状 |
| `workspace` | `POST /workspace` 响应 `ok`/`path`/`error` 解析；可选瘦 `WorkspaceInfo` |
| `sessions` | 瘦 list 行 + **仅** `server_conversation_id` 可作续聊 id |
| `chat_body` | `POST /chat/stream` **核心**字段（message / `client_sse_protocol` / conversation_id / approval_session_id）+ **可选块取值规则**（`insert_trimmed_str` / `temperature_for_chat_body` / `readonly_tool_ttl_cache_secs_for_chat_body` / `llm_context_tokens_for_chat_body`，S7a；`llm_thinking_mode_for_chat_body`，#737 ⑤） |
| `secrets` | `LlmSecretSlot` / Bearer 账户等**名字常量**（无 IO） |
| `handoff` | `#cm_api_base=` / `#cm_web_api_bearer=` 键名、RFC3986 分量编码、fragment 拼装（无 `history` / 无查询串） |
| `health` | `/health` degraded 检查摘要（不含壳 CORS） |
| `paths` | 跨端共用的端点路径常量与动态段构造器（≥2 端实际共用才收） |
| `slash_heads` | 斜杠 head 的规范形与别名归一（`/<head>` → `Head`，`Head::ALL` 即 TUI 菜单顺序）；**不含** handler |
| `slash_caps` | 各端支持的共享 head 能力表（`Surface::Desktop` / `Tui` / `Repl`）；端独占命令不进表，端内拦截判定由它派生 |
| `slash_menu` | `/` 补全菜单机制（触发判定 / `MenuItem` / 前缀过滤 / 内建优先 + skill 排序截断）；命令**文案**与 skill **来源**留端 |
| `slash_args` | 斜杠命令的**参数解析**（`AgentSub`：`list` / `ls` / 空参归一，`set` 携带 id）；**只做分类**，怎么写 / 报什么错 / 发不发请求全留端 |
| `slash_render` | 列表类命令的**行排版**（`SkillRow` + `skill_lines` → `Vec<String>`：抬头 / `  /id — 描述` / 空描述不留破折号 / 截断尾行 / 条数上限）；**空态文案留端** |
| `messages` | HTTP 错误体通用取错（`error` → `message` → `HTTP {status}`），display 层不属契约；另含嵌套 `{"error":{"code":…}}` 的 `api_error_code`（按 code 分流的唯一入口） |
| `conversation_state` | `POST /conversation/state` 的响应分类（写入成功 / 会话不存在 / 老 serve 无此路由 / 其它失败）+ 契约类型 re-export；不做等级比较、不算 min 链 |
| `prompt_tokens`（S6a） | tiktoken 快照 DTO + camelCase/snake_case 双键解析（无 IO） |
| `sse_dispatch`（S6b） | AG-UI 控制面 DTO + `SseControlSink` 钩子组签名 + `SseDispatch` 三态（钩子实现留端） |
| `ag_ui_parser`（S6c） | AG-UI 单行 JSON → 控制面分发（`parse_ag_ui_line`；仅 `serde_json` + `cm_sse_protocol`） |
| `tool_display`（S8） | 工具调用 → 单行展示推导（非占位 summary 优先、语义槽、截断残片打捞）；实时 SSE / TUI 回放 / Web 水合三路径共用 |
| `tool_card_input`（#737 ③） | `sse_dispatch::ToolResultInfo` → `ToolCardInput` 的**逐字段搬运**（`tool_card_input_from_result` / `tool_card_input_running`）；依赖方向 **`client-api → tool-card`**，见 §4.25 |
| `workspace_rel`（S9） | 工作区相对路径片段运算（`child_rel` / `parent_rel`；两端原本逐字等价） |
| `client_llm_presets`（S10） | LLM 网关预设表（7 条 `id`+`url`）+ URL→id / 下标 / 显示名投影；`server` 必在首项、`custom` 必在末项为不变量 |
| `context_axis`（S11） | 上下文用量口径：`ContextAxis`（`used` / `fixed` / `raw_cap` / `baseline_estimate`）、固定开销拆分、`ContextUsedWatermark`（滚动水位 + 压缩回落）、紧凑 token 文本、告警阈值 |
| `permission`（S12） | 五档权限等级线格式词表（`LEVELS`）、默认档（`DEFAULT_LEVEL`）、钳制展示顺序（`CLAMP_ORDER`）与 `normalize_level` 归一；**不含**任何等级比较 / 钳制规则（判定在 serve） |
| `keymap`（#649） | 跨端快捷键的**键位契约**：`Intent`（动作）/ `Scope`（在哪儿按，含「列表焦点」）/ `Surface`（哪些端）/ `Chord`（归一化键位，精确匹配修饰键）与 `BINDINGS` 表、`lookup` / `bindings_for`；**不含**事件类型（crossterm / `web-sys`）与措辞（各端自备 i18n），见 §12 |
| `autolink`（#737 ①） | 裸 `http(s)://` 地址的**字节区间**（`next_http_url` / `http_url_end_at` / `scheme_len_at`）：链前门、host 首字符、黑名单停用符（含全角）、括号深度配平、尾随标点按配平剥；**不含**事件改写与渲染（Desktop pulldown 事件层 / TUI `PartChars` 留端），见 §4.23 |
| `user_data_write`（#851） | `/user-data/prefs` 的**乐观写**判定：`parse_etag`（只认单个强 ETag 的引号数字）、`classify_user_data_write`（`Ok{revision}` / `Conflict`（**必须** 409 + `USER_DATA_CONFLICT`）/ `Failed{status,code}`）、`next_retry`（上限 2 + n×250ms 退避，两端同一个数）、`overlay_local_changes`（按基线算「本地改过哪些键」再叠到重读结果上）。**只覆盖 prefs**：`/user-data/workspaces/current/sessions`（整表数组 + 按工作区桶的 revision）**有意不纳**，理由见 #851 |
| `external_link`（#688 / #899） | 外链 scheme 的**解析**（`external_link_scheme`：RFC 3986 前缀、结果小写；相对路径与片段不是 scheme）与**放行集**判定（`external_link_scheme_in(url, allowed)`）。放行集按壳分且**有意**不同：Desktop 壳与 Web UI 用 `EXTERNAL_LINK_SCHEMES`（http / https / mailto / tel，交给系统浏览器 / 邮件客户端 / 拨号器），TUI 只开 http / https（交 `xdg-open` 一类本机程序，远端会话还降级成剪贴板）。TUI 的 `sanitize` 自留控制字符与长度门（`MAX_URL_LEN`）；单测钉住「TUI 的集是共享清单的子集」 |

---

## 4. 高价值抽取对照（现状路径）

**2026-09**：契约镜像瘦身落地——`crabmate-client-api` 不再本地镜像 Server 协议 DTO；`CommandApprovalData` / `ApprovalDecision` / `SessionListRow` / 审批 POST body / workspace 响应视图等改从契约 crate `crabmate`（0.5.2，`features=["protocol"]`）消费并按需 re-export（§4.3–4.5、§4.7 的「共享」类型即此来源）。client-api 仅保留产品逻辑：续聊 id 只认 `server_conversation_id`、degraded 文案、chat body 键集对照契约测试。SSE `command_approval` 数据形状不符契约（缺 `command`/`args`）时不弹审批：全屏 TUI 打印一条系统提示行（提醒回合可能无响应），Web 静默跳过。

**P3 收尾**：lib.rs 顶层 `pub use` 收窄为消费方实际使用的项（未收进顶层的项仍可经 `url::` / `workspace::` 等模块路径取用）；HTTP 状态 → 用户文案这类 display 层拼装移入 `messages` 模块（不属契约，Server 不依赖），后续新增用户文案优先落这里。

### 4.1 API 基址 + 路径拼接（优先）

| 端 | 路径 |
|----|------|
| frontend | `frontend/src/api/browser.rs` → `normalize_api_base_url` / `api_url` |
| tui (serve) | `crates/crabmate-tui/src/serve/url.rs` → `normalize_api_base` / `api_url` |

**注意**：`crabmate-connect` `handoff.rs` 的 `normalize_base_url` 语义不同（可补 `http://`、拒 `0.0.0.0` 等）。共享层只收**严格绝对基址**子集；连接页输入规范化仍留 connect。

### 4.2 鉴权双头

| 端 | 路径 |
|----|------|
| connect | `crates/crabmate-connect/src/probe.rs` → `attach_bearer` |
| tui (serve) | `crates/crabmate-tui/src/serve/client.rs` → `auth_headers` |
| frontend | `frontend/src/api/browser.rs` → `auth_headers` |

GitHub：`X-CrabMate-GitHub-Token` 目前主要在 frontend（+ 壳钥匙串槽）；tui 尚未接线——共享**头名常量**即可。

### 4.3 审批

| 端 | 路径 |
|----|------|
| tui (serve) | `serve/approval.rs`、`serve/client.rs` → `submit_chat_approval` |
| frontend | `sse_dispatch/types.rs`、`chat_stream/parser_v2.rs`、`api/http.rs` → `submit_chat_approval` |

共享：决策枚举、SSE `allowlistKey` 解析、body 形状。`approval_session_id` **生成器**可分端（`tui_…` vs `approval_…`），只共享合法字符约束若需要。

### 4.4 Workspace / Sessions

| 能力 | tui (serve) | frontend |
|------|----------|----------|
| workspace | `serve/workspace.rs` | `http.rs` / `http_workspace_projects.rs` |
| sessions | `serve/sessions.rs`（瘦 DTO） | `user_data.rs`（完整 `ChatSession` + PUT） |

共享：set 响应解析、list 行子集、`conversation_id_for_resume`（无本地 Web `id` 冒充）。file/dir/projects/clone、PUT 水合留 frontend。

### 4.5 Chat stream 核心 body

| 端 | 路径 |
|----|------|
| tui (serve) | `serve/chat_stream.rs` → `chat_stream_body` |
| frontend | `chat_stream/http_request.rs` → `build_chat_stream_post_body` |

共享核心字段（S4）与**可选块取值规则**（S7a，见 §4.12）；图像 / `stream_resume` / `llm_thinking_mode` / `executor_llm` 等仍留各端（取值来源是本端存储 / 本端语义）。

### 4.6 斜杠体系：head / 能力表 / 菜单（已落地）

| 端 | 路径 |
|----|------|
| tui | `crates/crabmate-tui/src/slash.rs`、`tui_mode/controls.rs` |
| frontend | `frontend/src/app/chat/composer/slash_control.rs`、`composer/slash_menu.rs` |

共享层分三件，端内只留 handler 与文案：

- `slash_heads` —— 规范身份 + 别名归一（`/<head>` → `Head`，`Head::ALL` 即 TUI 菜单顺序）；
- `slash_caps` —— 哪一端真的有 handler（`Surface::Desktop` / `Tui` / `Repl`），Web 的拦截判定由它派生；
- `slash_menu` —— `/` 浮层机制（触发判定 / `MenuItem` / 前缀过滤 / 内建优先 + skill 排序截断）。

**原 `crabmate_client_api::slash` 常量表已删除。** 它按「≥2 端共用」给命令分层，把 `agent` / `export` / `config` / `skills` 称作单端命令——issue #444 第一阶段之后这些都是共享 head，那条原则早就不成立；PR-A 补完 `mode` / `role` / `perm` / `status` 后，常量本身也成了**零使用者**（各端一律用 `Head::as_str()`）。留一个「看着是真相源、其实没人读、内容还是错的」模块比没有更糟：它先后误导过两次注释修订。端独占命令（Web 的 `clear` / `api-base` / `api-key`）既不进 `Head` 也不进能力表，由端内表判定。

**S5b（已落地）：菜单机制 + head 归一。** 两端原本各有一份逐字同构的 `/` 浮层实现（触发条件、`MenuItem` 字段、skill 项规则、「内建在前 + 按 id 排序 + 截断 24」），现已收进 `crabmate_client_api::slash_menu`（`slash_prefix` / `MenuItem::builtin` / `MenuItem::skill` / `matches_prefix` / `assemble`）——**命令文案仍留端**（Web 走 i18n，TUI 是编译期常量），skill **来源**两端类型不同（`SkillListItem` / `SkillEntry`）由端内 map 成 `MenuItem`。同一次改动把「主命令 + 别名」从散落的 match arm 收成 `crabmate_client_api::slash_heads`（`Head` + `head_of`）：执行端只对主命令写 arm（**穷尽
match**，新增变体编译器会拦），TUI 菜单从 `Head::ALL` 派生。两类静默失效因此消失 —— **别名归一**与**菜单候选**现在各有唯一出处：`/perm`（repl 里被拦截却没有 handler）与 `/fold` `/copy` `/ctl` `/editor` `/chat`（TUI 有 handler 却没有候选）分别是这两类。拦截判定 `is_*_control_slash` **仍不共享**：两端 handler 集不同，合成超集必然出现「拦了没 handler」，端独占命令（Web 的 `clear` / `api-base` / `api-key`）不进
`head_of`。

**S5c（已落地）：能力表。** 「这一端认不认 `/mode`」原本是三份手抄名单（Web 拦截、Web 分派、TUI 菜单），`/version` 就是由此变成「能敲但 `/help` 不写」。现在 `crabmate_client_api::slash_caps` 按端给一次（`Surface::Desktop` / `Tui` / `Repl`），Web 的 `is_web_control_slash` 由它派生，端独占命令（`clear` / `api-base` / `api-key`）另走端内表。两侧都有测试夹：表中每条都必须「拦得住且能分派」，表外的共享 head 必须原样发给模型。**`is_control_slash` 的拦截集刻意大于 `Surface::Repl`**：它还接住 `/background` `/editor` `/chat` 只为了回一句「只在全屏可用」——拦与做是两件事。

**S5d（已落地）：参数解析。** 机制三层落地后，handler 里的「子命令串 → 意图」仍是两份手写 `match`，而且已经漂了：`/agent ls` 只有 TUI 认（`info_cmd.rs` 的 `Some("list") | Some("ls")`），Web 的 `handle_agent` 只匹配 `"list"` —— 同一条命令在一端列角色、在另一端打「用法」。现在归一到 `crabmate_client_api::slash_args::AgentSub::parse`（`List` / `Set(id)` / `SetMissingId` / `Unknown(raw)`），两端 `match` 只留「怎么列」「怎么写」；`SetMissingId` 与 `List` 刻意分开，合并会让 `/agent set` 静默列出角色。同一批把 Web `/export` 手写的格式词表换成既有的 `chat_export::ExportFormat::parse`（`md`
别名与空串默认 `json` 都在那里）。**只收纯分类**：`/config` 没有一起收 —— 它空参在 TUI 是「用法」、在 Web 是「摘要」，那是设计差异而非重复实现，抹平等于改行为。

**S5e（已落地）：列表行渲染。** `/skills` 的排版（抬头 / `  /id — 描述` / 空描述不留破折号 / 截断尾行 / 24 条上限）原先是两端各一份，并且已经漂了：Web 把空描述印成 `  /id — `（悬着分隔符），截断尾行则只有 TUI 有。现收进 `crabmate_client_api::slash_render`（`SkillRow` + `skill_lines` → `Vec<String>`）：输出 `Vec` 而非拼好的 `String`，TUI 的 `push_lines` 与 Web 的 `join("\n")` 各取所需，观感差异不受影响；`24` 这个上限也从两处字面量变成共享常量。**空态不进共享层** —— 两端对「为什么空」的解释不同（Web 带 serve 的 `skills_dir`，TUI 带 cache 里记下的错误串）。

**`#737` 低优先（已落地）：插入文本 `builtin_insert(head, surface)`。** 两端各写一个穷尽 `match head` 给
`MenuItem.insert`（27 个 head 逐个比对过，**三处已分叉**：`/settings` 的尾随空格 —— Desktop 吃 `<section>` 参数、
TUI 的设置面板不吃；`/config reload` 与 `/agent list` —— TUI 把（唯一 / 只读的）子命令填死，Desktop 只填正名）。
现收进 `slash_menu::builtin_insert(head, Surface)`：差异摆在同一处（两次相邻 arm），端内 `builtin_item` 只剩**说明
文案**的 match（文案本来就留端）。三处差异**保持原样** —— 是补全体验的取舍，不是口径分叉。两条守卫用例：每个 head 的
insert 首词必须是 `Head::as_str()`、三处差异逐条钉住（顺带钉 `Surface::Repl` 跟 Desktop，它没有补全菜单）。

### 4.7 Health 探测子集（已落地）

| 端 | 行为 |
|----|------|
| connect | `/health` → prefs → **壳 CORS**（`probe.rs`）；degraded 文案用 `health_degraded_note` |
| tui (serve) | `GET /health`；2xx 时同样解析 degraded 并打 stderr，不失败 |

共享：`crabmate_client_api::health_degraded_note`。CORS / Origin 常量仍属壳专用。

### 4.8 Hash 交接键名（已落地）

| 端 | 路径 |
|----|------|
| connect | `handoff.rs` → `build_*_handoff_url` |
| frontend | `api/connect_handoff.rs`（消费 + `replaceState`） |
| web-host | `root.rs` → `page_url` |
| Playwright | `e2e/fixtures/api.ts`（TS 不能依赖 crate；字面量须与常量一致） |

共享：`API_BASE_HASH_KEY` / `BEARER_HASH_KEY`、`percent_encode_unreserved`、`handoff_hash_fragment`。`history.replaceState`、hash 解析解码仍留 WASM（`urlencoding`）。

### 4.9 端点路径常量（已落地）

共享：`crabmate_client_api::paths`——只收 **≥2 端实际共用**的端点（`/health`、`/status?view=shell`、`/upload`、`/chat/stream`、`/chat/approval`、`/chat/branch`、`/workspace*`、`/user-data/{prefs,llm-overrides,workspaces/current/sessions}`、`/config/session/conversation-store`）；动态段用构造器（如 `chat_stream_cancel(job_id)`）。消费方：frontend `api/*`、tui `serve/`（`client.rs` / `sessions.rs` / `user_data.rs` / `workspace.rs` / `chat_stream.rs`）、connect `probe.rs`、tui CLI。单端端点（workspace `file*`、mcp-servers 等）与 `/uploads/` 静态资产不收，仍留各端字面量。

### 4.10 通用 HTTP 错误文案（已落地）

共享：`messages::http_error_text`（body `error` → `message`，trim 后非空才采用）+ `messages::http_error_message`（→ `HTTP {status}` 兜底）。消费方：frontend `http.rs`（`http_error_detail_from_body`）、`http_workspace_clone.rs`、`http_workspace_projects.rs`、`session_store.rs`（原 message 优先统一为 error 优先）。

留端（display 层差异）：code + `request_id` 拼装与 240 字符截断（frontend `http.rs`）、clone 的 `{code}: … (HTTP {status})` 包装、i18n 前缀与 401/403 特判文案（connect `probe.rs`、frontend `user_data.rs`）、tui `serve/error.rs` 的类型化 `thiserror` Display。`http_error_status_code` 的括号反解已删除（#746：错误改携带结构化 status，见 §4.26）。

### 4.11 SSE / AG-UI 纯解析（S6，S6a / S6b / S6c / S6d / S6e 已落地）

**现状重复面**（2026-09 实测）：

| 端 | 路径 | 行数 | 性质 |
|----|------|------|------|
| frontend | ~~`frontend/src/sse_dispatch/types.rs`~~ → `crabmate-client-api::sse_dispatch`（S6b 已下沉） | 351 | 纯 DTO + `Option<&mut dyn FnMut(..)>` 钩子组；**零** `i18n` / `Locale` / `wasm-bindgen` |
| frontend | ~~`frontend/src/api/chat_stream/parser_v2.rs`~~ → `crabmate-client-api::ag_ui_parser`（S6c 已下沉；本地仅余 16 行 `SseParser` 薄壳） | 830（非测试约 490） | 纯 AG-UI JSON → 控制面分发；仅依赖 `serde_json` + `crabmate::cm_sse_protocol` + 上述 DTO |
| tui | ~~`crates/crabmate-tui/src/serve/chat_classify.rs`~~ → 仅余「`SseControlSink` 收集器 → `LineAction`」适配器（S6d 已下沉） | 365（非测试约 215） | 自建子集已删；分类走 `parse_ag_ui_line`，本地只做槽位 → 终端动作映射 |
| frontend | `hydrate/conversation.rs` → `TiktokenPromptTokensSnapshot` | 21 | 纯 serde DTO（被 Sink 签名引用，须随迁） |
| frontend | `hydrate/prompt_tokens_apply.rs` → `parse_tiktoken_prompt_tokens_value` / `tiktoken_from_ag_ui_object` | 23 | 纯函数（同文件 `apply_conversation_prompt_tokens_from_sse` 绑 leptos 信号，**留端**） |

TUI 侧判据：`serve/chat_stream.rs:5-8` 已 `use crabmate::cm_sse_protocol::…; use crabmate_client_api::{ChatStreamCoreFields, build_chat_stream_core_body, paths};` —— 依赖通道已通，收敛分类器**无需新增跨包依赖**。

**下沉目标**：`crabmate-client-api` 新增 `sse_dispatch`（DTO + 钩子组）、`ag_ui_parser`（`parse_ag_ui_line` / `SseDispatch` 三态）、`prompt_tokens`（tiktoken DTO + 解析）。

**必须留端**：

| 留端项 | 原因 |
|--------|------|
| 钩子**实现**（写 leptos `RwSignal` / TUI 终端态） | `types.rs` 只定义签名；实现属产品 UI |
| `ChatStreamCallbacks`（`Rc<dyn Fn>` 组合）+ `send_chat_stream` | 与 wasm `fetch` 同处 `chat_stream/mod.rs` |
| WASM `fetch` / `ReadableStream` 帧读取 | 浏览器运行时（`body_reader.rs`） |
| `Locale` 参数与错误文案 | i18n 不回退；`handle_sse_block` 3 处调用留端 |
| 工具**跨帧累积** | 两端 `TOOL_CALL_ARGS` / `TOOL_CALL_END` 均为显式空实现；实际累积在 `app/chat/composer/stream/callbacks/builders/tool_callbacks.rs`，写 `RwSignal<HashMap<…>>` |

**风险控制**：`sse_dispatch::` 实测 **27 个** frontend 消费文件（约 47 处引用）、`TiktokenPromptTokensSnapshot` **10 个**（不含定义处）。为免大范围改 import，`frontend/src/sse_dispatch/mod.rs` 保留为 `pub use crabmate_client_api::sse_dispatch::*;` 转发壳，消费方路径 `crate::sse_dispatch::X` 不变（含 `CommandApprovalData`）。S6c 后 frontend 仅 `parser_v2.rs` 一处经 `V2Parser` 调用共享解析，调用面已收窄到 1 个实现点。

**TUI 收敛方式**（S6d 已落地）：`chat_classify.rs` 的自建 `classify_line` 改为「`SseControlSink` 收集器 → `LineAction`」适配器：7 个钩子闭包只往 `RefCell<Collected>` 写槽位（永不失败，故无需 `?` 传播），随后 `resolve()` 把槽位映射回 `LineAction` / `TermError::RunError`；未消费的子类仍回落 `Skip`（保持现状语义）。为此共享层补两处钩子：`SseControlSink::on_reasoning_delta`（思维链与正文分流：终端把思维链分流到 stderr，Web 写入尾泡 `reasoning_text`；`None` 回落 `on_delta` 仅为兜底）与 `SseWorkspaceToolHooks::on_command_approval_invalid`（畸形审批载荷提示行，避免终端回合静默挂起；Web 端不注册 →
保持静默）。`LineAction` 与 `classify_line` 签名未变，`serve/chat_stream.rs` 零改动。

### 4.12 chat body 可选块取值规则（S7a 已落地）

| 端 | 路径 |
|----|------|
| tui (serve) | `serve/chat_stream.rs` → `chat_stream_body` / `client_llm_json`（原私有 `insert_trimmed` 已删） |
| tui (mode) | `tui_mode/settings.rs` → `turn_context_tokens` / `turn_tool_cache_secs` / `turn_temperature`（薄包装）；`tui_mode/mod.rs` 装配点 |
| frontend | `api/client_llm_storage.rs` → `client_llm_json_for_chat_body` / `executor_llm_json_for_chat_body` / `chat_temperature_override_from_storage` / `readonly_tool_ttl_cache_secs_for_chat_body` |

共享五条纯规则（`crabmate_client_api::chat_body`）：

| 函数 | 规则 |
|------|------|
| `insert_trimmed_str` | `trim` 后非空才写入，且**写入 trim 后的值**（空值不写键，而非写 `null`） |
| `llm_context_tokens_for_chat_body` | `trim` 后为非空数字且 `> 0` 才发送 |
| `temperature_for_chat_body` | 有限且落在 `0.0..=2.0` 才发送 |
| `readonly_tool_ttl_cache_secs_for_chat_body` | `follow_server` 时省略键；否则发 `0` |
| `llm_thinking_mode_for_chat_body` | 只发字面 `on` / `off`；`server` / 空 / 未知一律**省略键**（= 跟随服务端）。契约三态，见 §4.22 S7b 与 §6 S7b（#737 ⑤） |

语义收敛点：frontend 原实现判空用 `trim`、**写入原值**，TUI 写入 `trim` 后的值；统一为 **trim-on-write**（与同模块 `apply_optional_id` 先例一致）。frontend mem 在持久化边界已 trim，实际出站行为不变；唯一差异是钥匙串回落 key 也会被 trim（严格性提升，与 TUI 一致）。

**留端**（取值来源是本端语义，不在本次范围）：

| 留端项 | 原因 |
|--------|------|
| `llm_thinking_mode` 的**「跟随服务端」选项** | 取值规则已共享（上表，#737 ⑤）；但 Desktop 的 UI 是两态、不提供第三态（其 `server` 旧值在 hydration 归一到 `off`）—— 那是 **UI 能力差异**，不是口径 |
| `executor_llm` 整块是否发送 | 官方 Client 强制主轮/执行轮同身份，属产品语义 |
| `stream_resume` / 图像 | 本端存储与终端能力 |
| 校验类（`is_valid_temperature`、`validate_temperature_override`、`validate_llm_context_tokens_override`） | 是**保存期校验**（空视为合法 + 出文案），非出站取值规则，混用易漂移 |

### 4.13 工作区相对路径片段运算（S9 已落地）

| 端 | 路径 |
|----|------|
| frontend | `frontend/src/app/workspace/tree.rs` → `workspace_child_rel` / `workspace_parent_rel`（现为 `pub use` 转发） |
| tui | `crates/crabmate-tui/src/tui_mode/workspace_tree.rs` → `ws_child_rel` / `ws_parent_rel`（现为 `pub use` 转发） |

共享：`crabmate_client_api::workspace_rel::{child_rel, parent_rel}`——两端原本**逐字等价**的两条纯函数
（父+子名拼装、父目录推导；POSIX 风格与 serve 的 `path` 查询一致）。下沉后两端调用点零改动，
删除的是第二份「看起来一样、迟早不一样」的实现。

**留端**（各端 UI 结构，不是同一份规则）：

| 留端项 | 原因 |
|--------|------|
| `workspace_expand_ancestor_dirs` / `workspace_prune_subtree_state` | 仅 Web：`HashSet` 展开集 + 目录缓存维护 |
| TUI `build_ws_rows` / `ws_root_replace_keep` / `ws_row_index_near` | 仅 TUI：缓存扁平化成可见行、光标位移 |
| `crates/crabmate-tui/src/workspace_path.rs`（`~` 展开、`~user` 拒绝） | 仅 TUI：终端进程的 `HOME` 语义（见 `remote_cli_tui.md`） |

### 4.14 LLM 网关预设表（S10 已落地）

| 端 | 路径 |
|----|------|
| frontend | `frontend/src/client_llm_presets.rs` → `api_base_select_value_for_draft`（现为 `pub use` 转发） |
| tui | `crates/crabmate-tui/src/tui_mode/settings_panel_schema.rs` → `API_BASE_PRESETS` / `GATEWAY_SERVER_ID` / `GATEWAY_CUSTOM_ID` / `gateway_pick_of`（现为 `pub use` 转发）；`settings_panel_draw.rs::api_base_display` 改调共享 `display_id_for_url` |

共享：`crabmate_client_api::client_llm_presets`——`PRESETS`（7 条 `id`+`url`）+ 三个投影：
`select_id_for_url`（Web `<select>` 值语义）/ `index_for_url`（TUI `pick` 下标语义）/
`display_id_for_url`（显示名，不含占位项）。两条不变量由共享层单测钉住：`server` 必在首项、
`custom` 必在末项——`index_for_url` 用「空→首项、未知→末项」代理这两个 id。

**为什么上收**：两份表逐字相同，且 TUI 侧注释原文写着「与 `frontend/src/client_llm_presets.rs`
的 `CLIENT_LLM_API_BASE_PRESETS` **同源拷贝**；改 URL / 增删条目需两仓同步」——用注释管理漂移。
TUI 内部还有第三处内联匹配（`settings_panel_draw.rs::api_base_display`），一并收敛。

**顺带清理（Web 侧）**：本地 `ClientLlmApiBasePreset` 的 `suggested_model`（「选此项时填建议模型名」）
在 `frontend` 内**零消费点**——功能从未接线，下沉时一并删除，不保留空壳字段。

**留端**：TUI 的循环选择状态机与渲染仍在 `settings_panel*.rs`（只借 `index_for_url` 取下标）；
Web 的 `api_base_preset_select` 字符串链路（写入已保存模型预设的标签）不动。

---

### 4.15 上下文用量口径（S11 已落地）

| 端 | 路径 |
|----|------|
| frontend | `app/shell/status/context.rs`（轴线与文本，已改为消费共享实现并 re-export）、`chat_session_state.rs`（`ContextUsedWatermark` 改 re-export）、`app/context_usage_page.rs` |
| tui | `tui_mode/state/context.rs`（`set_prompt_tokens` / `context_text`，状态行 `ctx` 段）、`serve/chat_classify.rs`（从 `RUN_FINISHED` / `conversation_saved` 帧摘 `tiktokenPromptTokens` → `LineAction::PromptTokens`；并从 `timeline_log` 的 `kind=context_trim` 取 `after_tokens` → `LineAction::ContextTrim` 回落水位） |

共享实现（`crabmate_client_api::context_axis`）：

| 项 | 规则 |
|----|------|
| `ContextAxis` | 显示口径 `used / raw_cap`（分子分母都含每轮固定开销）；`fixed` 为用量条灰段；`baseline_estimate` = 无服务端实测、仅有 `GET /status` 基线（文本带 `~`） |
| `context_axis_split` | `F = used − (message_tokens + attachment_tokens)`；缺 `used_input_tokens` / `message_tokens` 返回 `None`（调用方退化为 `fixed = 0`）；content 超 `used` 时 `saturating_sub` 记 0，不 panic |
| `context_axis_apply_watermark` | 单调不减；`baseline_estimate` 不施水位；水位 `key` 与当前 cid 不一致时不施（切会话 / 重发流换 cid 的瞬间不得把旧峰值搬到新会话） |
| `ContextUsedWatermark` | `observe` 取滚动最大且 `key` 变化即重置；`reset` **允许回落**（压缩 / 裁剪后必须跟着降，否则状态栏停在旧峰值） |
| `format_compact_tokens` / `format_compact_cap_tokens` | 已用保留一位小数 `k`、上限用整 `k`；阈值 `≥ 10_000` |
| `CONTEXT_WARN_PCT` | 用量条告警阈值 `90.0`，原为 `status_context.rs` 与 `context_usage_page.rs` 两处字面量 |

**留端**（装配而非口径，不进共享层）：

| 留端项 | 原因 |
|--------|------|
| 分母「上下文窗口」的取值 | 需读本机设置与 `/status`（frontend `status_bar_effective_llm_context_tokens`），是各端偏好层 |
| 分子的 tiktoken 快照匹配 | frontend 要按 `conversation_id` 比对活动会话（`status_bar_context_snapshot_for_active_session`） |
| `status_context_meter_fill_class` | CSS 类名，属 presentation |

**TUI 侧消费点**（随 S11 一并落地）：用量实测有两个来源：`GET /conversation/messages` 水合响应（snake_case `tiktoken_prompt_tokens`，新会话即有初始占用，Web/TUI 同口径）与 `RUN_FINISHED` / `CUSTOM conversation_saved` 流事件（camelCase `tiktokenPromptTokens`，不是顶层 `stream_ended` 子对象），`serve/chat_classify.rs` 把它摘成 `LineAction::PromptTokens`（子串守卫，只有终止帧才多解一次 JSON），经 `StreamSink::on_prompt_tokens` → `UiEvent::PromptTokens` 进 `UiState::set_prompt_tokens`，再由 `context_text` 拼出状态行 `ctx` 段。水位按服务端 `conversation_id` 归属：cid
还没绑上时只存快照、不记水位（宁缺不猜，否则切会话后旧峰值会挂到新会话上）。web / tui 因此共用同一份 fill 口径与阈值。**回落同样下沉**：`context_trim_after_used_tokens`（解析 `timeline_log` 的**字符串化** `detail`，取 `after_tokens`）与 `context_trim_watermark_reset`（`bound_active` / `after` / `cid` 三条件）也在 `context_axis`；TUI 的 `UiState::reset_used` 与 Web 的 `timeline_dispatch` 调的是同一套规则 —— 压缩 /
裁剪后水位回落，不再只增不减。另：`/conv new` 与切换会话会 `UiState::clear_usage`；新会话无 cid 时回落 `GET /status?view=shell` 的 `tiktoken_new_session_baseline_by_agent_role`（按 role 的 system-only 粗估，与 Desktop `status_bar_new_session_baseline_prompt_tokens` 同一查表顺序）并以 `~` 标明估算，避免新会话继续显示上一个会话的数字（`context_text` 只看 `snapshot`、不看 cid）；首轮结束回填 cid 后若这一轮仍无实测，TUI 另发 `WorkerJob::RefreshUsage` 只取水合响应里的 `tiktoken_prompt_tokens`，回包按 `conversation_id` 门控（晚到 = 已切走则丢弃）——与 Desktop 流收尾 `bump_session_hydrate_nonce`
同口径，避免基线失效后掉回占位 `—`。

### 4.16 权限等级词表（S12 已落地；仅词表与路径）

| 端 | 路径 |
|----|------|
| frontend | 已接入：`frontend/src/app/shell/status/permission_chip.rs`（`normalize_level` / `perm_display_with`）、`frontend/src/app/settings/permission_block.rs`（设置页「工具」分区的权限块）、`frontend/src/api/http_permission.rs`（`GET /permission` 请求层） |
| tui | 已接入：`crates/crabmate-tui/src/tui_mode/worker_jobs.rs`（`fetch_permission_view` 拉 `PermissionView`、`job_write_permission` 写档位）、`crates/crabmate-tui/src/tui_mode/status.rs` 的 `PERM` 段（状态栏 `perm <线格式档位>`，未知画 `—`） |

不是这份词表的两处（别对错号）：`app_prefs.rs` 的 `permission_level_default` / `permission_level_max` 是**设置字段**；
`serve/chat_stream.rs` / `tui_mode/approve.rs` 的 `permission_level: None` 是 **chat body 字段**。

共享实现（`crabmate_client_api::permission` + `paths::permission`）：

| 项 | 规则 |
|----|------|
| `LEVELS` | 五档线格式，**自低到高**：`chat` / `read` / `workspace` / `approved` / `unrestricted`（与服务端 `PermissionLevel` 的 serde 线格式一致） |
| `DEFAULT_LEVEL` | `approved`——服务端「无会话意图 + 无配置覆盖」时落地的档位；客户端只用于占位文案，不参与判定 |
| `CLAMP_ORDER` | `ceiling` → `role` → `session_mode` 的**固定展示顺序**；服务端 `PermissionClamp` 只有这三个变体（文档里出现过的 `sandbox` 未实现，测试钉住不许照文档加回来） |
| `normalize_level` / `is_known_level` | `trim` + 大小写不敏感；不认识的值返回 `None`，由调用方决定「忽略」还是「未知值兜底」，**不猜默认档** |
| `paths::permission(agent_role, conversation_id)` | `GET /permission` 查询串：两个参数都按 RFC3986 分量编码，空白等同未指定（不发 `agent_role=` 这种空值）；都不给时返回裸路径，由服务端按配置默认等级 + 无会话意图处理 |

**留端（铁律）**：等级比较、`available` / `effective` 计算、min 链钳制、六轴投影**全部**在 serve（`cm_types/permission_level.rs`），客户端不复制任何一条——共享层只做字符串归一与顺序声明，避免 Web / TUI 各写一份同义词后再漂移。

**能力探测**：老 serve 没有 `/permission`（404），这是客户端判断「该 serve 是否支持权限等级」的唯一手段；**不要**用 `/status` 探测——它对新旧 serve 都会成功，无法区分能力。

**状态**：词表与路径构造已落地；**前端（Desktop / Android / Web）已接**——设置页「工具」分区里的只读块（组件 `frontend/src/app/settings/permission_block.rs`，请求层 `frontend/src/api/http_permission.rs`，从 `http.rs` 拆出以守住单文件 920 行棘轮）：显示当前等级 + 来源、服务端上限 + 来源、可选档位、收窄轴（固定顺序，未知轴丢弃），并带一个手动「刷新」（连点只让最后一次请求落地）；文案在 `frontend/src/i18n/settings_permission.rs`（`settings.rs` 已近 920 行，按域拆出）——`ceiling_source` 在契约里是**裸字符串**（`config` / `derived_loopback` /
`derived_non_loopback`），客户端负责本地化，未知来源原样透出而不并入「配置上限」；`/permission` 的 **404 显示「该 serve 不支持」而不是报错**（404 在读 body 之前判定——能力答案不该依赖只有 200 才需要的读取）。块底部另有一行说明「未按会话或角色收窄」，因为标签写的是「当前等级」而这里只是静态投影。TUI 已接：状态栏环境段最右端显示 `perm <线格式档位>`（`tui_mode/status.rs` 的 `PERM` 段 + `tui_mode/worker_jobs.rs` 的 `fetch_permission_view`，与 `/status` 同一个 worker
任务，避免拼出「旧 model + 新等级」），优先级最低——窄终端先丢它，`None`（老 serve / 未拉到）时整段消失而**不**回落配置默认档（`/status` 的 `permission_level_default` 回答的是「没意图时会落到哪」，不是「此刻是哪」）。详情（上限 / 可选档 / 收窄轴）仍只在 Desktop 设置页。两端都**不传** `agent_role` / `conversation_id`（设置页没有「即将发送的角色」概念，按角色 / 会话收窄的档位属于聊天现场），所以矩阵里四端都是 `reduced`（见 [`client_capability_matrix.md`](./client_capability_matrix.md)）。

### 4.17 会话状态写入口（`POST /conversation/state`；共享层已落地，界面待接）

服务端新增的**空闲态**写入口：不发消息也能改会话级运行态意图（`permission_level` / `session_mode` / `agent_role`），下一回合与 `GET /permission` 立刻读到新值。此前唯一的写入通道是 `/chat` 的字段，且落盘发生在**回合结束**，所以「点一下、不发消息」改不动任何东西。

| 项 | 规则 |
|----|------|
| `paths::CONVERSATION_STATE` | `"/conversation/state"`，无查询参数；与 `GET /permission` 同面（受保护，需 Bearer）。与 `PERMISSION` 是两个端点，拼错会得到 404 并被误判成「老 serve」 |
| 请求体 | **直接用契约的 `ConversationStatePatch`**（不镜像）：三字段皆可选但至少给一个；写入是**部分更新**（只 `UPDATE` 传了的列），所以切等级时不要顺带回传 `session_mode` / `agent_role`——那会把过期值写回去，或送一个未确认的角色吃 400 |
| 响应 | `ConversationStateView`：`active_*` 是落库**意图**（允许高于生效上限），`permission` 是写后重算的投影。一次请求即可刷新选择器，不必再打 `GET /permission`；解析不出 View 时记为失败，不造「半截成功」 |
| `messages::api_error_code` | 取 `{"error":{"code":…}}` 的嵌套 `code`；`http_error_text` 只认顶层字符串，拿人读文案反推分支就是把文案当契约 |
| `classify_conversation_state_response(status, body)` | 收敛成 `Ok` / `NotFound` / `Unsupported` / `Failed{status, code}` 四态；成功载荷装箱，避免失败路径为它付内存 |
| 复用 | `permission::normalize_level`（本地先拒未知档，服务端只会回 400）、`ordered_clamped_axes`（收窄轴顺序）；**不**新增任何等级比较或 min 链 |

**404 两义（分类函数存在的理由）**：老 serve 没有这条路由 → axum 默认 404（body 不是 `ApiError` 形状）→ `Unsupported`；新 serve 会话不存在 / 已过期 → 404 + `CONVERSATION_NOT_FOUND` → `NotFound`。按状态码硬分会把「会话过期」显示成「该 serve 太旧」，或反过来让用户去重新绑定一个其实存在的会话。这个 `Unsupported` 必须与 `GET /permission` 的裸 404 落进**同一个** capability 状态，否则会出现「只读块说不支持、选择器说会话不存在」。

**500 与 404 不能混**：库写失败回 `CONVERSATION_STORE_ERROR`（500，幂等可重试——同值重复 POST 只是重复 `UPDATE`），不能被当成「会话不存在」。服务端为此专门把这两条分开（`021d4606` / `630cd3b0`），客户端也要分开。

**没有「清空意图」**：`permission_level: null` 经 serde 变 `None` = 未提供 = 不写该列；三字段全空撞 `EMPTY_CONVERSATION_STATE_PATCH` 400。所以 UI **不提供**「恢复服务端默认」，只能选具体档位（或关掉选择器）。

**写序（单一意图源）**：回合结束的落盘只写「本回合请求里显式带的字段」，所以 `/chat` 必须永远带**用户当前选的意图**，而不是发送瞬间的快照——否则回合结束会把旧值写回，反向覆盖用户在建回合期间的空闲态切换（服务端刻意不拿旧快照回写）。

**状态**：共享层（路径常量 / `api_error_code` / 四态分类）已落地并有单测；**前端（Desktop / Android / Web）已接意图选择器**——设置页「工具」分区的权限块升级为「只读投影 + 档位选择器」（`frontend/src/app/settings/permission_block.rs`，请求层 `frontend/src/api/http_conversation_state.rs`）：选项只列服务端给的 `available`，点一下先写**同一个**意图信号（与 `/chat` 发送路径同源，经 `ChatShellLeptosContext` 提供），已绑定会话时再 `POST /conversation/state` 立刻落盘并用响应自带的写后投影刷新显示；没有已持久化会话时只写本地意图并提示「发送后生效」（服务端不做 upsert）。四态落地：`Ok`
刷新投影、`NotFound` 提示会话过期、`Unsupported` 并入 `GET /permission` 的同一个 capability 状态、`Failed{500}` 说「可重试」而不是「会话不存在」。`/chat` 现在总是带用户当前选的意图（`permission_level` 省略 = 沿用会话持久值）。TUI 只有状态栏 `perm` 读数（§4.16），另加 `/perm [<level>]` 斜杠命令（repl 与全屏 `tui` 共用同一个 `/perm` head；issue #444 PR-A 之后 Web 也有这条命令）：与 `/mode` `/role` 同一套客户端
override，随**下一条**消息进 `permission_level`，`off` 清除；**不在客户端校验档位名**——可选集由 `GET /permission` 的 `available` 决定，写死词表只会在服务端新增档位时误拒，未知值交给服务端拒绝更准确。**底栏 chip 已补上**（`frontend/src/app/shell/status/permission_chip.rs`）：显示 `意图 → 生效`（没表达意图就只显示生效档；两者都不知道则画占位 `—`（chip 恒在，与 TUI 的 `perm` 段同一条规则），不拿 `/status` 的 `permission_level_default` 顶替），点开复用 `.status-mode-menu-*` 的 Portal 菜单就地切档，写路径与设置页同规则。
**会话切换清空意图**也做了：`permission_intent_owner` 记住这份意图是为哪个本地会话选的，壳层 effect 只看「当前会话 id
是否仍是归属」，与请求时序无关——刻意不挂在水合回调里，因为同一会话的回前台 / 流收尾都会重新水合，在那里清会把用户刚选的档误清。**不需要**水合 `active_permission_level`：意图是 `Option`，`None` 的语义就是「沿用该会话已保存的值」，把服务端值写进意图等于「没选过也被记成选过」，此后切会话清理就无从判断。

### 4.18 会话模式词表（S13 已落地；仅词表与判定）

`ask` / `plan` / `act` 是 serve 契约里 `session_mode` 的合法取值，与 §4.16 的权限等级同属「契约词表」，但此前散在九处：Web 侧七处 `matches!(m.as_str(), "ask" | "plan" | "act")`（`user_prefs_sync` ×2、`session_mode_defaults`、`status_session_mode_seg`、`session_hydrate`、`composer/stream/mod`、`foreground_resume`），TUI 侧 `tui_mode/settings.rs` 的 `SESSION_MODES` 常量与 `main.rs` 里又一遍内联 `matches!`。

现在词表在 `crabmate_client_api::session_mode`：`SESSION_MODES`（顺序即 UI 顺序）+ `is_known_mode(&str)`。**判定与改造前逐字等价** —— 不 trim、不折叠大小写；Web 那七处保持各自的「先 `trim().to_ascii_lowercase()` 再判定」，TUI CLI 保持严格比较。下沉的目的是让词表有唯一出处，不是顺手放宽输入。

代价对照：服务端新增一档时，改造前要改九处，且漏改的两个方向都不显式失败 —— 漏在解析侧会把合法值当非法丢掉，漏在校验侧则让用户选得进去、发不出去。

### 4.19 单轮流式生命周期归约（S15 已落地；`turn_lifecycle`）

> **编号提醒**：issue #458 与 `frontend/src/app/chat/turn_lifecycle/mod.rs` 的注释把这一步称作「中间层设计的 S1」。那是另一套编号（中间层 S1–S4 + W0-x，见 [`tui_multi_server.md`](./tui_multi_server.md) §9），与本文档 §6 分期表里的 **S1**（`url` + `auth` + `secrets` 常量，早已 ✅）**不是一回事**。本步在本文档记作 **S15**。

| 端 | 路径 |
|----|------|
| frontend | `frontend/src/app/chat/turn_lifecycle/mod.rs` 退化成 13 行 `pub(crate) use`；原 `reducer.rs`（279 行）与 `tests.rs`（226 行）删除 |
| tui | **已接入（#898）**：`UiState::turn`（`TurnLifecycleState`）+ `attach_generation`，见 `tui_mode/turn_state.rs`；`running()` 直接问 `turn_lifecycle_coarse_busy`（旧的 `st.running: bool` 删除） |

共享实现（`crabmate_client_api::turn_lifecycle`）：

| 项 | 规则 |
|----|------|
| `TurnPhase` | `Idle` / `Attaching` / `Streaming`（带 `StreamSubPhase`）/ `Draining` / `Terminal`（带 `TurnOutcome`）；除 `Idle` 外都记 `attach_generation` —— 迟到的旧 attach 事件靠代际比对丢弃，不靠时间戳 |
| `TurnLifecycleEvent` | 壳侧喂入的六种语义事件：`AttachPrepared` / `HttpStreamOpened` / `SseControl` / `ShellReleased` / `UserAbortRequested` / `TimelineModelFinal`；`StreamControlEvent` 因被 `SseControl` 直接持有而一并迁入（前端 `composer::stream::stream_control_reducer` 保留同路径 re-export） |
| `apply_turn_lifecycle` | 纯归约：给定状态 + 事件 → 新状态。无 IO、无 `js_sys`；信号读写与 dispatch 时机全留壳侧 |
| `turn_lifecycle_coarse_busy` | `Attaching` / `Streaming` / `Draining` 三态；**不含** loading 占位与 abort 槽 |
| `turn_lifecycle_model_ui_busy` | 状态栏「模型生成中」：`Attaching` / `Draining` / `Streaming` 的 `ModelOutput` 子阶段，且 `model_timeline_final` 之后一律 `false`（工具可能仍忙，但「模型在生成」已经不成立） |
| `turn_lifecycle_tool_ui_busy` | 状态栏「工具执行中」与时间线门闩：仅 `Streaming` 的 `ToolUiBusy` 子阶段 |
| `turn_lifecycle_stream_turn_busy(state, abort_present)` | `coarse_busy ∨ abort_present`：合成器可用性与「停止」按钮门闩 |

**第二步：busy 判定从两份闭包收成一份实现。** 构造点只有 `chat_session_state::make_stream_turn_busy_memo`；`make_chat_stream_busy_memos` 与 `ChatShellLeptosContext::perm_turn_in_flight`（`app/shell/runtime_context.rs`）都改调它。此前两处各写一个同形 `Memo::new`，一致性只靠注释「改一边必须同时改另一边」维持。

**一个谓词、四个界面**：`perm_turn_in_flight` 被设置页权限块、底栏 `perm` chip、`/perm` 命令的参数层共同读取。所以 `turn_lifecycle_stream_turn_busy` 同时是「停止」门闩与「回合进行中不许换档」的守卫 —— 改它等于同时改两个产品行为，不变量是「停止可点」与「换档被拒」永远同真同假。

**留端（见 §5）**：Leptos 信号、`abort_cell` 的锁、SSE 钩子与 `dispatch` 时机都在壳侧；共享层只回答「给定状态与事件，现在忙不忙、下一个状态是什么」。

**代价对照**：改造前 Web 有状态机、TUI 只有布尔旗标，跨端一致性靠人读代码；改造后至少「同一端内多个消费点」由编译器保证同源（改一处就全部改到）。跨端一致性仍取决于 TUI 是否真接入 —— 这也是本步把自己限制在「只搬不改」的原因，语义调整留给中间层 S2。

**回归**：8 个测试随迁（client-api 289 → 297），前端 `wasm32` clippy 干净；`app/mod.rs` 的模块别名未动，`crate::app::turn_lifecycle::…` 与 `crate::app::chat::turn_lifecycle::…` 两条既有路径都继续成立，8 处消费点零改动。

**TUI 接入（#898，`tui_mode/turn_state.rs`）**：

| 项 | 形状 |
|----|------|
| 状态 | `UiState::turn`（`TurnLifecycleState`）；`running()` = `turn_lifecycle_coarse_busy(turn)`，原 `st.running: bool` 删掉（读点 41 处 / 21 个文件改调方法；写点改 `begin_turn()` / `release_turn()`，多数在测试夹具） |
| 开回合 / 收尾 | `begin_turn()`（代际 +1 + `AttachPrepared`，`dispatch_turn` 唯一调用） / `release_turn()`（`ShellReleased`：`TurnDone`、停泊槽被让位、worker 已退出） |
| 流内事件 | 只喂三种：正文 / 思维链增量 → `ModelTextDelta`，`ToolStart` → `ToolCallDeclared`，`ToolEnd` → `ToolResult` |
| 代际 | `attach_generation` 随 `TurnRequest` 给 worker、再贴回 `UiEvent::Turn`；`on_turn_event` / `apply_to_parked` 按它丢弃上一轮的迟到事件 |

**只搬不改的两条边界**：① **不**喂 `StreamDone` / `StreamError` / `StreamUserAbort` /
`UserAbortRequested` —— TUI 的终局只有 `TurnDone` 一处，多喂一个会把 `running()` 提前拉低
（`cancel_sent` 仍是独立的一格：「已请求取消但还没收尾」共享层没有对应格）；② 四个谓词里
TUI 目前只消费 `coarse_busy`（TUI 的状态行不分「模型在生成」/「工具在跑」两个 chip），
`model_ui_busy` / `tool_ui_busy` 已在状态里算着，接入点见 `turn_state` 用例。

**唯一的语义变化 = 代际丢弃**（本 issue 的目的）：上一轮的迟到事件不再落进新一轮的 transcript，
也不再收掉新一轮的「在跑」（旧实现里那条 `TurnDone` 会把 `running` / `cancel_sent` 一起清掉）。
当时代价是「被顶掉那一轮不记账」（`record_turn_outcome` 的 resume 点 / `fold_after_turn` / 排队消息 /
澄清问卷都不再跑），**#907 已把它补上**：

| 项 | 结论（#907，`tui_mode/turn_done.rs`） |
|----|------|
| 两半拆开 | `on_turn_done` = `release_turn_state`（状态：`running()` / `cancel_sent` / `cancel` 槽 / `turn_started` / 面板锁 / `quit_pending` 退出闸）+ `settle_turn`（记账）+ `wrap_up_after_turn`（折叠 → 排队 → 问卷） |
| 底稿 | `dispatch_turn` 覆盖 `sent_turn` / `cancel_sent` / 用量诊断**之前**收下 `SupersededTurn`（代际 + 断点原文 + 取消标志 + 诊断状态）存进 `UiState`（随会话走，停泊槽也带） |
| 认领 | 迟到的 `TurnDone` 按代际认领底稿（当前视图那条路与停泊槽那条路各一处）；**认不上就仍然丢弃** —— 没有可记的事实，硬写只会把别人的账记到这一轮头上 |
| 只记账 | 会话 id 与标题回填 / 用量水合 / 断点（用那一轮的原文）/ 用量诊断（用那一轮的序号）/ 会话刷新意图；出错行写明「（上一轮，已被顶掉）」 |
| 不碰状态 | `running()` 不落、`cancel_sent` 不清、取消槽不撤、面板不解锁、退出闸不落地 |
| 收口三件 | 折叠 / 排队消息 / 澄清问卷**只在当前没在跑时**做 —— 在跑时折叠会把这一轮的过程行按上一轮的结局贴标签、排队消息会抢跑；那些行在同一个 transcript 里，等这一轮自己的 `TurnDone` 收口时不丢 |

**仍按既有行为丢弃的一种**（不是代际问题，早于 #898 就如此）：会话被让位（`abandon_parked_turns`
已经 `release_turn()`）后**回到该会话、视图已空闲**，此时那一轮的 `TurnDone` 代际相符但
`running()` 为假 → 落不到直派那条路。它没有底稿（没人 dispatch 过新一轮），要补得让「让位」也留
底稿，属后续议题。

### 4.20 块级 Markdown 切分（#600 已落地；结论：**不共享**）

原设想是把 Web 侧 `app/chat/transcript/line_markdown.rs` 的「块切分 / 补丁计划 / 增量缓存 key」
下沉共享层供 TUI 复用。复核后**只做解耦、不做下沉**（PR #629）：

| 项 | 结论 |
|----|------|
| 块切分规则 | 从 HTML 生成中摘出，落 `frontend/src/markdown/blocks.rs`：`BlockSplitter` → `SealedBlock`（`Blank` / `Markdown(src)` / `Fence{ch,run,lang,body}`）；HTML 仍由 `line_markdown.rs::render_sealed` 生成 |
| `plan_tui_body_patch` | **不搬**：语义是「闭合块 HTML 前缀相等 → append，否则 ReplaceAll」，纯 DOM patch 概念 |
| `TuiBodyParseCache` | **不搬**：Web 流式专有（前缀校验 + 行边界推进），TUI 逐帧全量重绘，没有增量需求 |
| 下沉 `crabmate-client-api` | **不做**：无第二个消费者（本表与 §5 同一条判决） |

三条理由：

1. **补丁计划没有第二个消费者**。TUI 是逐帧全量重绘（`assistant_styled` → `Vec<(Style, char)>` →
   ratatui buffer），既不 patch 也没有「冻结块」。
2. **两端围栏语义是故意不同，不是重复实现**：

   | 端 | 规则 | 出处 |
   |----|------|------|
   | Web | 严格 CommonMark：同字符 + `run >= 起始` + info 空才闭合 | `markdown/blocks.rs::parse_fence_line` |
   | TUI | 任何围栏开关行都翻转，不比较字符与长度 | `tui_mode/md.rs::is_fence_switch`（`md_fence.rs` 头注释写死「与渲染层同规则」） |

   强行统一会让「屏幕上是一块、复制出去是另一块」复发——正是本仓在主里已修过的那类缺陷。
3. **无共享消费者的下沉会变成「没人读的真相源」**——§4.6 删掉 `slash` 常量表时立的判决。

**代价对照**：改造前「切分规则」只能通过 HTML 片段断言（30 条用例全是字符串包含），规则还与
`closed_md_html(..)` 交织在同一函数里；改造后块序列可独立断言（`blocks.rs` 12 条用例，host target 跑），
而 `TuiBodyChunks.closed: Vec<Arc<String>>` 形状未变，`tui_body_dom` / `tui_stream_dom_sync` 零改动。

**已知接受的差异**：`flush_pending` 改用 `mem::take`（原 `clear` 保留容量）、标题/分隔线分支多一次
`to_string()`；流式每帧只吸收 0–2 行，量级可忽略。

**如果将来真要合并两套 renderer**，那是产品决定（视觉差异归一），应另开 issue，不要挂在 #600 下。

### 4.21 消息卡片内容口径（`message_card`，#727 P0+P1 已落地）

Desktop（`frontend`）与 TUI（`crates/crabmate-tui`）渲染同一种「消息卡片」（用户 / 助手气泡、思维链块、
工具行、过程段摘要），但**卡片内容的口径**一直是两份实现各写一遍：两边注释都写着「口径对齐 TUI」，
靠人肉保持。P0 先把现状与口径定死，P1 把纯逻辑下沉到 `crabmate-client-api::message_card`。

**分层判决**：**结构共享、措辞留端、渲染留端**（同 `keymap` 的取舍）。

| 层 | 归谁 | 例子 |
|----|------|------|
| 结构与判定（事实） | `crabmate-client-api::message_card` | `ToolOutcome`、`ProcessRunTail`、`ProcessRunShape`、`ProcessRunSummary`、`SegmentFacts`、`process_run_tail` |
| 措辞（自然语言词） | 各端 | Web `i18n::chat_process_summary(..)`（有 `Locale`）；TUI `run_tail` 的中文常量（固定中文） |
| 符号（字形） | 各端 | Web ⏳ / ✅ / ⚠️；TUI 进度位 `⠿` + ✓ / ✗ / `?` |
| 渲染（DOM / ratatui） | 各端 | `<details>` vs 折叠行、CSS、`aria-*` |

**统一前 vs 统一后**（P1 已改的两处）：

| 维度 | 统一前 Desktop | 统一前 TUI | 统一后 |
|------|----------------|------------|--------|
| 工具结局 | `ToolRowOutcome` 5 态（Running / Done / Failed / StoppedUser / InterruptedStale） | `ToolState` 3 态（Running / `Finished(Option<bool>)`） | `ToolOutcome` 6 态（含两端并集：`Stopped` / `Interrupted` / `Unknown`） |
| 过程段收尾 | `RunTail` 3 档（Done / Failed / Stopped） | `run_tail` 5 档（完成 / 有失败 / 已中断 / 已取消 / 出错） | `ProcessRunTail` 5 档 + `process_run_tail(&SegmentFacts)` 一份判定 |
| 过程段读数形状 | `i18n::chat_process_head` 的 `(tools == 0, tools == steps)` | `run_summary` 的同款 match | `ProcessRunShape::of(steps, tools)`（ThinkOnly / ToolOnly / Mixed） |

**口径（本次拍板）**：

1. 「纯思考段 + 整轮被用户取消」= **已取消**（`Cancelled`）。Desktop 旧实现说「已中断」，现在与 TUI 同一说法。
2. 「段内工具被停表 / 陈旧中断」= **已中断**（`Stopped`）；「段内有工具判失败」= **有失败**（`Failed`）；
   「段内无工具且整轮失败」= **出错**（`Errored`）。
3. `Unknown`（已结束但服务端没给成败）**不并入失败视觉档**：TUI 用 `?` 单独一档，共享的 `is_failure_like()`
   刻意不含它（并进去等于替服务端猜一个成败）。Web 侧给它单独的 `❔` 与 `i18n::status_tool_unknown`。

**P2 已落地（#729）**：`crabmate-tool-card::card::note_dedup` 收「名字 ↔ note」判重 / 压平（原 TUI 自写规则），
TUI 工具行改吃共享层并**显示人类可读工具名**（`tool_human_name`，与 Desktop 同源；未映射回落 id），
「名字已由 note 表达就省略名字」那张 TUI 独有表随之删除（两端在同一状态下说同样的话）。

**D4 也已落地（#731）**：一行文案的**来源**合一 —— TUI 的实时与回放都走
`crabmate_tool_card::tool_card_compact_text`（Desktop 同一份生成器，`ZhHans`），再用
`tool_signal_beside_tool` 取旁侧信号；serve 没给 `summary` / 生成不出内容时仍回退到 summary 与输出首行。
顺带修掉 Desktop 侧标题后的残余分隔符（信号里的 `: exit 0` → `exit 0`，即 `exec — : exit 0` 不再出现）。
TUI 工具行的标签与说明之间用 `: `（`✓ 读取文件: a.rs`），与 Desktop 的「标签槽 + 旁侧信号」同义。

**P3 也已落地（#733）**：详情合一。共享层新增 `tool_detail_presentable` / `tool_detail_text`
（`tool_card_text` → 剥机器状态行 → 与行文案去重，**三步顺序固定在函数体内**；`strip_machine_status_lines`
自 `frontend/src/message_loading.rs` 下沉到 `crabmate-tool-card::card::machine_status`）。Desktop 的
`tool_detail_body` 从此调唯一出口；TUI 的实时（`chat_classify` → `tool_row::row_detail`）与**历史回放**
（`history.rs` → `tool_details` 侧表）同走它，TUI 的 `/detail` 浮层再按共享 `split_detail_segments`
给 ```` ```diff ```` 段着色（`DiffLineKind` → `Palette` 槽）。两端「一行 + 详情」都收进
`crabmate-tool-card`：**新增一条展示规则只改生成器一处**。详情与行文案相同（或剥完成空）的退化
情形不产生详情（`row_detail` 判空；Desktop 那侧是 `detail_trim != summary.trim()`）。

**仍未做**：无（P3 已落地，见上）。

### 4.22 共享层落地后的一致性欠账（#737 ④ 盘点，2026-12 实测）

共享实现落进 `crabmate-client-api` 不等于两端都接上：还剩「一端接、一端没接」与「两端都接但取值口径不同」两类残留。
下表把 §4.2 / §6 里散着的那几条并排列出，只记实测状态，不含新决定（`S7b` 一行随后由 #737 ⑤ 定稿）。

| 项 | 共享实现 | 已接的端 | 缺口 / 分叉 | 结论 |
|----|----------|----------|-------------|------|
| §4.2 GitHub token 头名 | `auth::HEADER_GITHUB_TOKEN` + `github_token_header_value`（`lib.rs` re-export） | frontend：`api/browser.rs` 的 `auth_headers` 拼头，token 走壳钥匙串槽 `github` | TUI 整仓零引用；`crabmate-connect` 的 `probe.rs` 只带 Bearer | 常量已单源；TUI 接线属功能新增，未排期 |
| S6e SSE 帧切分 | `sse_frame`：`next_sse_block` / `next_sse_block_raw` / `flush_sse_tail` / `process_sse_buffer_step` / `SseFrameKind` / `SseBufferProgress` / `SseBlock` | frontend：`api/chat_stream/sse_frame.rs` 转发全部；TUI：`serve/chat_stream.rs` 用 `next_sse_block` / `flush_sse_tail` / `SseBlock` | 无欠账；只有 `SseFrameKind` / `SseBufferProgress` 没有 TUI 消费者（TUI 只切块，不按帧类型分派） | 已落地；§6 那行原写「可选，缓做」，已按现状改 ✅ |
| S7b `llm_thinking_mode` | `chat_body::llm_thinking_mode_for_chat_body`（#737 ⑤） | frontend：`api/client_llm_storage.rs` 的 `client_llm_json_for_chat_body` 改吃共享规则（mem 已归一为 `on` / `off`，故恒有值） | TUI：`serve/chat_stream.rs` 的 `client_llm_json` 改吃同一规则（`server` / 空 / 未知 → 省略键） | **已定权威口径**：契约三态（`on` / `off` 显式、`server` 与省略 = 跟随服务端）；剩余「Desktop 不提供第三态」是 UI 能力差异 |
| S7c 错误里的结构化 status | `api/http_error.rs` 的 `ApiHttpError`（#746）：`status` 留在错误值里，`route_unavailable()` / `create_directory_unsupported()` 读字段 | frontend：`api/http.rs` 的 dir/file 回退链（读 `status` 字段）；`http_scoped` 四个入口吐 `ApiHttpError` | 无（`http_error_status_code` 已删） | **已落地，但不共享**：4 个消费点全在 `http.rs`，TUI 零对应代码 —— 下沉 `client-api` 只是挪位置（§4.26） |

注：§4.16 的表格原先把两端都记成「没接」，与同节状态段及代码（`permission_chip.rs` 的 `normalize_level` / `perm_display_with`、
`tui_mode/worker_jobs.rs` 的 `PermissionView`）矛盾；已按实测改写。

### 4.23 裸 URL 边界判定（`autolink`，#737 ① 已落地）

Desktop（`frontend/src/markdown/autolink.rs`）与 TUI（`crates/crabmate-tui/src/tui_mode/md/links.rs`）各写一份
「在正文里找 http(s) 地址 + 剥尾随标点」。**同一段回答里的同一个链接**，两端判出的区间不同、且都不报错 ——
一端点得开、一端点不开。P0 先把差异并排对出来，P1 把扫描下沉到 `crabmate-client-api::autolink`。

**分层判决**：**边界判定共享、事件层与渲染留端**。共享层只给字节区间（`next_http_url` / `http_url_end_at` /
`scheme_len_at`）；Desktop 留 pulldown 事件改写（`rewrite_events` → `Tag::Link { link_type: Autolink }`）与
流式行内渲染，TUI 留 `PartChars` / `LinkSeg` / `wrap_styled_rows` / `remap_links`（终端专属）。

**统一前 vs 统一后**：

| 维度 | 统一前 Desktop | 统一前 TUI | 统一后（本次口径） |
|------|----------------|------------|--------------------|
| 链前边界 | 前一字符须非 ASCII 字母数字且非 `_` | 无此门 | 取 Desktop：`xhttps://x` 不算地址 |
| host 首字符 | 须字母数字 / `[` / 非 ASCII 停用符 | 无检查 | 取 Desktop：`https://(a)` 之类按普通文本 |
| 地址体 | **白名单**（ASCII punct 表里没有 `{` `}`） | **黑名单**（停用符表，放行 `{` `}`） | 取 TUI：`…/{id}` 是完整地址 |
| 括号 | 只按**计数**剥尾部 | 扫描时**深度配平** | 取 TUI：`…/a)b` 截到 `a` |
| `]` / `}` 尾部 | 不配平才剥 | 无条件剥 | 取 Desktop：`…/a[1]` 保留完整 |
| 全角停用符 | 11 个（`…` `—` `（` 会吃进地址） | 23 个（并集） | 取 TUI 全集 |
| `'` | 收进地址体 | 停用符 | 取 TUI：`foo('https://x')` 的地址不带引号 |

**口径（本次拍板）**：逐行取更严的一侧，**两端都不再保留例外** —— 所以**两端的行为都有变化**：

- TUI：`…/a[1]`、`…/{id}` 不再被剁（尾部 `]` / `}` 改按配平剥）；`xhttps://…` 不再算地址（补链前门）；
  补 host 首字符门（`https://(a)` 之类按普通文本）；`'` 原本就是停用符，无变化。
- Desktop：`'` 不再进地址（原白名单里有）；`{` `}` 现在留在地址里；全角停用符 11 → 23 个
  （新增 `（` `【` `「` `『` `《` `》` `〈` `〉` `…` `—` `～` `·` 共 12 个现在截断地址）；地址**中间**配不平的 `)` 现在截断（原先只剥尾部）。

**文件**：`crates/crabmate-client-api/src/autolink.rs`（+20 条用例）。消费者：`frontend/src/markdown/autolink.rs`
（`pub(super) use` 转发）、`frontend/src/markdown/stream_inline.rs`（href 的 scheme 校验改吃 `scheme_len_at`）、
`crates/crabmate-tui/src/tui_mode/md/links.rs`（`find_url` 只剩转调）。

**验收（按字面能跑）**：

```bash
grep -rn "fn url_end\|fn scan_url_end\|fn is_url_stop\|fn trim_trailing_punct\|fn scheme_len_at\|fn next_http_url" frontend/src crates
```

只剩 `crates/crabmate-client-api/src/autolink.rs` 一处。

### 4.24 过程段折叠的段划分（#737 ② P0 对照表；P1 只抽阈值与形状）

折叠这条线已经共享了**收尾词**（§4.21 的 `process_run_tail`），剩下的是**段边界 / 阈值 / 例外**仍两份：
Desktop `frontend/src/domain/transcript_fold.rs`（821 行；每帧从全量 turns 重算计划）与
TUI `crates/crabmate-tui/src/tui_mode/state/fold/mod.rs`（555 行；就地打 `hidden` / `sticky` 标记）。
本节只记实测对照与判决，不含新决定。

| 维度 | Desktop（`transcript_fold.rs`） | TUI（`state/fold/`） | 判决 |
|------|--------------------------------|----------------------|------|
| 段切分谓词 | `is_process_row(&StoredMessage)`：`is_tool` 优先 → true；`role ∈ {user, system}` → false；否则 id 前缀 `turn-think-` / `turn-commentary-` 或 `state == CommentaryBeforeTools` | `is_process(&LogLine)`：`Thinking` / `Tool` / **中途答案**（`LogLine::is_commentary`：工具行一出现就把本轮在它之前的 `Assistant` 行标上） | **不抽**（输入端是两种数据模型）；2026-12-18 把 TUI 的中途答案也认成过程行（下注） |
| 阈值 | `MIN_RUN = 2` | `MIN_RUN = 2` | **已抽**：`message_card::MIN_PROCESS_RUN`（P1） |
| 段键 | `{first_id}#{occurrence}`（`fold_run_key`），`occurrence` 按**全部**过程段计数（模型会跨回合复用 `tool_call_id`） | 无段键：段是行下标区间，展开态靠成员行的 `sticky` 位 | **不抽**（TUI 没有 DOM，不需要稳定键） |
| 折不折的例外 | 段长 < 2，或**段内还有 Loading 行** → 整段不折 | 段长 < 2；已折过（`hidden`）、用户展开过（`sticky`）的行不算 | 见下「刻意差异」 |
| 幂等 | 每帧从全量重算 `plan_folds`（构造上幂等） | `is_open_process` 排除已折 / 已展开行 → `fold_process_runs` 可反复调 | 不抽 |
| 整轮结局从哪来 | `AbortedTurnAnchor` 锚点 → `aborted_turn_region` 圈出那一轮（#705）；找不到 → `Finished` | `fold_after_turn(cancelled, failed)` 当场拿到 | 不抽（数据来源不同） |
| 段内事实 | `tool_trace` → `any_failed` / `any_stopped`；`any_running` 恒 false（Loading 段已被排除）；`turn_failed` **不填**（Desktop 没有「整轮失败」这个事实） | `ToolOutcome` → `any_running` / `any_failed`；`turn_failed` 填 `fold_after_turn` 的 `failed`；`any_stopped` **不填**（`tool_state` 只有 Running / Done / Failed / Unknown） | 判定已共享（§4.21），事实各填各的 |
| 收尾词 | `process_run_tail(&SegmentFacts)` | 同一份 | 已共享（#727） |
| 读数形状 | `ProcessRunSummary::shape()`（= `ProcessRunShape::of`） | `ProcessRunShape::of(steps, tools)` | **已抽**（P1，见下） |
| 用户展开过的段 | `expanded: HashSet<段键>`；命中的段仍留在计划里但 `folded = false`；刷新后工具行 id 被改写 → 键变 → 展开态失效（#691 非目标） | `sticky_visible`（成员）+ `run_open`（摘要行）；`/fold` toggle；切会话 / 回放失效 | 语义一致、载体不同 → 不抽 |

> **2026-12-18 对齐（#741 后的补）**：TUI 的「哪一行算过程行」补上了**中途答案** ——
> `state/tools::mark_commentary_before_tools` 在工具行出现时把本轮在它之前的 `Assistant` 行标成
> `commentary`，`fold::is_process` 认它，与 Desktop `is_process_row` 的 commentary 支
> （`turn-commentary-*` / `CommentaryBeforeTools`）同口径。此前 TUI 只认 `Thinking` / `Tool`：
> 中途答案会把一段过程行**切成两段**（还可能留下长度 1 的孤儿 think 不折），与 Desktop 的
> 「一轮一段」不一致。段切分谓词本身仍**不抽**（输入端是两种数据模型）。

**刻意差异（不是欠账）**：**「段内还有 Loading 整段不折」只有 Desktop 有**。TUI 有 `fold_after_turn` 这个
明确触发点，运行中的段不会被看到；Desktop 没有「轮」的数据结构，只能用「段内没有 Loading 行」近似，
自己兜住「别把正在跑的过程折起来」。

**终端 / 渲染专属（不参与共享）**：TUI 的摘要行（`LineKind::Process` + `▸ ` / `▾ ` 前缀）、`fold_cursor`、
`remap_after_fold`（视口锚点）、`FOLD_NAV_KEY = 'g'` / `parse_fold_arg`（`/fold [n|all|close]`）、
`after_fold_change`（搜索重扫）、`tool_pending.clear()`；Desktop 的 DOM 侧 `app/chat/transcript/fold_sync.rs`
（摘要节点、`folded_only_prev`、`mount_state` 的段戳）。

**P1 判决（本次只做这两处）**：

1. **阈值单源**：`message_card::MIN_PROCESS_RUN`，两端 `MIN_RUN` 改引它（原先两处各写 `2`，注释互相「对齐」）。
2. **形状判定**：Desktop 的 `FoldRun::think_only()` / `tool_only()` 是 `ProcessRunShape::of` 的本地镜像
   （只有测试在用），删除 → 测试直接断言 `ProcessRunShape::of(steps, tools)`。

**不抽的三处及理由**：段切分谓词的输入端是 `&StoredMessage` vs `LineKind` 两种数据模型 —— 抽成中性枚举后，
真正会漂的「哪一行算过程行」映射仍各留一份，共享的只剩一句 `matches!`（不满足「抽完能删掉一份」）；
段键只有 Desktop 需要；折叠机制一个是「每帧重算的计划」、一个是「就地打标记」。


### 4.25 工具卡输入搬运（`tool_card_input`，#737 ③ 已落地）

两类本来就共享（`sse_dispatch::ToolResultInfo`、`crabmate_tool_card::ToolCardInput`），中间那段**逐字段搬运**
两端各写一份：Desktop 的 `message_format/tool_card/mod.rs`（`tool_result_to_card_input`）与
`app/chat/composer/stream/callbacks/builders/tool_callbacks.rs` 里那个 14 字段的 `ToolCardInput { … }` 字面量
（执行中态）；TUI 的 `tool_row.rs`（`card_input_from_result` / `card_input_running`）。字段增删时靠两处字面量
各自编译报错 —— 风险低，但仍是「改一边会悄悄不一致」的面。

**依赖方向（拍板）**：**`crabmate-client-api → crabmate-tool-card`**（本仓 path）。理由：展示 crate 保持
`serde_json`-only（**不拖契约 crate**），而 `ToolResultInfo` 属共享 DTO 层，所以由共享层去够展示 crate；
反向（`tool-card → client-api`）会把 `crabmate` 契约拖进展示 crate。这条边记在 `AGENTS.md` 的边界段。

| 函数 | 规则 |
|------|------|
| `tool_card_input_from_result(&ToolResultInfo)` | 14 个字段一一对应搬运；缺省字段原样落 `None` / 空串 / `0`（不猜默认） |
| `tool_card_input_running(name, summary, derived, goal_id, tool_call_id)` | 执行中：名字 trim、`result_version = 1`、`ok = None`、空 output、`summary = derived` 或 serve 的 `summary` |

`goal_id` / `tool_call_id` 只有 Desktop 拿得到（TUI 的 `TOOL_CALL_START` 帧不带）→ TUI 传 `None`。

**消费方**：Desktop 的 `message_format/stored_message.rs`（持久化展示字段）与 `tool_callbacks.rs`（执行中卡片）；
TUI 的 `tool_row.rs`（`pub(crate) use` 转出旧名 `card_input_from_result`，调用点不动；`chat_classify` / `history`
改用共享名 `tool_card_input_running`）。`message_format/tool_card` 子模块随之删除。

**没抽的部分**：文案与渲染（`tool_card_compact_text` / `tool_detail_text` 本就在 tool-card 里，#731 / #733）。

### 4.26 请求错误携带结构化 HTTP status（`ApiHttpError`，#746 已落地）

`frontend/src/api/http.rs` 的 `http_error_status_code(err: &str)` 从回显文案里 `(` … `)` 反解状态码 ——
文案是给人看的（i18n 组装、detail 自己还可能带括号），反解只是「status 被丢掉了」的后遗症。
`/workspace/dir` 与 `/workspace/file` 那条回退链（404/405 → `create_directory` → `.gitkeep`）靠它分流。

**判决：不是共享欠账。** 4 个消费点全在 `http.rs` 内部，TUI 侧零对应代码（没有 workspace dir 创建路径）——
下沉 `crabmate-client-api` 只是挪位置，不满足 #737 的准入标准（「抽完能删掉一份」）。

| 项 | 落点 |
|----|------|
| 错误值 | `api/http_error.rs` 的 `ApiHttpError { status: Option<u16>, message }`；`None` = 传输层失败 / JSON 解析失败 / 200 带业务 `error` 字段 |
| 分流谓词 | `route_unavailable()`（`Some(404 \| 405)`）、`create_directory_unsupported()`（`422` + 文案含 `create_directory` —— 字段名只能读文案，422 的 detail 是 serve 自由文本） |
| 到 UI 边界 | `From<ApiHttpError> for String` 取 `message`：公开签名仍 `Result<_, String>`，文案逐字符不变 |
| 取 status 的入口 | `http_scoped` 四个既有入口（`fetch_json*`）与 `do_fetch_json` 直接吐 `ApiHttpError`：`?` 落到 `Result<_, String>` 时经 `From` 取文案，尾部表达式用 `ui(...)`（`api/http_error.rs`）—— **没有新增零参 `ACTIVE` 读者**（`active_scope` 预算仍 2：新增一个零参入口就是 ratchet 违规，所以改的是既有入口的返回类型） |

4 条 host 用例钉住：`500` 的响应不因文案里有括号数字被当成别的状态（旧反解真正会错的是**业务 `error`
串**——200 带 `error`、没有状态码前缀——里自带的括号数字：`目录已存在 (405)` 会被 parse 成 405 → 静默换路）；
404/405 之外不算路由不可用；
「422 但文案没提字段」与「文案提了字段但状态码不是 422」都不算旧后端不认 `create_directory`；
`String::from` 取到的就是渲染后的文案。

### 4.27 设置输入的校验边界（`settings_input`，#892 已落地）

设置页（Desktop `frontend/src/app/settings/`）与 TUI 设置面板各校验同一批输入框的保存值，
**边界与判定两份**，靠注释「对齐 Desktop」维持 —— 而 api base 那一条**已经分叉**：

| 字段 | TUI（改前） | Desktop（改前） |
|---|---|---|
| temperature | `tui_mode/settings.rs::is_valid_temperature`（`0.0..=2.0` 且 `is_finite`） | `app/settings/commit.rs::validate_temperature_override`（同边界，但分「不可解析 / 越界」两条文案） |
| context tokens | `is_valid_context_tokens` + `CONTEXT_TOKENS_MAX = 10_000_000` | `validate_llm_context_tokens_override`，上限是**字面量** `10_000_000` |
| api base | `validate_api_base`（`to_ascii_lowercase()` 后比 `http(s)://`） | `app/settings/sections.rs` 内联的**大小写敏感** `starts_with` |

共享实现（`crabmate_client_api::settings_input`）：

| 项 | 规则 |
|----|------|
| `NumberField` | `Empty`（trim 后空 = 未设置，两端都当合法）/ `Valid` / `Unparsable` / `OutOfRange` |
| `temperature_input` | `0.0..=2.0` 且 `is_finite`；`inf` / `nan` 落 `OutOfRange`（保住 Desktop 原先「越界」那条文案，不让它变成「不是数字」） |
| `context_tokens_input` | `u64` 且 `<= CONTEXT_TOKENS_MAX`（`0` 可存，只是不随轮发送） |
| `api_base_is_valid` | 空 = 合法；否则必须被 `normalize_api_base` 认作绝对 `http(s)` 基址 |
| 常量 | `TEMPERATURE_MIN` / `TEMPERATURE_MAX` / `CONTEXT_TOKENS_MAX` |

**行为变化（有意，仅一处）**：`api_base_is_valid` 取 `normalize_api_base` 的口径（大小写敏感）
⇒ TUI 不再放行 `HTTPS://x`（原先保存时放行、出站时被规范化丢成空串）。Desktop 行为不变；
TUI `settings_tests.rs` 那条「前缀大小写不敏感」断言随之改写。

**留端**：文案（i18n / 终端中文常量）与校验时机；**思考模式**不收 —— TUI 接受
`server` / `on` / `off` 三态、Desktop 只有 `on` / `off`，那是 UI 能力差异（§4.12），不是重复实现。

### 4.28 工作区 409 的「复位 → 再设」（`workspace_switch_step`，#893 已落地）

`POST /workspace` 一实例一工作区：实例已绑在 A 时提交 B 回 `409 WORKSPACE_ALREADY_SET`，原地换根
只有「空路径复位 → 再设」一条路。分类器早已共享（`classify_workspace_set_failure`），但**编排与
结果形状**两端在同一个 commit 窗口里各写一遍（TUI `a82c4bf0` / #888，Desktop `225c2ff0` / #890），
并已分叉：TUI 的失败带 `reset`（分「原绑定没动」与「已复位、新路径没落地」），Desktop 只剩一句
文案 —— 后者的真实根**已经变了**，界面却停在旧根上。

共享实现（`crabmate_client_api::workspace`）：

| 项 | 规则 |
|----|------|
| `WorkspaceSwitch { path, reset }` | 显式切换的结果；`reset` 说明途中先发过一次空路径复位 |
| `WorkspaceSwitchError { reset, cause }` | `reset: true` = 复位那一步已生效（实例现在停在 serve 默认根，原绑定回不来了） |
| `WorkspaceSwitchStep` | `Switched` / `ResetThenRetry` / `Failed` |
| `workspace_switch_step(already_reset, outcome)` | 唯一决策点：**只有 `AlreadySet` 且还没复位过**才 `ResetThenRetry`（其它失败不重复打请求）；复位之后再撞不再重试 |

两端各留 ~10 行 IO 循环（TUI `serve/workspace.rs::set_workspace_auto_reset` / Desktop
`api/http_workspace_projects.rs::post_workspace_set_rebind`）。Desktop 同时删掉本地
`WorkspaceSetFailure`（与共享 `WorkspaceSetError` 逐字段同形）并补上 `reset: true` 分支：
`commit_workspace_root` 那一支调 `adopt_serve_default_root`（与「恢复默认根」共用：重拉面板 + 会话
分桶），`/workspace <path>` 的失败提示也分成两句。

**留端**：文案（TUI 中文行 / Desktop i18n）、后台回放那条**刻意不**自动复位的路径
（`post_workspace_set_checked` / `session/workspace_bind.rs`）、`/workspace/projects` 的 409。

### 4.29 权限意图的写入守卫（`permission_intent`，#894 已落地）

同一套守卫写过三遍 —— TUI `tui_mode/permission_intent.rs::apply_permission_level`、Desktop
底栏 chip（`app/shell/status/permission_chip.rs::apply_permission_level`）与 Desktop 设置页
权限块（`app/settings/permission_block.rs::apply_level_selection`）—— 注释里互相指认
「与 TUI 是同一条守卫」。展示配对（`意图 → 生效`）此前也是两份：共享层已有
`permission::perm_display_with`，TUI 又在 `status_values` 里重写了它的 `bound = false` 分支，
再把 `bound` 硬编码成 `true` 去调一次 `perm_value`。

共享实现（`crabmate_client_api::permission_intent`）：

| 项 | 规则 |
|----|------|
| `plan_level_write(turn_in_flight, bound_conversation)` | 唯一决策点 → `LevelWritePlan`：`RefusedTurnRunning`（**且不改意图** —— 改了就把「被拒」变成「悄悄延后到下一轮生效」）/ `IntentOnly`（没有已持久化会话，服务端不做 upsert）/ `PersistNow` |
| `permission_level_patch(conversation_id, level)` | 落盘体**只发等级这一列**（回传 `session_mode` / `agent_role` 会把过期值写回去，或送一个未确认的角色吃 400） |
| `confirms_intent(outcome)` | 只有 `Ok(view)` 算「意图已被服务端确认」（清 pending + 用写后投影刷新生效档）；`NotFound` / `Unsupported` / `Failed` 与传输错误都不算 ⇒ 折掉生效投影、`pending` 留着 |

**顺手删掉的那份**：TUI 的 `status_values`（连 `status_info::perm_value` 一起）—— 它重写的正是
`perm_display_with` 的 `bound = false` 分支；现在 `perm_status_text` 直接调共享函数一次算完。
`StatusInfo` 的 `permission` / `permission_intent` / `permission_pending` 三个字段随之并成
**一个**已合成的文本字段（合成是共享层的一件事，拆成三个字段就得在每个消费点重算一遍）。
随函数一起作废的 5 条 TUI 矩阵用例由 `permission::tests` 接手；**接线**另有 2 条端内用例
（`tui_mode/permission_pending_tests.rs`：无已绑定会话 + 有意图 → 只显示意图；无会话无意图 →
`~approved`）—— 规则用例在共享层，`bound` 有没有传对只有端内能钉（改前 `perm_value` 里
硬编码过 `true`）。

**留端**：文案（i18n / 终端中文常量）、信号（`RwSignal` / 终端状态）、IO，以及「意图归属本地
会话、切会话清空」（Desktop 的 `permission_intent_owner` + 壳层 effect；TUI 在切会话处直接清
override —— 效果等价，但只有一端需要 owner 记录，按「无第二消费者不下沉」留着）。**词表校验
也留端**：Desktop 先 `normalize_level` 再谈守卫（选择器只列 `available`），TUI 刻意不校验
（可选集由服务端 `available` 决定，本地写死会在服务端新增档位时误拒）。

### 4.30 主题 slug 的名字表（`theme_slug`，#897 已落地）

主题**名字**两端各列了一遍 —— Web `frontend/src/app_prefs.rs` 的 `THEME_SLUGS` /
`THEME_CSS_SLUGS`，TUI `tui_mode/palette.rs` 的 `THEME_NAMES` / `THEME_OPTIONS`。加一个主题要
改 `frontend/themes/<slug>.css` **再加两处表**：漏在 Web 那侧只是设置页选不到，漏在 TUI 那侧是
`CM_TUI_THEME=<新名>` 被当未知名忽略（看起来像「终端不认这个主题」，不报错）。

共享实现（`crabmate_client_api::theme_slug`，纯命名、无 IO）：

| 项 | 规则 |
|----|------|
| `THEME_CSS_SLUGS` | 可写进 `data-theme` 的 CSS 预设（**不含** `system`；`crabmate-dark` 由 `styles/tokens.css` 的 `:root` 提供） |
| `THEME_SYSTEM` / `THEME_SLUGS` | `system` 只存在于偏好层；`THEME_SLUGS` = `system` + `THEME_CSS_SLUGS`（单测钉住两张表只差首项） |
| `DEFAULT_THEME_SLUG` | `shadcn-light`：偏好缺失 / 非法 / 旧 slug（`light`、`dark`、`material`…）都回退它 |
| `normalize_theme_slug` | `trim` 后命中才原样返回；**不**折叠大小写、**不**认旧 slug 的同义词 |
| 命名约定 | 每个 CSS slug 以 `-light` / `-dark` 收尾 —— `theme_css_is_light` 按后缀判明暗（Android 壳据此切状态栏图标），单测钉住 |

**留端**：`resolve_data_theme_slug`（`system` → 深/浅，要 `matchMedia` / Tauri 提示）与
`theme_css_is_light`（只有 Android 壳一个消费者）；每个 slug 的**本地化标签**
（`i18n::settings_theme_preset_label`、TUI 面板文案）；**颜色值**（`check-token-mirrors.sh` 已把
TUI palette 逐槽钉住）。TUI 的两个**终端独有**名字（`shadcn-transparent` / `default-dark`）
不进共享表：它们没有对应 CSS 文件，而且各自要一个 `Palette` const。

**TUI 侧的接线守卫**（`theme_names_cover_every_shared_css_slug`）：共享表的每个 slug 都必须
出现在 `THEME_NAMES` 里；`THEME_NAMES` 比共享表多出来的只能是那两个终端独有名字
（`TERMINAL_ONLY_THEME_NAMES`）；`system` 不得进 `THEME_NAMES`（终端拿不到 OS 明暗）。

### 4.31 `/status?view=shell` 的客户端投影（`status_shell`，#895 已落地）

`GET /status?view=shell` 的字段，Desktop 走契约类型
`crabmate::cm_api_contract::StatusShellView`，TUI 却是**手写 JSON key**：
`tui_mode/serve_defaults.rs::from_status` 的 `v.get("model")` / `"default_agent_role_id"` /
`"default_session_mode"` / `"agent_role_ids"` / `conversation_store_sqlite_*`，外加
`slash.rs::handle_status` 又一遍（`status` / `model` / `api_base` / `default_agent_role_id` /
`default_session_mode` / `executor_model` / `llm_context_tokens` / `context_char_budget`）。
契约字段改名时 Desktop 编译期红；TUI **静默变空** —— `/agent list` 说「该 serve 未提供
`agent_role_ids`」、设置面板把「未提供」显示成「关」，读起来像服务端配置问题。

共享实现（`crabmate_client_api::status_shell`，纯解析）：

| 项 | 规则 |
|----|------|
| `StatusShellProjection` | 壳层需要的子集。**`Option` = 这个 serve 没给该字段**（老版本），与「给了 `false` / 空串」不是一回事 —— 所以**不**套契约的 `#[serde(default)]`（`conversation_store_sqlite_active` 的「未提供」与「关」在面板上是两个操作），`default_session_mode` 也**不**套它的 `default = "act"` |
| `project_status_shell(&Value)` | 入站宽容：缺字段 / 类型不符一律当「没给」，不报错（老 serve 与未来新字段都不能让 `/status` 整块拿不到） |
| 键名单源 | `projection_matches_every_contract_field`：用**契约实例**序列化出来的 JSON 投影、逐字段断言 —— 契约改名转红 |

**TUI 的两处接入**：`serve_defaults.rs::from_status` 吃投影（并删掉本地的 `string_list` /
`baseline_by_role`）；`/status` 命令（`slash.rs::handle_status`）直接
`serde_json::from_value::<StatusShellView>` —— 那里要打印 8 个标量，契约类型最省事（改名即编译
报错）。两处**行为差异（有意）**：`default_session_mode` 缺省打印契约默认 `act`（原先是 `-`）、
`llm_context_tokens` / `context_char_budget` 为 `0` 时打印 `-`（原先打 `0`）—— 都是给人看的一行
dump，且更贴近「没有」；整个解析失败时该命令报错而不是逐项打 `-`。

**留端**：那行 dump 的排版与措辞；`/permission` 与 `/workspace/git` 的另两次 worker 拉取
（`/status` 本来就不带这两块）。**不为它改契约**：`?view=shell` 仍是「壳层所需字段的稳定子集」。

### 4.32 设置的层次取值（`setting_layer`，#896 已落地）

「这一项此刻用的是哪一层的值」原先两端各写各的：TUI 是 `tui_mode/settings.rs` 的 `Layer` /
`EffectiveView` / `effective_value`（override ＞ user-data ＞ `/status` 默认 ＞ 跟随，面板每行
显示来源层）；Desktop 是 `app_prefs.rs` 的 `status_bar_effective_model` /
`status_bar_effective_llm_context_tokens`（只有两层，各自手写「空白算未设置」）。

共享实现（`crabmate_client_api::setting_layer`）：

| 项 | 规则 |
|----|------|
| `Layer` | `Override` / `Stored` / `Default` / `Follow` 四层，含义两端同一份 |
| `Effective<T>` | `{ layer, value }`；`Follow` 恒 `value: None`，其余三层恒有值 |
| `resolve_layer(o, s, d)` | 只做**顺序判定**：取第一个 `Some`，全空即 `Follow` |

**归一化留端**（本模块不 trim / 不判空 / 不解析数字）：各字段「什么算有值」不同 ——
Desktop 的 `model` 只 trim、`llm_context_tokens` 只认正数（`0` / 非数字与空串一样让位），TUI
一律 `normalize_str`（空白 → `None`）。所以 `resolve_layer` 只吃**已经归一过**的 `Option<T>`。

**接入**：TUI 的 `Layer` 改 `pub use`、`EffectiveView` 变 `Effective<String>` 的别名
（`effective_value` 只留 `normalize_str`）；Desktop 两个 `status_bar_effective_*` 改走
`resolve_layer(None, stored, …)`（Desktop 没有本进程 override，第一层恒 `None`），并补 2 条
用例钉住各自的「什么算存了」。

**不为它动的**：归一化规则、状态栏的占位符（`-` / `0`）、TUI 面板每行的显示文案；Desktop
的 role / session_mode / thinking 是**两态 UI 选择**（「default」哨兵项）而非三层取值，
不走 `resolve_layer`。

### 4.33 外链 scheme 的解析与放行集（`external_link`，#688 / #899 已落地）

外链 scheme 的**判定**早就在共享层（`crabmate_client_api::external_link`，Desktop 壳的
`open_external_url` 与 Web UI 的点击拦截共用一份），但 TUI 自己又写了一份**解析**：
`tui_mode/links.rs` 的 `has_web_scheme`（`to_ascii_lowercase()` 后比 `http://` / `https://` 前缀）。
**放行集**的差异是有意的（TUI 把地址交给 `xdg-open` 一类本机程序，远端会话还降级成剪贴板文本，
`mailto:` / `tel:` 不该放行），但「什么算 scheme、大小写怎么归一」不该有两份（#899）。

| 项 | 规则 |
|----|------|
| `external_link_scheme(url)` | RFC 3986 §3.1 的 scheme 前缀（`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`），结果小写；`/x:y`、`a/b:c`、`#c`、`//host:443/x` 都不是 scheme |
| `external_link_scheme_in(url, allowed)` | 解析 + **调用方给的**放行集（#899 新增，放行集成了参数） |
| `external_link_scheme_allowed(url)` | 等价于 `external_link_scheme_in(url, EXTERNAL_LINK_SCHEMES)`；Desktop 壳 / Web UI 走它 |
| `EXTERNAL_LINK_SCHEMES` | `http` / `https` / `mailto` / `tel` |

**放行集按壳分、且有意不同**：TUI 的 `TUI_LINK_SCHEMES = ["http", "https"]`（`tui_mode/links.rs`）
比共享清单窄 —— `mailto:` / `tel:` 不放开；TUI 的 `sanitize` 仍自留控制字符与 `MAX_URL_LEN` 门。
单测钉住两条：(1) TUI 的集是共享清单的子集（共享层删 scheme 时先撞它）、`mailto:` / `tel:`
在两个集里答案不同；(2) 已知差异 —— 换 RFC 3986 解析后 `//` 不再是必要条件，`http:example.com` /
`https:/x` 也放行（旧前缀比较会拒），scheme 仍是 http(s)，交出去的面没变。

**删掉的那一份**：`has_web_scheme`（TUI 自写解析）。**没动**：Desktop / Web 的放行集。

## 5. 明确不共享

| 类别 | 原因 | 代表 |
|------|------|------|
| 块级 Markdown 切分 / patch 计划 | 无第二消费者；两端围栏语义故意不同（见 §4.20） | `frontend/src/markdown/blocks.rs` |
| Tauri 导航 / Origin 白名单 | WebView 安全模型 | `connect` `navigation.rs` / `allowed_origin.rs` |
| 壳 CORS 探测 | 仅包内 UI | `probe_shell_cors`、`SHELL_WEBVIEW_*` |
| Desktop 生命周期 | 托盘、单实例 | `desktop-tauri` |
| Android Keystore / 返回键 | Kotlin 桥 | `Secure*Store.kt`、`MainActivity.kt` |
| WASM `fetch` / AbortSignal / LS | 浏览器运行时 | `frontend/src/api/browser.rs`、`chat_stream/mod.rs`、`body_reader.rs` |
| SSE **钩子实现**（非解析） | 产品 UI（写信号 / 终端态） | `app/chat/composer/stream/callbacks/**`、`sse_dispatch` 的钩子实现、`tui_mode/*` |
| TTY 审批 / reedline | 终端交互 | `approval_tty.rs`、`crabmate-tui` main |
| 工作区文件树 / clone SSE | 仅 Web | `http.rs` file/dir、`http_workspace_clone.rs` |

---

## 6. 分期

| 阶段 | 交付 | 验收 |
|------|------|------|
| **S0** | 本文档；命名与依赖边界共识 | 与 AGENTS / `remote_cli_tui` / connect 无冲突 |
| **S1** ✅ | `crabmate-client-api`：`url` + `auth` + `secrets` 常量；tui-core / connect / frontend 改依赖 | clippy；表征测试；`wasm32` check（frontend） |
| **S2** ✅ | `approval` 类型/解析；两端替换拷贝 | 审批决策串与 `allowlistKey` 单测对齐 |
| **S3** ✅ | `workspace` set 解析 + `sessions` 瘦模型 | tui `/workspace` `/conv list` 与 Web 字段一致 |
| **S4** ✅ | `chat_body` 核心字段 builder | `client_sse_protocol` 钉点不易漏 |
| **S5a** ✅ | hash 交接键名 + fragment 拼装；connect / frontend / `crabmate-web` 改依赖 | 键名与 `%2F` 编码单测对齐 |
| **S5 health** ✅ | `health_degraded_note`；connect / tui-core 改依赖 | degraded JSON 单测；CORS 仍留 connect |
| **S5 slash** ✅ | 斜杠四层：`slash_heads`（身份 + 别名）/ `slash_caps`（能力表）/ `slash_menu`（菜单机制）/ `slash_args`（参数解析）；端内只留 handler 与文案 | tui / web 控制命令匹配一致；WASM 体积与编译时间可接受 |
| **S5 paths/messages** ✅ | 端点路径常量（`paths`）+ 通用 HTTP 取错（`messages`） | 40 处路径替换零字面量漂移；错误文案取值顺序统一 error 优先 |
| **S6a** ✅ | `prompt_tokens`：`TiktokenPromptTokensSnapshot` + `parse_tiktoken_prompt_tokens_value` / `tiktoken_from_ag_ui_object` 下沉；frontend 侧 re-export | 既有 camelCase/snake_case 用例随迁通过；`apply_conversation_prompt_tokens_from_sse` 留端；frontend `wasm32` check |
| **S6b** ✅ | `sse_dispatch`：DTO + 4 组钩子 + `SseDispatch` 下沉；`frontend/src/sse_dispatch/mod.rs` 改 `pub use crabmate_client_api::sse_dispatch::*;`（`types.rs` 删除） | 47 处 `crate::sse_dispatch::` 消费点零 import 改动（含 `CommandApprovalData` 转发）；`ToolJobState` 契约轮询样例等 4 个单测随迁通过；frontend `wasm32` check |
| **S6c** ✅ | `ag_ui_parser`：`parser_v2.rs` 非测试部分下沉；frontend `V2Parser` 退化为 16 行薄壳（仅实现本地 `SseParser`） | `golden_ag_ui_v2_parser_matches_expected` / `RUN_FINISHED` / `RUN_ERROR` / `tool_call_result` / `multi_line_tool_call_splits` 等 14 个单测随迁至 client-api 并通过；frontend `wasm32` clippy |
| **S6d** ✅ | TUI `serve/chat_classify.rs` 改为共享解析适配器（Sink 收集器 → `LineAction`）；共享层补 `on_reasoning_delta` / `on_command_approval_invalid` 两钩子 | TUI 213 单测通过（`chat_classify` 14 项含 unknown type / 非 AG-UI 回落 / RUN_ERROR 三项新增）；未消费子类仍回落 `Skip`；`scripts/lizard-rust.sh` CCN ≤10；`scripts/check-boundaries.sh` ok；`serve/chat_stream.rs` 零改动 |
| **S6e** ✅ | `sse_frame` 帧切分（`SseFrameKind` / `SseBufferProgress` / `process_sse_buffer_step` / `flush_sse_tail` / `next_sse_block`）下沉；frontend `api/chat_stream/sse_frame.rs` 转发全部、TUI `serve/chat_stream.rs` 用 `next_sse_block` / `flush_sse_tail` | 两端都已委托共享层；`SseFrameKind` / `SseBufferProgress` 仍只有 frontend 消费（TUI 只切块，不按帧类型分派）（§4.22） |
| **S7a** ✅ | `chat_body` 可选块取值规则下沉：`insert_trimmed_str` / `temperature_for_chat_body` / `readonly_tool_ttl_cache_secs_for_chat_body` / `llm_context_tokens_for_chat_body`；frontend 与 tui 改委托并删本地重复实现（TUI 私有 `insert_trimmed` 删除） | 两端语义统一为 trim-on-write（frontend 原写原值 → 写 trim 值，持久化边界已 trim 故出站不变）；两端既有相关单测全通过（frontend 679 / tui 217 / 契约 86）；`wasm32` clippy；`lizard` CCN ≤10；`check-boundaries.sh` ok |
| **S7b** ✅ | 权威口径 = **契约三态**（Server `parse_client_llm_override`：`on` / `off` 显式、`server` 与省略 = 跟随服务端、其它值 400）；共享 `chat_body::llm_thinking_mode_for_chat_body`，两端 `client_llm_json*` 改吃它（#737 ⑤） | client-api 1 条新用例（`on` / `off` 发；`server` / 空 / `ON` / `None` 省略）；frontend 1 条 pin 住「Desktop 两态恒有值」；tui / frontend 全绿 |
| **S7c** ✅ | 错误携带结构化 HTTP status（`ApiHttpError`，#746）：删 `http_error_status_code` 括号反解，回退链读 `status` 字段；**不下沉 client-api**（前端内部，见 §4.26） | 4 条 host 用例（字段而非文案 / 404·405 / 422+字段名 / `String::from` 文案）；frontend 1016 全绿 |
| **S9** ✅ | `workspace_rel`：`child_rel` / `parent_rel` 下沉；frontend `workspace_tree` 与 tui `tui_mode/workspace_tree` 改 `pub use` 转发（调用点零改动） | client-api 150 单测（含 5 个新增）；tui `workspace_tree` 既有断言通过；`wasm32` clippy；`check-boundaries.sh` ok |
| **S10** ✅ | `client_llm_presets`：`PRESETS` + `select_id_for_url` / `index_for_url` / `display_id_for_url` 下沉；frontend `api_base_select_value_for_draft` 与 tui `API_BASE_PRESETS` / `gateway_pick_of` / `api_base_display` 改共享 | 两端表合一（删 TUI 第三处内联匹配与 Web 无消费的 `suggested_model`）；client-api 156 单测（含 11 个新增）；tui 623 全绿；`wasm32` clippy；`check-boundaries.sh` ok |
| **S13** ✅ | `session_mode`：`SESSION_MODES` + `is_known_mode` 下沉；Web 七处内联 `matches!` 与 TUI 两处（常量 + CLI 校验）改共享 | client-api 新增 2 单测；frontend 762 / tui 1165 全绿；字面量零残留 |
| **S14** ✅ | `slash_render`：`SkillRow` + `skill_lines` 下沉（`/skills` 抬头 / 条目 / 空描述 / 截断尾行 / 条数上限） | 5 个单测；TUI `cmd_skills` 与 Web `handle_skills` 同源；空态文案仍留端 |
| **S15** ✅ | `turn_lifecycle`：单轮流式生命周期归约 + 四个 busy 谓词下沉（Web 接入、TUI 只留接入点）；`make_stream_turn_busy_memo` 归一两处手写 memo | 8 个测试随迁通过；client-api 289 → 297；frontend `wasm32` clippy；`check-boundaries.sh` ok |
| **#737 ①** ✅ | `autolink`：裸 http(s) 地址边界判定下沉（`next_http_url` / `http_url_end_at` / `scheme_len_at`），两端删本地扫描 | 19 条共享用例；grep 只剩共享一处；`client-api` 475 / `frontend` 1011 / `tui` 1520 全绿 |
| **#737 ②** ✅（P0） | 过程段折叠的段划分对照表（§4.24）；P1 只抽**阈值**（`message_card::MIN_PROCESS_RUN`）与**形状判定**（删 Desktop 两个本地镜像方法） | 段切分谓词 / 段键 / 折叠机制**判决不抽**（理由见 §4.24）；两端单测全绿 |
| **#737 ③** ✅ | `tool_card_input`：`ToolResultInfo → ToolCardInput` 的逐字段搬运下沉（`tool_card_input_from_result` / `tool_card_input_running`），删两端副本与 `message_format/tool_card` 子模块；依赖方向 **`client-api → tool-card`**（记进 `AGENTS.md` 边界段） | 4 条共享用例（逐字段 / 缺省 / 运行态两例）；`card_input_running` 变体一并合并；两端单测全绿 |
| **#737 低优先** ✅ | `slash_menu::builtin_insert(head, Surface)`：内置命令的菜单插入文本单源（三处两端口径差异显式化：`/settings` 尾随空格、`/config reload`、`/agent list`）；端内 `builtin_item` 只剩文案 match | 2 条守卫用例（每个 head 的首词 = 正名 / 三处差异逐条）；两端既有菜单用例全绿 |
| **#892** ✅ | `settings_input`：设置输入的校验边界下沉（`temperature_input` / `context_tokens_input` / `api_base_is_valid` + 三个常量）；TUI `is_valid_*` 与 Desktop `validate_*` 退化成「映射到文案」的薄壳，`api_base` 改吃 `normalize_api_base` 的口径（见 §4.27） | 共享层 11 条新用例；client-api 516 / tui 1620 / frontend 1088 全绿；`api_base` 的大小写分叉消掉（TUI 不再放行 `HTTPS://x`） |
| **#893** ✅ | `workspace_switch_step` + `WorkspaceSwitch` / `WorkspaceSwitchError` / `WorkspaceSwitchStep` 下沉；两端各留 IO 循环，Desktop 删本地 `WorkspaceSetFailure` 并补 `reset: true` 分支（见 §4.28） | 共享层 6 条新用例；tui 1620 / frontend 1088 全绿；`check.sh` ok |
| **#894** ✅ | `permission_intent`：写入守卫（`plan_level_write`）、落盘体（`permission_level_patch`）与「算不算确认」（`confirms_intent`）下沉；TUI 删 `status_values` / `perm_value`，`StatusInfo` 三个权限字段并成一个合成文本（见 §4.29） | 共享层 4 条新用例 + TUI 侧 2 条 `bound` 接线用例；client-api 520 / tui 1618 / frontend 1088 全绿；`check.sh` ok |
| **#897** ✅ | `theme_slug`：主题 slug 名字表（`THEME_CSS_SLUGS` / `THEME_SLUGS` / `THEME_SYSTEM` / `DEFAULT_THEME_SLUG` / `normalize_theme_slug`）下沉；Web 改 re-export，TUI 加「共享表全覆盖」守卫（见 §4.30） | 共享层 4 条新用例 + TUI 1 条覆盖守卫；client-api 524 / tui 1619 / frontend 1088 全绿 |
| **#895** ✅ | `status_shell`：`/status?view=shell` 的客户端投影（`StatusShellProjection` + `project_status_shell`）下沉，键名用**契约实例**钉住；TUI `serve_defaults::from_status` 吃投影、`/status` 命令改吃契约 `StatusShellView`（见 §4.31） | 共享层 4 条新用例（含契约实例那条）；client-api 528 / tui 1619 / frontend 1088 全绿 |
| **#896** ✅ | `setting_layer`：`Layer` / `Effective<T>` / `resolve_layer` 下沉（override ＞ user-data ＞ `/status` 默认 ＞ 跟随，归一化留端）；TUI `effective_value` 改委托、Desktop 两个 `status_bar_effective_*` 改走同一判定并补 2 条用例（见 §4.32） | 共享层 3 条新用例；client-api 531 / tui 1620 / frontend 1090 全绿 |
| **#898** ✅ | TUI 接入 `turn_lifecycle`：`UiState::turn` + `attach_generation`（`tui_mode/turn_state.rs`），`running()` = `turn_lifecycle_coarse_busy`；代际随 `TurnRequest` → `UiEvent::Turn` 回传，旧代际事件丢弃；流内只喂 3 个 `SseControl`（见 §4.19） | TUI 4 条新用例（含「旧代际事件丢弃且不能收掉新一轮」，当前视图与停泊槽各一条）；tui 1620 → 1624 全绿；`check.sh` ok |
| **#899** ✅ | `external_link_scheme_in(url, allowed)`：放行集变成调用方参数，`external_link_scheme_allowed` 改为复用；TUI 删自写的 `has_web_scheme`，`sanitize` 改调共享解析 + 本端 `TUI_LINK_SCHEMES`（只开 http / https，见 §4.33） | 共享层 1 条 + TUI 2 条新用例（含「TUI 的集 ⊆ 共享清单」）；client-api 532 / tui 1626 全绿；`check.sh` ok |

**建议开工顺序**：S0 → S1–S4 → S5a / S5 health → S5 slash / paths / messages（均已完成）→ **S6a → S6b → S6c → S6d**（均已完成；S6e 亦已落地，见 §4.22）→ **S7a**（已完成）→ **S8 / S9 / S10**（均已完成）→ **S7b**（已完成，见 §4.22）→ **S15**（`turn_lifecycle` 归约，已完成，见 §4.19）。

每步独立小 PR，均**不新增 crate**、不动 `scripts/rust-pkg-dirs.txt`；每步以 `make check`（含 frontend `wasm32` clippy）+ `make test` 收口。

---

## 7. 风险与缓解

| 风险 | 缓解 |
|------|------|
| WASM 依赖拖进原生 IO | client-api 禁止 `reqwest`/`tokio`/`tauri`；CI 对 client-api 做 `wasm32` check（若 frontend 依赖） |
| connect 与严格 URL 语义混淆 | 文档写清两段式：输入规范化（connect）→ 严格基址（client-api） |
| 大爆炸重构 | 每阶段一个小 PR；先 tui-core 迁入再改 frontend |
| 契约漂移 | 审批/会话字段以 Server OpenAPI / sse-protocol 为准；单测钉字符串 |

---

## 8. 已拍板（本规划）

| 项 | 决定 |
|----|------|
| 共享形态 | 新建 **`crabmate-client-api`**（纯逻辑），不是扩大 `connect` 或 `tui-core` |
| 依赖 | frontend / tui-core / connect / `crabmate-web` → client-api |
| IO | 仍分端：`fetch` vs `reqwest` vs keyring |
| 下一步 | 功能并行；剩余单端逻辑不强行上收 |
| SSE 解析边界（S6） | **纯解析 + DTO** 下沉 `crabmate-client-api`（`sse_dispatch` / `ag_ui_parser` / `prompt_tokens`）；**钩子实现 / wasm 帧读取 / i18n 文案 / 工具跨帧累积** 留端 |
| S6 不新增 crate | 全部落 `crabmate-client-api` 现有边界内；`crates/` 布局与 `rust-pkg-dirs.txt` 不变 |

---

## 9. 非本规划事项

- Server D2 硬删同进程 `chat|repl|tui`（见 Server `client_shell_split.md` §2.5）。
- `crabmate-tui` 钥匙串 / GitHub 头 / `stream_resume`（终端功能，见 `remote_cli_tui.md`）。
- P4 全屏 ratatui / P5 发版说明。

---

## 10. 工具展示行推导（`tool_display`，S8）

> 落地于 `crates/crabmate-client-api/src/tool_display.rs`。覆盖三条路径：实时 SSE（TUI / Web）、
> TUI 历史回放（`tui_mode/history.rs`）、Web 会话水合（`hydrate/conversation_timeline.rs`）。

**为什么上收**：Server 的 `TOOL_CALL_START.summary` 在摘要推导失败时会直接下发占位串 `tool: <name>`
（Server `tool_call_summary_from_args`）。此前两端各自兜底——Web 的 `run_command_card.rs` 认出占位后解析
参数 JSON，TUI 只把「像 JSON 的串」丢掉（`run_command` 参数恒为 JSON，于是命令一并丢失）。两份手写规则
必然漂移，故收敛为一份纯函数：

```rust
pub struct ToolDisplayInput<'a> { pub name: &'a str, pub summary: Option<&'a str>, pub args: Option<&'a str> }
pub fn is_placeholder_summary(name: &str, summary: &str) -> bool;
pub fn tool_display_line(input: &ToolDisplayInput<'_>) -> Option<String>;
```

**推导顺序**（对所有工具同一套，无按工具名特判）：

1. `summary` 非空且非占位 → 用它；
2. `args` 是 JSON 对象 → 语义槽：`shell`（`command`/`cmd`/`script` + `args`）、`path`/`paths`、
   `pattern`/`query`/`regex`/`symbol`、`url`/`endpoint`、`id`/`name`/`session_id`/`action`；
   值接受 string / array / number / bool（Server 侧 `command: String` 遇数组即弃）；
3. `args` 是**被截断**的 JSON 残片 → 仅按引号扫描捞 `command`，绝不把半截 JSON 打进正文；
4. 非 JSON 文本（旧式预览，如 `path=/etc/hosts`）→ 单行原样；
5. 都不行 → `None`，由各端用自己的 i18n 兜底（`tool: <name>` / `工具: <name>`）。

`Query` 槽排在 `Path` 之前：`search_in_files` 同时带 `pattern` 与 `root`，后者是 `root=.`，几乎无信息量。

**边界**：仍属「纯解析 / 纯推导」——不碰 IO、Tauri、`web-sys`、`reqwest`、`tokio`；i18n 文案与
工具卡 DOM 留端。`TOOL_CALL_ARGS` 的钩子（`SseWorkspaceToolHooks::on_tool_call_args`）与
`StreamSink::on_tool_args` 已接通，但当前 Server 的 START 与 ARGS 同源（`arguments` 优先，否则
240 字符 `argsPreview`），消费第二帧暂无新增信息——接线是为 Server 将来分片下发参数留口。

**行为变化（有意）**：`run_command` 的展示文本由「args 优先」改为「非占位 summary 优先」。以前 Web
在 `summary` 与 args 都给得出内容时取 args，TUI 取 `summary`；统一后两端一致取 `summary`——
它由 Server 的摘要推导产生，通常比原始参数更贴近「做了什么」。

## 11. 水合行 → v2 投影键映射（`layout_projection`，#545）

`GET /conversation/messages` 的 `layout` 是**会话级**元数据（不随 `limit` / `before_index`
切片），服务端对 v2 会话稳定写 `layout_schema_version = 2` 并逐段给出
`segment_kind` / `before_tool_call_id` / `turn_id`。`crates/crabmate-client-api/src/layout_projection.rs`
把它当**校验器 + 行键来源**用，规则如下（纯函数、无 IO；Web 已接，**TUI 判为不需要**，理由见本节末）：

1. 只有 `layout_schema_version >= 2` 才参与；`None` / 老版本直接回落 legacy。
2. 本地行按 user 行切回合，服务端段按相邻同 `turn_id` 分组；页首那个 user 行不在本页的
   **不完整回合**不参与校验（`window_start_index > 0` 时只尾部对齐完整回合）。
3. 每回合比：时间线段**只比数量**（服务端把时间线一律提到回合首，顺序不可比）、非时间线段
   逐项比 kind + 锚点（`before_tool_call_id` / `tool_call_id`）。任一处不符 → 整页 `Fallback`。
4. 对齐成功才改键：旁白 `turn-commentary-{tool_call_id}`、工具 `turn-tool-{segment_id}`、
   时间线 `turn-timeline-{turn_id}-{n}`、终答 `turn-final-answer#prev{n}`；user 行
   `turn-user-{turn_id}`、「服务端不产段」的行（`assistant` 空正文只带 reasoning 等）
   `turn-row-{turn_id}-{回合内下标}`、窗口页首半截回合 `turn-prev-{页内下标}`。同键跨回合
   复用按时间序归档（更早的拿 `#prev1`、`#prev2`…），与流式路径
   `archive_stale_projection_rows` 的产物同形，因此刷新前后 id 一致。
5. **对齐成功后整页不得残留 `h_{毫秒}_{序号}`**：留一条没改，纯问答会话就会每次刷新重新赋值
   并重写持久化（用户行 / reasoning-only 行也是 `h_` 时间戳 id），`#545` 的「刷新 N 次 id
   序列不变」就名存实亡。真正保持原 id 的只有「整页回落 legacy」。
6. **终答不占规范键**：`turn-final-answer` 是流式路径当前那一行的独占键，水合历史行占用它
   会让下一回合 `sync_turn_projection` upsert 到历史行、挤掉已显示的旧正文。因此
   `ChatSession::has_v2_finalized_rows` 仍只认规范键——**纯问答会话 id 稳定了，但仍走 legacy
   的服务端快照替换路径**（不 append-only：上下文压缩会真改历史，只追加会显示陈旧内容）。

合并侧（`frontend/src/app/chat/hydrate/session.rs`）：先丢「已被结果卡代表的调用短卡」再映射
（否则段数与本地工具行数必然对不上），映射成功**且真的落了 v2 键**才 stamp v2，此后同一会话
只追加服务端新回合（按「本页覆盖的 local user 数」对齐，翻过更早页后仍能追加）。

**TUI 不接入（#900 盘点结论）**：TUI 的历史回放是扁平的 `Vec<LogLine>` **行下标模型**
（`tui_mode/history.rs` 里没有行键概念，`layout_schema_version` / `segment_kind` 在 TUI 零引用）。
本模块做的是「按段对齐后**改写已持久化行的 id**」，而 TUI 既没有 `StoredMessage` 数组、也不按 id
做 diff ⇒ 没有可改写的键，复用不成立。若将来 TUI 引入稳定行键，再回头评估（#900 记为「不单独开 issue」）。

### 11.1 更早一页（`before_index`）为什么只做页内编号

尾页那套「按 `layout` 逐段对齐」依赖**回合序号可从尾部倒推**；`before_index` 拉回来的页只带
`window_start_index`（消息下标），拿不到「这一页首条属于第几个回合」，硬按尾部对齐会配上错误的
`turn_id`。因此更早页的行统一取 `turn-prev-{window_start_index}-{n}`：

- 同一窗口重复加载 → 同一批 id → prepend 的 id 去重幂等（以前每次都是新的 `h_{…}`，同一页会被
  插入两次）；
- 窗口下标进键名 → 两个不同的页不会撞键；
- **无 `layout` 的老会话不改**（保持「无元数据、行为不变」的既有承诺）。

真要做成语义键，需要 Server 侧在分页响应里给出「本页首条对应的回合序号」——属契约增强，
不在本仓单方面决定。

### 11.2 `turn-final-answer` 规范键的独占语义（待 Server 侧确认）

客户端约定：规范键只属于**流式路径当前那一行**；历史终答一律归档成 `#prev{n}`，回合收尾的
`detach_final_answer_row_in_messages` 也按序归档。该约定是本仓保证的（`detach` 在 `sync` 之前），
但 Server 侧文档尚未写明「同一 `tool_call` 的终答行在持久化投影里不再重写」是否成立——
若 Server 未来要回填/重放终答行，需先与本约定对齐。

## 12. `/help` 共享条目表（`help`）

`crates/crabmate-client-api/src/help.rs` 给三端 `/help` 的**命令集 + usage 签名 + 一句话摘要**。
落点选择的理由：`/help` 杂乱的根源不是排版，而是两份文案各自生长 —— Desktop 在
`i18n/chat_column.rs` 有 18 条一行摘要（补全菜单的描述），TUI 另写了三十条 200~600 字符的长句
（一条塞十几个子命令）。加一个命令要改两处，漏一处就是「能敲但 help 不写」（`/version` 曾如此）。

共享什么、不共享什么：

| 内容 | 归属 |
|---|---|
| 命令集（`Head`）、usage 签名、显示顺序 | `help::ENTRIES` + `entries(Surface)`，按 `slash_caps` 过滤 |
| 摘要与 usage 文本 | 共享层给中文；Desktop 用既有 i18n 覆盖同 `head`（摘要，以及带中文占位符的 usage），缺翻译回落中文 |
| 左列补齐与列宽 | `help::display_width` / `help::left_cell` + `help::LEFT_COL`：按**显示宽度**补（汉字两列），两端同一函数、同一个列宽 |
| 键位 | `keymap`（#649）：`BINDINGS` 是两端**唯一**的键位来源（意图 + 键位 + 分组 + 端），`/help` 与设置页的「快捷键」只提供措辞 |
| 端独占命令 | 各端补（TUI 的 `/lane` 子命令细节；Web 的 `/api-base` / `/api-key` / `/clear`） |
| 区域操作 | TUI 是键盘导航，Web 是鼠标，没有共同形态 |

Desktop 的 `/help` 也有一组「快捷键」，条目取自 `settings/shortcuts_block::shortcut_rows` —— 与设置页那行说明同一份来源，只列 `hotkeys::implemented` 为真的动作。

反漂移：`every_supported_head_is_documented_per_surface` 把「某端 supported 但 help 没条目」
变成测试红；两端各自的覆盖用例（TUI `help_lists_every_tui_head`、Web
`help_rows_list_every_intercepted_head`）继续钉本端拦截集。

呈现差异（有意）：两端都是**只读可滚动浮层**，都不写 transcript —— TUI 那侧是浮层（Esc 关、
↑↓/PgUp/PgDn 滚）；Desktop 那侧是帮助面板（`app/chat/composer/help_panel.rs`，走
`FocusableModalPanel`，Esc / 关闭按钮，滚动交给 `.modal-body` 的 `overflow: auto`，焦点落在滚动
容器上所以方向键原生可用，重开时整棵子树重新挂载即回到顶部）。Desktop 早先的形态是把三十多行
帮助当 `role:"system"` 消息插进会话 —— 顶走对话、不可重开、没有模态语义（#876 改成面板）。
面板正文是等宽 `<pre>`，于是**不需要 markdown 围栏**：旧形态里 transcript 的 `.msg-md-prose` 是
`white-space: normal`，围栏外的补齐空格会被浏览器折叠成单个空格，列对齐只在围栏里成立；连带
`CM_WEB_DISABLE_MARKDOWN`（`markdown_render=false`）下也不必再分叉（那不是「正文退化成纯文本」
而是面板形态本身就不依赖 markdown）。分组同构（`命令 / commands` + `快捷键 / keys`），区域操作
不搬。
