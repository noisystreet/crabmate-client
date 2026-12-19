# 帧合帧调度（`frame_schedule`）

Issue: #762。实现：`frontend/src/frame_schedule.rs`（+ `web.rs` / `native.rs`）。

## 问题：把「一帧」和 `requestAnimationFrame` 绑死

rAF 是**不保证活性**的原语：WebKitGTK 在失焦 / 遮挡 / 隐藏时不派发。旧实现在两处
（`app/chat/transcript/stream_dom_sync.rs`、`app/chat/scroll/follow.rs`）各自写了一套
「去重标志 + 代次号 + 200 ms 自愈 Timeout + rAF」：

- 自愈 Timer 在隐藏 / 最小化页面被夹到 ~1 s（见 `api/chat_stream/body_reader.rs` 的记载）；
- 自愈复位标志并直接同步，却**不取消**挂起的 rAF → 失焦期间每个 token 多挂一个回调，
  聚焦瞬间同一帧里全部执行（每个都全量 plan + DOM patch + 贴底）；
- 这套四件套被复制了两份，第三处还会再写错。

## 做法：一帧是自有概念，通道只是实现细节

| 状态 | 通道 | 理由 |
|------|------|------|
| focused + visible | `request_animation_frame_with_handle` | 保留「布局已更新」语义，最省 |
| 失焦但可见（多窗口并排） | `MessageChannel` 宏任务 | 仍要 flush，只是换条路；**失焦 ≠ 不可见** |
| hidden / 最小化 | `MessageChannel` 宏任务 | 不进定时器队列，不受 ~1 s 夹逼 |

定时器哨兵降级为最后一道保险（rAF 被遮挡却没失焦这种读不到状态的情况），且与 rAF
**互相取消**：谁先跑谁把另一条 `cancel()` 掉（`AnimationFrameRequestHandle::cancel` /
`Timeout` 的 Drop）。恢复（`focus` / `visibilitychange`）时把挂起的补跑一次。

调用方只看到三个方法：`FrameCoalescer::new(lane)` / `request(task)` / `flush_now()`。
**业务代码不再直接写 rAF 或 Timeout** —— 这是「通用」的落点：没有第二份实现可写错。

## 不变量（host 单测钉住）

- **I1 单挂起**：一条 lane 同时至多一个待执行任务，重复请求并进已排的那次。
- **I2 不滞留**：执行 / 作废后，已排的 rAF 与定时器都被取消。
- **I3 活性**：任何 focus / visibility 组合下，请求后有限时间内都会执行一次。
- **I4 恢复不放大**：从失焦 / 隐藏恢复，至多补跑 1 次。
- **I5 幂等 + 请求等价**：任务必须**从最新状态全量重算**；且同一 lane 的请求彼此等价
  （合并时后到的闭包被丢弃 ⇒ 不得携带快照 / 目标值这类逐次参数）。
- **I6 收尾可确定**：`flush_now()` 返回即「状态与 DOM 一致」。

纯决策在 `FrameLane`（不碰平台 API ⇒ `cargo test --lib` 在 host 上就能测）；
通道与句柄在 `web`（wasm）/ `native`（host 测试与 SSR）两个同名实现里。

## 读数与回归守卫

- `layout_debug_counters`：`note_frame_run` / `note_frame_coalesced` /
  `note_frame_stale_skip` / `note_frame_flush_now` / `note_frame_channel`（仅 `debug_assertions`）。
- `globalThis.__CM_FRAME_STATS__()`（仅 `debug_assertions`）→ 每 lane 的
  `{runs, coalesced, stale_skipped, pending, flush_now, channel_raf, channel_macro, channel_deferred}`，
  供 e2e 断言。`channel_*` 记「这条请求选了哪条通道」（哨兵不算通道：它总是与选中的通道同时排上）；
  `flush_now` 只记真的消费掉一次挂起帧的次数。
- `e2e/specs/raf-stall-repro.spec.ts`：可挂起的 rAF 替身模拟失焦，断言 I3（气泡照常出现）、
  I2（停摆期间不攒回调）、I4（恢复后不补跑）、I6（收尾后 `flush_now > 0` 且 `pending === 0`）。
- `e2e/specs/frame-channel-selection.spec.ts`：按窗口状态选通道那两条 ——
  失焦但可见走 `MessageChannel`（`channel_macro` 涨、`channel_raf` 不涨），
  hidden 期间不画（`channel_deferred` 涨、`runs` 不涨、`pending === 1`）而
  `visibilitychange` 回来后 `flush_now` 恰好补 1 次。造「失焦」要覆盖
  `document.hasFocus()` 并派发真实 `blur` 事件 —— CDP 的
  `Emulation.setFocusEmulationEnabled(false)` 实测不改它（Playwright 1.66 自带 Chromium）。

## 收尾 barrier（I6）怎么接的

收尾点调 `ChatSessionSignals::flush_transcript_frame_or_arm()`（句柄由
`wire_tui_stream_sync_effect` 写入 `ChatSessionSignals::transcript_frame`：写入点即创建点，
`StoredValue::new_local` 持 `Rc`、不破该结构的 `Copy`）。四个收尾点：`on_done` / `on_error` /
overlay 清空（`clear_stream_text_overlay`）/ 水合完成。

它**武装**而不只是 `flush_now`：Leptos 的 `Effect` 是 `spawn_local` 的异步任务，收尾点写信号的
那一刻 transcript 的同步 Effect 还没 `request` —— 只判「有挂起就 flush」在这一刻多半空转。
武装后那一次 `request` 自己同步跑完，收尾的确定性才真的落在收尾点上。隐藏期不武装、也不画
（与 `request` 的 `defer_hidden` 同一条约定）：挂起留给 `visibilitychange` 那一次补。

## 第二批（同系列另一 PR）

- **读流让步按时间片**（`api/chat_stream/body_reader.rs`）：从「每 meaningful 帧让一次」改成
  预算 `YIELD_SLICE_BUDGET_MS` —— 让步次数与**实际耗时**成正比。成批到达的帧不再把读流钉死。
- **隐藏期不画**：`FrameCoalescer::new_deferring_hidden`（transcript lane 用）在
  `document.hidden()` 时不排任何通道，只挂起；`visibilitychange` 回来那一次全量补上。
- **一次性 rAF 站点迁入**：`scroll_to_bottom` / `scroll_to_top`（`chat/scroll/follow.rs`）、
  prepend 视口补偿（`chat/scroll/shell.rs`）。后者的快照**不捕获进闭包**（合帧要求请求等价），
  走 `PREPEND_ANCHOR` 槽位，只认合并窗口里最早那份。
- 迁移后 `e2e/specs/raf-stall-repro.spec.ts` 的停摆断言收紧到 `pendingCount() === 0`。

## 明确不迁

- 菜单 anchor（`agent_role_menu` / `session_mode_seg` / `permission_chip` 的那一帧重锚定）
- `sidebar_nav/mode_actions.rs` 的双 rAF、`ide/codemirror.rs` 的 `after_animation_frame`

它们的 **rAF 次数本身是语义**（「两帧后」/「等微任务刷完 DOM 再挂载」），且不累积回调；
失焦时延后到聚焦是可接受的。迁进来会把语义改成「下一次 flush」，反而错。

## 真壳实测（WebKitGTK 2.54.3 + Tauri 壳，xvfb）

`bash scripts/probe-desktop-shell.sh` 的默认探针在**应用起来之后**打一条 `FRAME-PROBE`
（不能在启动期量：wasm 调试构建要 ~25 s，主线程忙着启动时 rAF 与宏任务都会被饿死 —— 本次踩过，
4 s 时量到的 `raf=1 mc=0` 是「启动」不是「停摆」）。两次独立运行一致：

```text
FRAME-PROBE focused=true hidden=false state=visible raf=1 mc=20 mcFirstMs=22
  lanes=transcript{runs=1,raf=1,macro=0,deferred=0,pending=0,flush=0}
        follow_snap{runs=1,raf=2,macro=0,deferred=0,pending=1,flush=0}
```

- **rAF 的活性比「失焦才停摆」更差**：xvfb 下窗口**有焦点且可见**（`focused=true hidden=false`），
  可 800 ms 内 rAF 只派发 1 次（同步那一次）。⇒ 200 ms 哨兵不是「第二道保险」，是这套环境里的
  **主通道**；「rAF 不保证活性」这条前提成立，而且**不限于失焦**。
- **`MessageChannel` 可用**：20 次往返全部送达、首条 22–40 ms。⇒ 失焦 / 隐藏换宏任务这条路成立。
  送不完时探针发一条 `PROBE-FAIL`（脚本据此非零退出），所以这条是**可断言**而非只报数。
- **`__CM_FRAME_STATS__` 在真壳里可读**（调试构建）：lane = `transcript` / `follow_snap`。
- **测不到的一格**：真·失焦与最小化。xvfb 里没有窗口管理器，壳窗口始终 `focused=true` /
  `hidden=false`，这两个值改不了 ⇒ 需要**带 WM 的桌面**手工确认；在那之前
  「Tauri 最小化时 `document.hidden` 是否翻 `true`」仍是**未核**（设计按 `defer_hidden` 成立
  的前提走，但不把它当成已验证的事实）。手工步骤：在带 WM 的桌面跑
  `bash scripts/probe-desktop-shell.sh --settle 90 --keep`，窗口开着时最小化，看日志里的
  `FRAME-PROBE`（未打出来说明还在等应用就绪）与 `ALIVE`；要反复看就把 `--probe` 换成
  周期性打点的探针（见 `docs/design/desktop_shell_debugging.md` §2）。
