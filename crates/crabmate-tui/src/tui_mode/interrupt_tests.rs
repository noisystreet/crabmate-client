//! `interrupt.rs` 的单测：**key → 在途标记** 的映射（`#[path]` 子模块，压单文件行数）。
//!
//! 为什么要有这一层：`worker.rs` 的用例只证明「被打断一定发 `UiEvent::Interrupted`」，
//! 而「收到之后标记确实被放掉」是另一半 —— 缺了它，`Interrupted` 发得再准也照样卡死。

use std::sync::mpsc;

use super::super::test_support::{test_app, test_client, test_prefs};
use super::super::worker::InterruptKey;
use crate::serve::{WorkspaceDirData, WorkspaceDirEntry};

fn dir(path: &str, entries: Vec<WorkspaceDirEntry>) -> WorkspaceDirData {
    WorkspaceDirData {
        path: path.to_string(),
        entries,
        error: None,
    }
}

fn entry(name: &str, is_dir: bool) -> WorkspaceDirEntry {
    WorkspaceDirEntry {
        name: name.to_string(),
        is_dir,
    }
}

#[test]
fn ws_root_interrupt_releases_the_pending_flag_and_says_why() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    // 「根目录请求已发出、结果不会再来」——旧实现里这就是永久自锁的起点。
    app.st.ws_begin_root_fetch();
    assert!(app.st.ws_root_pending);

    app.on_interrupt(InterruptKey::WsRoot {
        generation: app.st.ws_generation,
    });

    assert!(
        !app.st.ws_root_pending,
        "中断必须放掉在途标记，否则 r 键与 focus_workspace 的去重判断一起被挡住"
    );
    assert_eq!(
        app.st.ws_root_err.as_deref(),
        Some("请求已中断"),
        "从没成功加载过时要把原因落到侧栏，不能继续显示「加载中」"
    );
    assert!(
        app.st.ws_begin_refresh(),
        "放掉标记之后重试必须能重新入队（旧 bug 就是卡在这里）"
    );
}

#[test]
fn ws_dir_interrupt_collapses_the_expanded_but_uncached_dir() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.ws_root_replace(dir("/p", vec![entry("a", true)]));
    assert_eq!(app.st.ws_toggle_dir(), Some("a".to_string()));
    assert!(!app.st.ws_loading.is_empty());

    app.on_interrupt(InterruptKey::WsDir);

    assert!(app.st.ws_loading.is_empty(), "在途标记要放掉");
    assert!(
        !app.st.ws_expanded.contains("a"),
        "没有缓存的目录要收起：留着就是一个永远转的「…」"
    );
    assert!(
        !app.st.ws_rows.iter().any(|r| r.loading),
        "占位行不能留在屏幕上"
    );
}

/// 别的 job 的中断不能顺手清掉工作区的在途标记（key 映射错位的兜底）。
#[test]
fn an_interrupt_for_another_job_leaves_the_workspace_alone() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.ws_begin_root_fetch();
    app.on_interrupt(InterruptKey::Sessions);

    assert!(
        app.st.ws_root_pending,
        "会话刷新的中断不该动工作区的在途标记"
    );
    assert!(app.st.ws_root_err.is_none());
}

/// 旧代请求被取消时，不能清掉新请求的在途标记与期限。
///
/// 场景：R1 在途 → 切根（代数自增）+ R2 发出 → R1 被 `wind_down` 取消。取消事件
/// 若不带代际就会把 R2 的标记一起清掉，界面提前显示「已经没人在拉了」。
#[test]
fn an_interrupt_from_a_stale_root_request_is_ignored() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.ws_begin_root_fetch();
    let stale = app.st.ws_generation;

    app.st.ws_reset_after_switch();
    app.st.ws_begin_root_fetch();

    app.on_interrupt(InterruptKey::WsRoot { generation: stale });

    assert!(app.st.ws_root_pending, "新请求的在途标记不能被旧代取消清掉");
    assert!(app.st.ws_root_deadline.is_some(), "期限也归新请求");
    assert!(app.st.ws_root_err.is_none(), "不该给新请求落旧代的失败文案");
}

/// 旧代根结果晚到时丢弃，且**不清**新请求的在途标记。
#[test]
fn a_stale_root_reply_is_dropped_without_clearing_the_new_pending_flag() {
    let client = test_client();
    let mut prefs = test_prefs();
    let (job_tx, _job_rx) = mpsc::channel();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mut app = test_app(&client, &mut prefs, ui_rx, ui_tx, job_tx);

    app.st.ws_begin_root_fetch();
    let stale = app.st.ws_generation;
    app.st.ws_reset_after_switch();
    app.st.ws_begin_root_fetch();

    app.on_workspace_root(Ok(dir("/old", vec![entry("a", false)])), false, stale);

    assert!(!app.st.ws_ready, "旧根的树不该被写进来");
    assert!(app.st.workspace_path.is_none(), "标题不该写成旧根");
    assert!(app.st.ws_root_pending, "在途标记归新请求，不能被旧结果清掉");
}
