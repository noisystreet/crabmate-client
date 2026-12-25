/**
 * `mock-tui-stream-flicker.spec.ts` 的**页面内闪烁监控 harness**（#776 P2 拆 spec 时抽出）。
 * 行为不变：拦 fetch（逐帧喂 `/chat/stream` + 延迟 hydrate）、挂 MutationObserver + 定时
 * 采样；`stop()` 回 `gaps` / `disappears` / `samples` / `fullRebuilds` / `frozen` /
 * `hydrateFetches`。**会被 Playwright 序列化后丢进页面** —— 只能用形参，不得引用模块作用域。
 */

export type FlickerGap = { marker: string; chunkIndex: number; tMs: number };
export type DomDisappear = {
  id: string;
  marker: string;
  chunkIndex: number;
  tMs: number;
  kind: "missing" | "empty";
};

export type FlickerMonitorResult = {
  gaps: FlickerGap[];
  disappears: DomDisappear[];
  samples: Array<{ tMs: number; a: boolean; b: boolean; chunkIndex: number }>;
  fullRebuilds: number;
  frozen: Array<{ id: string; marker: string }>;
  hydrateFetches: number;
};

export type FlickerMonitor = {
  freezeReady: (marker: string) => void;
  stop: () => FlickerMonitorResult;
};
export type FlickerHarnessOptions = {
  chunks: string[];
  delayMs: number;
  hydrateDelayMs: number;
  convId: string;
  markerA: string;
  markerBFull: string;
  markerBPrefix: string;
  sampleMs: number;
};

/** 页面内脚本本体（**自包含**：见文件头注）。 */
export function installFlickerHarnessScript({
  chunks,
  delayMs,
  hydrateDelayMs,
  convId,
  markerA,
  markerBFull,
  markerBPrefix,
  sampleMs,
}: FlickerHarnessOptions): void {
  Object.defineProperty(globalThis, "__TAURI_INTERNALS__", {
    configurable: true,
    value: { invoke: () => Promise.resolve(null) },
  });

  const state = globalThis as typeof globalThis & {
    __cmChunkIndex?: number;
    __cmFlickerMonitor?: FlickerMonitor;
    __cmStreamStartedAt?: number;
    __cmHydrateFetches?: number;
    /** 延迟 hydrate 的响应已交回页面（收尾等它，不再睡 `HYDRATE_DELAY_MS + 800`）。 */
    __cmHydrateResolved?: boolean;
  };
  state.__cmChunkIndex = -1;
  state.__cmStreamStartedAt = 0;
  state.__cmHydrateFetches = 0;
  state.__cmHydrateResolved = false;

  const originalFetch = window.fetch.bind(window);
  window.fetch = (input, init) => {
    const url =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.href
          : input.url;
    const method = (
      init?.method ?? (input instanceof Request ? input.method : "GET")
    ).toUpperCase();

    if (url.includes("/conversation/messages") && method === "GET") {
      state.__cmHydrateFetches = (state.__cmHydrateFetches ?? 0) + 1;
      return new Promise<Response>((resolve) => {
        window.setTimeout(() => {
          // 响应交回页面这一刻就是「延迟 hydrate 到了」的信号，测试等它。
          state.__cmHydrateResolved = true;
          resolve(
            new Response(
              JSON.stringify({
                conversation_id: convId,
                // 必须 > conversation_saved 的 revision，才会触发 should_merge
                revision: 2,
                // 故意使用与本地投影不同的 id / 扁平结构，诱导 TUI full_html 重建
                messages: [
                  {
                    role: "user",
                    content: "复现流式闪烁",
                    name: null,
                  },
                  {
                    role: "assistant",
                    content: markerA,
                    name: null,
                  },
                  {
                    role: "assistant",
                    content: "",
                    tool_calls: [
                      {
                        id: "t1",
                        type: "function",
                        function: {
                          name: "list_tree",
                          arguments: "{}",
                        },
                      },
                    ],
                  },
                  {
                    role: "tool",
                    content: "empty",
                    tool_call_id: "t1",
                    name: "list_tree",
                  },
                  {
                    role: "assistant",
                    content: markerBFull,
                    name: null,
                  },
                ],
                total_count: 5,
                window_start_index: 0,
                has_older: false,
              }),
              {
                status: 200,
                headers: { "content-type": "application/json" },
              },
            ),
          );
        }, hydrateDelayMs);
      });
    }

    if (!url.includes("/chat/stream") || method !== "POST") {
      return originalFetch(input, init);
    }

    state.__cmStreamStartedAt = performance.now();
    const encoder = new TextEncoder();
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        let index = 0;
        const push = () => {
          if (index >= chunks.length) {
            controller.close();
            return;
          }
          state.__cmChunkIndex = index;
          controller.enqueue(encoder.encode(chunks[index]));
          index += 1;
          window.setTimeout(push, delayMs);
        };
        push();
      },
    });
    return Promise.resolve(
      new Response(body, {
        status: 200,
        headers: {
          "content-type": "text/event-stream; charset=utf-8",
          "x-conversation-id": convId,
          "x-stream-job-id": "1",
        },
      }),
    );
  };

  // 安装闪烁监控（在 seed/reload 后 DOM 就绪时由测试调用 install）
  (
    globalThis as typeof globalThis & {
      __cmInstallFlickerMonitor?: () => void;
    }
  ).__cmInstallFlickerMonitor = () => {
    const MARKER_A_LOCAL = markerA;
    const MARKER_B_LOCAL = markerBPrefix;
    const gaps: FlickerGap[] = [];
    const disappears: DomDisappear[] = [];
    const samples: Array<{
      tMs: number;
      a: boolean;
      b: boolean;
      chunkIndex: number;
    }> = [];
    const frozen = new Map<string, string>();
    const frozenList: Array<{ id: string; marker: string }> = [];
    let aSeen = false;
    let aWasVisible = false;
    let bSeen = false;
    let bWasVisible = false;
    let fullRebuilds = 0;
    let sampleTimer = 0;

    const nowMs = () =>
      Math.round(performance.now() - (state.__cmStreamStartedAt || 0));

    const transcriptText = () => {
      const root =
        document.querySelector<HTMLElement>(
          '[data-testid="chat-tui-transcript"]',
        ) ?? document.querySelector<HTMLElement>(".messages-inner");
      return (root?.innerText ?? "").replace(/\s+/g, " ");
    };

    const findReadySection = (marker: string) => {
      const sections = [
        ...document.querySelectorAll<HTMLElement>(
          "section.chat-tui-turn[data-tui-msg-id]",
        ),
      ];
      return sections.find(
        (s) =>
          (s.innerText ?? "").includes(marker) &&
          s.getAttribute("data-tui-live") !== "1" &&
          !s.classList.contains("chat-tui-turn--loading"),
      );
    };

    const inspectFrozen = () => {
      for (const [id, marker] of frozen) {
        const el = document.querySelector<HTMLElement>(
          `section.chat-tui-turn[data-tui-msg-id="${id.replace(/"/g, '\\"')}"]`,
        );
        if (!el) {
          disappears.push({
            id,
            marker,
            chunkIndex: state.__cmChunkIndex ?? -1,
            tMs: nowMs(),
            kind: "missing",
          });
          continue;
        }
        const text = (el.innerText ?? "").replace(/\s+/g, " ").trim();
        if (!text.includes(marker)) {
          disappears.push({
            id,
            marker,
            chunkIndex: state.__cmChunkIndex ?? -1,
            tMs: nowMs(),
            kind: "empty",
          });
        }
      }
    };

    const track = (
      visible: boolean,
      seen: { v: boolean },
      was: { v: boolean },
      marker: string,
    ) => {
      if (visible) {
        if (seen.v && !was.v) {
          gaps.push({
            marker,
            chunkIndex: state.__cmChunkIndex ?? -1,
            tMs: nowMs(),
          });
        }
        seen.v = true;
        was.v = true;
      } else if (seen.v) {
        was.v = false;
      }
    };

    const aSeenBox = { v: false };
    const aWasBox = { v: false };
    const bSeenBox = { v: false };
    const bWasBox = { v: false };

    const sample = () => {
      const text = transcriptText();
      const a = text.includes(MARKER_A_LOCAL);
      const b = text.includes(MARKER_B_LOCAL);
      samples.push({
        tMs: nowMs(),
        a,
        b,
        chunkIndex: state.__cmChunkIndex ?? -1,
      });
      track(a, aSeenBox, aWasBox, MARKER_A_LOCAL);
      track(b, bSeenBox, bWasBox, MARKER_B_LOCAL);
      aSeen = aSeenBox.v;
      aWasVisible = aWasBox.v;
      bSeen = bSeenBox.v;
      bWasVisible = bWasBox.v;
      void aSeen;
      void aWasVisible;
      void bSeen;
      void bWasVisible;
      inspectFrozen();
    };
    const root =
      document.querySelector('[data-testid="chat-tui-transcript"]') ??
      document.querySelector(".messages-inner");
    if (!root) throw new Error("transcript root not found");

    // 拦截 transcript.innerHTML 赋值：full rebuild 若丢掉已出现正文即记 gap
    {
      const desc = Object.getOwnPropertyDescriptor(
        HTMLElement.prototype,
        "innerHTML",
      );
      if (desc?.set && desc.get) {
        let htmlHadA = false;
        let htmlHadB = false;
        Object.defineProperty(root, "innerHTML", {
          configurable: true,
          enumerable: true,
          get() {
            return desc.get!.call(this);
          },
          set(html: string) {
            const next = String(html ?? "");
            if (htmlHadA && !next.includes(MARKER_A_LOCAL)) {
              gaps.push({
                marker: `${MARKER_A_LOCAL}[innerHTML]`,
                chunkIndex: state.__cmChunkIndex ?? -1,
                tMs: nowMs(),
              });
            }
            if (htmlHadB && !next.includes(MARKER_B_LOCAL)) {
              gaps.push({
                marker: `${MARKER_B_LOCAL}[innerHTML]`,
                chunkIndex: state.__cmChunkIndex ?? -1,
                tMs: nowMs(),
              });
            }
            desc.set!.call(this, html);
            if (next.includes(MARKER_A_LOCAL)) htmlHadA = true;
            if (next.includes(MARKER_B_LOCAL)) htmlHadB = true;
          },
        });
      }
    }
    const mo = new MutationObserver((mutations) => {
      for (const m of mutations) {
        if (m.type === "childList" && m.removedNodes.length > 0) {
          if (
            [...m.removedNodes].some(
              (n) =>
                n instanceof HTMLElement &&
                (n.matches?.("section.chat-tui-turn") ||
                  n.querySelector?.("section.chat-tui-turn")),
            )
          ) {
            fullRebuilds += 1;
          }
        }
      }
      sample();
    });
    mo.observe(root, {
      childList: true,
      characterData: true,
      subtree: true,
    });
    sampleTimer = window.setInterval(sample, sampleMs);

    state.__cmFlickerMonitor = {
      freezeReady(marker) {
        const section = findReadySection(marker);
        if (!section) throw new Error(`ready section not found: ${marker}`);
        const id = section.getAttribute("data-tui-msg-id");
        if (!id) throw new Error(`missing data-tui-msg-id for ${marker}`);
        if (!frozen.has(id)) {
          frozen.set(id, marker);
          frozenList.push({ id, marker });
        }
      },
      stop() {
        mo.disconnect();
        window.clearInterval(sampleTimer);
        return {
          gaps,
          disappears,
          samples,
          fullRebuilds,
          frozen: frozenList,
          hydrateFetches: state.__cmHydrateFetches ?? 0,
        };
      },
    };
  };
}
