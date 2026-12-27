use super::*;

fn row(id: &str) -> SessionListRow {
    SessionListRow {
        id: id.to_string(),
        title: String::new(),
        updated_at: 0,
        pinned: false,
        starred: false,
        server_conversation_id: None,
        server_revision: None,
        workspace_root: None,
    }
}

/// 切工作区时：`/conv new` 建的行还没被认领，就该回收，落点取桶里的另一行
/// —— 那行是服务端 active，`next_active` 缺了写入层会拒绝删除。
#[test]
fn unclaimed_blank_is_reclaimed_on_workspace_switch() {
    assert_eq!(
        plan_workspace_switch_reclaim(Some("s_blank"), false, None, &[row("s_blank"), row("s1")]),
        Some(("s_blank".to_string(), "s1".to_string()))
    );
}

/// 三种不该回收的情形：已绑定对话（删了丢正文）、有轮次在等绑定、
/// 桶里只剩这一行（删了桶就空了，服务端 active 没有落点）。
#[test]
fn claimed_blank_or_last_row_is_not_reclaimed() {
    let two = [row("s_blank"), row("s1")];
    assert_eq!(
        plan_workspace_switch_reclaim(Some("s_blank"), true, None, &two),
        None,
        "已绑定 conversation_id 的行不是空行"
    );
    assert_eq!(
        plan_workspace_switch_reclaim(Some("s_blank"), false, Some("c1"), &two),
        None,
        "有轮次在等行 id 绑定：此刻清掉会让那一轮的正文无处落"
    );
    assert_eq!(
        plan_workspace_switch_reclaim(Some("s_blank"), false, None, &[row("s_blank")]),
        None,
        "只剩这一行时不删，免得桶变空"
    );
    assert_eq!(
        plan_workspace_switch_reclaim(None, false, None, &[row("s1")]),
        None,
        "没用过 /conv new：没有可回收的行"
    );
}

#[test]
fn fresh_new_session_inserts_blank_row() {
    assert_eq!(
        decide_new_session(false, None, &[row("s1")]),
        NewSessionDecision::InsertBlank
    );
    assert_eq!(
        decide_new_session(false, None, &[]),
        NewSessionDecision::InsertBlank
    );
}

#[test]
fn in_flight_new_session_is_ignored() {
    // 连按两次 `/conv new`：第二次不能插行（否则列表里多一条没人认领的空会话）。
    assert_eq!(
        decide_new_session(true, None, &[row("s1")]),
        NewSessionDecision::IgnoreInFlight
    );
    assert_eq!(
        decide_new_session(true, Some("s_new"), &[row("s_new")]),
        NewSessionDecision::IgnoreInFlight
    );
}

#[test]
fn unsent_blank_row_is_reused() {
    assert_eq!(
        decide_new_session(false, Some("s_new"), &[row("s_new"), row("s1")]),
        NewSessionDecision::ReuseBlank
    );
}

#[test]
fn deleted_blank_row_falls_back_to_insert() {
    // 那条空行被别的端删掉了：快照非空且不含它 → 重新插入，不能卡在复用分支。
    assert_eq!(
        decide_new_session(false, Some("gone"), &[row("s1")]),
        NewSessionDecision::InsertBlank
    );
}

#[test]
fn empty_snapshot_still_reuses() {
    // 列表还没拉到 / 刷新失败：没有「被删除」的证据，宁可复用也不重复插行。
    assert_eq!(
        decide_new_session(false, Some("s_new"), &[]),
        NewSessionDecision::ReuseBlank
    );
}

#[test]
fn pending_blank_row_is_not_usable() {
    let rows = [row("s_new"), row("s1")];
    assert!(
        selection_is_pending_blank(Some("s_new"), &rows, 0),
        "选中新建的空行：这是当前会话，不该走切换"
    );
    assert!(
        !selection_is_pending_blank(Some("s_new"), &rows, 1),
        "选中别的会话：照常切换"
    );
    assert!(
        !selection_is_pending_blank(None, &rows, 0),
        "没有待绑定行：照常切换"
    );
    assert!(
        !selection_is_pending_blank(Some("s_new"), &rows, 9),
        "下标越界不该 panic，也不该命中"
    );
}

#[test]
fn deferred_action_covers_the_in_flight_window() {
    // 行 id 有了就立即做（即使「在途」标记还没清）。
    assert_eq!(
        plan_deferred_action(Some("s_new"), true),
        DeferredAction::Now("s_new")
    );
    assert_eq!(
        plan_deferred_action(Some("s_new"), false),
        DeferredAction::Now("s_new")
    );
    // 行 id 没有且 `NewBlank` 在途：先攒着，等行 id 到手。
    assert_eq!(plan_deferred_action(None, true), DeferredAction::Defer);
    // 没有待登记的会话行（普通会话）：不能把它的 cid / 标题往索引里塞。
    assert_eq!(plan_deferred_action(None, false), DeferredAction::Skip);
}

#[test]
fn new_blank_outcome_adopts_while_still_on_the_new_session() {
    let applied = SessionIndexApplied {
        local_id: "s_new".into(),
        reused_blank: true,
        created_blank_id: None,
    };
    assert_eq!(
        plan_new_blank_outcome(&applied, false, None, Some("标题"), None),
        NewBlankOutcome::Adopt {
            local_id: "s_new".into(),
            reused_blank: true,
            title: Some("标题".into()),
            bind_conversation_id: None,
        }
    );
}

#[test]
fn new_blank_outcome_adopts_when_a_turn_is_waiting_to_bind() {
    // 首轮已拿到 cid、行 id 刚回来：`conversation_id` 也是 Some，但必须认领而非回收。
    let applied = SessionIndexApplied {
        local_id: "s_new".into(),
        reused_blank: false,
        created_blank_id: None,
    };
    assert_eq!(
        plan_new_blank_outcome(&applied, true, Some("c1"), None, Some("s1".into())),
        NewBlankOutcome::Adopt {
            local_id: "s_new".into(),
            reused_blank: false,
            title: None,
            bind_conversation_id: Some("c1".into()),
        }
    );
}

#[test]
fn new_blank_outcome_reclaims_after_switching_away() {
    let applied = SessionIndexApplied {
        local_id: "s_new".into(),
        reused_blank: false,
        created_blank_id: None,
    };
    assert_eq!(
        plan_new_blank_outcome(&applied, true, None, Some("标题"), Some("s1".into())),
        NewBlankOutcome::Reclaim {
            local_id: "s_new".into(),
            next_active: Some("s1".into()),
        }
    );
}

/// 回归用例：左栏删空后服务端补出来的那一行必须进入待绑定记账。
///
/// 不认领的表现就是用户报的那一例：首轮结束只刷新列表，既不 `BindServer`
/// 也不 `SetTitle`，左栏那条「新会话」一直是默认标题、也不带绑定标记。
#[test]
fn adopted_blank_after_delete_receives_bind_and_title() {
    use std::sync::mpsc;

    use super::super::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    assert!(app.st.conversation_id.is_none(), "起始就在新会话上");

    app.on_session_index(
        Ok(SessionIndexApplied {
            local_id: "s_del".into(),
            reused_blank: false,
            created_blank_id: Some("s_new".into()),
        }),
        SessionIndexOp::Delete {
            local_id: "s_del".into(),
            next_active: None,
            server_conversation_id: None,
        },
    );
    assert_eq!(
        app.index.local_new_session.as_deref(),
        Some("s_new"),
        "补出来的空白行要进入待绑定记账"
    );
    // 收尾刷新先入队（与生产同序），之后才是首轮的绑定。
    assert!(
        matches!(job_rx.try_recv(), Ok(WorkerJob::RefreshSessions)),
        "删除回包后要刷新左栏"
    );

    // 首条消息就是这一行的标题（与 Web 同规则）。这一步**必须排在绑定之前**：
    // `bind_new_session` 的成功回包会把 `local_new_session` 清成 `None`。
    app.retitle_new_session_for_first_turn("帮我查下日志");
    match job_rx.try_recv() {
        Ok(WorkerJob::SessionIndex(SessionIndexOp::SetTitle { local_id, title })) => {
            assert_eq!(local_id, "s_new", "标题要写到补出来的那一行上");
            assert_eq!(title, "帮我查下日志");
        }
        _ => panic!("首条消息应发出 SetTitle"),
    }

    app.bind_new_session("c1");
    match job_rx.try_recv() {
        Ok(WorkerJob::SessionIndex(SessionIndexOp::BindServer {
            local_id,
            conversation_id,
        })) => {
            assert_eq!(local_id, "s_new", "cid 要绑到补出来的那一行上");
            assert_eq!(conversation_id, "c1");
        }
        _ => panic!("首轮绑定应发出 BindServer"),
    }
}

/// 删空后补出来的空白行要认领；当前在别的会话上、或 `NewBlank` 在途时不认领。
#[test]
fn delete_that_empties_the_list_adopts_the_created_blank() {
    assert_eq!(
        plan_after_delete_blank(Some("s_new"), false, false),
        Some("s_new"),
        "删空后补的空白行必须被认领，否则那一轮既不会绑定也不会起名"
    );
    assert_eq!(
        plan_after_delete_blank(Some("s_new"), true, false),
        None,
        "当前还在别的会话上：补出来的行不是这次对话的落点"
    );
    assert_eq!(
        plan_after_delete_blank(Some("s_new"), false, true),
        None,
        "NewBlank 在途：它的回包会 Adopt 同一行"
    );
    assert_eq!(
        plan_after_delete_blank(None, false, false),
        None,
        "没补行（还有别的会话）：没有要认领的"
    );
}

// ── 未绑定会话可切回（issue #845）────────────────────────────────────────────

/// 切走一条「有东西可回去」的未绑定会话：那一行**不**回收，改走 `SetActive`。
///
/// 回收掉就等于把回程路删了 —— 停泊槽里那份实时 transcript 再也点不回来（原先只能
/// 等它绑定 cid 后靠历史回放补，期间左栏根本没有它的行）。
#[test]
fn leaving_a_live_unbound_session_keeps_its_row() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.local_new_session = Some("s_new".into());
    app.st.running = true; // 首轮还在跑，cid 还没回来

    app.leave_current_for_switch(Some("s1".into()));

    assert_eq!(
        app.index.unbound_row.as_deref(),
        Some("s_new"),
        "留住那一行，左栏才有入口点回来"
    );
    assert!(
        app.index.local_new_session.is_none(),
        "它不再是「当前正在用的新会话」"
    );
    match job_rx.try_recv() {
        Ok(WorkerJob::SessionIndex(SessionIndexOp::SetActive { local_id })) => {
            assert_eq!(local_id, "s1", "active 要跟着走到目标行");
        }
        _ => panic!("留住行时只该发 SetActive（删行与改 active 是两件事）"),
    }
    assert!(job_rx.try_recv().is_err(), "不该再发 RemoveBlank");
}

/// 只建了空行（没跑、没内容）的未绑定会话仍旧回收 —— 否则左栏多一条谁也不再动的
/// 「0 消息」空会话（Web `reclaim_disposable_blank_session` 回收的正是它）。
#[test]
fn leaving_an_untouched_blank_row_still_reclaims_it() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.local_new_session = Some("s_new".into());
    // `/conv new` 自己写的系统行不算内容。
    app.st
        .push_line(LineKind::System, "已登记新会话（左侧会话栏）");

    app.leave_current_for_switch(Some("s1".into()));

    assert!(app.index.unbound_row.is_none(), "空壳行不留");
    match job_rx.try_recv() {
        Ok(WorkerJob::SessionIndex(SessionIndexOp::RemoveBlank {
            local_id,
            next_active,
        })) => {
            assert_eq!(local_id, "s_new");
            assert_eq!(next_active.as_deref(), Some("s1"));
        }
        _ => panic!("空壳行仍要回收"),
    }
}

/// 点回留住的那一行：从停泊槽直接接回，**不**重发历史请求（槽里就是最新内容）。
#[test]
fn selecting_the_kept_unbound_row_returns_to_the_parked_session() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    // 停泊槽里那条未绑定会话（键 `None`）。
    app.st.conversation_id = None;
    app.st.running = true;
    app.st.push_line(LineKind::User, "还没绑定的一轮");
    app.park_current_session();
    // 当前视图是已绑定的 A；左栏里留着未绑定那条的行。
    app.st.conversation_id = Some("cA".into());
    let mut row_a = row("sA");
    row_a.server_conversation_id = Some("cA".into());
    app.st.sessions = vec![row_a, row("s_new")];
    app.st.selected = 1;
    app.index.unbound_row = Some("s_new".into());

    app.use_selected();

    assert!(app.st.conversation_id.is_none(), "接回的是那条未绑定会话");
    assert!(app.st.running, "接回后仍是「正在生成」");
    assert_eq!(
        app.index.local_new_session.as_deref(),
        Some("s_new"),
        "记账回到 `local_new_session`（绑定 / 起名只认它）"
    );
    assert!(app.index.unbound_row.is_none(), "不再是「已离开但留着」");
    assert!(
        app.st.history_pending.is_none(),
        "槽里就是最新内容：不该重发 GET /conversation/messages"
    );
    assert!(
        app.parked.keys().any(Option::is_some),
        "刚切走的 A 要进停泊槽"
    );
    // 这次切换不该动会话索引（草稿 / 权限投影那些顺手的 job 不算）。
    while let Ok(job) = job_rx.try_recv() {
        assert!(
            !matches!(job, WorkerJob::SessionIndex(_)),
            "切回留住的那一行不该发索引变更（它没有 cid 可绑）"
        );
    }
}

/// 还有一条未绑定会话留在左栏时 `/conv new` 拒绝新建：`unbound_row` 只有一个槽，而服务端
/// 建空行会复用「空白行」—— 两条会话会抢同一个行 id。
#[test]
fn a_kept_unbound_session_blocks_conv_new() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.unbound_row = Some("s_new".into());

    app.new_session();

    assert!(
        job_rx.try_recv().is_err(),
        "不该发 NewBlank：那会插出第二条未绑定会话"
    );
    let last = app.st.lines.last().expect("要说清为什么没新建");
    assert!(last.text().contains("未绑定"), "{}", last.text());
}

/// 停在槽里的未绑定会话拿到 cid 时，绑定要落到**留住的那一行**上，而不是另插一行。
#[test]
fn a_parked_unbound_session_binds_the_row_kept_for_it() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.unbound_row = Some("s_new".into());

    app.bind_new_session("c_new");

    match job_rx.try_recv() {
        Ok(WorkerJob::SessionIndex(SessionIndexOp::BindServer {
            local_id,
            conversation_id,
        })) => {
            assert_eq!(local_id, "s_new", "cid 要落到留住的那一行");
            assert_eq!(conversation_id, "c_new");
        }
        _ => panic!("应当发 BindServer，而不是另插一行（EnsureListed）"),
    }
}

/// 用户把「留住的那条未绑定会话」那一行从侧栏删了：记账与槽里那份内存要一起作废 ——
/// 否则 `unbound_row` 留着会永久挡住 `/conv new`（它只有一个槽），而那一行已经不存在了。
#[test]
fn deleting_the_kept_unbound_row_clears_the_record() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    // 槽里那条未绑定会话（键 `None`）+ 左栏留住的行。
    app.st.conversation_id = None;
    app.st.running = true;
    app.st.push_line(LineKind::User, "还没绑定的一轮");
    app.park_current_session();
    app.st.conversation_id = Some("cA".into());
    app.index.unbound_row = Some("s_new".into());

    app.on_session_index(
        Ok(SessionIndexApplied {
            local_id: "s_new".into(),
            reused_blank: false,
            created_blank_id: None,
        }),
        SessionIndexOp::Delete {
            local_id: "s_new".into(),
            next_active: None,
            server_conversation_id: None,
        },
    );

    assert!(
        app.index.unbound_row.is_none(),
        "行都没了，记账必须一起丢（否则 `/conv new` 永远被挡）"
    );
    assert!(
        !app.parked.keys().any(Option::is_none),
        "槽里那份也没有入口能点回去：一起丢掉"
    );
}

/// 删的是别的行：留住的那条不动。
#[test]
fn deleting_another_row_keeps_the_unbound_record() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.unbound_row = Some("s_new".into());

    app.on_session_index(
        Ok(SessionIndexApplied {
            local_id: "sA".into(),
            reused_blank: false,
            created_blank_id: None,
        }),
        SessionIndexOp::Delete {
            local_id: "sA".into(),
            next_active: None,
            server_conversation_id: None,
        },
    );

    assert_eq!(app.index.unbound_row.as_deref(), Some("s_new"));
}
