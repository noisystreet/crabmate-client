use std::sync::mpsc;

use super::super::test_support::{test_app, test_client, test_prefs};
use super::super::worker::WorkerJob;
use super::*;
use crate::serve::{SessionIndexOp, SessionListRow};
use crate::tui_mode::state::LogLine;

/// 回放时 Server 的占位摘要（`tool: run_command`）必须被丢掉并回退到输出首行：
/// 否则重开会话的工具行又变回「只有工具名」，正是实时路径刚修掉的那个现象。
#[test]
fn replay_drops_placeholder_summary_in_favour_of_output() {
    let note = tool_note(
        "run_command",
        Some("tool: run_command"),
        "git status (exit=0):\n位于分支 main",
    );
    assert_eq!(note.as_deref(), Some("git status (exit=0):"));
}

#[test]
fn replay_prefers_real_summary_over_output() {
    let note = tool_note("run_command", Some("make -C build"), "ignored");
    assert_eq!(note.as_deref(), Some("make -C build"));
}

/// 信封里没有 `summary` 的 `run_command`：回放那一行也从输出正文推导命令本身 ——
/// 否则会退成输出首行 `命令：git status`，与标签槽叠成 `命令执行: 命令：git status`。
#[test]
fn replay_derives_the_command_from_the_output_when_summary_is_missing() {
    let body = r#"{"crabmate_tool":{"name":"run_command","ok":true,"output":"命令：git status\n退出码：0"}}"#;
    let (text, ok, _detail, _path) = tool_history_row("run_command", body);
    assert_eq!(text, "✓ 命令执行: git status", "ok={ok:?}");
}

fn pending(title: &str) -> HistoryRequest {
    HistoryRequest {
        conversation_id: "c1".to_string(),
        prev_conversation_id: None,
        title: title.to_string(),
    }
}

fn response(v: serde_json::Value) -> ConversationMessagesResponse {
    serde_json::from_value(v).expect("response parses")
}

/// 回放失败回滚时，草稿必须跟着会话一起退回：屏幕回到 A，输入框也得是 A 的。
///
/// 不修的话，用户对着 A 的 transcript 按回车，发出去的是 B 留下的那段草稿
/// —— 正是「草稿串会话」这个要消灭的问题，只是入口换到了失败回滚这条路径。
#[test]
fn failed_replay_rolls_the_draft_back_with_the_session() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    // 状态：当前在 B，输入框里是 B 的草稿；A 那边也留着半句。
    app.st.conversation_id = Some("B".to_string());
    app.drafts.save(Some("A"), "A 的半句");
    app.drafts.save(Some("B"), "B 的草稿");
    app.st.set_input("B 的草稿");
    app.st.history_pending = Some(HistoryRequest {
        conversation_id: "B".to_string(),
        prev_conversation_id: Some("A".to_string()),
        title: "A".to_string(),
    });

    on_result(&mut app, "B", None, Err("boom".to_string()), None);

    assert_eq!(
        app.st.conversation_id.as_deref(),
        Some("A"),
        "绑定应回滚到原会话"
    );
    assert_eq!(
        app.st.input_snapshot(),
        "A 的半句",
        "输入框必须跟着回滚，否则这段草稿会发到别的会话里"
    );
    assert_eq!(
        app.drafts.load(Some("B")),
        Some("B 的草稿"),
        "B 的草稿仍留在它自己名下，没有被写坏"
    );
}

/// 切换前是未绑定会话（典型：`/conv new` 之后还没发消息、或原会话刚被删）：失败后要退回
/// 那个视图，但输入框里那条**目标会话**的草稿不能变成未绑定会话的开场白。
#[test]
fn failed_replay_without_a_fallback_keeps_the_draft_off_the_new_session() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.conversation_id = Some("B".to_string());
    app.drafts.save(Some("B"), "B 的草稿");
    app.st.set_input("B 的草稿");
    app.st.history_pending = Some(HistoryRequest {
        conversation_id: "B".to_string(),
        prev_conversation_id: None,
        title: "B".to_string(),
    });

    on_result(&mut app, "B", None, Err("gone".to_string()), None);

    assert_eq!(app.st.conversation_id, None, "应改为新会话");
    assert!(
        app.st.input_snapshot().trim().is_empty(),
        "目标会话的草稿不该被带进新会话：{:?}",
        app.st.input_snapshot()
    );
    assert_eq!(
        app.drafts.load(Some("B")),
        Some("B 的草稿"),
        "草稿仍留在原会话名下"
    );
    assert!(
        app.drafts.load(None).is_none(),
        "「未绑定」槽不该收下这条草稿"
    );
}

#[test]
fn tool_history_row_uses_done_mark_and_truncates_head() {
    let long = format!("{}\ntail", "x".repeat(TOOL_HEAD_WIDTH * 2));
    let (text, ok, detail, _path) = tool_history_row("read_file", &long);
    assert!(text.starts_with("? 读取文件: "), "got {text}");
    assert!(text.chars().count() < TOOL_HEAD_WIDTH + 32, "got {text}");
    assert_eq!(ok, None, "纯文本结果没有成败信号");
    assert_eq!(detail, None, "纯文本结果没有信封 → 也没有详情");
}

/// 信封正文必须解包：整段 `{"crabmate_tool":…}` 印出来与实时差一整条街。
/// 一行文案自 #731 起由共享 compact 生成器产出（与 Desktop 同一份），`ok` 要一并带出来
/// —— 它同时决定 `✓` 与正文颜色。
#[test]
fn envelope_body_is_unwrapped_like_the_live_path() {
    let body = r#"{"crabmate_tool":{"v":1,"name":"read_file","summary":"read file: a.rs","ok":true,"output":"content\nmore"}}"#;
    let (text, ok, detail, _path) = tool_history_row("read_file", body);
    assert_eq!((text, ok), ("✓ 读取文件: a.rs".to_string(), Some(true)));
    assert!(
        detail.is_some(),
        "信封里的 output 要挂成 /detail 的正文（#733）"
    );
}

/// 生成器认不出的 summary 形状（这里是中文 `读：`）只剩通用词「文件」—— 这是共享生成器
/// 的现状而不是回退（Desktop 对同一个信封也印它），记在这里免得以后当成 bug 又查一遍。
#[test]
fn unknown_summary_shape_falls_back_to_the_generic_signal() {
    let body = r#"{"crabmate_tool":{"v":1,"name":"read_file","summary":"读：a.rs","ok":true,"output":"content\nmore"}}"#;
    let (text, ok, _detail, _path) = tool_history_row("read_file", body);
    assert_eq!((text, ok), ("✓ 读取文件: 文件".to_string(), Some(true)));
}

/// 信封没给 `summary` 时退回 output 首行；没给 `ok` 时仍是 `(done)`，不猜成败。
#[test]
fn envelope_without_summary_falls_back_to_output_head() {
    let body = r#"{"crabmate_tool":{"v":1,"name":"exec","output":"exit 0\n…"}}"#;
    let (text, ok, _detail, _path) = tool_history_row("exec", body);
    assert_eq!((text, ok), ("? exec: exit 0".to_string(), None));
}

#[test]
fn tool_history_row_without_body_keeps_name_only() {
    assert_eq!(
        tool_history_row("bash", "   "),
        ("? bash".to_string(), None, None, None)
    );
}

/// 按列宽而不是字符数：96 个汉字会折两行，必须在折行前截住。
#[test]
fn head_excerpt_counts_display_width() {
    let cjk = "汉".repeat(TOOL_HEAD_WIDTH);
    let head = head_excerpt(&cjk);
    assert_eq!(head.chars().count(), TOOL_HEAD_WIDTH / 2, "got {head}");
    // ASCII 一格一列，能放满。
    let ascii = "x".repeat(TOOL_HEAD_WIDTH + 10);
    assert_eq!(head_excerpt(&ascii).chars().count(), TOOL_HEAD_WIDTH);
}

#[test]
fn rows_to_lines_maps_roles_and_folds_tool_body() {
    let resp = response(serde_json::json!({
        "messages": [
            {"role": "user", "content": "问题"},
            {"role": "assistant", "content": "回答", "reasoning_content": "先想想"},
            {"role": "tool", "name": "read_file", "content": "1|fn main() {}\n2|}"}
        ]
    }));
    assert_eq!(
        rows_to_lines(&resp),
        vec![
            (LineKind::User, "问题".to_string(), None, None, None),
            (LineKind::Thinking, "先想想".to_string(), None, None, None),
            (LineKind::Assistant, "回答".to_string(), None, None, None),
            (
                LineKind::Tool,
                "? 读取文件: 1|fn main() {}".to_string(),
                None,
                None,
                None,
            ),
        ]
    );
}

/// 打开 / 切换会话（`apply_page`）落地的历史也要**默认折叠**：契约把「回合结束与历史回放」
/// 写成同一条，`/older` 前插那一侧早就调了 `fold_process_runs`，这里曾漏掉 —— 于是打开一个
/// 聊过多轮的会话就是满屏 thinking / 工具行，与刚在线跑完那一轮折成摘要的样子完全不同。
#[test]
fn a_replayed_page_folds_its_process_runs_by_default() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.st.conversation_id = Some("c1".to_string());
    app.st.history_pending = Some(pending("长会话"));

    // 连续两条过程行（thinking + 工具）才够 `MIN_PROCESS_RUN` 的阈值。
    let resp = response(serde_json::json!({
        "messages": [
            {"role": "user", "content": "问题"},
            {"role": "assistant", "content": "", "reasoning_content": "先想想"},
            {"role": "tool", "name": "read_file", "content": "1|fn main() {}"}
        ]
    }));
    on_result(&mut app, "c1", None, Ok(resp), None);

    let idxs: Vec<usize> = app
        .st
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind() == LineKind::Process)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(idxs.len(), 1, "连续过程行段要折成一条摘要行");
    assert_eq!(idxs[0], 1, "摘要插在段首：紧跟 user 行，成员在它之后");
    let summary = &app.st.lines[idxs[0]];
    assert!(
        summary.text().contains("2 步"),
        "摘要读数：{:?}",
        summary.text()
    );
    assert_eq!(
        app.st.lines.iter().filter(|l| l.is_hidden()).count(),
        2,
        "thinking 与工具行折进摘要，默认不渲染"
    );
    // 折得上也要展得开：`run_members` 靠「成员带 hidden / sticky」认段，所以回放行必须与实时行
    // 一样是过程行 —— 否则这一段折进去就再也打不开（`/fold` 会说「没有可展开的内容」）。
    assert_eq!(app.st.toggle_process_run(idxs[0]), Some(true));
    assert_eq!(
        app.st.lines.iter().filter(|l| l.is_hidden()).count(),
        0,
        "展开后成员重新可见"
    );
}

/// 回放的助手正文先做围栏配平：孤儿开符会让余下正文整段变代码块背景。
#[test]
fn replayed_assistant_text_drops_orphan_fence() {
    let resp = response(serde_json::json!({
        "messages": [{
            "role": "assistant",
            "content": "结论\n```rust\n这段正文被孤儿围栏挡住了\n"
        }]
    }));
    let rows = rows_to_lines(&resp);
    let (kind, text, _, _, _) = rows.first().expect("应有一行");
    assert_eq!(*kind, LineKind::Assistant);
    assert!(!text.contains("```"), "孤儿开符应被降级：{text:?}");
    assert!(text.contains("结论"), "{text:?}");
    assert!(
        text.contains("这段正文被孤儿围栏挡住了"),
        "正文不能丢：{text:?}"
    );
}

/// 信封里的 `ok` 要一路传到渲染层的 `tool_ok`：它决定正文颜色。
/// 只改文案不改颜色，回放看起来仍与现场不同。
#[test]
fn envelope_ok_reaches_the_row_as_tool_ok() {
    let resp = response(serde_json::json!({
        "messages": [{
            "role": "tool",
            "name": "read_file",
            "content": r#"{"crabmate_tool":{"v":1,"name":"read_file","summary":"read file: a.rs","ok":false,"output":"denied"}}"#
        }]
    }));
    let rows = rows_to_lines(&resp);
    assert_eq!(
        (rows[0].0, rows[0].1.clone(), rows[0].2),
        (LineKind::Tool, "✗ 读取文件: a.rs".to_string(), Some(false))
    );
    assert!(rows[0].3.is_some(), "详情也要一路带到侧表（#733）");
}

/// 回放失败要**整套**回退：绑定、历史、光标一起回来。
///
/// 切走时 `switch_to_conv` 已经把原会话（transcript / 用量 / 在途取消）挪进停泊槽；只把
/// 绑定改回去的话，屏幕上留下的是切走后的空壳 —— 用户看到的是「回弹了，历史也没了」，
/// 而且同一会话在槽里与视图上各存一份。
#[test]
fn a_failed_replay_brings_the_previous_session_back_whole() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    fn row(id: &str, cid: Option<&str>) -> SessionListRow {
        SessionListRow {
            id: id.to_string(),
            title: format!("会话 {id}"),
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: cid.map(str::to_string),
            server_revision: None,
            workspace_root: None,
        }
    }
    // 站在 A（有历史），列表里另有一条 C。
    app.st.sessions = vec![row("s_a", Some("cA")), row("s_c", Some("cC"))];
    app.st.conversation_id = Some("cA".to_string());
    app.st.push_line(LineKind::Assistant, "A 的历史");
    app.st.selected = 1;
    app.use_selected();
    assert_eq!(
        app.st.conversation_id.as_deref(),
        Some("cC"),
        "先要真的切过去（切走时 A 进停泊槽）"
    );

    on_result(&mut app, "cC", None, Err("会话不存在".to_string()), None);

    assert_eq!(
        app.st.conversation_id.as_deref(),
        Some("cA"),
        "绑定要回到原会话"
    );
    assert!(
        app.st.lines.iter().any(|l| l.text().contains("A 的历史")),
        "原会话的历史必须接回来（它一直在停泊槽里）：{:?}",
        app.st.lines.iter().map(LogLine::text).collect::<Vec<_>>()
    );
    assert_eq!(app.st.selected, 0, "光标吸附回原会话那一行");
    let _ = job_rx.try_iter().count();
}

/// 回放失败后的落点：**永远**回到切换前那个视图，绝不新建会话。
///
/// `prev = None` 不是「没有地方可回」—— 它表示切换前站在未绑定会话上。原先这一支会
/// `new_session()`，于是只读的失败反而往索引里插一行、并把界面弹回新会话（线上症状
/// 「点了会话又回弹到新会话」）。行若真的没了，下一条消息的 `ensure_session_listed` 会补。
#[test]
fn a_failed_replay_never_opens_a_new_session() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    // 切换前站在**未绑定**会话上（`/conv new` 之后还没发消息）—— 这就是 `prev = None`。
    app.st.conversation_id = None;
    app.st.history_pending = Some(HistoryRequest {
        conversation_id: "cA".to_string(),
        prev_conversation_id: None,
        title: "A".to_string(),
    });

    on_result(&mut app, "cA", None, Err("会话不存在".to_string()), None);

    assert!(
        app.st.conversation_id.is_none(),
        "要退回切换前的未绑定视图，而不是另开一条"
    );
    assert!(
        !job_rx.try_iter().any(|job| matches!(
            job,
            WorkerJob::SessionIndex(SessionIndexOp::NewBlank { .. })
        )),
        "只读的失败不许往会话索引里插行（那就是「回弹 + 左栏多一行」）"
    );
}

/// `/older` 的门控：五类拒绝理由各一例 + 唯一的放行分支带上游标。
#[test]
fn older_gate_refuses_each_reason_and_enqueues_on_the_happy_path() {
    let page = HistoryPage {
        window_start: 40,
        has_older: true,
        loading: false,
    };
    // ① 回合在跑
    assert!(matches!(
        older_gate(true, false, Some("c1"), Some(&page)),
        OlderGate::Refuse(_)
    ));
    // ② 切换会话的回放还在途：游标还是上一个会话的
    assert!(matches!(
        older_gate(false, true, Some("c1"), Some(&page)),
        OlderGate::Refuse(_)
    ));
    // ③ 没有会话绑定 / 只有空白
    assert!(matches!(
        older_gate(false, false, None, Some(&page)),
        OlderGate::Refuse(_)
    ));
    assert!(matches!(
        older_gate(false, false, Some("   "), Some(&page)),
        OlderGate::Refuse(_)
    ));
    // ④ 没有游标（未回放过）
    assert!(matches!(
        older_gate(false, false, Some("c1"), None),
        OlderGate::Refuse(_)
    ));
    // ⑤ 已有一次在途 / 已到最早一条
    let loading = HistoryPage {
        loading: true,
        ..page
    };
    assert!(matches!(
        older_gate(false, false, Some("c1"), Some(&loading)),
        OlderGate::Refuse(_)
    ));
    let exhausted = HistoryPage {
        has_older: false,
        ..page
    };
    assert!(matches!(
        older_gate(false, false, Some("c1"), Some(&exhausted)),
        OlderGate::Refuse(_)
    ));
    // 放行：`before_index` 取游标，会话 id 去掉首尾空白。
    assert_eq!(
        older_gate(false, false, Some(" c1 "), Some(&page)),
        OlderGate::Enqueue {
            conversation_id: "c1".to_string(),
            before_index: 40,
        }
    );
}

/// 回放在途时 `/older` 必须被拒：此刻 `conversation_id` 已改绑新会话，而 `history_page`
/// 仍是上一个会话的游标，放行就会把别的会话的一页前插进来。这里走完整的 `load_older`，
/// 同时断言**真的没有发出请求**，而不只是拒绝文案。
#[test]
fn load_older_is_refused_while_a_session_replay_is_in_flight() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    // 模拟 `/conv use B`：已改绑，回包还没落地。
    app.st.conversation_id = Some("B".to_string());
    app.st.history_pending = Some(HistoryRequest {
        conversation_id: "B".to_string(),
        prev_conversation_id: Some("A".to_string()),
        title: "B".to_string(),
    });
    app.st.set_history_page(40, true);

    load_older(&mut app);

    assert!(job_rx.try_recv().is_err(), "回放在途时不该发出翻页请求");
    assert!(
        !app.st.history_page.expect("page").loading,
        "在途标记不该被置起"
    );
    let last = app.st.lines.last().expect("应有一行拒绝提示");
    assert!(
        last.text().contains("正在载入会话历史"),
        "got {}",
        last.text()
    );
}

/// 到顶续翻必须**静默**：没有更早时既不请求，也不往 transcript 写「已经是第一条」——
/// 在顶连按 PgUp 是高频动作，每按一次写一行就成了噪音。
#[test]
fn load_older_on_top_is_silent_when_there_is_nothing_older() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.conversation_id = Some("c1".to_string());
    app.st.push_line(LineKind::User, "内容");
    app.st.set_history_page(0, false);
    let before = app.st.lines.len();

    load_older_on_top(&mut app);

    assert!(job_rx.try_recv().is_err(), "没有更早时不该发请求");
    assert_eq!(app.st.lines.len(), before, "拒绝理由不该落进 transcript");
}

/// 有游标时到顶续翻与 `/older` 同源：发出请求并置在途标记。
#[test]
fn load_older_on_top_enqueues_when_a_cursor_is_available() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.conversation_id = Some("c1".to_string());
    app.st.push_line(LineKind::User, "内容");
    app.st.set_history_page(40, true);

    load_older_on_top(&mut app);

    assert!(app.st.history_page.expect("page").loading, "在途标记要置起");
    assert!(
        matches!(
            job_rx.try_recv(),
            Ok(WorkerJob::ConversationHistory {
                before_index: Some(40),
                ..
            })
        ),
        "到顶续翻要带同一个游标"
    );
}

/// 前插页回包不得清屏：屏幕上已有的最新页原地保留，只在头部多出更早的行。
#[test]
fn older_result_prepends_without_resetting_the_transcript() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.conversation_id = Some("c1".to_string());
    app.st.push_line(LineKind::User, "最新的问题");
    app.st.set_history_page(2, true);
    app.st.set_older_loading(true);

    let resp = response(serde_json::json!({
        "total_count": 3,
        "window_start_index": 0,
        "has_older": false,
        "messages": [{"role": "user", "content": "更早的问题"}]
    }));
    on_older_result(&mut app, "c1", Ok(resp));

    let texts: Vec<&str> = app.st.lines.iter().map(|l| l.text()).collect();
    let older = texts.iter().position(|t| t.contains("更早的问题"));
    let newest = texts.iter().position(|t| t.contains("最新的问题"));
    assert!(older.is_some() && newest.is_some(), "{texts:?}");
    assert!(older < newest, "更早的行必须排在前面：{texts:?}");
    assert!(!app.st.has_older_pages(), "window_start=0 应视为到底");
}

/// 切走之后到达的前插回包必须丢掉（否则旧会话的历史会插进新会话）。
#[test]
fn older_result_is_dropped_after_switching_sessions() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.conversation_id = Some("c2".to_string());
    app.st.push_line(LineKind::User, "另一个会话");
    app.st.set_history_page(2, true);
    app.st.set_older_loading(true);

    let resp = response(serde_json::json!({
        "messages": [{"role": "user", "content": "旧会话的历史"}]
    }));
    on_older_result(&mut app, "c1", Ok(resp));

    let texts: Vec<&str> = app.st.lines.iter().map(|l| l.text()).collect();
    assert!(
        !texts.iter().any(|t| t.contains("旧会话的历史")),
        "{texts:?}"
    );
    let page = app.st.history_page.expect("page 仍在");
    assert!(!page.loading, "在途标记要复位，否则 /older 再也发不出去");
}

/// 四种丢弃条件各自都要挡住；只有全绿才落地。
#[test]
fn reply_guard_drops_on_any_stale_signal() {
    // running, pending_matches, current_matches
    let cases = [
        ((true, true, true), false),
        ((false, false, true), false),
        ((false, true, false), false),
        ((false, false, false), false),
        ((false, true, true), true),
    ];
    for ((running, pending, current), want) in cases {
        assert_eq!(
            should_apply_reply(running, pending, current),
            want,
            "running={running} pending={pending} current={current}"
        );
    }
}

#[test]
fn summary_line_omits_zero_revision_and_says_resumed() {
    let resp = response(serde_json::json!({"total_count": 3}));
    let line = summary_line(&pending("调试 read_file"), &resp);
    assert!(line.contains("已续接会话「调试 read_file」"), "got {line}");
    assert!(line.contains("3 条消息"), "got {line}");
    assert!(line.contains("/conv new"), "got {line}");
    assert!(!line.contains("revision"), "revision 0 不该出现：{line}");
    assert!(!line.contains("更早"), "got {line}");
}

#[test]
fn summary_line_reports_revision_and_older_pages() {
    let resp = response(serde_json::json!({
        "total_count": 120,
        "revision": 9,
        "has_older": true
    }));
    let line = summary_line(&pending("x"), &resp);
    assert!(line.contains("revision 9"), "got {line}");
    assert!(line.contains("/older"), "got {line}");
}

/// #733 review：喂 `row_detail` 去重的是**未截断**的旁侧信号（`note_signal`）——
/// 显示那一行才 `head_excerpt` 截到 96 显示列。两者混用会让长信号剥不掉详情首行，
/// 同一条结果实时与回放就展开出不同的文本。
#[test]
fn note_signal_stays_untruncated_for_the_detail_scrub() {
    let long = format!("read file: {}", "a".repeat(TOOL_HEAD_WIDTH * 2));
    let body = serde_json::json!({
        "crabmate_tool": {
            "v": 1, "name": "read_file", "summary": long, "ok": true, "output": "x"
        }
    })
    .to_string();
    let input = parse_tool_envelope(&body, Some("read_file")).expect("信封");
    let signal = note_signal(&input).expect("有 summary 就有信号");
    assert!(
        signal.chars().count() > TOOL_HEAD_WIDTH,
        "信号本身不截断：{}",
        signal.chars().count()
    );
    let (text, _, _, _) = tool_history_row("read_file", &body);
    assert!(
        text.chars().count() < signal.chars().count(),
        "显示那一行仍是截断过的"
    );
}

/// 启动默认续接的回归用例。
///
/// 背景：这条行为被关过一次（只留显式 `conversation_id`），而 `tui` 子命令并没有那个
/// flag —— 于是启动恒为空白 transcript，左栏却列着历史。本组用例把「默认要加载」钉住，
/// 同时钉住几条不该变的前提（显式指定优先、只做一次、屏幕上已有内容时不抢屏）。
mod startup_replay {
    use std::sync::mpsc;

    use crate::serve::{ServeClient, SessionListRow};
    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};
    use crate::tui_mode::worker::WorkerJob;

    use super::super::replay_startup_conversation;

    /// 左栏一行：`(行 id, 服务端 cid, 标题)`。
    fn row(id: &str, conv: Option<&str>, title: &str) -> SessionListRow {
        SessionListRow {
            id: id.to_string(),
            title: title.to_string(),
            updated_at: 0,
            pinned: false,
            starred: false,
            server_conversation_id: conv.map(str::to_string),
            server_revision: None,
            workspace_root: None,
        }
    }

    /// 一条 lane 的初态：`active` 是 serve 报的 active 会话行 id。
    fn lane<'a>(
        client: &'a ServeClient,
        prefs: &'a mut crate::SessionPrefs,
        rows: Vec<SessionListRow>,
        active: Option<&str>,
    ) -> (crate::tui_mode::LaneApp<'a>, mpsc::Receiver<WorkerJob>) {
        let (ui_tx, ui_rx) = mpsc::channel();
        let (job_tx, job_rx) = mpsc::channel();
        let mut app = test_app(client, prefs, ui_rx, ui_tx, job_tx);
        app.st.active_session_id = active.map(str::to_string);
        app.st.replace_sessions(rows);
        (app, job_rx)
    }

    /// 排出去的必须是「回放某个 cid」（`ConversationHistory{ before_index: None }`）。
    fn replay_target(job_rx: &mpsc::Receiver<WorkerJob>) -> Option<String> {
        match job_rx.try_recv().ok()? {
            WorkerJob::ConversationHistory {
                conversation_id,
                before_index: None,
            } => Some(conversation_id),
            _ => None,
        }
    }

    /// 默认行为：启动就把 serve 正在用的那个会话载进来（不是空白屏）。
    #[test]
    fn startup_replays_the_active_conversation() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (mut app, job_rx) = lane(
            &client,
            &mut prefs,
            vec![
                row("s1", Some("c1"), "旧问题"),
                row("s2", Some("c2"), "在用"),
            ],
            Some("s2"),
        );

        replay_startup_conversation(&mut app);

        assert_eq!(
            app.st.conversation_id.as_deref(),
            Some("c2"),
            "active 行要被绑定上"
        );
        assert_eq!(
            replay_target(&job_rx).as_deref(),
            Some("c2"),
            "要真的去拉那个会话的历史"
        );
    }

    /// 显式指定优先：CLI / lane 给了 cid 就不看 active 行。
    #[test]
    fn an_explicit_conversation_wins_over_the_active_row() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (mut app, job_rx) = lane(
            &client,
            &mut prefs,
            vec![
                row("s1", Some("c1"), "旧问题"),
                row("s2", Some("c2"), "在用"),
            ],
            Some("s2"),
        );
        app.st.conversation_id = Some("c9".to_string());

        replay_startup_conversation(&mut app);

        assert_eq!(app.st.conversation_id.as_deref(), Some("c9"));
        assert_eq!(replay_target(&job_rx).as_deref(), Some("c9"));
    }

    /// 只做一次：左栏 `r` 刷新会反复走这条路径，再回放一次就冲掉了当前对话。
    #[test]
    fn the_startup_replay_happens_only_once() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (mut app, job_rx) = lane(
            &client,
            &mut prefs,
            vec![row("s2", Some("c2"), "在用")],
            Some("s2"),
        );

        replay_startup_conversation(&mut app);
        assert!(replay_target(&job_rx).is_some());
        replay_startup_conversation(&mut app);
        assert!(
            replay_target(&job_rx).is_none(),
            "第二次不该再排一个回放 job"
        );
    }

    /// 屏幕上已经有内容（索引晚到 / 用户先聊起来了）：不抢屏。
    #[test]
    fn an_occupied_transcript_is_left_alone() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (mut app, job_rx) = lane(
            &client,
            &mut prefs,
            vec![row("s2", Some("c2"), "在用")],
            Some("s2"),
        );
        app.st
            .push_line(crate::tui_mode::state::LineKind::User, "先聊起来的一句");

        replay_startup_conversation(&mut app);

        assert_eq!(app.st.conversation_id, None, "不该绑定");
        assert!(replay_target(&job_rx).is_none());
    }

    /// serve 没报 active（或那一行还没绑服务端 id）：宁可空白，也不挑一个「差不多的」。
    #[test]
    fn no_active_row_means_no_replay() {
        let client = test_client();

        // serve 没报 active。
        let mut no_active = test_prefs();
        let (mut app, job_rx) = lane(
            &client,
            &mut no_active,
            vec![row("s1", Some("c1"), "旧问题")],
            None,
        );
        replay_startup_conversation(&mut app);
        assert!(replay_target(&job_rx).is_none(), "没有 active 就不回放");
        assert_eq!(app.st.conversation_id, None);
        drop(app);

        // active 指着一行还没有 cid 的（例如 `/conv new` 建的空行）：不拉，也**不许挪光标**
        // —— 那里可能是 `apply_pending_select` 刚按 id 定位好的行。
        let mut blank_active = test_prefs();
        let (mut app, job_rx) = lane(
            &client,
            &mut blank_active,
            vec![row("s1", Some("c1"), "旧问题"), row("s2", None, "新会话")],
            Some("s2"),
        );
        let before = app.st.selected;
        replay_startup_conversation(&mut app);
        assert!(replay_target(&job_rx).is_none(), "没有 cid 就没什么可拉");
        assert_eq!(app.st.conversation_id, None);
        assert_eq!(app.st.selected, before, "拿不到 cid 时选中行必须还原");
    }

    /// 已经有回放在途（首屏极快 + 用户先 `/conv use` 过）：不再叠一次请求。
    #[test]
    fn an_in_flight_replay_is_not_started_again() {
        let client = test_client();
        let mut prefs = test_prefs();
        let (mut app, job_rx) = lane(
            &client,
            &mut prefs,
            vec![row("s2", Some("c2"), "在用")],
            Some("s2"),
        );
        app.st.conversation_id = Some("c2".to_string());
        app.st.history_pending = Some(crate::tui_mode::state::HistoryRequest {
            conversation_id: "c2".to_string(),
            prev_conversation_id: None,
            title: "在用".to_string(),
        });

        replay_startup_conversation(&mut app);

        assert!(
            replay_target(&job_rx).is_none(),
            "在途回放已经会给出内容，别再排一个"
        );
    }
}
