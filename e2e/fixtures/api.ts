/**
 * serve API 的基址 / Web Bearer / `#…` 交接 URL（issue #776 P1：`helpers.ts` 按域拆出的 api 域）。
 *
 * 依赖方向只有一条：`session.ts` / `real_llm.ts` / `session_assertions.ts` → 这里，
 * 本文件不反向依赖任何其它 helper 域（所以不会成环）。**与 `http.ts` 不是一回事**：
 * 那个改真实响应的个别字段（`route.fetch`），这里只算 URL 与头。spec 侧照旧从
 * `../fixtures/helpers`（barrel）导入，import 不用改。
 */
import type { BrowserContext, Page } from "@playwright/test";
import * as fs from "fs";
import * as path from "path";

/**
 * 远程 serve API 基址（无尾 `/`）；空 = 同 Origin。
 * crabmate-web 托管页面（4173）时，API 走独立纯 API serve（8080），
 * 由脚本导出 `CRABMATE_API_BASE` 注入；同 Origin 手动模式为空串。
 */
export function apiBase(): string {
  return (process.env.CRABMATE_API_BASE || "").trim().replace(/\/+$/, "");
}

/** 把 API 相对路径拼到 API 基址；同 Origin 时原样返回。 */
export function apiUrl(path: string): string {
  const base = apiBase();
  if (!base) return path;
  return `${base}${path}`;
}

/** 浏览器访问受保护 `/user-data` 等接口所需的 Web API Bearer（≠ 模型 API_KEY）。 */
export function resolveWebApiBearerToken(): string {
  return (process.env.CM_WEB_API_BEARER_TOKEN || "").trim();
}

/** handoff 键名 golden（单一来源）：与 crabmate-client-api 单测共读同一份 JSON，
 * 防两侧常量漂移（Rust 侧守护见 `crabmate-client-api` `golden_file_matches_constants`）。 */
let handoffKeysCache: { apiBase: string; bearer: string } | undefined;

function loadHandoffKeys(): { apiBase: string; bearer: string } {
  if (handoffKeysCache) return handoffKeysCache;
  const goldenPath = path.resolve(
    process.cwd(),
    "..",
    "crates/crabmate-client-api/tests/golden/handoff_keys.json",
  );
  const golden = JSON.parse(fs.readFileSync(goldenPath, "utf8")) as {
    api_base_hash_key?: string;
    web_api_bearer_hash_key?: string;
  };
  const apiBase = golden.api_base_hash_key ?? "";
  const bearer = golden.web_api_bearer_hash_key ?? "";
  if (!apiBase || !bearer) {
    throw new Error(`handoff golden 缺键: ${goldenPath}`);
  }
  const keys = { apiBase, bearer };
  handoffKeysCache = keys;
  return keys;
}

/** 首页 URL；跨 Origin 时带 `#<api_base 键>=` 交接（WASM 消费后写入 localStorage 供刷新），
 * 设了 `CM_WEB_API_BEARER_TOKEN` 时再带 Bearer 交接。键名来自 handoff golden JSON，
 * 与 `crabmate-client-api` `API_BASE_HASH_KEY` / `BEARER_HASH_KEY` 由测试守护一致。 */
export function homeUrlWithOptionalWebBearer(pathname = "/"): string {
  const keys = loadHandoffKeys();
  const parts: string[] = [];
  const api = apiBase();
  if (api) {
    parts.push(`${keys.apiBase}=${encodeURIComponent(api)}`);
  }
  const bearer = resolveWebApiBearerToken();
  if (bearer) {
    parts.push(`${keys.bearer}=${encodeURIComponent(bearer)}`);
  }
  if (parts.length === 0) return pathname;
  const sep = pathname.includes("#") ? "&" : "#";
  return `${pathname}${sep}${parts.join("&")}`;
}

/**
 * 为 Playwright 页内 `fetch`（含 `page.evaluate`）注入 Authorization。
 * 仅 localStorage/hash 不够：裸 fetch 不走前端 `api` 封装。
 *
 * 也接受 `BrowserContext`（#776：多标签用例用 `context.newPage()` 开的第二页），
 * 那样**之后**新开的页也带这个头 —— 只挂 `Page` 的话第二页是裸的。
 */
export async function applyWebApiBearerHeaders(
  page: Page | BrowserContext,
): Promise<void> {
  const bearer = resolveWebApiBearerToken();
  if (!bearer) return;
  await page.setExtraHTTPHeaders({
    Authorization: `Bearer ${bearer}`,
  });
}
