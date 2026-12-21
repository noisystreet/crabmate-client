//! 会话列表、当前会话、后端流式 job 与水合 nonce 的**信号聚合**。
//!
//! # 写入关系（简表）
//!
//! - **`sessions` / `active_id`**：侧栏、合成器、持久化 `Effect`、工具/导出等；流式助手正文增量默认进 [`Self::stream_text_overlay`]，收尾时合并回会话，**不一定**每 token 触发 `sessions` 无效化。
//! - **`stream_transport`**：[`ChatStreamTransport`] 单 **`RwSignal`** 收敛 **attach 代际** + **Idle / 已绑定会话**（内含 **`job_id`**）；[`ChatSessionSignals::clear_stream_resume_handles`] 将车道置回 Idle 并重置 [`Self::stream_last_sse_event_seq`]；[`ChatSessionSignals::bind_stream_to_session`] 在 bump 后写入 Bound。SSE `id:` 序号单独为 **`stream_last_sse_event_seq`**，避免热路径上整包传输状态无效化。与 **`stream_text_overlay`** 的联合象限见 [`StreamLaneOverlayPhase`] / [`ChatSessionSignals::stream_lane_overlay_phase_untracked`]。
//! - **代际门闩**：每次发起新 `/chat/stream` attach 时递增 [`ChatStreamTransport::attach_generation`]；[`crate::app::chat::composer::stream::context::ChatStreamCallbackCtx`] 捕获该值，回调内若与当前不一致则视为陈旧。
//! - **`session_sync`**：服务端 `conversation_id` / revision，与 `POST /chat/branch` 等对齐。
//! - **`session_hydrate_nonce` / `reasoning_preserved` / `conversation_prompt_tokens`**：拉取会话正文与水合时的补偿字段；后者供底栏展示 prompt token 粗估。
//! - **`stream_text_overlay`**：尾条 `loading` 助手消息的流式正文/思维链旁路缓冲（字段见 [`ChatSessionSignals`]）。**只读展示**须经 [`crate::stream_text_overlay::message_text_for_display_including_stream_overlay`]（`parent_session_id` 为该消息所在会话 id），勿仅对 `StoredMessage` 调 [`crate::message_format::message_text_for_display_ex`]。
//!
//! # `sessions` 向量的写入通道（命名封装）
//!
//! 底层仍是 [`RwSignal::update`]；下列方法仅用于**标明语义来源**，便于检索竞态（水合 nonce、流绑定 id、分支 revision 等），并非运行时强制分区。
//!
//! | 方法 | 典型调用方 |
//! |------|-----------|
//! | [`Self::update_sessions_hydration`] | `app::chat::hydrate::session` |
//! | [`Self::update_sessions_composer`] | `app::chat::composer::wires`、`session_ops::patch_active_session`（经 `sessions`） |
//! | [`Self::update_sessions_stream_sse`] | `composer_stream::callbacks::stream_session_access` |
//! | [`Self::update_sessions_branch`] | `chat_actions`、`POST /chat/branch` 成功后 revision |
//! | [`Self::update_sessions_message_row`] | `message_row_actions`（再生/分支截断） |

use std::collections::HashMap;
use std::sync::Arc;

use leptos::prelude::GetUntracked;
use leptos::prelude::*;

use crate::app::chat::hydrate::conversation::TiktokenPromptTokensSnapshot;
use crate::app::session::sync::SessionSyncState;
use crate::domain::transcript_fold::AbortedTurnAnchor;
use crate::frame_schedule::FrameCoalescer;
use crate::message_loading::{is_stream_attach_loading_conflict, messages_have_loading_tool};
use crate::sse_dispatch::ToolJobState;
use crate::storage::ChatSession;
use crate::stream_text_overlay::StreamTextOverlay;

/// 水合成功后与会话绑定的 tiktoken prompt 粗估（见 `GET /conversation/messages`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationPromptTokenHydrate {
    pub conversation_id: String,
    pub tiktoken: Option<TiktokenPromptTokensSnapshot>,
}

/// 上下文用量水位：同一会话内服务端 `used_input_tokens` 的滚动最大值（单调不减），
/// `key`（服务端 `conversation_id`）变化即重置；压缩 / 裁剪经 `reset` 允许回落。
///
/// **实现已下沉**到 `crabmate_client_api::context_axis::ContextUsedWatermark`（S11，与 TUI 共用同一口径，
/// 见 `docs/design/client_shared_logic.md`）；此处 re-export 保住
/// `crate::chat_session_state::ContextUsedWatermark` 的既有引用路径。
pub use crabmate_client_api::context_axis::ContextUsedWatermark;

/// `/chat/stream` 传输层：单调 **`attach_generation`** 与 **`lane`**（Idle | 已绑定会话及重连句柄）。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ChatStreamTransport {
    pub attach_generation: u64,
    pub lane: ChatStreamTransportLane,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ChatStreamTransportLane {
    /// 无进行中的流式写绑定（或已 [`ChatSessionSignals::clear_stream_resume_handles`]）。
    #[default]
    Idle,
    /// 已 [`ChatSessionSignals::bind_stream_to_session`]；SSE 回调应写入 `session_id`。
    Bound {
        session_id: String,
        job_id: Option<u64>,
    },
}

impl ChatStreamTransport {
    #[must_use]
    pub fn bound_session_id(&self) -> Option<&str> {
        match &self.lane {
            ChatStreamTransportLane::Idle => None,
            ChatStreamTransportLane::Bound { session_id, .. } => Some(session_id.as_str()),
        }
    }

    /// 仅当无在途流（Idle）时才允许清空重连句柄；Bound 期间清空会丢失
    /// `job_id` / SSE 序号 / overlay，导致后台流切后台后无法软续传。
    ///
    /// 会话切换路径（[`crate::app::chat::composer::apply_shell_after_active_session_changed`]）依赖此判定；
    /// 流结束由 `on_stream_ended` / `on_error` 自行清 lane。
    #[must_use]
    pub(crate) fn resume_handles_clear_allowed(&self) -> bool {
        self.bound_session_id().is_none()
    }

    fn bump_attach_generation(&mut self) -> u64 {
        self.attach_generation = self.attach_generation.wrapping_add(1);
        self.attach_generation
    }

    fn bind_stream_session(&mut self, session_id: String) {
        self.lane = ChatStreamTransportLane::Bound {
            session_id,
            job_id: None,
        };
    }

    fn rebind_stream_resume(&mut self, session_id: String, job_id: u64) {
        self.lane = ChatStreamTransportLane::Bound {
            session_id,
            job_id: Some(job_id),
        };
    }

    fn clear_resume_handles(&mut self) {
        self.lane = ChatStreamTransportLane::Idle;
    }

    pub(crate) fn set_stream_job_id(&mut self, jid: u64) {
        if let ChatStreamTransportLane::Bound { job_id, .. } = &mut self.lane {
            *job_id = Some(jid);
        }
    }
}

/// [`ChatStreamTransportLane`] 与尾条 [`StreamTextOverlay`] 的联合象限（只读快照；调试与水合守卫用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamLaneOverlayPhase {
    IdleClear,
    IdleWithOverlay,
    BoundClear,
    BoundWithOverlay,
}

/// 与单轮 `/chat/stream` 尾条 overlay 相关的 **`RwSignal`**（热路径仅 bump overlay，不克隆整块 [`ChatStreamTransport`]）。
#[derive(Clone, Copy, Debug)]
pub struct ChatStreamSessionLane {
    pub text_overlay: RwSignal<Option<StreamTextOverlay>>,
}

/// 是否存在仍处于 Loading 的工具时间线气泡（与 SSE `tool_running` 互补，避免状态栏已「就绪」但卡片仍在转圈）。
///
/// 会话 id 取 [`Self::effective_stream_message_session_id`]（与进行中 SSE 写入目标一致，无流时回落 UI 当前会话）。
pub fn session_has_loading_tool_message(chat: ChatSessionSignals) -> bool {
    let sid = chat.effective_stream_message_session_id();
    chat.sessions.with(|sessions| {
        sessions
            .iter()
            .any(|s| s.id == sid && messages_have_loading_tool(&s.messages))
    })
}

/// 在 `sid` 会话中是否存在**与即将发起的 `/chat/stream` attach**相冲突的 Loading：
/// 任意工具 Loading，或 **非** `except_plain_assistant_id` 的普通助手 Loading。
///
/// 用于「截断后再生」路径：`truncate_at_user_message_and_prepare_regenerate` 会先插入一条 **Loading**
/// 尾条助手；须排除该 id，否则会把自身当成冲突而永远无法 `attach`。
#[must_use]
pub(crate) fn session_has_conflicting_stream_loading_in_messages(
    sessions: &[ChatSession],
    sid: &str,
    except_plain_assistant_id: &str,
) -> bool {
    let Some(s) = sessions.iter().find(|sess| sess.id == sid) else {
        return false;
    };
    s.messages
        .iter()
        .any(|m| is_stream_attach_loading_conflict(m, except_plain_assistant_id))
}

/// [`session_has_conflicting_stream_loading_in_messages`] 的会话信号封装（订阅 `sessions`）。
#[must_use]
pub fn session_has_conflicting_stream_loading_placeholders(
    chat: ChatSessionSignals,
    except_plain_assistant_id: &str,
) -> bool {
    let sid = chat.effective_stream_message_session_id();
    chat.sessions.with(|sessions| {
        session_has_conflicting_stream_loading_in_messages(
            sessions,
            &sid,
            except_plain_assistant_id,
        )
    })
}

/// Web 流式：`tool_timeline_busy_ui` 见 [`make_chat_stream_busy_memos`]（[`crate::app::chat::turn_lifecycle`] + Loading 工具占位）。
///
/// **`stream_turn_busy_ui`** 与「停止」门闩同源，由 [`crate::app::chat::turn_lifecycle`] 驱动。
#[derive(Clone, Copy)]
pub struct ChatStreamBusyMemos {
    pub stream_turn_busy_ui: Memo<bool>,
    pub tool_timeline_busy_ui: Memo<bool>,
    /// 底栏「模型生成中」指示（Attaching / Draining / 非工具 Streaming）。
    pub model_status_busy: Memo<bool>,
}

/// 单轮「stream busy」Memo：`TurnLifecycle` 粗 busy ∨ **`AbortController` 槽位**。
///
/// 「停止」门闩、合成器可用性、权限换档守卫必须给出**同一个答案**。此前两处各自手写同形
/// closure（本文件 [`make_chat_stream_busy_memos`] 与
/// [`crate::app::shell::runtime_context`] 的 `perm_turn_in_flight`），只能靠注释「改一边必须
/// 同时改另一边」约束；抽成这里后只剩一份。
///
/// `abort_present` 在 `stream_abort_epoch` 变化时才重算：槽位是 `Mutex`（非 signal），
/// 它自身不会产生响应式依赖 —— 所以 closure 内先 `get()` 一次 epoch。
#[must_use]
pub fn make_stream_turn_busy_memo(
    turn_lifecycle: RwSignal<crate::app::turn_lifecycle::TurnLifecycleState>,
    stream_abort_epoch: RwSignal<u32>,
    abort_present: Arc<dyn Fn() -> bool + Send + Sync>,
) -> Memo<bool> {
    Memo::new(move |_| {
        let _ = stream_abort_epoch.get();
        crate::app::turn_lifecycle::turn_lifecycle_stream_turn_busy(
            turn_lifecycle.get(),
            abort_present(),
        )
    })
}

/// 在 [`crate::app::chat::wire::chat_domain::wire_chat_domain_effects`] 内**单次**构造，经 [`crate::app::chat::handles::ChatColumnShell`] 下发到底栏 / 合成器 / 消息行。
///
/// **`stream_turn_busy_ui`**：[`TurnLifecycle`] 粗 busy ∨ **`AbortController` 槽位**；
/// 与 [`crate::app::chat::stream::user_abort::stream_ui_inflight_untracked`] 使用同一套谓词。
/// Loading 占位须在 `on_done` / 中止 / 错误路径于 `messages` 上收口（见 `composer_stream/callbacks/done_session`）。
#[must_use]
pub fn make_chat_stream_busy_memos(
    chat: ChatSessionSignals,
    turn_lifecycle: RwSignal<crate::app::turn_lifecycle::TurnLifecycleState>,
    stream_abort_epoch: RwSignal<u32>,
    abort_present: Arc<dyn Fn() -> bool + Send + Sync>,
) -> ChatStreamBusyMemos {
    use crate::app::turn_lifecycle::{turn_lifecycle_model_ui_busy, turn_lifecycle_tool_ui_busy};

    let tool_timeline_busy_ui = Memo::new(move |_| {
        turn_lifecycle_tool_ui_busy(turn_lifecycle.get()) || session_has_loading_tool_message(chat)
    });
    let model_status_busy = Memo::new(move |_| turn_lifecycle_model_ui_busy(turn_lifecycle.get()));
    let stream_turn_busy_ui =
        make_stream_turn_busy_memo(turn_lifecycle, stream_abort_epoch, abort_present);
    ChatStreamBusyMemos {
        stream_turn_busy_ui,
        tool_timeline_busy_ui,
        model_status_busy,
    }
}

/// 折叠摘要的「已中断」锚点最多留几条（#705）。
///
/// 只截断最旧的：同会话里连续中断很多轮才会碰到，正常一轮一个锚点。
pub const MAX_ABORTED_TURN_ANCHORS: usize = 16;

/// 与单会话聊天、流式 `/chat/stream`、服务端快照对齐相关的响应式句柄。
#[derive(Clone, Copy)]
pub struct ChatSessionSignals {
    pub sessions: RwSignal<Vec<ChatSession>>,
    pub active_id: RwSignal<String>,
    pub session_sync: RwSignal<SessionSyncState>,
    pub session_hydrate_nonce: RwSignal<u64>,
    /// 流式 attach 代际、绑定会话与断线重连句柄（[`ChatStreamTransport`]）。
    pub stream_transport: RwSignal<ChatStreamTransport>,
    /// SSE `id:` 行最后序号（与 `stream_transport` 解耦，避免热路径整包克隆）。
    pub stream_last_sse_event_seq: RwSignal<u64>,
    /// 流式 SSE 累积的 `reasoning_text`（服务端不存），hydration 覆盖后从此恢复。
    pub reasoning_preserved: RwSignal<HashMap<String, String>>,
    /// 当前尾条 `loading` 助手消息的流式正文/思维链增量；**不**写入 [`Self::sessions`]，减少历史行重算。
    pub stream_text_overlay: RwSignal<Option<StreamTextOverlay>>,
    /// #801：当前 live 行的正文**已由哪条投影行接管**（渲染侧唯一的「该不该藏」判据）。
    ///
    /// 由投影落点写（`TurnLayout::set_answer_claim`）、新段 / 工具批收尾 / 流结束时清；
    /// 渲染只按身份判（`crate::domain::answer_claim::answer_hide`），**不比文本**。
    /// 丢失即 fail-open（不藏）—— 所以清点漏一处也不会藏掉正文。
    pub answer_claim: RwSignal<Option<crate::domain::answer_claim::AnswerClaim>>,
    /// 当前应订阅 [`Self::stream_text_overlay`] 热路径的助手 `message_id`（仅该行 Markdown 组件订阅，避免 Tauri/WebView 主线程假卡死）。
    pub stream_overlay_display_mid: RwSignal<Option<String>>,
    /// overlay 内容变更计数（滚动跟底 / 持久化防抖等轻量订阅，勿直接 `.get()` 整包 [`Self::stream_text_overlay`]）。
    pub stream_overlay_revision: RwSignal<u64>,
    /// 工具输出流式累积（tool_call_id → 文本），避免每 chunk 写 sessions。
    pub tool_output_chunks: RwSignal<HashMap<String, String>>,
    /// 后台任务（`run_command` 的 `async:true`）运行态快照（tool_call_id → 轮询结果）。
    pub tool_job_states: RwSignal<HashMap<String, ToolJobState>>,
    /// 写盘工具卡「打开此文件」目标（tool_call_id → 工作区相对路径；SSE 期从结构化 arguments 捕获）。
    ///
    /// 运行时 overlay（同 [`Self::tool_output_chunks`]）：服务端持久化信封不含 arguments，
    /// 重载/水合后无路径 → 不渲染按钮（不做假按钮）。
    pub tool_file_paths: RwSignal<HashMap<String, String>>,
    /// 最近一次成功水合的 tiktoken prompt 计数（与 [`ConversationPromptTokenHydrate::conversation_id`] 对齐，防串会话）。
    pub conversation_prompt_tokens: RwSignal<Option<ConversationPromptTokenHydrate>>,
    /// 正在拉取更早一页历史（`GET /conversation/messages?before_index=`）。
    pub history_loading_older: RwSignal<bool>,
    /// 会话水合拉取/解析失败（与流式 `status_err` 分离，供底栏重试面板）。
    pub conversation_hydration_err: RwSignal<Option<String>>,
    /// 底栏「上下文」水位（[`ContextUsedWatermark`]）：会话内服务端 `used_input_tokens` 的滚动最大值，单调不减。
    pub context_used_watermark: RwSignal<ContextUsedWatermark>,
    /// 用户**主动中断**过的那些轮的定位戳（#705；[`AbortedTurnAnchor`] = 会话 id + 该轮收口时
    /// 最后一条挂载行的消息 id）。**有界列表**（写锚点处按 [`MAX_ABORTED_TURN_ANCHORS`] 截断），
    /// 旧轮不会被新的中断抹掉。
    ///
    /// 只追加、不清理：折叠摘要只让落在某个区间里的段读 `TurnOutcome::Aborted`
    /// （`domain::transcript_fold::aborted_turn_region`）。新轮的行排在锚点之后，自然不命中；
    /// 会话被清 / 水合换了一批消息 id 时锚点找不到 → 退回「完成」。
    /// 不要把它换成「本轮是否被中断」的布尔：`abort_cell` 收口即清，而布尔会被下一轮清掉后
    /// 让上一轮的「已中断」翻回「完成」。
    ///
    /// 前提：`session_id` 是会话的稳定唯一键（按 id 命中，不比对内容）。会话被删除后条目还在，
    /// 但同 id 的会话不会再出现，所以只是留一条不会被命中的记录。
    pub aborted_turn_anchors: RwSignal<Vec<AbortedTurnAnchor>>,
    /// transcript DOM 同步 lane 的句柄（#762 I6 收尾 barrier）。
    ///
    /// 写入点即创建点（`app::chat::transcript::stream_dom_sync::wire_tui_stream_sync_effect`），
    /// 收尾点经 [`Self::flush_transcript_frame_or_arm`] 把最后一帧从通道回调里拿出来同步跑掉。
    /// 用 `new_local` 是因为它持 `Rc`（非 `Send` / `Sync`）；`StoredValue` 自身是 `Copy`，
    /// 不破本结构的 `Copy`。
    pub transcript_frame: StoredValue<Option<FrameCoalescer>, LocalStorage>,
}

impl ChatSessionSignals {
    /// 清空流式 overlay 与展示订阅目标（`on_done` / 用户中止 / 新 attach 前）。
    #[inline]
    pub fn clear_stream_text_overlay(self) {
        self.stream_text_overlay.set(None);
        self.stream_overlay_display_mid.set(None);
        // #801：overlay 与 claim 是一对 —— claim 只描述「刚从 overlay 交出去的那段正文」，
        // overlay 一清，这次移交窗口就结束了（`on_done` / 用户中止 / `on_error` / 新 attach /
        // 后台恢复都走这里）。不清的话它会一直挂着，等某个「尾泡仍是 Loading」的新形态踩中。
        if self.answer_claim.get_untracked().is_some() {
            self.answer_claim.set(None);
        }
        // overlay 清空是一个收尾点（#762 I6）：正文从旁路回到常驻行，别把这一帧留在队列里。
        self.flush_transcript_frame_or_arm();
    }

    /// I6 收尾 barrier（#762）：回合收尾时把 transcript 的收尾帧从通道回调里拿出来。
    ///
    /// 收尾点（`on_done` / `on_error` / overlay 清空 / 水合完成）调它 —— 否则最后一帧会停在
    /// rAF / 宏任务队列里，「回合结束了但 DOM 还是旧内容」。没有挂起时是 **no-op**（不白跑
    /// 一次全量 plan + patch），挂起时立刻跑；没有挂起但收尾点刚写过信号时武装「下一次请求
    /// 立刻跑」—— Leptos 的 `Effect` 是异步任务，那一刻它还没 `request`。
    #[inline]
    pub fn flush_transcript_frame_or_arm(self) {
        self.transcript_frame.with_value(|slot| {
            if let Some(lane) = slot {
                lane.flush_now_or_arm();
            }
        });
    }

    /// 同步 overlay 展示订阅目标（尾泡轮换 / 工具后续写时须与 [`StreamTextOverlay::message_id`] 一致）。
    #[inline]
    pub fn set_stream_overlay_display_mid(self, message_id: &str) {
        if message_id.is_empty() {
            self.stream_overlay_display_mid.set(None);
        } else {
            self.stream_overlay_display_mid
                .set(Some(message_id.to_string()));
        }
    }

    /// 流式或 overlay 未收尾时不应拉取服务端快照（避免水合与 SSE 写回竞态）。
    #[must_use]
    pub fn defers_conversation_hydration_untracked(self) -> bool {
        if self.stream_text_overlay.get_untracked().is_some() {
            return true;
        }
        self.stream_transport
            .get_untracked()
            .bound_session_id()
            .is_some()
    }
}

impl ChatSessionSignals {
    /// 流式 overlay 句柄（[`Self::stream_text_overlay`]）；传输层见 [`Self::stream_transport`]。
    #[must_use]
    pub const fn stream_session_lane(self) -> ChatStreamSessionLane {
        ChatStreamSessionLane {
            text_overlay: self.stream_text_overlay,
        }
    }

    /// [`ChatStreamTransportLane`] 与 [`Self::stream_text_overlay`] 的联合象限（**不**订阅 UI）。
    #[must_use]
    pub fn stream_lane_overlay_phase_untracked(self) -> StreamLaneOverlayPhase {
        let transport = self.stream_transport.get_untracked();
        let overlay_present = self.stream_text_overlay.get_untracked().is_some();
        match &transport.lane {
            ChatStreamTransportLane::Idle => {
                if overlay_present {
                    StreamLaneOverlayPhase::IdleWithOverlay
                } else {
                    StreamLaneOverlayPhase::IdleClear
                }
            }
            ChatStreamTransportLane::Bound { .. } => {
                if overlay_present {
                    StreamLaneOverlayPhase::BoundWithOverlay
                } else {
                    StreamLaneOverlayPhase::BoundClear
                }
            }
        }
    }

    /// 工具时间线 / 「哪条会话上有 loading 工具」等：有在途流时与 Bound 会话 id 一致，否则与侧栏 [`Self::active_id`] 一致。
    #[must_use]
    pub fn effective_stream_message_session_id(self) -> String {
        self.stream_transport
            .get()
            .bound_session_id()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| self.active_id.get())
    }

    /// 当前全局 attach 代际（**不**订阅 UI）；与 [`crate::app::chat::composer::stream::context::ChatStreamCallbackCtx::attach_generation`] 比对。
    #[must_use]
    pub fn stream_attach_generation_untracked(self) -> u64 {
        self.stream_transport.get_untracked().attach_generation
    }

    /// 记录本轮 attach 时 SSE 回调应写入的会话（须与 [`crate::app::chat::composer::stream::make_attach_chat_stream`] 内 [`crate::app::chat::composer::stream::context::ChatStreamCallbackCtx::bound_stream_session_id`] 使用同一字符串）。
    ///
    /// `attach_generation` **须**为同轮 [`Self::bump_stream_attach_generation`] 的返回值。
    #[inline]
    pub fn bind_stream_to_session(self, session_id: String, attach_generation: u64) {
        #[cfg(not(debug_assertions))]
        let _ = attach_generation;
        self.stream_transport.update(|t| {
            #[cfg(debug_assertions)]
            debug_assert_eq!(
                t.attach_generation, attach_generation,
                "bind_stream_to_session: attach_generation must match bump_stream_attach_generation"
            );
            t.bind_stream_session(session_id);
        });
    }

    /// 回前台软续传：保持 `job_id` 与已有 overlay，仅抬升 attach 代际并重绑 Bound。
    #[inline]
    pub fn rebind_stream_resume(self, session_id: String, job_id: u64, attach_generation: u64) {
        #[cfg(not(debug_assertions))]
        let _ = attach_generation;
        self.stream_transport.update(|t| {
            #[cfg(debug_assertions)]
            debug_assert_eq!(
                t.attach_generation, attach_generation,
                "rebind_stream_resume: attach_generation must match bump_stream_attach_generation"
            );
            t.rebind_stream_resume(session_id, job_id);
        });
    }

    /// 当前 Bound 的 `(session_id, job_id)`；Idle 为 `None`。
    #[must_use]
    pub fn stream_bound_resume_handles_untracked(self) -> Option<(String, Option<u64>)> {
        match self.stream_transport.get_untracked().lane {
            ChatStreamTransportLane::Idle => None,
            ChatStreamTransportLane::Bound { session_id, job_id } => Some((session_id, job_id)),
        }
    }

    /// 发起新一轮流式 attach 时调用，返回**本轮**代际值（写入 [`crate::app::chat::composer::stream::context::ChatStreamCallbackCtx::attach_generation`]）。
    #[inline]
    pub fn bump_stream_attach_generation(self) -> u64 {
        let mut out = 0u64;
        self.stream_transport.update(|t| {
            out = t.bump_attach_generation();
        });
        out
    }

    /// 清空断线重连用的服务端流句柄（响应头 `x-stream-job-id` 与 SSE `id:` 序号）。
    ///
    /// 与「重置 `sessions` 向量」无关；会话切换、流结束、致命错误等路径应调用此处。
    /// 将传输车道置为 Idle（**不**回退 [`ChatStreamTransport::attach_generation`]）。
    pub fn clear_stream_resume_handles(self) {
        self.stream_transport
            .update(ChatStreamTransport::clear_resume_handles);
        self.stream_last_sse_event_seq.set(0);
    }

    /// [`GET /conversation/messages`] 水合合并与 reasoning 恢复。
    #[inline]
    pub fn update_sessions_hydration(self, f: impl FnOnce(&mut Vec<ChatSession>)) {
        self.sessions.update(f);
    }

    /// 合成器：发送、重试、取消流、新建会话等。
    #[inline]
    pub fn update_sessions_composer(self, f: impl FnOnce(&mut Vec<ChatSession>)) {
        self.sessions.update(f);
    }

    /// SSE 流式回调（须与 [`Self::stream_transport`] Bound 会话 / attach 快照一致）。
    #[inline]
    pub fn update_sessions_stream_sse(self, f: impl FnOnce(&mut Vec<ChatSession>)) {
        self.sessions.update(f);
    }

    /// `POST /chat/branch` 成功后对齐 `server_revision` 等。
    #[inline]
    pub fn update_sessions_branch(self, f: impl FnOnce(&mut Vec<ChatSession>)) {
        self.sessions.update(f);
    }

    /// 消息行：再生、分支、本地截断。
    #[inline]
    pub fn update_sessions_message_row(self, f: impl FnOnce(&mut Vec<ChatSession>)) {
        self.sessions.update(f);
    }
}

#[cfg(test)]
mod conflict_loading_tests {
    use super::session_has_conflicting_stream_loading_in_messages;
    use crate::storage::{ChatSession, StoredMessage, StoredMessageState};

    fn plain_assistant(id: &str, state: Option<StoredMessageState>) -> StoredMessage {
        StoredMessage {
            id: id.to_string(),
            role: "assistant".to_string(),
            text: String::new(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state,
            is_tool: false,
            tool_call_id: None,
            tool_name: None,
            created_at: 0,
        }
    }

    fn loading_tool(id: &str) -> StoredMessage {
        StoredMessage {
            id: id.to_string(),
            role: "assistant".to_string(),
            text: String::new(),
            reasoning_text: String::new(),
            image_urls: vec![],
            state: Some(StoredMessageState::Loading),
            is_tool: true,
            tool_call_id: Some("tc1".into()),
            tool_name: Some("read_file".into()),
            created_at: 0,
        }
    }

    #[test]
    fn except_assistant_loading_does_not_conflict() {
        let sid = "s1";
        let keep = "asst_new";
        let sessions = vec![ChatSession {
            id: sid.to_string(),
            layout_schema_version: crate::storage::CURRENT_LAYOUT_SCHEMA_VERSION,
            title: String::new(),
            draft: String::new(),
            messages: vec![plain_assistant(keep, Some(StoredMessageState::Loading))],
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: None,
            server_revision: None,
            workspace_root: None,
            history_total: None,
            history_window_start: None,
            history_has_older: None,
        }];
        assert!(!session_has_conflicting_stream_loading_in_messages(
            &sessions, sid, keep
        ));
    }

    #[test]
    fn other_assistant_loading_conflicts() {
        let sid = "s1";
        let sessions = vec![ChatSession {
            id: sid.to_string(),
            layout_schema_version: crate::storage::CURRENT_LAYOUT_SCHEMA_VERSION,
            title: String::new(),
            draft: String::new(),
            messages: vec![
                plain_assistant("old", Some(StoredMessageState::Loading)),
                plain_assistant("new", None),
            ],
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: None,
            server_revision: None,
            workspace_root: None,
            history_total: None,
            history_window_start: None,
            history_has_older: None,
        }];
        assert!(session_has_conflicting_stream_loading_in_messages(
            &sessions, sid, "new"
        ));
    }

    #[test]
    fn loading_tool_conflicts_even_when_except_matches_assistant() {
        let sid = "s1";
        let sessions = vec![ChatSession {
            id: sid.to_string(),
            layout_schema_version: crate::storage::CURRENT_LAYOUT_SCHEMA_VERSION,
            title: String::new(),
            draft: String::new(),
            messages: vec![
                loading_tool("t1"),
                plain_assistant("asst_new", Some(StoredMessageState::Loading)),
            ],
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: None,
            server_revision: None,
            workspace_root: None,
            history_total: None,
            history_window_start: None,
            history_has_older: None,
        }];
        assert!(session_has_conflicting_stream_loading_in_messages(
            &sessions, sid, "asst_new"
        ));
    }
}

#[cfg(test)]
mod resume_handles_clear_allowed_tests {
    use super::*;

    #[test]
    fn idle_allows_clearing() {
        assert!(ChatStreamTransport::default().resume_handles_clear_allowed());
    }

    #[test]
    fn bound_without_job_blocks_clearing() {
        let mut t = ChatStreamTransport::default();
        t.bump_attach_generation();
        t.bind_stream_session("s1".into());
        assert!(!t.resume_handles_clear_allowed());
    }

    #[test]
    fn bound_with_job_blocks_clearing() {
        let mut t = ChatStreamTransport::default();
        t.bump_attach_generation();
        t.bind_stream_session("s1".into());
        t.set_stream_job_id(7);
        assert!(!t.resume_handles_clear_allowed());
    }
}

#[cfg(test)]
mod context_used_watermark_tests {
    use super::ContextUsedWatermark;

    #[test]
    fn unobserved_is_zero() {
        assert_eq!(ContextUsedWatermark::default().used(), 0);
    }

    #[test]
    fn takes_running_max_within_same_key() {
        let mut w = ContextUsedWatermark::default();
        w.observe("s1", 100);
        assert_eq!(w.used(), 100);
        // 回落观测（L5 Skills 正文变短）不改水位。
        w.observe("s1", 40);
        assert_eq!(w.used(), 100);
        // 新高才推进。
        w.observe("s1", 150);
        assert_eq!(w.used(), 150);
    }

    #[test]
    fn key_tracks_last_observed() {
        let mut w = ContextUsedWatermark::default();
        assert_eq!(w.key(), "");
        w.observe("c1", 100);
        assert_eq!(w.key(), "c1");
        // 同 key 观测量不改变归属。
        w.observe("c1", 40);
        assert_eq!(w.key(), "c1");
        w.observe("c2", 10);
        assert_eq!(w.key(), "c2");
    }

    #[test]
    fn session_switch_resets_to_new_key() {
        let mut w = ContextUsedWatermark::default();
        w.observe("s1", 500);
        w.observe("s2", 30);
        assert_eq!(w.used(), 30);
        // 切回旧会话也重置（不记忆历史峰值）。
        w.observe("s1", 60);
        assert_eq!(w.used(), 60);
    }

    #[test]
    fn reset_lowers_watermark_on_trim() {
        let mut w = ContextUsedWatermark::default();
        w.observe("s1", 500);
        // 压缩 / 裁剪后重置：允许水位回落（区别于 observe 的滚动最大）。
        w.reset("s1", 200);
        assert_eq!(w.used(), 200);
        assert_eq!(w.key(), "s1");
        // 重置后继续滚动最大：新高才推进。
        w.observe("s1", 150);
        assert_eq!(w.used(), 200);
        w.observe("s1", 260);
        assert_eq!(w.used(), 260);
    }
}
