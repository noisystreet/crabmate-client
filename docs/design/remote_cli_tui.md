# 远程 CLI / TUI（路径 B）

> **状态**：方案（已拍板走 **远程客户端**；**P3 已落地** `repl` 斜杠 `/help` `/workspace` `/conv`；**P4 已落地（M1–M4）**：全屏 `tui` 流式 transcript + 状态（宽屏为右栏底部纵栈、`F3` 折叠；窄屏为底部单行） + 单行/多行输入 + Ctrl+C 取消 + 左栏会话与 `/status` 联动 + 审批浮层 + thinking 折叠 + 工具行摘要 + `/find` 搜索 + 翻页滚动 + 助手正文行内 Markdown 轻渲染 + `/background` 全屏背景（kitty 像素 / 每格底色两档，`crabmate-tui caps` 打印终端探针） + 工作区目录树浏览（右栏仿 Desktop 默认显示；Ctrl+W 聚焦，含未设置时按 p 从项目池选择） + **多 serve 连接**（`--connect <name>=<url>` 追加
> lane，主连接恒为首条、名为 `local`、bearer 复用；左栏下半列出全部连接，**单条也显示**，`Alt+←/→` 或点行切换 —— 只换视图，不打断在途回合；每条 lane 行还带该 serve 当前的工作区末段，`POST /workspace` 的 409 `WORKSPACE_ALREADY_SET`（一实例一工作区）不再挡路 —— 自动先复位再设（回显写明复位过；「另起 lane」只留给复位本身被挡回）；审批浮层随 lane 隔离，但无排队、非活动 lane 提示与全局计数） + 状态行**上下文用量**段（`ctx 116.9k / 1000k (11.7%)`，取自
> `tiktokenPromptTokens`（**任意携带该键的帧** —— TUI 不按帧类型过滤，`RUN_FINISHED` / `conversation_saved` 是常见来源，故一轮中途也可能刷新，见 issue #476）；分母优先本机 `context_tokens`，数据来自 `GET /conversation/messages` 水合（新会话即有初始占用）与携带该键的流帧；会话内水位单调，但 `timeline_log` 的 `context_trim`（历史压缩 / 工具输出裁剪 / 摘要）会让它**回落**到服务端给的 `after_tokens`（ADR 0005 的后半句）；`/conv new` 与切换会话会清空用量快照；新会话尚无服务端 `conversation_id` 时回落 `GET /status?view=shell` 的 `tiktoken_new_session_baseline_by_agent_role`（system-only 粗估，按
> agent role 取：显式角色 → 默认角色 → `""` 档），显示为带 `~` 前缀的估算值；首轮结束回填 `conversation_id` 后基线失效，此时若这一轮仍无实测，回合末补拉一次 `GET /conversation/messages` 的 `tiktoken_prompt_tokens`（与 Desktop 流收尾水合同路，回包按 cid 门控），所以不会从 `~12k` 掉回 `—`；既无实测也无基线时才是占位 `—`）；设置面板 W1+W2+W4 已落地（W3 后置项未落地）；**P5 已落地**：README
> 双语安装/用法同步，`make tui-release` 产出仅二进制的 `crabmate-tui_*.deb`（无图标、无配置；v* tag 的 GitHub Release 亦附带））
> **范围**：`crabmate-client` 新增终端面；`crabmate serve` 仍为执行权威  
> **关联**：Server [`client_shell_split.md`](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_shell_split.md)、[`命令行与路由.md`](https://github.com/noisystreet/CrabMate/blob/main/docs/命令行与路由.md)、本仓 [`contract_pin.md`](./contract_pin.md) / [`personal_cloud_runbook.md`](./personal_cloud_runbook.md)

---

## 1. 目标与非目标

### 目标

1. 在 **Client 仓**提供官方终端入口：连接已运行的 `crabmate serve`，经 **HTTP + SSE** 对话 / 审批 / 工作区等。
2. 与 Desktop / Android / 浏览器共用同一契约钉点（`vX.Y.Z`）与鉴权模型（Web Bearer；GitHub 头/Cookie 按端）。
3. 发版与壳解耦：终端产物可独立 `.deb` / cargo 安装，**不**内嵌、**不** spawn `serve`。

### 非目标

- **不**把 Server 同进程 `repl`/`tui`（`run_agent_turn`）剪贴进本仓。
- **不**在本仓引入 Agent / 工具执行栈 / `path` 回主仓。
- **不**强制立刻删除 Server 的 `crabmate chat|repl|tui`（可并行一段时间，再 deprecate）。
- **不**在 P1 追求与现网 TUI 布局像素级一致。

---

## 2. 决策总览

| 项 | 决定 |
|----|------|
| 形态 | **远程客户端**（同 Tauri 壳）：只认 `serve` API |
| 二进制名 | **`crabmate-tui`**（避免与 Server 包名 `crabmate` / Desktop `crabmate-desktop` 冲突） |
| 子命令（终态） | `connect`（探测）· `chat`（单轮/管道）· `repl`（交互行编辑）· `tui`（全屏，M1–M4 已落地） |
| 契约 | crates.io `crabmate` `0.11.0` + `protocol`（与 `frontend` 同一钉点） |
| HTTP 客户端 | `reqwest` + rustls；SSE 解析对齐协议 crate |
| 连接配置 | 复用/对齐 connect 键：`api_base`、Web Bearer；密钥读取与壳**同源**（read-only 回退，见 §4），不写壳槽位。Bearer 在壳侧**按窗口分槽**（`<account>:<label>`），TUI 按「分槽主窗口槽 → 不分槽旧槽」顺序读；多窗口时无法把 `--api-base` 映射到窗口 label，只取主窗口那一份，连别的 `serve` 时用 `--bearer` |
| GitHub | 原生端：钥匙串槽 `github` + `X-CrabMate-GitHub-Token`；无浏览器 Cookie 路径 |
| 审批 | `POST /chat/approval`；TTY 用菜单/读行；`--yes` 对齐 Server `chat --yes` 语义（仅远程放行决策，执行仍在 serve） |

```
crabmate-tui ──HTTP/SSE──► crabmate serve ──► Agent / tools
     ▲                         ▲
     │                         └── 同进程旧 repl/tui（过渡期仍可留在 Server）
     └── crabmate-client 仓发版
```

---

## 3. 仓内布局（拟定）

```text
crates/
  crabmate-connect/     # 已有：probe / Bearer / keyring（壳）
  crabmate-tui-core/    # 新建：API 客户端、SSE 消费、会话/审批、配置
  crabmate-tui/         # 新建：二进制 clap；chat / repl +（后）全屏 tui
```

- `tui-core`：**无** Tauri 依赖，可供测试与未来其它宿主复用。
- 可逐步把 `crabmate-connect` 里与「纯 HTTP 探测」重叠的逻辑抽到共用模块；**不**阻塞 P1（P1 可先在 `tui-core` 内复制最小 probe）。
- 多端（WASM / connect / tui）共用纯逻辑的边界与分期见 [`client_shared_logic.md`](./client_shared_logic.md)（拟建 `crabmate-client-api`）。

> **2026-09**：`crabmate-tui-core` 已并入 `crabmate-tui`（`src/serve/` 模块）；上述「仓内布局（拟定）」为规划期记录，现状以 [`client_shared_logic.md`](./client_shared_logic.md) §2 为准。

禁止：`path = "../crabmate_agent/..."`。

---

## 4. 能力映射（Server 同进程 → 远程）

| 能力 | Server 现状 | 远程 `crabmate-tui` |
|------|-------------|----------------------|
| 一轮对话 | `run_agent_turn` | `POST /chat/stream`（主路径）或 `/chat` |
| 断线续传 | TUI SSE mirror | 注 3（见文末） |
| 审批 | 进程内 dialoguer | SSE 控制面 + `POST /chat/approval` |
| 回合取消 | 进程内中断 | Ctrl+C → `POST /chat/stream/{job_id}/cancel`（job 取响应头 `x-stream-job-id`；旧 serve 无路由时降级为本地中断） |
| 斜杠 /skills | 同进程 | `GET /skills`（与 `/` 补全菜单同一份缓存） |
| 工作区 | 本地 path | `POST /workspace`、`GET /workspace/...` |
| 会话列表/分支 | SQLite 同库 | `/user-data/.../sessions`、`POST /chat/branch` |
| 模型密钥 | 本机 keyring → 回合注入 | 每轮请求体 `client_llm.{api_key,model,api_base}`（同 WASM UI 设置子集）；CLI/env 提供，缺省时 read-only 回退壳钥匙串 |
| GitHub token | 现已请求作用域 | 头 `X-CrabMate-GitHub-Token` |

> **HTTP / SSE 超时预算（TUI 侧）**：建连 10s、非流式请求（health / 审批 / JSON API）30s、取消 5s（`src/serve/client.rs`、`src/serve/json_api.rs`）；`/chat/stream` **不设**请求级总超时（长回合会被掐断），改由字节级空闲上限 90s（≈ serve `KeepAlive` 6 个心跳）判定 NAT / 代理黑洞，并在已拿 `x-stream-job-id` 时按上表「断线续传」自动续流（`src/serve/chat_stream.rs`）。**读到 EOF 不等于回合完成**：只有终态帧（`RUN_FINISHED` / `RUN_ERROR`）能宣布完成，没见到就按读失败处理（有 job 句柄时给 `InterruptedStream` 去续流）——与 Desktop 的 #780 是同一条不变量，TUI 这一侧由 #782 补上。
> 两端空闲数不同是故意的：TUI 只数**字节**（90s，注释帧也会重置），Desktop 另有一条「久无 `data:` 负载」的回合级兜底（按服务端默认 3600s，见 `frontend/src/api/chat_stream/body_reader.rs`）。

> **模型密钥 / Web Bearer（CLI/env + 壳钥匙串回退，P3 已落地）**：`crabmate-tui chat|repl` 支持 `--llm-api-key` / `--llm-model` / `--llm-api-base`（env 沿用 serve 侧模型 env 名：`CM_API_KEY` / `CM_MODEL` / `CM_API_BASE`），有任一非空时随 `POST /chat/stream` 发送 `client_llm.{api_key,model,api_base}`，语义同 WASM UI「设置 → API 密钥/模型」——供 bearer 鉴权且服务端未设 `API_KEY` 的 serve（如个人云）使用；密钥仅存进程内、不落盘。`--bearer` 仍是 Web Bearer（≠ 模型 API_KEY）。**`--bearer` / `--llm-api-key`（或对应 env）缺省时**，TUI read-only 回退读取桌面壳已写入同一系统钥匙串（service
> `com.crabmate.credentials`）的槽位：`tauri_connect_web_api_bearer` / `tauri_client_llm_api_key`，不写壳槽位；`--no-keyring` 关闭回退（无条目或钥匙串不可用时静默跳过）。

---

## 5. 分期

| 阶段 | 交付 | 验收 |
|------|------|------|
| **P0** | 本文档；命名与边界共识 | 与 AGENTS / 路径 A 无冲突 |
| **P1** | `crabmate-tui`：`chat` 单轮 + Bearer + `/chat/stream` 文本输出 | 对本地 `serve` 跑通一轮；CI 可选 smoke |
| **P2** | 交互 `repl`（reedline 或最小行编辑）+ 审批 TTY + 会话 id 续聊 | 非白名单命令可审批；Ctrl+C 干净退出 |
| **P3** | 工作区/会话斜杠子集与 WASM 设置对齐的常用操作 | `/workspace`、列会话等 |
| **P4** | 注 1（见文末「表格长备注」） | 注 1（见文末「表格长备注」） |
| **P5** | 文档 / `.deb` 安装说明；Server 侧标注同进程 CLI「过渡 / deprecate 窗口」 | **已落地**：README 双语安装/用法同步；Client `make tui-release` 产出仅二进制的 `crabmate-tui_*.deb`（无图标、无配置；v* tag 的 GitHub Release 亦附带）。Server 侧「过渡窗口」标注为**主仓事项**（见 §8） |

**建议开工顺序**：P1 → P2；P4 可与 P3 并行但不要阻塞 P2。

---

## 6. 风险

| 风险 | 缓解 |
|------|------|
| 与 Server `crabmate` 二进制名冲突 | 固定 `crabmate-tui` |
| SSE/审批语义漂移 | 钉契约 tag；复用协议 crate；对照 WASM `chat_stream` |
| 用户期望「一条命令无 serve」 | README 写明须先 `crabmate serve`；个人云场景连远程 URL |
| 范围膨胀（复刻全部斜杠） | P1–P2 只保证对话+审批；其余按使用频率加 |
| 双实现维护（旧同进程 + 新远程） | Server 文档标明官方终端迁 Client；旧入口给迁移期 |

---

## 7. 已拍板

| 项 | 决定 |
|----|------|
| 策略 | **B：远程 CLI/TUI 进 Client 仓** |
| 同进程 Agent CLI | **不**迁入；Server 可暂留 |
| 执行权威 | 仅 `serve` |
| 下一步 | P4/P5 已收尾：M1–M4、设置面板 W1+W2+W4（W3 后置项未落地）、README 双语与 `.deb` 发版均落地；后续按使用频率迭代；Server 侧标注同进程 CLI 过渡窗口（§8） |

---

## 8. 非本仓事项（Server）

- 文档：官方矩阵增加「Terminal remote client」；CLI/TUI 同进程改为「过渡」。
- 日后：`crabmate tui|repl` help 指向 `crabmate-tui`；再定删除时间表。

---

## 9. 已收口的缺口（issue #844 已做）

全屏 `tui` 的 `/resume` 落地时复核出的两处遗留，均**不阻塞**用法；两条都在 issue #844 里做完了（留档备查）：

1. **传输中断不再丢 `conversation_id`**。`TermError::InterruptedStream` 带上 `conversation_id`（取自响应头，
       见 [`serve/chat_stream.rs`](../../crates/crabmate-tui/src/serve/chat_stream.rs) `stream_read_error`），
       worker 的 `split_turn_result` 把它接回 `ChatStreamOutcome` —— 首轮中断也照样绑上会话，不必等下一条消息。
2. **全屏自动续流**。worker 的 `run_turn_job` 补了与文本模式同源的重试循环（`AUTO_RESUME_MAX_ATTEMPTS` /
       `AUTO_RESUME_BACKOFF` 从 `turn.rs` 共享，不各写一份）；退避期间用户已请求取消就不再重开
       （`StreamCancel::cancel_requested`）。「正在重试」**不新增**状态栏形态 —— transcript 落一行系统提示
       （`流中断，自动续流 n/2（job … · seq …）`），次数用尽后仍留 `/resume` 这个手动出口。

---

## 10. Web Bearer 的来源与 401 归因

`serve` 的受保护路由（`/chat*`、`/user-data/*`、`/workspace*` 等）在配置了 `web_api_bearer_token` 时要求 `Authorization: Bearer` 或 `X-API-Key`，而 **`/health` 不校验**。所以「`/connect` 探测通过、随后拉会话列表 401」是可能状态，不是矛盾 —— 排查必须从鉴权头出发，而不是从连通性出发。

**取值顺序**（`crates/crabmate-tui/src/shell_keyring.rs`）：

1. 显式 `--bearer` / `CM_WEB_API_BEARER_TOKEN`（`--no-keyring` 或显式空串会关闭回退）；
2. 桌面壳的按窗口分槽 `tauri_connect_web_api_bearer:main`；
3. 分槽前的裸槽 `tauri_connect_web_api_bearer`（只对从未跑过分槽桌面版本的安装有效）。

账户名拼接只有一份（`crabmate_client-api::secrets::scoped_bearer_account`），桌面壳写、TUI 读共用 —— 两处各写一遍 `format!` 就会回到 #394 那个「桌面能用、TUI 401」的形态。已知边界：TUI 无法把 `--api-base` 映射到窗口 label，多桌面窗口时只能拿到主窗口那份。

**归因口径**（`src/serve/error.rs` / `src/serve/client.rs`）：

- 非 2xx 先按 JSON 错误体取人读文案与稳定 `code`，渲染成 `<CODE>: <message>`；扁平 `{code, message, request_id}` 与嵌套 `{error: {code, message}}` **分开取**、不互相回退（两种 `code` 语义不同），取不到才回落 `HTTP {status}: <截断 body>`。
- 401 **且本连接没有 Bearer** 时，再补一句成因（`--bearer` / 环境变量未提供、钥匙串槽未命中）。带了 Bearer 的 401 不补：那是「有凭据但不匹配」，下一步动作相反。
- 钥匙串探测的命中槽名与「全部未命中」都写一行 stderr；但全屏 `tui` 占用 alternate screen，那行读不到 —— 所以结论性的成因必须落在错误文案里，这也是本条与 §9 那些「只在 stderr 提示」的做法不同之处。

## 表格长备注

长内容从表里移出：表格单元格内不能折行。

### 注 1 · **P4**

实验性 `tui`（ratatui）：流式 transcript + 状态行 + 左栏会话 + 多行底栏输入（**M1 已落地**）；左栏会话 + 状态行联动（**M2 已落地**）；审批浮层 / thinking 折叠 / 工具行摘要 / 滚动搜索 / 多行输入（**M3 已落地**）；工作区目录树浏览（**M4 已落地**：右栏仿 Desktop 默认显示；目录树聚焦时可按 p 从项目池选择/切换工作区）；只读文件视图（**M4 已落地**：`/editor [--md|--src] [<相对路径>]` 把聊天列切成只读文件视图、`/chat`（或输入框为空时 `Esc`）切回，视图开着时目录树 `Enter` 改为打开该文件而不是插路径；源码视图有行号 + 制表位展开；`.md` / `.markdown` 默认改走 **markdown 预览**（无行号栏 ——
围栏行不上屏、代码块插语言标签、连续空行折叠、一行源码可能折成多物理行，行号只会指错地方；复用聊天区的 `assistant_styled` → `wrap_styled_rows` → `styled_row_spans`，缓存按宽度 + 主题 + 内容版本失效、滚动按物理行计数；超过 4 000 源码行只渲染前 4 000 并在提示行说明；链接保留样式但暂不可点；`--src` 强制源码、`--md` 对任意文件强制预览），鼠标滚轮（一格 3 行，指针在聊天列时滚的是文件而不是被遮住的
transcript）、`PgUp`/`PgDn` · `Alt+↑/↓` · `Ctrl+Home`/`Ctrl+End` 滚动；`Ctrl+F` 是**文件内**查找（只搜当前这个文件，与聊天区搜 transcript 的 `/find` 两份状态互不影响：`Enter`/`Shift+Enter` 跳下/上一处、`Esc` 只关查找不退视图，有正文时提示行常驻「第 n / N 处」或「无匹配」，源码视图按源码行定位、md 预览按折行后的物理行定位）、`Ctrl+Y`（或 `/copy path`）把当前文件的**相对路径**送进剪贴板（内容仍走终端原生选择）、多 lane 时文件名行后补 `lane <名字>`（单 lane 省掉，恒等于当前这条；模式标签 `· 源码` / `· md 预览` 也在那一行，不再有第二行标题）；状态跟 lane 走并按 `ws_generation`
丢弃过期回包，切工作区不会把别人的文件画在当前标题下；只读，不做保存）；设置面板（**W1+W2+W4 已落地**：`/settings` / F6 打开**全屏设置页**，分区为外观（`theme`）/ 模型（模型名 / API Base（网关预设下拉 + 自定义 URL）/ 温度 / 上下文长度 / 思考模式 / API 密钥）/ 会话（Agent role / 会话模式 / 只读工具缓存开关），三层显示并合并保存到 serve user-data，密钥写本机钥匙串；**W3 后置项未落地**：MCP 全局开关 / `tool_timeout_secs`、Session SQLite 开关，见
[tui_settings_panel.md](./tui_settings_panel.md)）
只读视图里按这些**改文件**的 vim 键会直接进编辑态，不必先 `/editor --edit`：`i` `a` `I` `A` `o` `O` `s` `S` `C`（落 Insert）、`x` `X` `D` `~` `J` `r<c>` `dd` `Delete`（留 Normal）、`y` `p` `P`（行寄存器）、`:`（开命令行，`q` / `wq` 可用）；`begin_edit` 那几道门照样拦（没开文件 / 还在读 / 读取失败 / **已截断**），拦下的原因写在底部读数。

`Insert` 的 `Esc` 回 `Normal`，`Normal` 的 `Esc` 回只读（与 `:q` 同一条路，有未保存改动时被拦下并提示）；`h` `j` `k` `l` `w` `b` `e` `^` `0` `$` `G` `gg` 这些纯移动**不进**编辑态：只读源码视图有一枚 vim 光标（`nav`，画成反色一格，视口跟着滚），进的仍是「要改文件」那批键。

编辑态（Normal）的移动与改键：`w` `b` `e` 按词（词 = 空白 / 词字符 / 标点三类里的同类连续串，跨行 `w` 落下一行行首、`b` 落上一行末字）、`^` 到行首第一个非空白、`f<c>` / `t<c>` 落到行内下一个目标 / 它的前一格（找不到就不动）；数字前缀重复（`3j` / `2x` / `2dd` / `3G` / `2gg` / `2fb`、`20l` 越界由光标夹取收住；`0` 只在**没敲计数**时才是「到行首」）。`yy` / `dd` 写**一个**无名行寄存器，`p` / `P` 把整行贴到当前行下 / 上方（`n` 遍；寄存器空只在底部给一句提示，不改文本、不标脏；`yy`
自身也不标脏）——只按行，不做字符级粘贴、不做多寄存器 / 命名寄存器。词移动与只读光标共用同一份词边界（`editor_edit_motion`），只读态不接计数与 `f` / `t`（那要半个命令的状态，属于编辑内核那一份）。

`dirty` 的基线是**发出去那份**：`:w` 往返期间又改的笔数不会被清成已保存；`:wq` 退回只读后底部读数仍留一句 `已保存`。`u` 撤销（改动前原文压栈，上限 100 条；撤回原样后脏标自己落回）。`/` 开查找、`n` / `N` 跳下一处 / 上一处（`Ctrl+F` / `Enter` / `Shift+Enter` 的别名，只在只读态与编辑态 Normal 认，Insert 里 `/` `n` 就是字符）。底部读数行常驻模式：只读态 `-- 只读 --`、编辑态 `-- NORMAL --` / `-- INSERT --`（带 `行:列`、`已修改`、`:w 保存` 等）。

### 注 2 · **P5**

TTY 全屏可用；非白名单命令浮层审批（Esc=拒绝；Ctrl+E 展开看完整命令，展开后 ↑/↓、PgUp/PgDn、Home/End 滚动）；长对话可滚动（会话有更早历史时 `/older` 按 `before_index` 前插更早页，80 条/页，不清屏；已在顶部时新页保持贴顶，滚到顶再按 PgUp 会自动续翻）；多行可编辑发送（Alt+Enter 换行；粘贴整段文本经括号粘贴一次落进输入框，`CM_TUI_PASTE=off` 可关）；输入 `/` 弹出补全菜单（内建命令 + `GET /skills` 的 skill；↑↓ 选择 · Tab/Enter 补全 · Esc 关闭，候选为空时底部说明 skill 为何缺失）；左右两栏的列宽可按住分隔线拖拽调整，宽度记在**本机**（`$XDG_STATE_HOME/crabmate/tui-panes.json`，`CM_TUI_PANES_FILE`
可覆盖路径，见 #407）；窄终端（<120 列）自动隐藏左右栏；Ctrl+W 聚焦右栏工作区目录树（↑↓ 选择 · Enter 展开/收起或把文件相对路径插入输入框 · → 只展开 · ← 收起/回父 · Home/End/PgUp/PgDn 跳转翻页 · r 刷新并保留展开态（子列表重载后光标归位） · w 回会话 · 鼠标点击/滚轮同样可用，`CM_TUI_MOUSE=off` 关闭鼠标捕获；窄栏下文件名做**中段省略**（保留开头与扩展名，深层目录不再只剩
`…xx.rs`），光标行画不全时底部提示行改显示该行的完整相对路径）；左栏会话列也支持鼠标：单击某行即选中并切换（与 Enter 同一条 `use_selected`，所以回合进行中照样拒绝、未绑定的行照样给提示），点标题行 / 底部提示行只切焦点，点本栏任意处会作废待确认删除（删除本身是 `Delete` 先确认、`Shift+Delete` 免确认，在途回合拒绝）；滚轮**不碰会话列表**（列表窗口跟着选中行走，滚起来只能表现成「改选中」，而选中即切换），仍是滚 transcript；工作区目录树聚焦时按 p 从服务端项目池选择/切换（未设置=选择，已设置=切到另一项目）；多 serve 时 `--connect name=url` 追加连接，左栏下半列出全部连接（单条也显示），`Alt+←/→`
或点击行切换视图
### 注 3 · 断线续传

传输层中断（`TermError::InterruptedStream`，已拿到 job 句柄）时**自动续流**：`chat` / `repl` 自动重发 `stream_resume:{job_id,after_seq}`，上限 2 次、退避 `0.5s × 第 n 次`（`src/turn.rs`）；用尽后仍可 repl `/resume` 手动续（job 取响应头 `x-stream-job-id`；cancel 已送达的回合不可续，cancel 未送达时 job 可能仍在跑、仍可续）。全屏 `tui` **不自动续流**（事件循环里没有重试循环），但同样可 `/resume` 手动续：断点在 `tui_mode/resume.rs` 里按同一规则保留（传输中断，或 Ctrl+C 且 cancel 未送达），续流时复用普通回合的 `ChatStreamOptions` 装配、只多一个 `stream_resume`，且不重发用户消息那一行；切会话 /
`/conv new` 会作废断点（transcript 已换）
