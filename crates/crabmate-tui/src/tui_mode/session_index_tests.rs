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
