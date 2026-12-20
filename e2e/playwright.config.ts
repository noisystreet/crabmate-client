import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./specs",
  timeout: 120_000,
  expect: {
    timeout: 15_000,
  },
  fullyParallel: false,
  retries: 0,
  workers: 1,
  reporter: [
    ["list"],
    ["html", { outputFolder: "playwright-report", open: "never" }],
    // 失败取证（#776）：`github` 在 PR 里出内联注解，`json` 留一份机器可读的
    // 结果（flake / 耗时统计的原料，随 artifact 上传）。本地不在 Actions 里时
    // `github` reporter 不输出任何东西，不打扰。
    ["github"],
    ["json", { outputFile: "test-results/results.json" }],
  ],
  use: {
    // 页面由客户端自托管 crabmate-web 提供；API 走 CRABMATE_API_BASE（纯 API serve）。
    baseURL: `http://127.0.0.1:${process.env.CRABMATE_WEB_PORT || "4173"}`,
    headless: true,
    viewport: { width: 1280, height: 840 },
    actionTimeout: 15_000,
    screenshot: "only-on-failure",
    trace: "retain-on-failure",
  },
  projects: [
    {
      // CI 的集合 = **除 `real-llm-*` 外的全部** spec（排除式）。
      // 为什么不用 workflow 里的手写列表：加一个 spec 得回头改 yml，漏了就静默不跑
      // —— `scripts/e2e_ci_pending.txt` 里曾挂着 21 个「本机跑绿、尚未进 CI」的 spec。
      name: "chromium",
      use: { browserName: "chromium" },
      testIgnore: /real-llm-.*\.spec\.ts$/,
    },
    {
      // 真实模型用例（要 `API_KEY` 或壳钥匙串），按设计只本机：
      //   npx playwright test --project=real-llm
      name: "real-llm",
      use: { browserName: "chromium" },
      testMatch: /real-llm-.*\.spec\.ts$/,
    },
  ],
});
