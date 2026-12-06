//! 侧栏「（未加载 · r 重试）」那一格的两条回归用例（`#[path]` 子模块：`ws_event.rs` 贴着
//! 920 行门禁）。
//!
//! 背景：侧栏只有三档占位（`ws_sidebar::workspace_sidebar_rows`）——有原因写原因、在途写
//! 「加载中」、两样都没有写「未加载 · r 重试」。第三档的文案断言「没人拉过」，可它也可能是
//! 某次清空留下的残骸；那时屏幕上没有任何人能读到的原因，用户只能手按 `r`。
//!
//! 两条各守一半：
//! - `a_dead_worker_leaves_a_reason_instead_of_the_bare_retry_hint`：send 失败不许静默
//!   （以前只清 `pending`、不写原因，正好落进第三档）；
//! - `the_never_fetched_state_refetches_itself_once`：落进第三档时程序自己补一次，
//!   且不重复发。

use std::sync::mpsc;

use super::super::LaneApp;
use super::super::test_support::{test_app, test_client, test_prefs};
use super::super::worker::WorkerJob;

/// 造一条 lane：`job_tx` 的接收端留在调用方，测试据此「让 worker 死掉」或断言发过哪些 job。
fn lane<'a>(
    client: &'a crate::serve::ServeClient,
    prefs: &'a mut crate::SessionPrefs,
    job_tx: mpsc::Sender<WorkerJob>,
) -> LaneApp<'a> {
    let (ui_tx, ui_rx) = mpsc::channel();
    test_app(client, prefs, ui_rx, ui_tx, job_tx)
}

/// worker 已退出时：侧栏必须给出原因，而不是停在「未加载 · r 重试」。
///
/// 这条钉的是「同一件事别有两种说法」：transcript 里写着「刷新工作区失败：worker 已退出」，
/// 侧栏却画「没人拉过」，读起来像什么都没发生过，用户连该不该重试都不知道。
#[test]
fn a_dead_worker_leaves_a_reason_instead_of_the_bare_retry_hint() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let mut app = lane(&client, &mut prefs, job_tx);
    // 接收端一 drop，`job_tx.send` 就失败 —— 正是「worker 线程已经没了」的形状。
    drop(job_rx);

    app.st.ws_begin_root_fetch();
    app.refresh_workspace(false);

    assert!(
        !app.st.ws_root_pending,
        "在途标记必须放掉，否则 r 被去重挡住"
    );
    assert!(app.st.ws_root_deadline.is_none(), "期限也要一起撤");
    assert_eq!(
        app.st.ws_root_err.as_deref(),
        Some("worker 已退出"),
        "侧栏要能读到原因"
    );
    assert!(
        !app.st.ws_root_never_fetched(),
        "这一格说的是「没人拉过」，此情此景下它是假话"
    );
}

/// 停在「未加载 · r 重试」时自己补一次；补过之后不再重复发。
#[test]
fn the_never_fetched_state_refetches_itself_once() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let mut app = lane(&client, &mut prefs, job_tx);

    // 刚装配的 lane 正好在这一格（没就绪、没在途、没原因）。
    assert!(app.st.ws_root_never_fetched());
    app.self_heal_ws_root();
    assert!(app.st.ws_root_pending, "补发后要进「加载中」");
    assert!(!app.st.ws_root_never_fetched());
    match job_rx.try_recv().expect("必须发出一次根请求") {
        WorkerJob::RefreshWorkspace { keep, generation } => {
            assert!(!keep, "自愈走整体重置：这条 lane 本来就没有树可保");
            assert_eq!(generation, app.st.ws_generation, "代数取发起时的那份");
        }
        _ => panic!("补发的必须是根目录请求"),
    }

    // 已经在途：再扫一次不该再发（否则就是请求风暴）。
    app.self_heal_ws_root();
    assert!(job_rx.try_recv().is_err(), "在途时不得重复补发根请求");
}

/// 已经有树（`ws_ready`）时**不**自愈：那条 lane 的侧栏画的是树，不是那一格。
#[test]
fn a_loaded_tree_is_never_refetched_by_the_heal_path() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let mut app = lane(&client, &mut prefs, job_tx);
    app.st.ws_root_replace(crate::serve::WorkspaceDirData {
        path: "/p".into(),
        entries: Vec::new(),
        error: None,
    });

    app.self_heal_ws_root();
    assert!(!app.st.ws_root_pending);
    assert!(job_rx.try_recv().is_err(), "不必补发");
}

/// 有 tokio runtime 时（= 生产路径）根刷新**不再**进 worker 队列，改为直发。
///
/// 这条钉的是 #658：队列版本会把根刷新排进回合的 SSE 后面，那条流能跑几分钟，期间按 `r`
/// 与「变更后自动刷新」全都毫无反应。目录展开与打开文件早就是直发，只有根刷新漏着。
///
/// 断言方式是「`job_tx` 的接收端收不到东西」——直发路径经过 `handle.spawn`，不碰这条通道。
#[test]
fn root_refresh_skips_the_job_queue_when_a_runtime_is_present() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, job_rx) = mpsc::channel();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("测试用 runtime");

    rt.block_on(async {
        let mut app = lane(&client, &mut prefs, job_tx);
        app.st.ws_begin_root_fetch();
        app.refresh_workspace(false);

        assert!(
            job_rx.try_recv().is_err(),
            "有 runtime 就该直发，不得再排进 worker 队列"
        );
        assert!(app.st.ws_root_pending, "在途标记仍由发起方设置，回包时才清");
    });
}
