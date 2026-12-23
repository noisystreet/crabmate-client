import { test, expect } from "../fixtures/diagnostics";
import type { Page } from "@playwright/test";
import {
  installChatStreamRoute,
  seedSession,
  sendMessage,
} from "../fixtures/helpers";
import { frame, textMessageContent } from "../fixtures/sse";

// #780 回归：SSE 流**没有终态帧**就 EOF 时，不能被当成「回合完成」。
//
// 旧行为：EOF → `stream_finished_normally = true` → 合成 `on_stream_ended(Completed)` + `on_done()`
// → 还在 Loading 的工具行被盖上「已中断（流已结束仍未收到该工具的返回）」，且**不会续流**。
// 新行为：没有终态帧的退出（EOF / 读停顿 / 久无 `data:` 负载）一律交回上层 —— 有
// `x-stream-job-id` 就带 `stream_resume` 再发一次（能不能续上是服务端的事），不假装「完了」。
//
// 断言只盯一件可判别的事：**同一个 job 被再次请求**（旧实现在这里只有 1 次 POST 就收工）。

const SID = "e2e-stream-eof-no-terminal";

/** 装一个「正文吐完就 EOF、没有 RUN_FINISHED / stream_ended」的 mock，并返回 POST 计数读口。 */
async function installEofMockSse(page: Page): Promise<() => number> {
  const { posts } = await installChatStreamRoute(
    page,
    frame(1, textMessageContent("只有正文，没有终态帧")),
    // 固定 job id：续流请求带的还是同一个 job，才能验证「同一 job 被再次请求」。
    { conversationId: "e2e-eof-conv", streamJobId: "7" },
  );
  return posts;
}

test("没有终态帧的 EOF 不算回合完成：会带 stream_resume 再请求", async ({
  page,
}) => {
  const countPosts = await installEofMockSse(page);
  await seedSession(page, SID);
  await sendMessage(page, "eof without terminal");
  // 第一次 POST 必然发生（发消息就是发 /chat/stream）；随后必须**再请求**去续流。
  // 旧实现在这里 POST 只有 1 次就收尾（当成「完成」，给工具行盖「已中断」）。
  await expect.poll(() => countPosts(), { timeout: 15_000 }).toBeGreaterThan(1);
});
