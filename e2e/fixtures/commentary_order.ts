/**
 * `mock-commentary-before-tool-order.spec.ts` 的 **SSE 剧本 + DOM 顺序采样器**
 * （#776 P2「拆 500+ 行的 spec」时抽出；spec 原本 524 行）。
 *
 * 只做三件事：拼三种「旁白 vs 工具」时序的 SSE 剧本、在页面里逐帧采
 * `section.chat-tui-turn` 的下标（MutationObserver + 16ms 补采）、把采样读回来。
 * 断言仍在 spec 里（顺序不变量本身）。
 */
import type { Page } from "@playwright/test";
import { installDelayedMockSse } from "./helpers";
import {
  assistantAnswerPhase,
  delta,
  frame,
  frameSeq,
  json,
  parsingToolCalls,
  runFinished,
  toolCallResult,
  toolCallStart,
  toolRunning,
  turnSegmentEnd,
  turnSegmentStart,
  turnToolPhaseEnd,
} from "./sse";

const STREAM_DELAY_MS = 120;
export const CONV_ID = "e2e-commentary-before-tool-order";
export const COMMENTARY = "我先看一下工作区当前的结构，确认没有现有项目干扰。";
export const TOOL_SUMMARY = "列出目录";
const TOOL_NAME = "list_tree";
const TOOL_CALL_ID = "tc_list";
const FINAL_ANSWER = "工作区为空，可以开始创建项目。";
/** TUI 工具行 declutter 后 `.chat-tui-tool-one-line` 信号（human 名在旁，勿用 SSE summary 整句）。 */
export const CREATE_HELLO_CPP_SIGNAL = "hello.cpp";

export type DomOrder = {
  commentaryIdx: number;
  toolIdx: number;
  turnLabels: string[];
};

export type OrderSample = DomOrder & {
  inverted: boolean;
  bothVisible: boolean;
  atMs: number;
};

export function buildCommentaryThenToolSse(): string[] {
  const next = frameSeq(1);
  return [
    next(assistantAnswerPhase()),
    next(COMMENTARY),
    next(turnSegmentEnd({ segmentId: "seg-before-list" })),
    next(parsingToolCalls(true)),
    next(toolRunning(true)),
    next(
      toolCallStart({
        toolCallId: TOOL_CALL_ID,
        name: TOOL_NAME,
        summary: TOOL_SUMMARY,
      }),
    ),
    next(
      toolCallResult({
        toolCallId: TOOL_CALL_ID,
        content: ".",
        metadata: {
          name: TOOL_NAME,
          ok: true,
          summary: TOOL_SUMMARY,
        },
      }),
    ),
    next(turnToolPhaseEnd()),
    next(turnSegmentStart({ segmentId: "seg-final", kind: "answer" })),
    next(assistantAnswerPhase()),
    next(FINAL_ANSWER),
    next(runFinished()),
  ];
}

export function buildMidProcessSecondToolSse(): string[] {
  const next = frameSeq(1);
  const firstCommentary = "先列一下目录。";
  const secondCommentary = "目录是空的，接下来创建 hello.cpp。";
  return [
    next(assistantAnswerPhase()),
    next(firstCommentary),
    next(parsingToolCalls(true)),
    next(
      toolCallStart({
        toolCallId: "tc_list",
        name: "list_tree",
        summary: "列出目录",
      }),
    ),
    next(
      toolCallResult({
        toolCallId: "tc_list",
        content: ".",
        metadata: { name: "list_tree", ok: true, summary: "列出目录" },
      }),
    ),
    next(turnToolPhaseEnd()),
    next(turnSegmentStart({ segmentId: "seg-2", kind: "answer" })),
    next(assistantAnswerPhase()),
    next(secondCommentary),
    next(parsingToolCalls(true)),
    next(
      toolCallStart({
        toolCallId: "tc_create",
        name: "create_file",
        summary: "创建文件 hello.cpp",
      }),
    ),
    next(
      toolCallResult({
        toolCallId: "tc_create",
        content: "ok",
        metadata: {
          name: "create_file",
          ok: true,
          summary: "创建文件 hello.cpp",
        },
      }),
    ),
    next(turnToolPhaseEnd()),
    next(turnSegmentStart({ segmentId: "seg-final", kind: "answer" })),
    next(assistantAnswerPhase()),
    next("已创建。"),
    next(runFinished()),
  ];
}

export async function installOrderSampler(
  page: Page,
  commentary: string,
  toolNeedle: string,
) {
  await page.evaluate(
    ({ commentaryText, toolText }) => {
      const w = window as unknown as {
        __cmOrderSamples?: OrderSample[];
        __cmOrderObserver?: MutationObserver;
      };
      w.__cmOrderSamples = [];
      const started = performance.now();
      const sample = () => {
        const turns = [
          ...document.querySelectorAll<HTMLElement>("section.chat-tui-turn"),
        ];
        const turnLabels = turns.map((el) => {
          const role = [...el.classList]
            .find((c) => c.startsWith("chat-tui-turn--"))
            ?.replace("chat-tui-turn--", "");
          const preview = (el.innerText ?? "")
            .replace(/\s+/g, " ")
            .trim()
            .slice(0, 40);
          return `${role}:${preview}`;
        });
        const commentaryIdx = turns.findIndex((el) => {
          if (!el.classList.contains("chat-tui-turn--assistant")) {
            return false;
          }
          const text = el.innerText ?? "";
          return text.includes(commentaryText);
        });
        const toolIdx = turns.findIndex((el) => {
          if (!el.classList.contains("chat-tui-turn--tool")) {
            return false;
          }
          return (el.innerText ?? "").includes(toolText);
        });
        const bothVisible = commentaryIdx >= 0 && toolIdx >= 0;
        w.__cmOrderSamples!.push({
          commentaryIdx,
          toolIdx,
          turnLabels,
          bothVisible,
          inverted: bothVisible && commentaryIdx > toolIdx,
          atMs: Math.round(performance.now() - started),
        });
      };
      sample();
      const root =
        document.querySelector('[data-testid="chat-tui-transcript"]') ??
        document.body;
      const observer = new MutationObserver(() => sample());
      observer.observe(root, {
        childList: true,
        subtree: true,
        characterData: true,
      });
      w.__cmOrderObserver = observer;
      // 定时补采，避免仅依赖 mutation 漏掉同帧写入
      const timer = window.setInterval(sample, 16);
      (w as unknown as { __cmOrderTimer?: number }).__cmOrderTimer =
        timer as unknown as number;
    },
    { commentaryText: commentary, toolText: toolNeedle },
  );
}

export async function readOrderSamples(page: Page): Promise<OrderSample[]> {
  return page.evaluate(() => {
    const w = window as unknown as { __cmOrderSamples?: OrderSample[] };
    return [...(w.__cmOrderSamples ?? [])];
  });
}

export async function readCommentaryToolDomOrder(
  page: Page,
  commentary: string,
  toolNeedle: string,
): Promise<DomOrder> {
  return page.evaluate(
    ({ commentaryText, toolText }) => {
      const turns = [
        ...document.querySelectorAll<HTMLElement>("section.chat-tui-turn"),
      ];
      const turnLabels = turns.map((el) => {
        const role = [...el.classList]
          .find((c) => c.startsWith("chat-tui-turn--"))
          ?.replace("chat-tui-turn--", "");
        const preview = (el.innerText ?? "")
          .replace(/\s+/g, " ")
          .trim()
          .slice(0, 40);
        return `${role}:${preview}`;
      });
      const commentaryIdx = turns.findIndex((el) => {
        if (!el.classList.contains("chat-tui-turn--assistant")) {
          return false;
        }
        const text = el.innerText ?? "";
        return text.includes(commentaryText);
      });
      const toolIdx = turns.findIndex((el) => {
        if (!el.classList.contains("chat-tui-turn--tool")) {
          return false;
        }
        return (el.innerText ?? "").includes(toolText);
      });
      return { commentaryIdx, toolIdx, turnLabels };
    },
    { commentaryText: commentary, toolText: toolNeedle },
  );
}

export async function installDelayedSse(
  page: Page,
  events: string[],
  conversationId: string,
) {
  await page.addInitScript(
    ({ sseEvents, delayMs, convId }) => {
      Object.defineProperty(globalThis, "__TAURI_INTERNALS__", {
        configurable: true,
        value: { invoke: () => Promise.resolve(null) },
      });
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
        if (!url.includes("/chat/stream") || method !== "POST") {
          return originalFetch(input, init);
        }
        const encoder = new TextEncoder();
        const body = new ReadableStream<Uint8Array>({
          start(controller) {
            let index = 0;
            const push = () => {
              if (index >= sseEvents.length) {
                controller.close();
                return;
              }
              controller.enqueue(encoder.encode(sseEvents[index]));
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
    },
    { sseEvents: events, delayMs: STREAM_DELAY_MS, convId: conversationId },
  );
}
