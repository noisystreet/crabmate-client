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
  `note_frame_stale_skip`（仅 `debug_assertions`）。
- `globalThis.__CM_FRAME_STATS__()`（仅 `debug_assertions`）→ 每 lane 的
  `{runs, coalesced, stale_skipped}`，供 e2e 断言。
- `e2e/specs/raf-stall-repro.spec.ts`：可挂起的 rAF 替身模拟失焦，断言 I3（气泡照常出现）、
  I2（停摆期间不攒回调）、I4（恢复后不补跑）。

## 后续（另一 PR）

- 读流让步从「每 meaningful 帧一次」改成时间片；隐藏时只更新状态不画。
- 其余一次性 rAF 站点（菜单 anchor / prepend 补偿 / `scroll_to_top` / codemirror 量测）
  迁到同一调度器（它们现在只受「失焦时动作延后」影响，不是滞留问题）。
