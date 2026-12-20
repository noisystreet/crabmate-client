//! `/chat/stream` SSE 回调装配：与输入框 / 发送按钮解耦。
//!
//! - [`context`]：单次流式共享的 `ChatStreamCallbackCtx`。
//! - [`per_stream_accum`]：单轮流内的 `Cell`/`RefCell` 累计（正文增量计数、结束 reason 等），与 ctx 分层。
//! - [`stream_turn_scratch_state`]：单轮流 **lane + 尾泡 + FIFO** 收进 **单一 `RefCell` 快照**（与 `stream_turn_state` 枚举语义对齐）。
//! - [`stream_sse_scratch`]：[`StreamSseScratch`] 句柄，委托 [`stream_turn_scratch_state::StreamTurnScratchState`]，并挂载 [`stream_control_reducer`]。
//! - [`stream_control_reducer`]：单次 attach 的粗粒度阶段枚举与事件归约（阶段 A：观测 + 单测）。
//! - [`stream_turn_state`]：模型输出车道 [`StreamModelOutputLane`] 及 `lane_*` 的 `Cell` 薄封装（单测与热路径）。
//! - `shell_abort`：`AbortController` 与用户取消 Mutex 的集中读写。
//! - [`callbacks`]：装配 `ChatStreamCallbacks`（各 `on_*`），与 `send_chat_stream` 契约对齐；实现拆为 `callbacks/helpers`、`callbacks/builders`、`callbacks/assemble`。
//! - [`stream_attach_lifecycle`]：单次 attach 在 `spawn_local` 前的同步步骤（[`prepare_stream_attach`]、[`stream_attach_lifecycle::StreamAttachPrepared`]）。
//! - 壳层回合 busy 与 attach 代际见 **[`crate::app::chat::turn_lifecycle`]**（[`StreamControlSignals::begin_stream_run`] / [`StreamControlSignals::apply_release_turn_and_stream_run`]）。

mod callbacks;
mod context;
pub(crate) mod foreground_resume;
mod per_stream_accum;
mod shell_abort;
mod stream_attach_lifecycle;
pub(crate) mod stream_control_reducer;
mod stream_sse_scratch;
mod stream_turn_scratch_state;
mod stream_turn_state;
mod turn_canonical;

use crabmate_client_api::session_mode::is_known_mode;
use std::rc::Rc;
use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{SendChatStreamParams, send_chat_stream};
use crate::app::chat::hydrate::session::bump_session_hydrate_nonce;
use crate::app::chat::turn_lifecycle::TurnLifecycleEvent;
use crate::chat_session_state::ChatSessionSignals;
use crate::i18n::Locale;

use super::super::handles::ComposerStreamShell;
use stream_attach_lifecycle::prepare_stream_attach;

/// 长生命周期句柄：`attach` 闭包捕获，供每次发起流式请求复用。
pub(super) struct ComposerStreamHandles {
    pub chat: ChatSessionSignals,
    pub locale: RwSignal<Locale>,
    pub selected_agent_role: RwSignal<Option<String>>,
    pub agent_role_user_override: RwSignal<bool>,
    pub selected_session_mode: RwSignal<String>,
    pub session_mode_user_override: RwSignal<bool>,
    /// 权限等级意图（与设置页 / 底栏 chip 写的是**同一个**信号）。
    ///
    /// **走实参，不走 `try_chat_shell_ctx()`**：本函数在接线期执行，而
    /// `provide_context(ChatShellLeptosContext)` 在 `app_body` 里、比它晚 —— ctx 那时恒为
    /// `None`，意图于是从来进不了 `/chat/stream` 请求体（首轮会话尤其明显：没有已绑定会话，
    /// `POST /conversation/state` 那条写路径也走不了，选过的档压根没到服务端）。
    pub selected_permission_level: RwSignal<Option<String>>,
    pub shell: ComposerStreamShell,
}

type AttachChatStreamFn =
    dyn Fn(String, Vec<String>, String, Option<serde_json::Value>) + Send + Sync;

pub(super) type AttachChatStreamArc = Arc<AttachChatStreamFn>;

pub(super) fn make_attach_chat_stream(h: ComposerStreamHandles) -> AttachChatStreamArc {
    let ComposerStreamHandles {
        chat,
        locale: locale_sig,
        selected_agent_role,
        agent_role_user_override,
        selected_session_mode,
        session_mode_user_override,
        selected_permission_level,
        shell,
    } = h;

    Arc::new({
        let shell_outer = shell.clone();
        let chat = chat;
        let locale_sig = locale_sig;
        let selected_agent_role = selected_agent_role;
        let agent_role_user_override = agent_role_user_override;
        let selected_session_mode = selected_session_mode;
        let session_mode_user_override = session_mode_user_override;
        move |user_text: String,
              image_urls: Vec<String>,
              asst_id: String,
              clarify_json: Option<serde_json::Value>| {
            let conv = chat.session_sync.with(|s| s.stream_conversation_id());
            let prepared = prepare_stream_attach(chat, &shell_outer, locale_sig, asst_id.clone());
            let agent_role = selected_agent_role.get();
            agent_role_user_override.set(false);
            let session_mode = {
                let m = selected_session_mode.get().trim().to_ascii_lowercase();
                if is_known_mode(&m) { Some(m) } else { None }
            };
            session_mode_user_override.set(false);
            // 意图原样透传：归一发生在选择器落地那一刻，这里不再「修正」用户的选择。
            // 发送时才读值，所以「刚改档、立刻发消息」用的是新档。
            let permission_level = selected_permission_level.get_untracked();
            let cbs = callbacks::build_chat_stream_callbacks(Rc::clone(&prepared.stream_ctx));

            let gen_snapshot = prepared.attach_generation;
            let shell_for_stream_err = shell_outer.clone();
            let on_error_spawn = cbs.on_error.clone();
            let appr = prepared.approval_session_id.clone();
            spawn_local(async move {
                shell_for_stream_err.stream.dispatch_turn_lifecycle(
                    TurnLifecycleEvent::HttpStreamOpened {
                        attach_generation: gen_snapshot,
                    },
                );
                let stream_result = send_chat_stream(SendChatStreamParams {
                    message: user_text,
                    image_urls,
                    conversation_id: conv,
                    agent_role,
                    session_mode,
                    permission_level,
                    approval_session_id: Some(appr),
                    stream_resume_job_id: None,
                    stream_resume_after_seq: None,
                    signal: &prepared.abort_signal,
                    cbs: cbs.clone(),
                    loc: locale_sig.get_untracked(),
                    clarify_questionnaire_answers: clarify_json,
                })
                .await;
                if chat.stream_attach_generation_untracked() != gen_snapshot {
                    return;
                }
                // HTTP 读取结束后强制回落壳层 busy，避免悬挂连接或回调提前 return 时状态栏卡死。
                // 会话内 Loading 工具占位仅在 `on_error` / 用户中止等路径于 `messages` 上收口；本层不改时间线。
                // 正常路径仍由 `on_done` / `on_stream_ended` / `on_error` 与上述收口协同清理。
                shell_for_stream_err
                    .stream
                    .apply_release_turn_and_stream_run(gen_snapshot);
                if let Err(e) = stream_result {
                    if shell_abort::user_cancelled_flag(&shell_for_stream_err) {
                        crate::mobile_stream_keepalive::on_stream_attach_finished();
                        return;
                    }
                    if crate::i18n::is_stream_stopped_error(&e) {
                        crate::mobile_stream_keepalive::on_stream_attach_finished();
                        return;
                    }
                    if crate::i18n::is_stream_gone_error(&e) {
                        // #780：续流的 job 已不在服务端内存（那一轮跑完并落盘了 / serve 重启过）
                        // ⇒ 以**服务端会话**为真相重灌（工具结果就在那条记录里），别弹「对话失败」。
                        bump_session_hydrate_nonce(chat);
                        crate::mobile_stream_keepalive::on_stream_attach_finished();
                        return;
                    }
                    shell_for_stream_err.stream.status_err.set(Some(e.clone()));
                    on_error_spawn(e);
                }
                crate::mobile_stream_keepalive::on_stream_attach_finished();
            });
        }
    })
}

pub(crate) use shell_abort::{
    abort_in_flight_stream, mark_user_cancelled, spawn_post_chat_stream_cancel,
};

#[cfg(test)]
mod permission_intent_source_tests {
    /// 权限意图必须是**实参传进来的信号**，不能去读壳层 ctx。
    ///
    /// 回归锁：`make_attach_chat_stream` 在接线期执行，而 `provide_context(ChatShellLeptosContext)`
    /// 在 `app_body` 里、比它晚 —— ctx 那时恒为 `None`，`permission_level` 于是从来没进过
    /// `/chat/stream` 请求体。首轮会话尤其明显：还没有已绑定会话，`POST /conversation/state`
    /// 那条写路径也走不了，选过的档压根没到服务端（服务端按默认档 `approved` 跑，审批照弹）。
    /// `visibilitychange` 那条续传路径同理 —— 回调跑的时候没有响应式 owner。
    ///
    /// 用 `concat!` 拼被禁的名字：本文件自己 `include_str!` 进来看，别让断言文本自证命中。
    #[test]
    fn the_send_and_resume_paths_read_the_intent_signal_not_the_context() {
        let banned = concat!("try_chat_shell", "_ctx");
        for src in [include_str!("mod.rs"), include_str!("foreground_resume.rs")] {
            // 注释里可以解释「为什么不走 ctx」；要查的是**代码**里还有没有那次调用。
            let code: String = src
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !code.contains(banned),
                "发送 / 续传路径不得经壳层 ctx 取权限意图（接线期与可见性回调里 ctx 恒 None）"
            );
            assert!(
                src.contains("selected_permission_level"),
                "权限意图要作为实参信号传进来"
            );
        }
    }
}
