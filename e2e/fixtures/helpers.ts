/**
 * E2E 公共辅助的**入口 barrel**（issue #776 P1：这里曾是 793 行的单文件）。
 *
 * 按域拆到同目录的五个模块，spec 侧照旧 `from "../fixtures/helpers"` 导入 —— 名字与
 * 语义都没变，所以 70+ 个 spec 一行都不用改：
 *
 * - `api.ts`       serve API 基址 / Web Bearer / `#…` 交接 URL（handoff 键读 golden）
 * - `session.ts`   `seedSession` / `openSessionInRail` / `sendMessage`
 * - `sse_mock.ts`  `installMockSse` / `installDelayedMockSse` / `waitForMockSseDone`
 * - `wait.ts`      `waitForDomQuiet` / `waitForText`（通用 DOM 等待原语）
 * - `real_llm.ts`  凭证解析 / `setupRealLLMSession*` / `waitForHealth` / `waitForReadyWhileApproving`
 *
 * 新 helper 请落到**对应域的模块**并在下面补一行 re-export —— 别把本文件养回杂物间，
 * 它只做出口。
 */
export * from "./api";
export * from "./session";
export * from "./sse_mock";
export * from "./wait";
export * from "./real_llm";
