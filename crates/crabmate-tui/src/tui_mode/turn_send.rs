//! 发一轮对话：`ChatStreamOptions` 的装配与交给 worker 的派发。
//!
//! 从 `mod.rs` 拆出（单文件 ≤920 行门禁）。两个函数成对出现的原因：
//! `/resume` 与普通回合必须走 **同一套** 装配，只差一个 `stream_resume`，
//! 否则续流回来的那一轮参数会和原来那次请求不一致（模型、温度、role…）。

use crate::serve::{ChatStreamOptions, StreamCancel, StreamResume, new_approval_session_id};

use super::LaneApp;
use super::resume::TurnEcho;
use super::settings::{build_turn_client_llm, merge_turn, turn_temperature, turn_tool_cache_secs};
use super::state::LineKind;
use super::worker::{TurnRequest, WorkerJob};

impl LaneApp<'_> {
    /// 组装一轮的 `ChatStreamOptions`：override ＞ user-data 合成随轮字段；空白不发送
    /// （回落 serve 默认）。
    pub(super) fn build_turn_opts(
        &self,
        message: &str,
        stream_resume: Option<StreamResume>,
    ) -> ChatStreamOptions {
        let stored = self.persisted.as_ref();
        let model = merge_turn(
            &self.overrides.model,
            stored.and_then(|p| p.model.as_deref()),
        );
        let api_base = merge_turn(
            &self.overrides.api_base,
            stored.and_then(|p| p.api_base.as_deref()),
        );
        let role = merge_turn(
            &self.overrides.agent_role,
            stored.and_then(|p| p.role.as_deref()),
        );
        let session_mode = merge_turn(
            &self.overrides.session_mode,
            stored.and_then(|p| p.session_mode.as_deref()),
        );
        // 随轮 client_llm：override（model/api_base/api_key/thinking）＞ user-data
        // （context）；装配纯逻辑见 `settings::build_turn_client_llm`（空白不发送，回落
        // serve 默认）。thinking 的 override 由状态栏 `think` 开关写入 —— 点完立刻发下一轮
        // 也得按新值走，不能等 user-data 回包。
        let thinking = merge_turn(
            &self.overrides.thinking,
            stored.and_then(|p| p.thinking.as_deref()),
        );
        let client_llm = build_turn_client_llm(
            model.as_deref(),
            api_base.as_deref(),
            self.overrides.api_key.as_deref(),
            thinking.as_deref(),
            stored.and_then(|p| p.context_tokens.as_deref()),
        );
        // 温度（顶层 body.temperature，对齐 Desktop）：persisted 存原文，parse 有效才发送。
        let temperature = turn_temperature(stored.and_then(|p| p.temperature.as_deref()));
        // 只读工具缓存禁用（prefs disable=true）时顶层发 `readonly_tool_ttl_cache_secs: 0`。
        let readonly_tool_ttl_cache_secs =
            turn_tool_cache_secs(stored.and_then(|p| p.tool_cache_disabled));
        ChatStreamOptions {
            message: message.to_string(),
            approval_session_id: new_approval_session_id(),
            conversation_id: self.st.conversation_id.clone(),
            client_llm,
            agent_role: role,
            session_mode,
            // 权限等级没有 user-data 那一层（服务端持会话状态，不是客户端偏好）：
            // 只看 repl/tui 会话内的 override；None = 不表达意图。
            permission_level: self.overrides.permission_level.clone(),
            temperature,
            readonly_tool_ttl_cache_secs,
            stream_resume,
            // 普通回合不带问卷答案；`start_turn_with_clarify` 装配后再填这一格。
            clarify_questionnaire_answers: None,
        }
    }

    /// 把已组装好的回合交给 worker：重置运行态、记下原始输入、建取消通道。
    pub(super) fn dispatch_turn(&mut self, opts: ChatStreamOptions) {
        // 与 Desktop 同口径：在**别的**会话发新回合 = 先停掉那边还在跑的那一轮
        // （Desktop 是 `ac.abort()` + 抬 `attach_generation`，旧流不再写 UI）。TUI 的 worker
        // 是串行的，不停它的话新回合只能排在后面，而屏幕上看起来「已经在跑」。
        let abandoned = self.abandon_parked_turns(
            "已在别的会话发出新回合：这一轮已请求取消（一个连接同时只跑一轮）",
        );
        if abandoned > 0 {
            self.st.push_line(
                LineKind::System,
                &format!("已停掉 {abandoned} 条后台会话的在途回合（一个连接同时只跑一轮）"),
            );
        }
        // 新回合先收起问卷浮层（问卷本身不丢，`F7` 能重开）：否则它盖住这一段
        // transcript，而浮层上的 `Enter` 是一条能再发一轮的模态 —— 两个 SSE 流会
        // 并发写同一条 lane，`cancel` / `sent_turn` 也会被后发的那一轮顶掉。
        self.st.clarify_open = false;
        // 在途的历史回包从此没有落点（见 `history::should_apply_reply`）：清掉它，
        // 免得晚到的历史把刚发出的这一轮冲掉。
        self.st.history_pending = None;
        // 新回合：清上轮工具行映射并回到最新视图（搜索词保留、锚点释放）。
        self.st.reset_run_tools();
        self.st.view_offset = 0;
        // 与 `view_offset = 0` 配套：视口状态有两份，只清一份会让「在顶」残留到下一帧。
        self.st.body_at_top = false;
        self.st.release_search_anchor();
        // 上一轮若还没收到 `TurnDone`（正被这一轮顶掉）：先把它那三格的底稿收下来 ——
        // 下面几行都会覆盖掉（断点原文 / 取消标志 / 用量诊断），迟到的 `TurnDone` 只记账时
        // 要用（#907）。代际读的是**覆盖前**那个，也就是上一轮自己的代际。
        if let Some(echo) = self.sent_turn.take() {
            self.st.stash_superseded_turn(echo, self.st.cancel_sent);
        }
        // 断点要能把这一轮原样重发出去（`/resume`）。
        self.sent_turn = Some(TurnEcho {
            message: opts.message.clone(),
            conversation_id: opts.conversation_id.clone(),
        });
        self.st.begin_turn();
        self.st.cancel_sent = false;
        // 逐轮用量诊断的复位点（#472）：只有从这里复位，上一轮的「收到过快照」才不会漏到
        // 这一轮 —— 漏了就会把缺帧的轮次误记成已实测。
        self.st.turn_usage_diag.begin();
        // 本轮压缩提示的记账也在这里复位（#478）：起回合只有一个复位点，否则上一轮的
        // 行下标会指到这一轮的新行上。
        self.st.reset_trim_notice();
        // 耗时从「发出」算起：排队与建连同样是用户在等。
        self.turn_started = Some(std::time::Instant::now());
        let cancel = StreamCancel::new();
        self.cancel = Some(cancel.clone());
        let job = TurnRequest {
            session: opts.conversation_id.clone(),
            // 本轮的代际：`begin_turn` 刚抬的那个（上面那行）。worker 只是沿途把它贴回
            // 每条出站事件，UI 侧靠它丢弃上一轮的迟到事件（#898）。
            attach_generation: self.st.attach_generation,
            opts,
            cancel,
            yes: self.yes,
        };
        if self.job_tx.send(WorkerJob::Turn(Box::new(job))).is_err() {
            self.st.release_turn();
            self.sent_turn = None;
            self.st.push_line(LineKind::System, "回合 worker 已退出");
        }
    }
}
