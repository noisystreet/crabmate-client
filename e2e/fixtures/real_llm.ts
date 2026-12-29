/**
 * 真实 LLM 用例的辅助：凭证解析 / 会话设置 / 后端健康检查 / 就绪等待（waitForReadyWhileApproving）
 * （issue #776 P1：`helpers.ts` 按域拆出的 real-llm 域）。
 *
 * 只有 `real-llm-*` project 会用到；`resolveOptionalApiKeyFromEnvOrToml` 的明文
 * `API_KEY` 与 `CM_WEB_API_BEARER_TOKEN` 是两回事，别混用。
 */
import { expect, type Page } from "@playwright/test";
import * as fs from "fs";
import * as path from "path";
import {
  apiUrl,
  applyWebApiBearerHeaders,
  homeUrlWithOptionalWebBearer,
} from "./api";
import { TESTID } from "./testids";

/** 健康检查：poll /health 直到后端就绪。*/
export async function waitForHealth(
  baseUrl: string,
  maxRetries = 15,
  intervalMs = 1000,
) {
  for (let i = 0; i < maxRetries; i++) {
    try {
      const resp = await fetch(`${baseUrl}/health`);
      if (resp.ok) return;
    } catch {
      // 后端尚未就绪
    }
    await new Promise((r) => setTimeout(r, intervalMs));
  }
  throw new Error(`后端 ${baseUrl} 在 ${maxRetries * intervalMs}ms 内未就绪`);
}

export const DEFAULT_LLM_ENDPOINT = {
  apiBase: "https://api.deepseek.com",
  model: "deepseek-v4-flash",
} as const;

/**
 * 真实 LLM 的**模型端点**（api_base + model）单一口径：`CRABMATE_E2E_LLM_API_BASE` /
 * `CRABMATE_E2E_LLM_MODEL` 覆盖，缺省 DeepSeek（`DEFAULT_LLM_ENDPOINT`）。
 *
 * 为什么收在一处：原先只有 2 个 real-llm spec 自己读 env，其余 7 个直接把 DeepSeek
 * 写进 `setupRealLLMSession*` 的缺省调用里 —— 「换个模型跑整套 real-llm」只对一部分
 * 用例生效，看起来像产品问题。spec 不许再写这两个默认值（门禁 `check-e2e-llm-endpoint`）。
 */
export function resolveRealLlmEndpoint(): { apiBase: string; model: string } {
  return {
    apiBase:
      process.env.CRABMATE_E2E_LLM_API_BASE?.trim() ||
      DEFAULT_LLM_ENDPOINT.apiBase,
    model:
      process.env.CRABMATE_E2E_LLM_MODEL?.trim() || DEFAULT_LLM_ENDPOINT.model,
  };
}

export const DEFAULT_LLM_THINKING_MODE = "off" as const;

/**
 * 思考模式（本机两态 `on` / `off`）：`CRABMATE_E2E_LLM_THINKING_MODE` 覆盖，缺省 `off`。
 *
 * 为什么要能覆盖：有些模型**不允许关闭思考** —— 网关直接 400
 * `Model does not support disabling thinking. Please use low, high, or max.`，于是默认
 * `off` 那条路整轮失败，用例只能干等到就绪超时（看着像卡住）。显式
 * `llmConfig.thinkingMode` 仍然优先于本函数（`real-llm-thinking-echo` /
 * `real-llm-first-answer-no-duplicate` 要的就是 `on`，不受 env 影响）。
 */
export function resolveRealLlmThinkingMode(): "on" | "off" {
  const raw = process.env.CRABMATE_E2E_LLM_THINKING_MODE?.trim().toLowerCase();
  return raw === "on" ? "on" : DEFAULT_LLM_THINKING_MODE;
}

/** 环境变量 / 本地 TOML 中的明文模型密钥（可选）。不含本页已存密钥。 */
export function resolveOptionalApiKeyFromEnvOrToml(): string {
  const env = process.env.API_KEY?.trim();
  if (env) return env;

  const projectRoot = path.resolve(process.cwd(), "..");
  for (const name of ["config.toml", ".agent_demo.toml"] as const) {
    const fromFile = readApiKeyFromToml(path.join(projectRoot, name));
    if (fromFile) return fromFile;
  }
  return "";
}

/** 经已加载页面探测本机是否已有模型 `client_llm` 密钥（水合标志 / E2E 注入）。 */
export async function isClientLlmSetOnClient(page: Page): Promise<boolean> {
  return page.evaluate(() => {
    const w = window as unknown as {
      __CRABMATE_E2E_CLIENT_LLM_KEY?: string;
      __CRABMATE_CLIENT_LLM_KEY_SET?: boolean;
    };
    if (
      typeof w.__CRABMATE_E2E_CLIENT_LLM_KEY === "string" &&
      w.__CRABMATE_E2E_CLIENT_LLM_KEY.trim()
    ) {
      return true;
    }
    return w.__CRABMATE_CLIENT_LLM_KEY_SET === true;
  });
}

/**
 * 真实 LLM 凭证是否可用：明文 `API_KEY` / TOML，或 E2E 已注入本机密钥。
 * 调用前须已完成带 Web Bearer 的页面导航（见 `setupRealLLMSessionPreferringKeyring`）。
 */
export async function ensureRealLlmModelCredential(
  page: Page,
  apiKey: string,
): Promise<boolean> {
  if (apiKey.trim()) return true;
  return isClientLlmSetOnClient(page);
}

function readApiKeyFromToml(filePath: string): string {
  try {
    const raw = fs.readFileSync(filePath, "utf8");
    const inAgentSection: string[] = [];
    let inAgent = false;
    for (const line of raw.split("\n")) {
      const trimmed = line.trim();
      if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
        inAgent = trimmed.slice(1, -1).trim() === "agent";
        continue;
      }
      if (inAgent && trimmed.startsWith("api_key")) {
        const eqIdx = trimmed.indexOf("=");
        if (eqIdx === -1) continue;
        let val = trimmed.slice(eqIdx + 1).trim();
        if (
          (val.startsWith('"') && val.endsWith('"')) ||
          (val.startsWith("'") && val.endsWith("'"))
        ) {
          val = val.slice(1, -1);
        }
        if (val) inAgentSection.push(val);
      }
    }
    if (inAgentSection.length > 0) {
      return inAgentSection[inAgentSection.length - 1];
    }
  } catch {
    /* ignore */
  }
  return "";
}

export type RealLlmSetupOptions = {
  apiBase?: string;
  model?: string;
  contextTokens?: string;
  thinkingMode?: string;
};

/**
 * `setupRealLLMSession*` 的**公共体**（issue #776：原先两份 ~90 行逐字相同的拷贝）。
 *
 * `apiKey: null` = 「不注册 `__CRABMATE_E2E_CLIENT_LLM_KEY` 的 init script」—— 明文 key
 * 缺失、由壳钥匙串接管的那条路；其余步骤完全一致，所以只该有一份。
 */
async function runRealLlmSetup(
  page: Page,
  sid: string,
  apiKey: string | null,
  llmConfig?: RealLlmSetupOptions,
) {
  const endpoint = resolveRealLlmEndpoint();
  const cfg = {
    apiBase: llmConfig?.apiBase ?? endpoint.apiBase,
    model: llmConfig?.model ?? endpoint.model,
    contextTokens: llmConfig?.contextTokens ?? "1000000",
    thinkingMode: llmConfig?.thinkingMode ?? resolveRealLlmThinkingMode(),
  };

  if (apiKey !== null) {
    await page.addInitScript((key: string) => {
      (
        window as unknown as { __CRABMATE_E2E_CLIENT_LLM_KEY?: string }
      ).__CRABMATE_E2E_CLIENT_LLM_KEY = key.trim();
    }, apiKey);
  }

  // 思考模式为本机两态（on/off），存 webview localStorage；服务端 llm-overrides 不再存储。
  await page.addInitScript((mode: string) => {
    try {
      localStorage.setItem(
        "crabmate-llm-thinking-mode",
        mode.trim() === "on" ? "on" : "off",
      );
    } catch {
      /* ignore */
    }
  }, cfg.thinkingMode);

  await applyWebApiBearerHeaders(page);
  // 同 `seedSession`：等 `domcontentloaded` + composer，不用 `networkidle`（理由见那里）。
  await page.goto(homeUrlWithOptionalWebBearer("/"), {
    waitUntil: "domcontentloaded",
    timeout: 20_000,
  });
  await page.waitForSelector(`[data-testid="${TESTID.chatComposerInput}"]`, {
    timeout: 15_000,
  });

  // 设置 LLM 覆盖配置
  await page.evaluate(
    ({ url, c }: { url: string; c: typeof cfg }) =>
      fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          client_llm: {
            api_base: c.apiBase,
            model: c.model,
            llm_context_tokens: c.contextTokens,
            llm_thinking_mode: c.thinkingMode,
          },
        }),
      }),
    { url: apiUrl("/user-data/llm-overrides"), c: cfg },
  );

  // 设置 prefs
  await page.evaluate(
    (url: string) =>
      fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          locale: "zh",
          theme: "crabmate-light",
          side_panel_view: "hidden",
          side_width: 280,
          editor_layout_mode: false,
          status_bar_visible: true,
        }),
      }).catch(() => {}),
    apiUrl("/user-data/prefs"),
  );

  // 创建空会话
  await page.evaluate(
    ({ url, s }: { url: string; s: string }) => {
      const body = JSON.stringify({
        sessions: [
          {
            id: s,
            title: "e2e-real-llm",
            draft: "",
            messages: [],
            updated_at: Date.now(),
            pinned: false,
            starred: false,
          },
        ],
        active_session_id: s,
      });
      return fetch(url, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body,
      }).catch(() => {});
    },
    { url: apiUrl("/user-data/workspaces/current/sessions"), s: sid },
  );

  // 重载等待 UI（Bearer 已在首屏 hash 交接后写入本页存储）
  await page.reload({ waitUntil: "networkidle", timeout: 20_000 });
  await page.waitForSelector(`[data-testid="${TESTID.chatComposerInput}"]`, {
    timeout: 15_000,
  });
}

/**
 * 为真实 LLM 测试设置会话：API key + LLM 配置 + prefs + 空会话。
 *
 * 流程：
 *   1. 经 addInitScript 注入 `__CRABMATE_E2E_CLIENT_LLM_KEY`（浏览器无钥匙串时的测试钩子）
 *   2. 导航至首页并等待输入框就绪
 *   3. 设置 LLM 覆盖配置（api_base、model 等）
 *   4. 设置用户偏好
 *   5. 创建空会话
 *   6. 重载页面等待 UI 就绪（init script 仍生效）
 */
export async function setupRealLLMSession(
  page: Page,
  sid: string,
  apiKey: string,
  llmConfig?: RealLlmSetupOptions,
) {
  await runRealLlmSetup(page, sid, apiKey, llmConfig);
}

/**
 * 优先明文 `API_KEY`；否则依赖页面已注入的 E2E 密钥钩子（无则后续 ensure 会 skip）——
 * 那条路**不**注册 LLM key 的 init script（`apiKey: null`）。
 */
export async function setupRealLLMSessionPreferringKeyring(
  page: Page,
  sid: string,
  apiKey?: string,
  llmConfig?: RealLlmSetupOptions,
) {
  const key = (apiKey ?? resolveOptionalApiKeyFromEnvOrToml()).trim();
  await runRealLlmSetup(page, sid, key || null, llmConfig);
}

/** 等待就绪；若弹出审批对话框则点「始终允许」。 */
export async function waitForReadyWhileApproving(
  page: Page,
  timeoutMs = 180_000,
) {
  const deadline = Date.now() + timeoutMs;
  const statusBar = page.locator(`[data-testid="${TESTID.statusBar}"]`);
  const approvalModal = page.locator(`[data-testid="${TESTID.approvalModal}"]`);
  while (Date.now() < deadline) {
    if (await approvalModal.isVisible().catch(() => false)) {
      const allowAlways = page.locator(
        `[data-testid="${TESTID.approvalAllowAlways}"]`,
      );
      if (await allowAlways.isVisible().catch(() => false)) {
        await allowAlways.click();
      } else {
        await page
          .locator(`[data-testid="${TESTID.approvalAllowOnce}"]`)
          .click();
      }
      await expect(approvalModal).not.toBeVisible({ timeout: 10_000 });
      continue;
    }
    if ((await statusBar.textContent())?.includes("就绪")) return;
    // 等的是「两个信号之一」：审批框出现、或状态栏变成「就绪」—— 不是睡 250 ms 再看。
    // 上限 5 s 只为回到 `while` 判 deadline（`deadline - Date.now()` 更小时以它为准）。
    await page
      .waitForFunction(
        () => {
          const modal = document.querySelector(
            '[data-testid="approval-modal"]',
          );
          // 与 Playwright 的 `isVisible()` 同口径（有盒且不是 visibility:hidden）——
          // 口径不一致会让这里立刻返回 true 而 `isVisible()` 仍为 false，白转整个 deadline。
          if (
            modal &&
            modal.getClientRects().length > 0 &&
            getComputedStyle(modal).visibility !== "hidden"
          ) {
            return true;
          }
          const bar = document.querySelector('[data-testid="status-bar"]');
          return (bar?.textContent ?? "").includes("就绪");
        },
        undefined,
        {
          timeout: Math.min(5_000, Math.max(1, deadline - Date.now())),
          polling: 100,
        },
      )
      .catch(() => {}); // 超时 / 页面在导航：回到 while 再判一次 deadline
  }
  throw new Error(`流在 ${timeoutMs}ms 内未进入就绪状态`);
}
