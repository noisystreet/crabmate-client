# CrabMate E2E Tests

> **权威仓：本仓（crabmate-client）**。主仓 Server 不再维护 Playwright。

基于 Playwright 的端到端测试，覆盖前端 Web UI 的核心交互路径。

## 定位

本目录是**唯一**的自动化 E2E：页面行为（布局 / 流式渲染 / 设置页 / 分页…）都在这里跑 —— headless Chromium + 外部纯 API `crabmate serve`，随 PR 门禁（`.github/workflows/e2e-playwright.yml`）。

> **Victauri 已摘除（#152 / #548）**：原来的 54 个 Victauri 用例全是页面行为（0 个调用 Tauri IPC），却跑在最贵的 runner 上（编译 Tauri + 映射 WebView + xvfb）。已迁入本目录（Wave 1–5）：`status-bar` / `visible-messages` / `prefs-theme` / `session-crud` / `settings-page` / `keyboard-scroll` / `sse-control` / `ui-layout` / `user-data-api` / `turn-layout` / `side-toolbar` / `scroll-send` / `conversation-pagination` / `settings-model-registry`；`victauri-plugin` / `victauri-test` / nightly workflow / 临时 capability 注入一并删除。
> 三类**不**在这里跑：**壳能不能起来** → `scripts/smoke-desktop-shell.sh`（xvfb + 外部 serve；判据是壳进程存活 + 无 startup failed + 出现 WebKit 子进程）；**钥匙串往返** → `crates/crabmate-connect` 的 keyring 单测（内存后端，`cargo test` 里真做写入 → 读回）；**真实模型** → `specs/real-llm-*.spec.ts`（需 `API_KEY`，不进 CI）。
> `conversation` / `pagination` 迁入后**不再需要 `CM_E2E_FIXTURES=1`**：`mock-conversation-pagination.spec.ts` 用 `page.route` 按 query 造分页响应；`GET /conversation/messages` 的响应形状（全量 / `limit` 截尾 / `before_index` / 404）归 Server 仓集成测试。
> 已**删除**（测试对象已不存在，非迁移）：`victauri_ide_layout`（入口 testid `layout-mode-toggle` / `ide-layout-root` 随 UI 重构消失）与 `victauri_turn_layout` 的多工具用例（需按 AG-UI V2 时序重写）——因此 IDE 往返与多工具交错目前**没有自动化覆盖**。

## 前置条件

```bash
# 本仓根目录
make frontend
export CM_WEB_STATIC_DIR="$PWD/frontend/dist"

# 启动纯 API Server（同级主仓或 PATH 中的 crabmate；默认纯 API，不传 --with-web）：
#   ../crabmate_agent 下: cargo run -- serve
# UI 由客户端自托管 crabmate-web（本仓 web-host/）托管。
# 或一键：./scripts/e2e-playwright.sh（自动起 serve + crabmate-web）
```

## 快速开始

```bash
# 推荐：一键（会起纯 API serve + crabmate-web 托管 UI + 跑测试）
./scripts/e2e-playwright.sh

# 或手动（serve 纯 API + crabmate-web 已在跑、dist 已就绪）
cd e2e
npm ci
CRABMATE_API_BASE=http://127.0.0.1:8080 \
  no_proxy=127.0.0.1,localhost \
  npx playwright test
```

> 页面由 `crabmate-web`（默认 `127.0.0.1:4173`）托管，API 走 `CRABMATE_API_BASE`
> 指向的纯 API `serve`。脚本自动起两者并在 `CM_WEB_CORS_ALLOWED_ORIGINS`
> 放行 web Origin；手动跑时请自行配置（`serve` 启动前设
> `CM_WEB_CORS_ALLOWED_ORIGINS=http://127.0.0.1:4173`）。

### 常用选项

```bash
# 列出所有测试
npx playwright test --list

# 运行 mock SSE 回归测试（CI 中的标准模式）
npx playwright test specs/mock-overlay-timing.spec.ts

# 运行真实 LLM 测试（测试进程请显式设置 API_KEY；或壳钥匙串已有密钥）
npx playwright test specs/real-llm-*.spec.ts

# 运行单个用例（按名称过滤）
npx playwright test --grep "final_response"

# 显示浏览器窗口（调试用）
npx playwright test --headed

# 查看测试报告
npx playwright test --reporter=html
npx playwright show-report playwright-report/
```

## 目录结构

```
e2e/
├── package.json           — npm 项目配置（@playwright/test）
├── playwright.config.ts   — Playwright 配置（baseURL, 超时, reporter）
├── .gitignore
├── fixtures/
│   ├── diagnostics.ts     — 扩展 test：失败时附 console / pageerror（spec 的 test 从这里导）
│   ├── app_fixtures.ts    — 应用级 fixture：`seed(sid, opts?)` + 自动 Web API bearer（diagnostics 在它之上 extend）
│   ├── chat_page.ts       — Page Object `ChatPage`（`chat` fixture）：状态栏 / 正文列 / 输入框 / 发送键 + `send` / `openSession` / `expectReady`
│   ├── helpers.ts         — 公共辅助的**入口 barrel**（只 `export *`；spec 照旧只认它）
│   ├── api.ts             — serve API 基址 / Web Bearer / `#…` 交接 URL（handoff 键读 golden）
│   ├── session.ts         — seedSession / openSessionInRail / sendMessage
│   ├── sse_mock.ts        — installChatStreamRoute（/chat/stream 唯一入口）/ installMockSse / installDelayedMockSse / waitForMockSseDone
│   ├── wait.ts            — 通用 DOM 等待原语（waitForDomQuiet / waitForText）
│   ├── real_llm.ts        — 真实 LLM 凭证解析 / 模型端点 `resolveRealLlmEndpoint` / setupRealLLMSession* / waitForHealth / waitForReadyWhileApproving
│   ├── http.ts            — 改真实响应里的个别字段（route.fetch，不手写整份 mock）
│   ├── session_assertions.ts — 会话双写 / 导出一致性断言
│   ├── style.ts           — 读计算样式（断言颜色 / 尺寸的唯一入口）
│   ├── testids.ts         — `TESTID` 表：data-testid 的单一来源（spec 不许再写字面量）
│   ├── sse.ts             — SSE 帧构造器（信封 + 帧体 + 三种剧本）；spec 不再手写帧文本
│   ├── flicker_harness.ts — `mock-tui-stream-flicker` 的页面内闪烁监控 harness（`addInitScript` 脚本，**自包含**）
│   ├── statusbar_context.ts — 状态栏上下文芯片的读数解析 + `tiktokenPromptTokens` 快照的 SSE 装配
│   └── commentary_order.ts — 「旁白 vs 工具」三种时序的 SSE 剧本 + DOM 顺序采样器（`section.chat-tui-turn` 下标）
└── specs/
    ├── mock-overlay-timing.spec.ts  — mock SSE 回归测试（CI 运行）
    └── real-llm-zero-tool.spec.ts   — 真实 LLM 终答验证（本地运行）
```

## 测试编写指南

### 添加新测试

1. 在 `specs/` 下创建 `*.spec.ts`
2. 引入 `fixtures/helpers.ts` 中的辅助函数（它是 **barrel**：实际按域拆在 `api.ts` /
   `session.ts` / `sse_mock.ts` / `wait.ts` / `real_llm.ts`。新 helper 落对应域的模块，
   并在 `helpers.ts` 补一行 `export *` —— 别把 barrel 养回几百行的杂物间）。
   **seed 走 fixture**：测试回调解构 `async ({ page, seed })`，正文 `await seed(SID)`
   （要绑服务端会话 / 预置 messages 之类就传 `seed(sid, { session: {...} })` —— **别在页面载入后**
   自己 PUT `/user-data/workspaces/current/sessions`：SPA 有 400ms 防抖**整表**回写，会把你的桶盖回
   它内存里那份旧列表；mock 路由也要在 `seed` 之前装好，因为 `seed` 里绑着一次导航）
   （= `seedSession(page, sid, opts)`，`page` 由 fixture 绑定；模块级辅助函数仍调
   `seedSession(page, …)`）。`page` 的 Web API bearer 头由 `app_fixtures.ts` 的自动 fixture 加，
   不用自己调 `applyWebApiBearerHeaders`
3. `test` / `expect` 从 `../fixtures/diagnostics` 导入（失败取证 fixture 挂在那个 `test` 上；
   从 `@playwright/test` 导 `test` 会静默丢 console，门禁 `check-e2e-diagnostics-import` 会拦）。
   `type Page` / `Route` 这类类型导入照旧从 `@playwright/test` 取
4. SSE mock 帧用 `fixtures/sse.ts` 的构造器（`frame(id, body)` / `frameSeq` / `frameAt` /
   `numbered` / `custom` / `toolCall*`，整轮剧本用 `zeroToolTurn` / `toolTurn` /
   `thinkingTurn`），**不要**再手写 `'id: N\ndata: {...}\n\n'` —— 帧体按类型取
   `delta(text)` / `textMessageContent(text)` / `json({...})` / `runFinished()` /
   `runError({...})` / `toolCall*()`。门禁 `check-e2e-custom-type` 与 `check-e2e-sse-literal` 都会拦。
   字段形状以仓根 `fixtures/sse_ag_ui_golden.jsonl` 为准，由 `specs/sse-fixture-shape.spec.ts` 核对
5. 选择器：**优先 `getByRole(role, { name })`**（按钮 / 对话框 / 输入框都有 role，测的是用户与
   读屏器看到的东西）；没有稳定 role 时用 `TESTID` 表（`fixtures/testids.ts`）——
   `page.getByTestId(TESTID.statusBar)`，**不要**再写 `getByTestId("status-bar")` 这种字面量
   （门禁 `check-e2e-testid-literal` 会拦）。表里没有的名字加到 `testids.ts`（键 = camelCase(testid)）。
   **高频的那几个**（状态栏 / 正文列 / 输入框 / 发送键 / 滚动容器 + `send` / `openSession`）
   直接用 `chat` fixture（`fixtures/chat_page.ts` 的 `ChatPage`）：`await chat.send("你好")`、
   `await chat.expectReady()`、`expect(chat.scroller).toContainText(…)`；一次性的定位仍写
   `TESTID.x` —— 别再往 PO 里堆（它只收高频稳定的那几个）
   注意：`page.evaluate` / `waitForFunction` / `addInitScript` 的闭包在**浏览器**里跑，拿不到
   模块 import —— 那里写 `TESTID.x` 会 `ReferenceError`，所以页面内写字符串（或把值当参数传进去）

### 公共辅助函数

```typescript
// 创建空会话并加载页面
await seed('s_e2e_my_test');   // 测试回调解构 { page, seed }；seed = seedSession(page, …)

// 发送消息
await sendMessage(page, '你好');

// 拦截 /chat/stream POST 返回 mock SSE
await installMockSse(page, sseBody);

// 终端判断
await expect(page.locator('[data-testid="chat-messages-scroller"]'))
  .toContainText('期望文本', { timeout: 5000 });
```

### Mock SSE 协议格式

前端使用 **AG-UI（V2）** 协议解析 SSE。事件格式：

```json
// 正文相开始（相当于 V1 assistant_answer_phase）
{"type":"CUSTOM","customType":"assistant_answer_phase"}

// 正文增量（纯文本也可直接放到 data 行）
{"type":"TEXT_MESSAGE_CONTENT","delta":"回复内容"}
// 或纯文本：
data: 回复内容

// final_response（timeline_log 类型）
{"type":"CUSTOM","customType":"timeline_log",
 "data":{"kind":"","title":"final_response","detail":"内容"}}

// 工具调用
{"type":"TOOL_CALL_RESULT","toolCallId":"t1","content":"输出",
 "metadata":{"name":"read_file","ok":true}}

// 流结束
{"type":"RUN_FINISHED"}
```

**必须的响应头**：

```
content-type: text/event-stream; charset=utf-8
x-conversation-id: e2e-conv
x-stream-job-id: 1
```

完整示例见 `specs/mock-overlay-timing.spec.ts`。

## 真实 LLM 测试

`specs/real-llm-*.spec.ts` 需要真实 LLM 后端，不在 CI 中运行。

### 密钥解析

模型密钥（`client_llm`，≠ Web Bearer）优先级：

1. 环境变量 **`API_KEY`**（明文；经 `__CRABMATE_E2E_CLIENT_LLM_KEY` 注入页面，水合进内存）
2. 本仓根 `config.toml` / `.agent_demo.toml` 的 `[agent].api_key`（仅本地、勿提交）
3. 壳环境：本机钥匙串 / Android Keystore 已有 `client_llm`（产品路径；浏览器 Playwright 无钥匙串时用第 1 项）

若 `serve` 启用了 Web API Bearer，请额外导出 **`CM_WEB_API_BEARER_TOKEN`**（与设置页「Web API 共享密钥」同一串）。助手会：

1. 用 Playwright `extraHTTPHeaders` 给页内 `fetch` 加 `Authorization`（写 prefs / llm-overrides）
2. 经 `#cm_web_api_bearer=` 交接进 WASM 鉴权层（对话流等走前端封装）

否则 `/user-data` 会 401 并可能导致 setup 失败。

无模型密钥（环境/TOML/钥匙串皆无）时用例 `test.skip`。

### 模型端点（换模型跑）

`api_base` + `model` 只有一处口径：`fixtures/real_llm.ts` 的 `resolveRealLlmEndpoint()`，它读
`CRABMATE_E2E_LLM_API_BASE` / `CRABMATE_E2E_LLM_MODEL`，缺省 DeepSeek
（`https://api.deepseek.com` + `deepseek-v4-flash`）。**所有** `real-llm-*` 用例都吃这两个 env
（`setupRealLLMSession*` 的缺省已经接上它），所以换模型就是设 env 跑同一份用例：

```bash
API_KEY=… CRABMATE_E2E_LLM_API_BASE=https://your-gateway/v1 CRABMATE_E2E_LLM_MODEL=your-model \
  no_proxy=127.0.0.1,localhost,your-gateway \
  ./scripts/e2e-playwright.sh specs/real-llm-thinking-echo.spec.ts
```

**思考模式**同样是 env：`CRABMATE_E2E_LLM_THINKING_MODE=on|off`（缺省 `off`，口径
`resolveRealLlmThinkingMode()`）。有些模型**不允许关闭思考**（`glm-5.4` 的网关直接 400
`Model does not support disabling thinking. Please use low, high, or max.`），这时用默认
`off` 的用例整轮失败、只能干等到就绪超时（看着像卡住），跑它们要设 `=on`。
`real-llm-thinking-echo` / `real-llm-first-answer-no-duplicate` 自己显式传 `thinkingMode: "on"`，
不受这个 env 影响。

spec 里不许再写这两个默认值、也不许自己读那三个 env（门禁 `check-e2e-llm-endpoint`）——
过去只有 2 个 spec 读 env，其余 7 个把 DeepSeek 写死在缺省调用里，换模型时一半用例照旧打到
`api.deepseek.com`，看着像产品坏了。`no_proxy` 记得带上你自己的 `api_base` 域名（后端调
LLM 别走代理），本地 `serve` 的端口若被占用还要设 `CRABMATE_PORT` / `CRABMATE_WEB_PORT`。

### 本地运行

```bash
# 确保后端运行：纯 API serve + crabmate-web 托管 UI（一键：./scripts/e2e-playwright.sh
# 或手动起两者；跨 Origin 时设 CRABMATE_API_BASE + serve 的 CM_WEB_CORS_ALLOWED_ORIGINS）
# 钥匙串已有 client_llm 时可不必 export API_KEY
# 若启用 Web Bearer：
#   export CM_WEB_API_BEARER_TOKEN='…'
no_proxy=api.deepseek.com,localhost,127.0.0.1

cd e2e && npx playwright test specs/real-llm-*.spec.ts

# 三轮滚动用例另需显式开关：
REAL_LLM_E2E=1 npx playwright test specs/real-llm-three-turn-scroll.spec.ts
```

### 编写约定（新增 / 修改 spec 前必读）

以下三条来自 Issue #678 的复盘：三个 spec 长期脱管，根因都不是「产品坏了」，而是断言与
产品口径脱节。

1. **颜色 / 尺寸断言先问「这块像素是哪个属性画的」。** 用 `radial-gradient(...)`、伪元素或
   覆盖层绘制的元素，其 `background-color` 恒为 `transparent`，拿它去比设计 token 永远不成立。
   读样式统一走 `fixtures/style.ts` 的 `readComputed`；写「不等于某值」时**同时排除 transparent**，
   否则 `not.toBe(...)` 会假通过。
2. **环境给的值一律由 spec 显式注入。** 上下文窗口、origin、bearer 都是被测输入的一部分：
   改写真实响应走 `fixtures/http.ts` 的 `stubJson`（`route.fetch()` 后只改被测字段），匹配器用
   精确 pathname —— `**/status*` 会把 `/status-<hash>.css` 一起拦下。`stubJson` / `page.route`
   都必须在首次导航（`seedSession` 内部就 `goto`）**之前**注册。只关心读响应时用
   `stubJson(..., { method: "GET" })` 限定方法：同一条路径上的 PUT（前端回写偏好）会在测试
   收尾时仍在飞，让 handler 的 `route.fetch()` 抛 `Test ended`，表现为
   `1 error was not a part of any test` 并让整个 job exit 1（`stubJson` 已对此兜底，但能限定就限定）。
3. **mock spec 失败就修，不要用 `test.skip` 掩盖。** 环境差异（serve 版本落后、旧 DTO 缺字段）
   写进 `expect` 的失败信息，让人一眼看出是版本而不是渲染；确实无法在本机跑的真实模型用例才
   skip，且必须带原因 —— `scripts/check-e2e-skip-reason.sh` 会拦裸 `test.skip()` 与单参数调用。

### 注意事项

- **持久化验证**：mock SSE 不包含 `conversation_saved` 事件，无法验证消息持久化。持久化 / v2 投影回归由 `specs/mock-hydrate-layout-v2-projection.spec.ts`、`specs/mock-mid-process-commentary-duplicate.spec.ts`（重载后再断言）与 `specs/mock-conversation-pagination.spec.ts`（分页水合）覆盖。
- **第二次 answer_phase**：无 delta 的第二次 `assistant_answer_phase` 后紧跟 `RUN_FINISHED`，可触发 `followup_pending` 在 `on_done` 中处理的路径（PR #678 修复二的精确场景）。
- **状态栏等待**：`[data-testid="status-bar"]` 现位于右列（工作区列）的状态栈内；栈在右列收起时保留 DOM 但视觉隐藏，故只用 `toContainText`（读 textContent，对隐藏元素仍生效）判断流完成。需要 `toBeVisible` / 点击的用例须先展开右列（`seedSession(..., { sidePanelView: "workspace" })`）。
- **选择器偏好**：优先使用 `data-testid` 属性选择器，避免依赖文本或 CSS 类名。
- **TUI 流式闪烁**：`specs/mock-tui-stream-flicker.spec.ts` 用 8ms 采样 + `innerHTML` 钩子检测「正文首次出现后短暂消失」；含 delayed `conversation_saved` → `GET /conversation/messages`（revision+1）竞态。`specs/mock-ready-bubble-stability.spec.ts` 冻结已定稿 `section.chat-tui-turn` 的 `data-tui-msg-id`，断言流式中不消失。
- **助手正文清空再出现**：`specs/mock-assistant-content-blank.spec.ts` 冻结首次出现旁白的 `data-tui-msg-id`；旧 mid 移交后变空可接受，但旁白标记不得整段消失再出现。
- **空助手壳先于正文**：`specs/mock-empty-assistant-shell.spec.ts`
  - 发送后～首 token、工具结果后～下一轮正文：MutationObserver 采样；空 `.chat-tui-body` 的 `chat-tui-turn--assistant.is-loading` 即失败 — TUI 不挂载空 Loading 壳（有 overlay 正文后再出现）
- **工具前旁白恰好一条**：`specs/mock-commentary-no-duplicate.spec.ts` 断言流结束后旁白仍可见且 DOM/持久化恰好一条；并覆盖「上轮已有 commentary」时本轮不得被掏空。
- **晚到旁注（形态 A）**：`specs/mock-late-commentary.spec.ts` 对齐金样 `late_commentary_delta_after_tool_call`：工具先于旁白 delta，断言旁白仍在锚定工具之前且恰好一条。
- **流中顺序：描述先于工具**：`specs/mock-commentary-before-tool-order.spec.ts`
  - 旁白先到 / 中间过程第二步：防回归（当前绿）
  - **晚到旁白**（工具 SSE 先于 delta）：MutationObserver 采样；若出现「工具在上、旁白在下」则失败 — 锚点工具已存在时 open 旁白 upsert 到工具前（勿挂 loading 尾）
- **中间过程旁白不双写**：`specs/mock-mid-process-commentary-duplicate.spec.ts` 按 `chat_export_20260729_210001.md` 多工具时序；**流中采样**（每段旁白出现后 + 工具可见后再断言 DOM 恰好 1）；**就绪瞬间**（不等 hydration）断言 DOM / 持久化 / 导出形段各恰好 1；**重载后再断言**恰好 1。共享断言见 `fixtures/session_assertions.ts`（`sampleCommentaryStepsDuringStream`）。
- **真实 LLM 就绪瞬间成对双写**：`specs/real-llm-bubble-layout.spec.ts` 在 `waitForStableSessionMessages` **之前**检查相邻助手正文不得完全相同；其后仍比对重载前后 stored 一致（防 hydrate 拆合）。
- **导出会话「分析当前项目」**：`specs/mock-export-analyze-project-flicker.spec.ts` 按 `chat_export_*.md` 时序重放开场白 + `parsing_tool_calls` + 6× `read_file` + 分块长终答，断言助手正文气泡不归零。
- **水合双工具卡夹心**：`specs/mock-hydrate-duplicate-tool-cards.spec.ts` 按 `chat_export_20260808_212552.md`：mock `GET /conversation/messages` 返回空 `assistant.tool_calls` + `role=tool`；legacy 水合不得拆成两张卡，也不得出现「工具 → 终答 → 工具」三明治（工具前无 preamble 时也不应多造解读气泡）。
- **真实红测派生 mock**：`specs/mock-real-tool-bubble-vanish.spec.ts` 回放 `real-llm-tool-bubble-vanish` 的两条时序，共同根因是旁白离开 overlay 后在 canonical 里还没有工具锚点，`project_turn_web_v2` 便投影不出 `turn-commentary-*` 行（详见 `docs/Turn布局设计.md` §14 I15）：
  - **无 START 的 `TOOL_CALL_RESULT`** —— `drain(clear=true)` 掏空 overlay，而 canonical 无该工具步；
  - **`turn_segment_start{beforeToolCallId}` 先于 `TOOL_CALL_START`**（真实 SSE 的实际形态，两者相隔约 475ms）—— `reset_loading_tail_streaming_text` 已清 overlay，pending 旁白要等 `ToolCall` 才被吸收。
- **真实 LLM 工具回合闪没**：`specs/real-llm-tool-bubble-vanish.spec.ts` 用导出同款提示「分析一下当前目录下的源码」+ 迷你 `cpp-demo` 工作区；流中采样正文助手不得归零/闪回。需 `API_KEY` 或本机钥匙串 `client_llm`。
- **工具后无终答不得补空回复诊断**：`specs/mock-tool-only-turn-no-empty-diagnostic.spec.ts` 按「先流正文旁白 → `assistant_answer_phase` 后声明 `parsing_tool_calls` → 工具卡 → 直接 `RUN_FINISHED`」时序（`demote_answer_before_tools` 令 `answer_phase=false`、`delta_chars=0`，尾泡被 dedupe 移除后走 mid 缺失分支）；断言工具卡与旁白均可见、且不得出现 `(无回复：未进入正文阶段)` / `stream_ended=完成` 诊断（Server `Completed` 蕴含本轮必有可见输出）。
- **末轮思考收尾不丢（#715）**：`specs/mock-last-round-thinking.spec.ts` 按 serve 真实时序
  （非首轮只发 `turn_segment_end` + `turn_segment_start{kind:"answer"}`，**不**发 `assistant_answer_phase`）
  回放「工具前 reasoning + 末轮 reasoning + 终答」，断言收尾后末轮思考仍在 `section.chat-tui-turn--think`
  里、且落盘任一 message 的 `reasoning_text` 含它（对应 issue 的「整份会话 0 命中」）。
  对照：`specs/mock-post-tool-thinking.spec.ts` 在工具后多插了一个 `assistant_answer_phase`，把 lane 推成
  `AnsweringPendingFollowupBubble` → 下一个正文 delta 触发 `rotate_loading_segment` →
  `finalize_loading_segment` 顺手把 overlay 的 reasoning 合进 stored 行，恰好绕过了这条 bug（仍在本机清单里）。
- **中断后继续不得零回复**（真实 LLM，本地运行）：
  - `specs/real-llm-stop-then-continue.spec.ts`：长文本流式中点「停止」，再发「继续」，断言新回合有非空正文。
  - `specs/real-llm-stop-during-long-tool.spec.ts`：让模型同步执行 `sleep 120`，在工具卡 ⏳ 运行态点「停止」，再发「继续」。`run_command` 需先绑定工作区（用例自建临时目录并 `POST /workspace`），工具 id 取 `.chat-tui-tool-name` 的 `title` 属性。

### 监控分层（旁白 / 导出）

| 层 | 何时取样 | 查什么 | 主要用例 |
|----|----------|--------|----------|
| 0 流中 | 每段旁白出现后、工具可见后再采 | 已见旁白 DOM count===1；persist 不得 ≥2 | mid-process `sampleCommentaryStepsDuringStream` |
| A 就绪瞬间 | status=就绪后立刻 | 同文旁白 count===1；相邻助手正文不重复 | mid-process、real-llm early |
| B 重载后 | reload + 稳定 | 仍恰好 1；与 A 对比不得「水合才修好」 | mid-process reload |
| C 重载前后一致 | stable → reload → stable | role/is_tool/text 对齐 | real-llm（旧 hydrate 拆合） |
| D 写路径单测 | cargo test | `allow_final_answer` 门控；终答同文移交 | `frontend` `turn_layout` |

## CI 集成

GitHub Actions：本仓 `.github/workflows/e2e-playwright.yml`（PR → `main`；checkout Server 编纯 API `serve` + 本仓编 `crabmate-web` 回环托管 UI）。

**CI 跑哪些 spec 由 `e2e/playwright.config.ts` 决定（排除式）**：`chromium` project =
除 `real-llm-*` 以外的**全部** spec，CI 只写 `npx playwright test --project=chromium`。
workflow 里**不**再维护名单 —— 手写名单曾漏掉 21 个「本机跑绿」的 spec（#776）。
`real-llm-*`（要真实模型密钥）只本机：`npx playwright test --project=real-llm`。

门禁 `scripts/check-e2e-ci-coverage.sh` 反过来盯三件事：排除式还在（`--project=chromium`
+ `testIgnore`）、手写名单没有回来、`scripts/e2e_ci_pending.txt` 没有被重新登记。

门禁 `scripts/check-e2e-no-sleep.sh` 盯固定睡眠：`e2e/**/*.ts` 里 `.waitForTimeout(` 的
**调用**计数必须 ≤ `scripts/e2e_no_sleep_budget.txt` 里该文件的 `max=`（棘轮：只减不增，
清掉一处就把数字改小、清零就删条目；数字大于实际也失败）。要等就等信号 ——
`expect(locator)` / `expect.poll(...)` / `page.waitForFunction(...)` / `waitForText(...)`。

门禁 `scripts/check-e2e-custom-type.sh` 盯**帧的来源**：`e2e/specs/**/*.ts` 里 `customType`
的出现次数必须 ≤ `scripts/e2e_custom_type_budget.txt` 里该文件的 `max=`（同一套棘轮规则；
`specs/sse-fixture-shape.spec.ts` 是核对器，在门禁的 `EXEMPT` 里）。帧要走
`fixtures/sse.ts`；它的形状由 `specs/sse-fixture-shape.spec.ts` 对着
`fixtures/sse_ag_ui_golden.jsonl` 核对（`type` / `customType` 必须命中、字段名 ⊆ 金样字段，
客户端扩展登记在 `ALLOWED_EXTRA`）。

门禁 `scripts/check-e2e-sse-literal.sh` 是上一条的**补集**：`customType` 清零之后，spec 里还散着
不含 customType 的手写帧（纯文本 delta、`TEXT_MESSAGE_CONTENT` / `RUN_FINISHED` / `RUN_ERROR` /
`TOOL_CALL_*`）。它数 `e2e/specs/**/*.ts` 里 `\ndata: ` 这个**手写帧信封**的出现次数，规则同上
（`scripts/e2e_sse_literal_budget.txt`，棘轮；`specs/sse-fixture-shape.spec.ts` 同样在 `EXEMPT` 里）。
帧体按类型取 `delta(text)` / `textMessageContent(text)` / `json({...})` / `runFinished()` /
`runError({...})` / `toolCall*()`。

门禁 `scripts/check-e2e-chat-stream-route.sh` 盯 **mock 入口**：`e2e/**` 里不许再自己写
`page.route("**/chat/stream")`（硬零，无预算文件；实现本身 `fixtures/sse_mock.ts` 除外）。该端点的 mock 只有 `fixtures/sse_mock.ts`
一个入口 —— `installChatStreamRoute(page, script, opts)`：`script` 可以是固定正文、正文数组
（按调用序号取、不足沿用最后一条）或 `(call) => 正文`；`opts` 给 `conversationId` /
`streamJobId`（省略则按调用序号自增）/ `headers`；它自带 SSE 头（含 `access-control-expose-headers`）
并回 `{ posts }` 计数读口。`installMockSse` 就是它的老签名包装（`streamJobId: "1"`）。
fetch 层的分块流式 mock 仍是 `installDelayedMockSse`（不是 `page.route`，不受该门禁约束）。

门禁 `scripts/check-e2e-diagnostics-import.sh` 盯**取证接线**：每个 spec 的 `test` 必须来自
`../fixtures/diagnostics`，且 `e2e/` 里任何 `*.ts` 都不得从 `@playwright/test` 导 `test` ——
失败取证（console / pageerror）挂在那扩展 `test` 的自动 fixture 上，裸导入会静默丢，
且没有任何报错或红灯。

**失败时的 artifact**（`playwright-report`，`if: always()`）：html 报告 + `test-results/`
（失败截图、trace、`console-and-pageerror.txt`）+ `e2e-logs/`（`serve.log` /
`crabmate-web.log`：workflow 与 `scripts/e2e-playwright.sh` 都把两者的 stdout/stderr 重定向
到那里，失败时还会把尾部打进日志）。reporter：`list` + `html` + `github`（PR 内联注解）+
`json`（`test-results/results.json`，flake / 耗时统计的原料）。

本地全量 mock：`make frontend` 后 `./scripts/e2e-playwright.sh`（自动起纯 API serve + `crabmate-web`；或手动起两者后 `cd e2e && CRABMATE_API_BASE=http://127.0.0.1:8080 no_proxy=127.0.0.1,localhost npx playwright test`）。

权威 workflow：`.github/workflows/e2e-playwright.yml`（本仓 UI + checkout `noisystreet/CrabMate` 编纯 API `serve` + 本仓 `crabmate-web`）。

## 故障排除

| 问题 | 原因 | 解决 |
|------|------|------|
| `net::ERR_CONNECTION_REFUSED` | 后端（serve / crabmate-web）未运行 | `./scripts/e2e-playwright.sh`；或外部起纯 API `crabmate serve` + `crabmate-web` |
| 页面能开但 API 404 | 页面（4173）的 `/user-data` 等请求打到了静态 host（未设 `CRABMATE_API_BASE`，页面未带 `#cm_api_base=`） | 用脚本起环境或导出 `CRABMATE_API_BASE=http://127.0.0.1:8080` |
| 跨 Origin 请求被 CORS 拦 | `serve` 未放行页面 Origin | 启动 `serve` 前设 `CM_WEB_CORS_ALLOWED_ORIGINS=http://127.0.0.1:4173` |
| 测试超时 20s+ | 状态栏卡住或 SSE mock 未生效 | 检查响应头是否包含 `x-conversation-id` |
| `waitForFunction` timeout | 终答内容未出现 | 确认 SSE 使用 AG-UI V2 格式 |
| proxy 干扰（浏览器） | 环境变量 `http_proxy` 使浏览器无法访问本地后端 | `no_proxy=127.0.0.1,localhost` |
| proxy 干扰（后端 LLM） | 环境变量 `http_proxy` 使后端调用 LLM API 走代理超时 | 启动后端时设置 `no_proxy=api.deepseek.com,localhost,127.0.0.1`（替换为实际 `api_base` 域名） |
| 前端 WASM 未加载 | `frontend/dist` 未构建（或未设 `CM_WEB_STATIC_DIR`） | `make frontend` |
