//! 历史回放：`GET /conversation/messages` → transcript 行。
//!
//! 单独成模块而不是写进 `mod.rs`：那里已贴着 920 行门禁（同 `body_memo.rs` 的理由）。
//!
//! 回放是**只读**的：不写会话索引、不做 revision 合并、不产生任何副作用。
//! Desktop 的「切换会话 = 换一份 transcript」在这里同样成立，但**先不清屏**：
//! 屏幕只在拿到内容后才被替换，请求期间保留原内容加一行进度提示。这样请求失败时
//! 用户（连同绑定回滚）还在原来的位置，而不是对着一块空白。
//!
//! 回包是异步的，所以「这次回包还该不该落到屏幕上」必须显式判断（[`should_apply_reply`]）：
//! 等它的这段时间里用户可能已经切走、新建会话或直接开聊。

use crabmate_client_api::markdown_normalize::balance_unclosed_fence;
use crabmate_client_api::prompt_tokens::TiktokenPromptTokensSnapshot;
use crabmate_client_api::tool_display::is_placeholder_summary;
use crabmate_client_api::{ConversationMessagesResponse, ReplayRow};
use crabmate_tool_card::{ToolCardInput, flatten_tool_note, parse_tool_envelope};
use unicode_width::UnicodeWidthChar;

use super::state::{HistoryPage, HistoryRequest, LineKind, ReplayLine};
use super::tool_summary::tool_end_text;
use super::{LaneApp, WorkerJob};
use crate::tool_row::{row_detail, row_signal, row_signal_from_output, tool_card_input_running};

/// 历史工具行正文只留首行的前若干**显示列宽**。
///
/// 服务端存的是完整输出，一次 `read_file` 就可能上百行；实时路径本来也只显示一行摘要。
/// 按列宽而不是字符数截断：96 个汉字约 192 列，折行之后就不再是「一行摘要」了。
const TOOL_HEAD_WIDTH: usize = 96;

/// 请求回放：记下在途状态 → 绑定会话 → 清空 transcript → 发 worker job。
///
/// `prev_conversation_id` 由**调用方**给：它必须是「切换**前**那个视图的绑定」，而
/// `switch_to_conv` 在调用这里之前就把旧会话挪进了停泊槽（`st.conversation_id` 已被清空）。
/// 早先在本函数里读 `app.st.conversation_id` 记 prev，于是切换路径上它**永远**是 `None`
/// —— 失败回退那一支因此一直退到「开一条新会话」，正是「点了又回弹」的成因。
pub(super) fn replay_into(
    app: &mut LaneApp<'_>,
    conversation_id: String,
    title: Option<&str>,
    prev_conversation_id: Option<String>,
) {
    let label = title.unwrap_or("(by id)").to_string();
    // 先记 pending 再绑定：回包到达时要靠它判断「是不是我这次请求」。
    app.st.history_pending = Some(HistoryRequest {
        conversation_id: conversation_id.clone(),
        prev_conversation_id,
        title: label.clone(),
    });
    app.st.conversation_id = Some(conversation_id.clone());
    // 旧会话的用量不能留在状态栏上等新快照覆盖（切换失败时它还会一直在）。
    app.st.clear_usage();
    // 先不清屏：拿到内容后才在 `apply_page` 里替换。请求失败时原来的对话还在。
    app.st
        .push_line(LineKind::System, &format!("正在载入会话「{label}」的历史…"));
    let sent = app
        .job_tx
        .send(WorkerJob::ConversationHistory {
            conversation_id,
            before_index: None,
        })
        .is_ok();
    if !sent {
        app.st.history_pending = None;
        app.st
            .push_line(LineKind::System, "载入历史失败：worker 已退出");
    }
}

/// 回灌一页历史；过期回包直接丢弃。
pub(super) fn on_result(
    app: &mut LaneApp<'_>,
    conversation_id: &str,
    before_index: Option<u32>,
    result: Result<ConversationMessagesResponse, String>,
    snapshot: Option<TiktokenPromptTokensSnapshot>,
) {
    // 前插页与「切换会话回放」是两条独立的落地路径：前者不清屏、不动绑定，
    // 只认自己那个在途标记（`history_page.loading`）。
    if before_index.is_some() {
        on_older_result(app, conversation_id, result);
        return;
    }
    let Some(pending) = app.st.history_pending.as_ref() else {
        return;
    };
    let pending_matches = pending.conversation_id == conversation_id;
    let applies = should_apply_reply(
        app.st.running(),
        pending_matches,
        app.st.conversation_id.as_deref() == Some(conversation_id),
    );
    if !applies {
        // 只清「就是这次请求」的 pending：否则会把一个更新的在途请求一起清掉。
        if pending_matches {
            app.st.history_pending = None;
        }
        return;
    }
    let Some(pending) = app.st.history_pending.take() else {
        return;
    };
    // 用量快照只在这一支应用：回包被判为「不该生效」时（切会话失败 / 回合在途）跳过，
    // 与 Web 端一致 —— 否则会把上一次会话的水位记到当前会话上。
    match result {
        Ok(resp) => {
            // 快照只属于**真正落地**的那条会话：失败回退时在这里写就等于把目标的水位
            // 记到原会话头上（回退路径自己会把停泊那份的用量整套接回来）。
            if let Some(snap) = snapshot {
                app.st.set_prompt_tokens(snap);
            }
            apply_page(app, &pending, &resp);
        }
        Err(e) => revert_after_failed_replay(app, &pending, &e),
    }
}

/// 回放失败：把**切换前那个视图**整套接回来并说明原因，绝不新建会话。
///
/// 三件事，缺一件这个「回退」就是残缺的：
///
/// 1. **草稿换回**（顺序要紧）：此刻绑定还是目标会话，`swap_draft_in(prev)` 因此把目标那份
///    存回它自己名下、再取回原会话那份；
/// 2. **接回停泊槽**：切走时 `switch_to_conv` 已经把原会话的整份状态（transcript / 在途
///    取消 / 断点 / 用量）挪进 `parked`。只改绑定的话，屏幕上留下的是切走后的空视图 ——
///    「回退」就成了「把历史丢了」，而且同一会话在槽里与视图上各有一份，随后发消息时两边
///    开始打架；
/// 3. **光标吸附**：失败后高亮不该停在没进去的那一行。
///
/// `prev_conversation_id = None` 不是「没有地方可回」—— 它表示切换前站在**未绑定会话**上
/// （`/conv new` 之后还没发消息，或刚删完会话），那份状态同样在停泊槽里（键就是 `None`）。
///
/// 原先这一支会 `new_session()`：于是「读历史失败」这个**只读**动作反而往会话索引里插一行，
/// 并把界面弹回一个新会话 —— 线上症状「点了会话又回弹到新会话」就是它（站在空会话上点另一
/// 条、而那条的 `conversation_id` 在 serve 侧已不存在时，回放必失败）。真没有行也不怕：
/// 下一条消息的 `bind_new_session` / `ensure_session_listed`（#618）会补上，不必在这里抢着建。
fn revert_after_failed_replay(app: &mut LaneApp<'_>, pending: &HistoryRequest, e: &str) {
    let prev = pending.prev_conversation_id.clone();
    app.swap_draft_in(prev.as_deref());
    // 不在槽里（刚启动、或那条已被丢弃）时只能把绑定改回去：此时视图是切走后的空壳，
    // 没有历史可接。
    if !app.restore_parked_session(&prev) {
        app.st.conversation_id = prev.clone();
    }
    // 光标吸附回原会话那一行：`put_session_slot` 保留的是**视图**的 `selected`（= 没进去的
    // 那一行），不吸附的话左栏高亮与实际绑定不一致。
    if let Some(cid) = prev.as_deref()
        && let Some(idx) = app
            .st
            .sessions
            .iter()
            .position(|r| crate::serve::conversation_id_for_resume(r) == Some(cid))
    {
        app.st.selected = idx;
    }
    let landing = if prev.is_some() {
        "已回到原会话，可直接输入"
    } else {
        "已回到未绑定会话，可直接输入"
    };
    app.st.push_line(
        LineKind::System,
        &format!("载入会话「{}」的历史失败：{e}（{landing}）", pending.title),
    );
}

/// `/older` 的门控结果（纯函数便于单测：`load_older` 本身绑着 worker 通道）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum OlderGate {
    Enqueue {
        conversation_id: String,
        before_index: u32,
    },
    Refuse(&'static str),
}

/// 能不能往前翻一页；不能时给出**为什么**，而不是静默无事发生。
fn older_gate(
    running: bool,
    replay_pending: bool,
    conversation_id: Option<&str>,
    page: Option<&HistoryPage>,
) -> OlderGate {
    if running {
        return OlderGate::Refuse("回合进行中：等这一轮结束（或 Ctrl+C 取消）后再翻历史");
    }
    // 切换会话的回放还在途：`replay_into` 已经改绑 `conversation_id`，但 `history_page`
    // 仍是**上一个会话**的游标。放行就等于拿旧游标去请求新会话，回包还能通过下面
    // `on_older_result` 的 `same_session` 门控 —— 前插进来的那页属于别的会话。
    if replay_pending {
        return OlderGate::Refuse("正在载入会话历史，稍后再翻更早的消息");
    }
    let Some(cid) = conversation_id.map(str::trim).filter(|c| !c.is_empty()) else {
        return OlderGate::Refuse(
            "当前没有可翻的会话历史（先聊一句让它落盘，或用 /conv use 打开一个会话）",
        );
    };
    let Some(page) = page else {
        return OlderGate::Refuse("当前没有分页游标（先 /conv use 打开已落盘的会话）");
    };
    if page.loading {
        return OlderGate::Refuse("正在加载更早的消息…");
    }
    if !page.has_older {
        return OlderGate::Refuse("已经是第一条消息了（没有更早的历史）");
    }
    OlderGate::Enqueue {
        conversation_id: cid.to_string(),
        before_index: page.window_start,
    }
}

/// `/older`：把游标之前的一页历史拉回来并前插到 transcript 头部。
pub(super) fn load_older(app: &mut LaneApp<'_>) {
    match gate_older(app) {
        OlderGate::Enqueue {
            conversation_id,
            before_index,
        } => enqueue_older(app, conversation_id, before_index, false),
        OlderGate::Refuse(msg) => app.st.push_line(LineKind::System, msg),
    }
}

/// 滚到顶继续上翻（PgUp）自动续翻：与 `/older` 同一条路，但**拒绝时静默** ——
/// 在顶连按 PgUp 是高频动作，每按一次就往 transcript 写一行提示只会变成噪音。
/// 发请求失败同样静默：worker 已断时连按会刷出一屏一样的错误。
pub(super) fn load_older_on_top(app: &mut LaneApp<'_>) {
    if let OlderGate::Enqueue {
        conversation_id,
        before_index,
    } = gate_older(app)
    {
        enqueue_older(app, conversation_id, before_index, true);
    }
}

/// 门控求值：`/older` 与「到顶续翻」必须共用同一组理由，否则两条路径会各自漂移。
fn gate_older(app: &LaneApp<'_>) -> OlderGate {
    older_gate(
        app.st.running(),
        app.st.history_pending.is_some(),
        app.st.conversation_id.as_deref(),
        app.st.history_page.as_ref(),
    )
}

/// 真正发出翻页请求；`worker` 已退出时回滚在途标记，并按 `quiet` 决定是否说明原因。
fn enqueue_older(app: &mut LaneApp<'_>, conversation_id: String, before_index: u32, quiet: bool) {
    app.st.set_older_loading(true);
    let sent = app
        .job_tx
        .send(WorkerJob::ConversationHistory {
            conversation_id,
            before_index: Some(before_index),
        })
        .is_ok();
    if !sent {
        app.st.set_older_loading(false);
        if !quiet {
            app.st
                .push_line(LineKind::System, "加载更早的消息失败：worker 已退出");
        }
    }
}

/// 前插页回包：只在「仍停在同一会话、没有回合在跑、确实有一次翻页在途」时落地。
///
/// 其余情形（切走了 / 已开聊 / `/conv new`）把回包丢掉 —— 与 [`should_apply_reply`]
/// 对切换回放的门控同源，只是这里认的是另一份在途标记。
fn on_older_result(
    app: &mut LaneApp<'_>,
    conversation_id: &str,
    result: Result<ConversationMessagesResponse, String>,
) {
    let waiting = app.st.history_page.is_some_and(|page| page.loading);
    let same_session = app.st.conversation_id.as_deref() == Some(conversation_id);
    if !waiting || !same_session || app.st.running() {
        app.st.set_older_loading(false);
        return;
    }
    match result {
        Ok(resp) => {
            let rows = rows_to_lines(&resp);
            let n = rows.len();
            app.st.prepend_replayed(rows);
            // 空页还带 `has_older: true` 是服务端异常态：收敛成「没有更早」，否则
            // `/older` 会反复请求同一页、每次前插 0 行。
            app.st
                .set_history_page(resp.window_start_index, resp.has_older && n > 0);
            let tail = if app.st.has_older_pages() {
                "（仍有更早：继续 /older）"
            } else {
                "（已到最早一条）"
            };
            app.st
                .push_line(LineKind::System, &format!("已加载更早的 {n} 条消息{tail}"));
        }
        Err(e) => {
            app.st.set_older_loading(false);
            app.st
                .push_line(LineKind::System, &format!("加载更早的消息失败：{e}"));
        }
    }
}

/// 回包是否还能落到屏幕上。
///
/// 四种情况必须丢弃：
/// - 没有配套的在途请求（`replay_into` 之外来的，或已被用户的动作清掉）；
/// - 不是这次请求（连切两次会话，先发的那个回包晚到）；
/// - 当前绑定已经不是它（用户切走 / `/conv new`）；
/// - 回合在跑——屏幕上已经是新的对话内容，清屏就是丢用户的东西。
fn should_apply_reply(running: bool, pending_matches: bool, current_matches: bool) -> bool {
    !running && pending_matches && current_matches
}

/// 把一页历史写进 transcript。
fn apply_page(
    app: &mut LaneApp<'_>,
    pending: &HistoryRequest,
    resp: &ConversationMessagesResponse,
) {
    let rows = rows_to_lines(resp);
    app.st.reset_transcript();
    // 游标必须在 `reset_transcript` 之后写：它会连 `history_page` 一起清掉。
    app.st
        .set_history_page(resp.window_start_index, resp.has_older);
    if rows.is_empty() {
        // 空会话（刚建、还没发过消息）：说清可以直接输入，别报「载入了 0 行」。
        app.st.push_line(
            LineKind::System,
            &format!("会话「{}」暂无历史消息（可直接输入）", pending.title),
        );
        return;
    }
    for (kind, text, tool_ok, detail, path) in rows {
        // `tool_ok` 来自信封的 `ok`：它决定正文颜色（成功绿 / 失败红），不回传就只剩
        // 文案里的 `✓/✗`，与现场的颜色对不上。纯文本结果没有信号，仍是 `None`。
        // 历史行一律记为「已结束」（`push_replayed_line` 内部就是这么落的），
        // 所以不会被画成「进行中」。
        // `detail` 是 #733 的：回放行也带 `/detail` 的正文（与实时路径同一份生成器）。
        app.st
            .push_replayed_line(kind, &text, tool_ok, detail.as_deref(), path.as_deref());
    }
    // 回放历史也默认折叠（issue #369）：「回合结束 **与历史回放**」是同一条契约，`/older` 前插
    // 那一侧（`state_history::prepend_replayed`）早就在调，这里曾漏 —— 打开一个聊过多轮的会话
    // 就是满屏 thinking / 工具行，与刚在线跑完那一轮折成一条摘要的样子不同。
    app.st.fold_process_runs(None);
    app.st
        .push_line(LineKind::System, &summary_line(pending, resp));
}

/// 载入完成后的汇总行。
///
/// 明说「已续接」：启动时自动回放会绑定该会话，之后输入的消息续进它而不是新开会话
/// —— 这一点必须让用户看得见，否则会以为自己在一个新对话里。
fn summary_line(pending: &HistoryRequest, resp: &ConversationMessagesResponse) -> String {
    let mut facts = vec![format!("{} 条消息", resp.total_count)];
    // 服务端没给 revision 时是 0：别打出「revision 0」，那看起来像 bug。
    if resp.revision > 0 {
        facts.push(format!("revision {}", resp.revision));
    }
    if resp.has_older {
        facts.push("更早的消息用 /older 加载".to_string());
    }
    format!(
        "已续接会话「{}」（{}；要开新会话用 `/conv new`）",
        pending.title,
        facts.join("，")
    )
}

/// 启动后第一次拿到会话列表：**默认续接** serve 侧「正在用的那个会话」并回放它。
///
/// 这条口径订正过一次，两头的理由都留在这里：
/// - 曾经是「一拿到列表就回放 `active_session_id`」，后来因为「打开终端 = 接着上次 /
///   别人的对话」「继承不是本次选的工具目录」而整段关掉，只留显式 `conversation_id`；
/// - 但 `tui` 子命令**没有** `--conversation-id`（只有 `chat` / `repl` / `connect` 有），
///   于是「显式续接」这条后路在全屏界面里不存在 —— 启动恒为空白 transcript，而左栏明明
///   列着历史。现在恢复默认加载。
///
/// 代价明着付、写在屏幕上：载入哪个会话由 [`replay_into`] 的系统行点名（「正在载入会话
/// 「<title>」的历史…」），要开新对话用 `/conv new`，要换会话用左栏 Enter / `/conv use`。
/// 多端共用同一台 serve 时两处会落在同一个会话上 —— 这是「默认续接」的固有代价。
///
/// 优先级：显式 `conversation_id`（CLI / lane 指定）＞ serve 的 `active_session_id` 那一行。
/// 只尝试一次：否则每次 `r` 刷新左栏都会重放并冲掉当前 transcript。
pub(super) fn replay_startup_conversation(app: &mut LaneApp<'_>) {
    if app.index.history_auto_replayed {
        return;
    }
    app.index.history_auto_replayed = true;
    // 屏幕上已经有内容（索引首次拉取失败、用户先聊起来了，之后刷新才成功）：
    // 此时回放会把正在进行的对话冲掉，宁可不回放。
    if !app.st.lines.is_empty() {
        return;
    }
    // 已经有一次回放在途（首屏极快、用户先 `/conv use` 过）：再发一次只会多打一个请求、
    // 多一条「正在载入」行，晚到的回包还得靠 `should_apply_reply` 挡掉。
    if app.st.history_pending.is_some() {
        return;
    }
    if let Some(existing) = app.st.conversation_id.clone() {
        let prev = app.st.conversation_id.clone();
        replay_into(app, existing, None, prev);
        return;
    }
    // serve 报的 active 会话 = 左栏标记为「在用」的那一行；找不到就放弃，宁可空白也不挑
    // 一个「差不多的」会话喂给用户。
    let Some(pos) = app
        .st
        .sessions
        .iter()
        .position(|r| Some(r.id.as_str()) == app.st.active_session_id.as_deref())
    else {
        return;
    };
    // 借选中态复用 `selected_resume`（「这行能不能续」只有那一份判定），拿不到就**把光标
    // 还原**：那一行可能是 `/conv new` 刚建、还没有 cid 的空行，把光标留在那里等于悄悄
    // 改掉 `apply_pending_select` 刚定位好的行。
    let previous_selected = app.st.selected;
    app.st.selected = pos;
    let Some(resume) = app.st.selected_resume() else {
        app.st.selected = previous_selected;
        return;
    };
    let title = app.st.sessions[pos].title.trim().to_string();
    let prev = app.st.conversation_id.clone();
    replay_into(
        app,
        resume,
        (!title.is_empty()).then_some(title.as_str()),
        prev,
    );
}

/// 响应 → (行类型, 文本, 工具成败)。抽成纯函数便于单测：`apply_page` 剩下的只是作用到 `UiState`。
/// 第三项只对工具行有值，其余恒 `None`。
///
/// 助手正文先过 [`balance_unclosed_fence`]：回放是**终态**，一条消息里多出的孤儿开符
/// （模型写到一半的 ``` / 服务端展示合并留下的残片）会让 TUI 把余下正文全部涂成代码块
/// （`md::assistant_styled_text` 的 `in_fence` 进去就不出来）。流式期间不能这么做 ——
/// 那时停在未闭合围栏是正常状态，提前「修正」会让代码块在闭合瞬间跳变。
fn rows_to_lines(resp: &ConversationMessagesResponse) -> Vec<ReplayLine> {
    resp.replay_rows()
        .into_iter()
        .map(|row| match row {
            ReplayRow::User(t) => (LineKind::User, t, None, None, None),
            ReplayRow::Thinking(t) => (LineKind::Thinking, t, None, None, None),
            ReplayRow::Assistant(t) => (
                LineKind::Assistant,
                balance_unclosed_fence(&t),
                None,
                None,
                None,
            ),
            ReplayRow::Tool { name, body } => {
                let (text, ok, detail, path) = tool_history_row(&name, &body);
                (LineKind::Tool, text, ok, detail, path)
            }
            // 技能行与实时路径共用 `skill_line` 的文案：同一条注入不能在现场和回放里
            // 说两种话。
            ReplayRow::SkillInject(info) => (
                LineKind::Skill,
                super::skill_line::skill_line_text(&info),
                None,
                None,
                None,
            ),
        })
        .collect()
}

/// 历史工具行：`(文案, 成败, 详情)`。
///
/// `role=tool` 落盘的正文有两种形态：纯文本结果，或 `{"crabmate_tool":{…}}` 信封。
/// 后者必须解包——实时路径的 `note` 取的是 serve 的 `metadata.summary`，整段 JSON
/// 直接印出来会让回放和现场差一整条街。信封里的 `ok` 同时决定文案的 `✓`/`✗`
/// **和正文颜色**，所以要一起返回；纯文本结果没有信号 → `None`（不猜成败）。
///
/// 详情自 #733 起走共享出口（与 Desktop 同一份）：回放的 `/detail` 因此也能用，
/// 不再是「只有本进程跑过的工具带详情」。
fn tool_history_row(
    name: &str,
    body: &str,
) -> (String, Option<bool>, Option<String>, Option<String>) {
    if let Some(input) = parse_tool_envelope(body, Some(name)) {
        // 与实时路径同源（#731）：有 summary 时一行文案走工具卡的 compact 生成器
        // （取旁侧信号，名字已由标签承担）；没有 summary / 生成不出内容时保持原来的
        // 「summary → 输出首行」兜底。
        //
        // 去重喂的是**未截断**的 `signal`：实时路径的 `note` 就是它；回放若喂
        // `head_excerpt` 之后那串（96 显示列），长信号剥不掉详情首行 —— 同一条结果
        // 实时与回放会展开出不同的文本（#733 review）。
        let signal = note_signal(&input);
        let note = signal
            .as_deref()
            .map(head_excerpt)
            .or_else(|| tool_note(&input.name, input.summary.as_deref(), &input.output));
        let detail = row_detail(&input, signal.as_deref().unwrap_or_default());
        return (
            tool_end_text(&input.name, input.ok, note.as_deref()),
            input.ok,
            detail,
            // 这一行指哪个文件（issue #845 项 4）：与实时路径同一个共享规则。
            crabmate_tool_card::primary_path(&input),
        );
    }
    // 纯文本结果（老 serve，没有信封）：只能从正文推。仍先问共享生成器从输出正文推导的
    // 信号（`命令：git status` → `git status`）—— 直接印正文首行会与标签叠成
    // `命令执行: 命令：git status`。
    let mut plain = tool_card_input_running(name, "", None, None, None);
    plain.output = body.to_string();
    let note = note_signal(&plain)
        .map(|s| head_excerpt(&s))
        .or_else(|| tool_note(name, None, body));
    (
        tool_end_text(name, None, note.as_deref()),
        None,
        None,
        crabmate_tool_card::primary_path(&plain),
    )
}

/// 回放的工具行**旁侧信号**（未截断）：`summary` 非空时走共享 `row_signal`（与实时路径
/// 同一个入口），没 summary 时 `None`，由调用方回退「输出首行」。
///
/// 显示那一行要截断（[`head_excerpt`]，96 显示列）；喂 `row_detail` 的**去重**必须用它
/// 原值：截断后的串与详情首行对不上，长信号就剥不掉那一行（#733 review）。
fn note_signal(input: &ToolCardInput) -> Option<String> {
    input
        .summary
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .and_then(|_| row_signal(input))
        // 没有 `summary`（信封缺该字段）时仍问共享生成器从**输出正文**推导的信号：
        // `run_command` 的 `命令：git status` → `git status`，否则回放那一行会退到
        // 输出首行，与标签槽叠成 `命令执行: 命令：git status`。
        .or_else(|| row_signal_from_output(input))
}

/// 摘要：`summary` 优先，其次结果正文首行；先压成单行，再按显示宽截断。
///
/// 压平必须先做：`summary` 可能是「工具名 \n 工具名: 详情」，只取首行会留下一句纯
/// 工具名（信息全丢），不压平则整段挤进一行、名字出现两次。
fn tool_note(name: &str, summary: Option<&str>, body: &str) -> Option<String> {
    // 占位摘要（Server 摘要推导失败时的 `tool: <name>`）没有信息量，还会把工具行
    // 退回「只有工具名」：丢掉它，宁可回退到结果正文首行。
    let raw = summary
        .filter(|s| !s.trim().is_empty() && !is_placeholder_summary(name, s))
        .or_else(|| body.lines().next())?;
    let flat = flatten_tool_note(name, raw)?;
    Some(head_excerpt(&flat))
}

/// 首行按**显示列宽**截断（宽字符按 2 列算）。
fn head_excerpt(line: &str) -> String {
    let mut out = String::new();
    let mut width = 0usize;
    for ch in line.trim().chars() {
        let w = ch.width().unwrap_or(0);
        if width + w > TOOL_HEAD_WIDTH {
            break;
        }
        width += w;
        out.push(ch);
    }
    out
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
