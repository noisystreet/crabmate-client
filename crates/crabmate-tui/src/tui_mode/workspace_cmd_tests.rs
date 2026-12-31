use std::sync::mpsc;

use super::super::test_support::{test_app, test_client, test_prefs};
use super::super::worker::{UiEvent, WorkerJob};
use super::super::workspace_tree::WsPickState;
use super::{
    WsSetInput, WsSetOutcome, is_default_word, workspace_query_line, workspace_set_line,
    workspace_set_outcome, ws_set_input,
};
use crate::serve::{
    SessionIndexApplied, SessionIndexOp, SessionListRow, WorkspaceSwitch, WorkspaceSwitchError,
};
use crabmate_client_api::{WorkspaceSetError, WorkspaceSetErrorKind};

/// 普通失败（403 / 400 / 传输）：`kind` 只影响提示措辞，不影响「不许重置树」。
fn failed(msg: &str) -> WorkspaceSetError {
    WorkspaceSetError {
        kind: WorkspaceSetErrorKind::Failed,
        message: msg.to_string(),
    }
}

/// 409 `WORKSPACE_ALREADY_SET`：实例已绑别处。
fn already_set(msg: &str) -> WorkspaceSetError {
    WorkspaceSetError {
        kind: WorkspaceSetErrorKind::AlreadySet,
        message: msg.to_string(),
    }
}

/// 成功的切换结果：`reset` = 途中是否先做过一次复位。
fn switched(path: &str, reset: bool) -> Result<WorkspaceSwitch, WorkspaceSwitchError> {
    Ok(WorkspaceSwitch {
        path: path.to_string(),
        reset,
    })
}

/// 失败的切换结果：`reset` = 失败之前复位是否已经生效（原绑定已丢）。
fn switch_failed(
    cause: WorkspaceSetError,
    reset: bool,
) -> Result<WorkspaceSwitch, WorkspaceSwitchError> {
    Err(WorkspaceSwitchError { reset, cause })
}

/// 左栏会话行：只有 id 有意义，其余按空会话缺省。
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

#[test]
fn default_words_restore_serve_default() {
    // 空参不可表达「恢复默认根」（`parse_control` 把它归一成查询），故必须有词。
    for w in ["off", "none", "clear", "default", "Default"] {
        assert!(is_default_word(w), "{w} 应视为恢复默认根");
    }
    assert!(!is_default_word("/data/proj"));
    assert!(!is_default_word("defaults"));
}

#[test]
fn set_line_reports_default_root_for_empty_path() {
    assert!(workspace_set_line("").contains("默认根"));
    assert!(workspace_set_line("   ").contains("默认根"));
    assert_eq!(
        workspace_set_line("/data/proj"),
        "已切换到工作区：/data/proj"
    );
}

#[test]
fn query_line_covers_unset_and_error() {
    assert!(workspace_query_line(&Ok(String::new())).contains("未设置"));
    assert!(workspace_query_line(&Ok("/data/proj".into())).contains("/data/proj"));
    assert!(workspace_query_line(&Err("busy".into())).contains("busy"));
}

/// 服务端拒绝时，回显必须读作「失败」，不能半个字像成功。
#[test]
fn failed_set_never_reads_as_success() {
    let out = workspace_set_outcome(switch_failed(
        failed("工作区路径无效或不存在: No such file or directory (os error 2)"),
        false,
    ));
    match out {
        WsSetOutcome::Failed(line) => {
            assert!(line.contains("切换工作区失败"), "应明说失败：{line}");
            assert!(
                line.contains("工作区路径无效或不存在"),
                "应透传 serve 原文：{line}"
            );
            assert!(!line.contains("已切换"), "失败行不能含成功措辞：{line}");
        }
        other => panic!("Err 走了成功分支：{other:?}"),
    }
}

/// 409 的提示必须指向「另起 lane」，而不是让人以为换个路径重试就行。
#[test]
fn already_set_points_at_a_new_lane() {
    let out = workspace_set_outcome(switch_failed(
        already_set("该实例已绑定工作区 /abs/p"),
        false,
    ));
    match out {
        WsSetOutcome::Failed(line) => {
            assert!(line.contains("一实例一工作区"), "应点明约束：{line}");
            assert!(line.contains("另起 lane"), "应给出出路：{line}");
            // 服务端原文里的当前绑定路径要露出来，用户才知道「绑到哪了」。
            assert!(line.contains("/abs/p"), "应透传服务端原文：{line}");
            // 不能读作「切换失败，再试一次」——重试永远不会成功。
            assert!(!line.contains("切换工作区失败"), "不该混成普通失败：{line}");
            assert!(!line.contains("已切换"), "失败行不能含成功措辞：{line}");
        }
        other => panic!("409 走了别的分支：{other:?}"),
    }
}

/// 只有 `Switched` 才允许重置树：失败分支必须可区分，不能与成功混为一谈。
#[test]
fn only_confirmed_set_switches() {
    assert_eq!(
        workspace_set_outcome(switched("/data/proj", false)),
        WsSetOutcome::Switched("已切换到工作区：/data/proj".into())
    );
    // serve 用空串表示恢复默认根：回显不能是空路径。
    assert_eq!(
        workspace_set_outcome(switched("", false)),
        WsSetOutcome::Switched("已切换工作区：serve 默认根".into())
    );
    assert!(matches!(
        workspace_set_outcome(switch_failed(failed("boom"), false)),
        WsSetOutcome::Failed(_)
    ));
    // 失败行与成功行必须互斥（防止有人后来把两分支合并）。
    assert_ne!(
        workspace_set_outcome(switch_failed(failed("x"), false)),
        workspace_set_outcome(switched("x", false))
    );
}

/// 自动复位过就说出来：复位与新设之间实例回到 serve 默认根，
/// 同实例上别的 client 看得见那一刻，不能让人以为是无缝的。
#[test]
fn auto_reset_success_says_it_reset_first() {
    match workspace_set_outcome(switched("/data/b", true)) {
        WsSetOutcome::Switched(line) => {
            assert!(line.contains("/data/b"), "要回显新路径：{line}");
            assert!(line.contains("自动复位"), "复位过就要说：{line}");
        }
        other => panic!("成功切换应走 Switched：{other:?}"),
    }
    // 没复位过就不许多嘴（同值幂等 / 实例未绑定时不该提复位）。
    match workspace_set_outcome(switched("/data/b", false)) {
        WsSetOutcome::Switched(line) => {
            assert_eq!(line, "已切换到工作区：/data/b");
            assert!(!line.contains("复位"), "没复位过不该提：{line}");
        }
        other => panic!("成功切换应走 Switched：{other:?}"),
    }
}

/// 复位已生效、新设失败：根**已经变了**（停在 serve 默认根），所以要走「仍要重置树」
/// 的那一支，文案也不能读作成功或读作「原样没动」。
#[test]
fn failure_after_reset_is_its_own_branch() {
    match workspace_set_outcome(switch_failed(
        failed("工作区路径无效或不存在: No such file or directory (os error 2)"),
        true,
    )) {
        WsSetOutcome::FailedAfterReset(line) => {
            assert!(line.contains("已复位"), "要说清复位已生效：{line}");
            assert!(line.contains("未生效"), "要说清新路径没落地：{line}");
            assert!(
                line.contains("工作区路径无效或不存在"),
                "应透传 serve 原文：{line}"
            );
            assert!(!line.contains("已切换"), "不能读作成功：{line}");
        }
        other => panic!("复位后失败应走 FailedAfterReset：{other:?}"),
    }
    // 复位前的失败绝不能走这一支：那时根没动，重置树只会造出一棵假树。
    assert!(matches!(
        workspace_set_outcome(switch_failed(failed("boom"), false)),
        WsSetOutcome::Failed(_)
    ));
}

/// 切换工作区后必须立刻重拉左栏，并丢掉只属于旧桶的索引记账。
#[test]
fn workspace_switch_refetches_sessions_and_drops_old_bucket_index() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.local_new_session = Some("old-row".into());
    app.index.pending_select_session = Some("old-row".into());
    app.index.pending_bind_conversation = Some("old-cid".into());
    app.index.pending_session_title = Some("旧标题".into());
    app.index.new_session_pending = true;

    app.reset_workspace_after_switch();

    // 旧桶行 id / 待绑定状态带进新桶会让首轮 BindServer 报「会话行已不存在」。
    assert!(app.index.local_new_session.is_none());
    assert!(app.index.pending_select_session.is_none());
    assert!(app.index.pending_bind_conversation.is_none());
    assert!(app.index.pending_session_title.is_none());
    assert!(!app.index.new_session_pending);

    // 顺序固定（worker 串行）：先根列表，再会话列表。
    assert!(matches!(
        job_rx.try_recv(),
        Ok(WorkerJob::RefreshWorkspace { keep: false, .. })
    ));
    assert!(matches!(job_rx.try_recv(), Ok(WorkerJob::RefreshSessions)));
    assert!(job_rx.try_recv().is_err(), "不应再排队其它任务");
}

/// 换工作区要 best-effort 回收 `/conv new` 那条还没人认领的空行，且**排在切换请求
/// 之前**：会话索引端点只认 `workspaces/current`，等 serve 确认切换后再发 `RemoveBlank`
/// 就打到新桶上了（行 id 在旧桶，`remove_blank_row` 静默跳过，一行不删）。
#[test]
fn workspace_switch_reclaims_unclaimed_blank_row_before_switching() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.local_new_session = Some("s_blank".into());
    app.st.sessions = vec![row("s_blank"), row("s_other")];

    // 走真实入口（提交切换请求）而不是直接调收尾：回收的时机就在这一步。
    app.workspace_command_with(Some("/data/next".into()), |p| Ok(p.to_string()));

    assert!(app.index.local_new_session.is_none(), "记账仍要丢弃");
    match job_rx.try_recv() {
        Ok(WorkerJob::SessionIndex(SessionIndexOp::RemoveBlank {
            local_id,
            next_active,
        })) => {
            assert_eq!(local_id, "s_blank");
            assert_eq!(
                next_active.as_deref(),
                Some("s_other"),
                "被回收的行就是服务端 active，必须带上落点"
            );
        }
        _ => panic!("第一条 worker 任务应是空白行回收"),
    }
    assert!(
        matches!(job_rx.try_recv(), Ok(WorkerJob::WorkspaceSet(_))),
        "回收必须先于切换请求入队（worker 串行，先入队即先执行）"
    );
}

/// 已绑定对话的行不是空行：换工作区时不得回收（删掉就等于丢正文）。
#[test]
fn workspace_switch_keeps_a_claimed_session_row() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.st.conversation_id = Some("c1".into());
    app.index.local_new_session = Some("s_bound".into());
    app.st.sessions = vec![row("s_bound"), row("s_other")];

    app.workspace_command_with(Some("/data/next".into()), |p| Ok(p.to_string()));

    // 第一条就是切换请求本身：没有任何回收任务排在它前面。
    assert!(
        matches!(job_rx.try_recv(), Ok(WorkerJob::WorkspaceSet(_))),
        "已认领的行不该被回收"
    );
}

/// 收尾函数**不再**发回收请求：回收已前移到两个切换入口。
///
/// 留这条是为了防止有人把 `reclaim_blank_on_workspace_switch` 加回收尾里 —— 那时
/// serve 的 current 已是新桶，请求打在错的桶上；而只断言「发过 RemoveBlank」的用例
/// 照样会通过（那正是先漏掉的那个 bug）。
#[test]
fn reset_after_switch_does_not_reclaim() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.local_new_session = Some("s_blank".into());
    app.st.sessions = vec![row("s_blank"), row("s_other")];

    app.reset_workspace_after_switch();

    assert!(app.index.local_new_session.is_none(), "记账仍要丢弃");
    assert!(
        matches!(
            job_rx.try_recv(),
            Ok(WorkerJob::RefreshWorkspace { keep: false, .. })
        ),
        "收尾只刷新，不发回收"
    );
    assert!(matches!(job_rx.try_recv(), Ok(WorkerJob::RefreshSessions)));
    assert!(job_rx.try_recv().is_err(), "不应再排队其它任务");
}

/// 复位已生效、新设失败：根变了，收尾必须照成功那一支走（重拉根列表与会话列表）；
/// 复位前的普通失败绝不能触发重拉 —— 那时旧树还是对的。
#[test]
fn failure_after_reset_still_refetches_but_plain_failure_does_not() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.on_workspace_set(switch_failed(failed("路径不存在"), true));
    assert!(
        matches!(
            job_rx.try_recv(),
            Ok(WorkerJob::RefreshWorkspace { keep: false, .. })
        ),
        "复位后根已变，必须重拉根列表"
    );
    assert!(matches!(job_rx.try_recv(), Ok(WorkerJob::RefreshSessions)));

    app.on_workspace_set(switch_failed(failed("boom"), false));
    assert!(
        job_rx.try_recv().is_err(),
        "根没动的失败不该重拉（旧树仍然正确）"
    );
}

/// `/conv new` 的写入还在途时切了工作区：回包属于旧桶，不能在新桶里把行 id 记回来
/// （记回来会让新桶首轮结束的 `BindServer` 落到「会话行已不存在」）。
#[test]
fn in_flight_new_blank_from_old_bucket_is_not_recorded() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.index.new_session_pending = true;

    app.reset_workspace_after_switch();
    assert!(
        app.index.pending_new_blank_left_bucket,
        "在途新建属于旧桶，要打上标记"
    );

    // 回包到达：行 id 属于切换前的工作区。
    app.on_session_index(
        Ok(SessionIndexApplied {
            local_id: "s_old".into(),
            reused_blank: false,
            created_blank_id: None,
        }),
        SessionIndexOp::NewBlank {
            title: "新会话".into(),
        },
    );

    assert!(
        app.index.local_new_session.is_none(),
        "不能把旧桶的行 id 记回来"
    );
    assert!(
        app.index.pending_select_session.is_none(),
        "也不能在新桶的列表里等这行"
    );
    assert!(
        !app.index.pending_new_blank_left_bucket,
        "标记用一次即清，否则下次真正的新建也会被丢弃"
    );
}

/// 项目池切换与 `/workspace <路径>` 共用同一条回合守卫，且拒绝后要解锁视图。
#[test]
fn project_switch_is_refused_while_a_turn_is_running() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.st.running = true;
    app.st.ws_pick = Some(WsPickState {
        enabled: true,
        projects: vec!["proj".into()],
        busy: true,
        ..Default::default()
    });

    app.switch_ws_project("proj".into());

    assert!(job_rx.try_recv().is_err(), "回合中不得发切换请求");
    let pick = app.st.ws_pick.as_ref().expect("应留在选择视图");
    assert!(!pick.busy, "拒绝后必须解锁，否则 Enter 会被 busy 永久挡住");
    assert!(
        pick.error
            .as_deref()
            .is_some_and(|e| e.contains("回合进行中")),
        "原因要在原地可见：{:?}",
        pick.error
    );
}

/// 清除词不参与展开：`/workspace off` 必须仍是「恢复默认根」，不能被当成路径。
#[test]
fn default_words_skip_tilde_expansion() {
    for w in ["off", "none", "clear", "default"] {
        match ws_set_input(w, |_| panic!("清除词不应调用展开：{w}")) {
            WsSetInput::Submit { shown, payload } => {
                assert_eq!(payload, "");
                assert!(
                    shown.contains("默认根"),
                    "{w} 回显应说明恢复默认根：{shown}"
                );
            }
            WsSetInput::Rejected(l) => panic!("{w} 被拦下了：{l}"),
        }
    }
}

/// `~` 展开后的绝对路径才是载荷；回显要带出原输入，否则用户看不出落到了哪个目录。
#[test]
fn tilde_is_expanded_before_post() {
    match ws_set_input("~/proj", |_| Ok("/home/t/proj".into())) {
        WsSetInput::Submit { shown, payload } => {
            assert_eq!(payload, "/home/t/proj");
            assert!(shown.contains("/home/t/proj"), "应回显展开结果：{shown}");
            assert!(
                shown.contains("按本机 HOME 展开 ~/proj"),
                "应点明是本机 HOME 展开的（远端部署时这不是 serve 的家目录）：{shown}"
            );
        }
        WsSetInput::Rejected(l) => panic!("不该被拦下：{l}"),
    }
}

#[test]
fn unchanged_path_is_echoed_without_expand_note() {
    match ws_set_input("/data/proj", |_| Ok("/data/proj".into())) {
        WsSetInput::Submit { shown, payload } => {
            assert_eq!(payload, "/data/proj");
            assert_eq!(shown, "正在切换到工作区：/data/proj");
        }
        WsSetInput::Rejected(l) => panic!("不该被拦下：{l}"),
    }
}

/// 展不开（`~user` / 无家目录）时**不发请求**，且文案必须读作失败。
#[test]
fn unexpandable_tilde_is_rejected_without_request() {
    match ws_set_input("~root", |_| Err("不支持 `~user` 形式…".into())) {
        WsSetInput::Rejected(line) => {
            assert!(line.contains("切换工作区失败"), "失败措辞：{line}");
            assert!(line.contains("~user"), "应透传原因：{line}");
            assert!(!line.contains("已切换"), "不能像成功：{line}");
        }
        WsSetInput::Submit { payload, .. } => panic!("拦下失败，仍会 POST `{payload}`"),
    }
}

/// 空白载荷在 serve 语义里等于「空路径＝恢复默认根」，与用户想要的切换相反。
#[test]
fn blank_payload_is_rejected_not_treated_as_default_root() {
    match ws_set_input("   ", |_| Ok("  ".into())) {
        WsSetInput::Rejected(line) => assert!(line.contains("路径为空"), "{line}"),
        WsSetInput::Submit { payload, .. } => panic!("空白载荷不该 POST：`{payload}`"),
    }
}

/// 代数不符的回包必须被丢弃，否则旧工作区的目录内容会被写进新工作区的缓存。
#[test]
fn stale_workspace_dir_reply_is_dropped() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    use crate::serve::{WorkspaceDirData, WorkspaceDirEntry};
    let dir = |path: &str, name: &str| WorkspaceDirData {
        path: path.to_string(),
        entries: vec![WorkspaceDirEntry {
            name: name.to_string(),
            is_dir: false,
        }],
        error: None,
    };
    app.st.ws_root_replace(WorkspaceDirData {
        path: "/b".to_string(),
        entries: vec![WorkspaceDirEntry {
            name: "src".to_string(),
            is_dir: true,
        }],
        error: None,
    });
    let current = app.st.ws_generation;

    // 旧工作区的回包（代数小一号）：必须被丢弃。
    app.on_msg(UiEvent::WorkspaceDir {
        rel: "src".to_string(),
        generation: current.wrapping_sub(1),
        result: Ok(dir("/a/src", "stale.rs")),
    });
    assert!(
        !app.st.ws_dir_cache.contains_key("src"),
        "旧代数的回包应被丢弃"
    );

    // 当前代数的回包：正常写入。
    app.on_msg(UiEvent::WorkspaceDir {
        rel: "src".to_string(),
        generation: current,
        result: Ok(dir("/b/src", "fresh.rs")),
    });
    assert!(
        app.st.ws_dir_cache.contains_key("src"),
        "同代数的回包应生效"
    );
}

/// 被拦下时**一个 worker 任务都不发**：这条只有 job 通道能证明，返回值看不出来。
#[test]
fn rejected_input_never_reaches_the_worker() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.workspace_command_with(Some("~root".into()), |_| Err("不支持 `~user` 形式".into()));

    assert!(
        job_rx.try_recv().is_err(),
        "被拦下时不该发任何 worker 任务（含 WorkspaceSet）"
    );
    let last = app.st.lines.last().expect("应留一行失败回显");
    assert!(last.text().contains("切换工作区失败"), "{:?}", last.text());
}

/// 放行时发出去的是**展开后**的绝对路径，不是用户输入原文。
#[test]
fn expanded_path_is_what_gets_posted() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.workspace_command_with(Some("~/proj".into()), |_| Ok("/home/t/proj".into()));

    match job_rx.try_recv() {
        Ok(WorkerJob::WorkspaceSet(payload)) => assert_eq!(payload, "/home/t/proj"),
        _ => panic!("应发出 WorkspaceSet"),
    }
}

/// `/changelog` 把当前会话带给 serve（按会话过滤）；回包逐行落进 transcript。
#[test]
fn changelog_command_carries_the_conversation_and_prints_the_lines() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.st.conversation_id = Some("c9".into());

    app.changelog_command();

    match job_rx.try_recv() {
        Ok(WorkerJob::WorkspaceChangelog { conversation_id }) => {
            assert_eq!(conversation_id.as_deref(), Some("c9"), "要按会话过滤");
        }
        _ => panic!("应当发 WorkspaceChangelog"),
    }

    app.on_workspace_changelog(Ok(vec![
        "本会话改动 1 个文件：".to_string(),
        "  新建 src/a.rs".to_string(),
    ]));
    assert!(
        app.st
            .lines
            .last()
            .expect("末行")
            .text()
            .contains("src/a.rs")
    );

    app.on_workspace_changelog(Err("boom".into()));
    assert!(
        app.st
            .lines
            .last()
            .expect("末行")
            .text()
            .starts_with("读取变更集失败："),
        "失败要把 serve 的原文摆出来"
    );
}

/// `/mv` 只认两段参数：少 / 多都给用法提示（带空格的路径没法表达，不猜）。
#[test]
fn mv_args_need_exactly_two_segments() {
    use super::parse_mv_args;
    assert_eq!(
        parse_mv_args(Some("a.rs b.rs")),
        Some(("a.rs".to_string(), "b.rs".to_string()))
    );
    assert_eq!(
        parse_mv_args(Some("  a.rs   b.rs  ")),
        Some(("a.rs".to_string(), "b.rs".to_string())),
        "两侧与中间的空白吃掉"
    );
    assert_eq!(parse_mv_args(Some("a.rs")), None, "只有一段：缺目标");
    assert_eq!(parse_mv_args(Some("a b c")), None, "三段：不猜哪段是路径");
    assert_eq!(parse_mv_args(None), None);
    assert_eq!(parse_mv_args(Some("   ")), None);
}

/// `/mv a b` 发出去的是 `WorkspaceMv`，并且带上当前会话（改动要记进本会话的变更集）。
#[test]
fn mv_command_sends_the_job_with_the_conversation() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);
    app.st.conversation_id = Some("c9".into());

    app.mv_command(Some("src/a.rs src/b.rs".into()));

    match job_rx.try_recv() {
        Ok(WorkerJob::WorkspaceMv {
            from,
            to,
            conversation_id,
        }) => {
            assert_eq!((from.as_str(), to.as_str()), ("src/a.rs", "src/b.rs"));
            assert_eq!(conversation_id.as_deref(), Some("c9"));
        }
        _ => panic!("应当发 WorkspaceMv"),
    }
}

/// 源与目标相同：一个字节都不会变，别白发请求（也别让它落进 serve 的「文件已存在」那条路）。
#[test]
fn mv_command_with_the_same_path_does_nothing() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.mv_command(Some("src/a.rs src/a.rs".into()));

    assert!(job_rx.try_recv().is_err(), "不该发请求");
    let last = app.st.lines.last().expect("要说清为什么没动");
    assert!(last.text().contains("源与目标相同"), "{}", last.text());
}

/// 参数不够时只给用法提示，不发请求。
#[test]
fn mv_command_without_two_paths_only_explains_itself() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.mv_command(Some("only-one".into()));

    assert!(job_rx.try_recv().is_err(), "不该发请求");
    let last = app.st.lines.last().expect("要给用法提示");
    assert!(last.text().contains("用法：/mv"), "{}", last.text());
}

/// `/mv` 回包：成了一句「已重命名」，失败（典型是 409 目标已存在）把 serve 的原文摆出来。
#[test]
fn mv_result_prints_the_serve_text_on_failure() {
    use std::sync::mpsc;

    use crate::tui_mode::test_support::{test_app, test_client, test_prefs};

    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.on_workspace_mv(Err("目标已存在：b.rs（需 overwrite）".into()));
    let last = app.st.lines.last().expect("失败要说一句");
    assert!(last.text().starts_with("重命名失败："), "{}", last.text());
    assert!(
        last.text().contains("目标已存在"),
        "serve 的原文要原样带出来：{}",
        last.text()
    );

    app.on_workspace_mv(Ok("已重命名：a.rs → b.rs".into()));
    let last = app.st.lines.last().expect("成也要说一句");
    assert!(last.text().contains("已重命名"), "{}", last.text());
}
