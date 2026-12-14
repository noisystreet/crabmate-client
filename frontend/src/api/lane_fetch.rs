//! 一条 lane 的「连接作用域 + 刷新世代」句柄。
//!
//! # 为什么两样必须同处一室
//!
//! 单窗口多 lane 之后有两类 bug 长着同一副样子：**lane 级的信号是每 lane 一份，
//! 而「这次请求打哪台 serve」与「哪次刷新算最新」却只有一份全窗口的**——
//!
//! * 用 `connection_scope::active_holder()`（前台那条 lane 的作用域）：后台 lane 的
//!   刷新会把**前台 serve** 的目录树写进自己的信号 —— 切过去一看「工作区变成同一条」。
//! * 用模块级 `static ... AtomicU32` 当世代号：两条 lane 的刷新共用同一格计数，
//!   先发的那条在「不是最新」处早退、`loading` 留在 `true` —— 右栏一直骨架屏。
//!
//! [`LaneFetch`] 把两样钉进同一个句柄：持有它的人同时知道「打哪台」与「我这次是不是
//! 最新」。句柄按 lane 建（`WorkspaceSignals::new` 里一份，见
//! `AppSignals::new_lane`），所以「给这条 lane 建了一组信号、却忘了给它一份世代」
//! 在类型上就不成立。
//!
//! # 用法：刷新一律先取票
//!
//! ```ignore
//! let ballot = fetch.begin();
//! let out = fetch_workspace(fetch.scope(), None, locale).await;
//! if !fetch.is_latest(ballot) {
//!     return; // 被同 lane 的更新刷新取代 —— 收尾（复位 loading）交给它
//! }
//! // …写结果，然后把 loading 落回 false
//! ```
//!
//! 「不是最新就早退」**必须**搭配「只有最新那张票负责收尾」：`begin` 递增世代，
//! 最新那张票的持有者负责把 `loading` 落回 `false`。少了这一条，早退的人就又把
//! `loading` 留在了 `true` —— 正是上面第二类 bug 本身。

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::connection_scope::ScopeHolder;

/// 一次刷新的票：`begin` 发出的世代号。`Copy`，可跨 `await` 存活。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ballot(u32);

/// 一条 lane 的刷新句柄：**这一条 lane** 的作用域 + 世代号。
///
/// `Clone` 便宜（`Arc` 计数 + 一份 `ScopeHolder` 的 `Arc` 拷贝），随闭包捕获即可；
/// 两个 `LaneFetch` 只要是从同一份 clone 出来的就共用同一格世代 —— 它描述的是
/// 「这条 lane 的 workspace / status 刷新的先后」，不是某一次调用的局部状态。
#[derive(Clone)]
pub(crate) struct LaneFetch {
    scope: ScopeHolder,
    generation: Arc<AtomicU32>,
}

impl LaneFetch {
    /// 给一条 lane 建一份（`scope` 是**这条 lane 的**作用域，不是 `ACTIVE`）。
    pub(crate) fn new(scope: ScopeHolder) -> Self {
        Self {
            scope,
            generation: Arc::new(AtomicU32::new(0)),
        }
    }

    /// 这条 lane 的连接作用域：跨 lane 路径的请求一律经它，不问 `ACTIVE`。
    pub(crate) fn scope(&self) -> &ScopeHolder {
        &self.scope
    }

    /// 取一张票：从这一刻起，本次刷新是这条 lane 的最新一次。
    pub(crate) fn begin(&self) -> Ballot {
        Ballot(
            self.generation
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1),
        )
    }

    /// 这张票还是最新的吗（同一条 lane 里又 `begin` 过一次就为 `false`）。
    pub(crate) fn is_latest(&self, ballot: Ballot) -> bool {
        self.generation.load(Ordering::Acquire) == ballot.0
    }
}

#[cfg(test)]
mod tests {
    use super::{LaneFetch, ScopeHolder};

    fn lane(base: &str) -> LaneFetch {
        let holder = ScopeHolder::new_with_storage_label(None);
        holder.set_api_base(base);
        LaneFetch::new(holder)
    }

    /// 两条 lane 各有各的世代：一条 lane 的新刷新**不会**把另一条的在途结果判成过期。
    ///
    /// 这条就是「右栏一直加载中」的地基：模块级 static 时代，A 的刷新会让 B 在
    /// 「不是最新」处早退，`loading` 留在 `true`。
    #[test]
    fn one_lane_beginning_does_not_stale_another_lanes_ballot() {
        let a = lane("http://a:1");
        let b = lane("http://b:2");

        let ballot_a = a.begin();
        let ballot_b = b.begin();

        assert!(a.is_latest(ballot_a), "A 的票不该被 B 的 begin 判过期");
        assert!(b.is_latest(ballot_b));
    }

    /// 同一条 lane 里再取一张票 → 旧票过期；只有最新那张负责收尾。
    #[test]
    fn a_newer_ballot_supersedes_the_previous_one_in_the_same_lane() {
        let a = lane("http://a:1");
        let first = a.begin();
        assert!(a.is_latest(first));

        let second = a.begin();
        assert!(!a.is_latest(first), "旧票应当过期");
        assert!(a.is_latest(second), "最新那张仍是最新");
    }

    /// `scope()` 给的是**这条 lane 自己**的那一份：两条 lane 打两台 serve，互不串。
    ///
    /// 反面对照是 `connection_scope::active_holder()` —— 它只会给前台那条。
    #[test]
    fn each_handle_carries_its_own_lanes_scope() {
        let a = lane("http://a:1");
        let b = lane("http://b:2");
        assert_eq!(a.scope().api_base(), "http://a:1");
        assert_eq!(b.scope().api_base(), "http://b:2");
    }

    /// `Clone` 出来的句柄共用同一格世代（同一个 lane 的不同闭包各持一份副本，
    /// 互相仍看得见对方的刷新）。
    #[test]
    fn clones_share_one_generation_counter() {
        let a = lane("http://a:1");
        let copy = a.clone();

        let first = a.begin();
        let _second = copy.begin();
        assert!(!a.is_latest(first), "副本上的 begin 必须让原件的票过期");
    }
}
