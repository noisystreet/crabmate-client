//! 查找命中落在折叠段里时的展开请求与补滚（issue #704）。
//!
//! 折叠只改 `display`（成员 wrap 带 `.chat-tui-turn-wrap--folded`），而会话内查找的
//! 跳转只做「改光标 + `scrollIntoView` + 加高亮类」：隐藏元素没有布局盒，
//! `scrollIntoView` 是空操作 —— 界面表现就是「跳过去什么也没有」，计数却照常增加。
//!
//! 这里**请求**展开而不是直接改类名：写 `fold_manually_open`（`fold_sync` 的段戳求差与
//! 摘要点击共用的那份单一真源），下一帧 `fold_ops` 幂等地摘掉 `--folded`；展开落地后
//! 再补做那次被吞掉的滚动（[`scroll_to_pending_find_hit`]）。
//!
//! 两条语义（#704 拍板）：
//! - 关掉查找面板后**保持展开**：写的就是 sticky 的那个集合，不另造「临时展开」状态；
//! - 同一跳（`query` + 命中 id）只展开一次：自动展开是「这一跳」的事件响应，不是持续
//!   守卫 —— 否则用户手动点摘要折回会被下一帧抢回去（按钮像坏了）。
//!
//! 独立成文件是为了守 `fn-nloc` 的单文件 920 行硬帽（`stream_dom_sync.rs` 已贴顶）。

use std::collections::HashSet;

use leptos::prelude::*;

use super::fold_sync::folded_run_key_for_member;
use super::stream_dom_sync::{FindOverlaySnapshot, TuiStreamSyncSignals};
use super::transcript_sync::TuiMountState;
use crate::app::session::search::scroll_message_into_view;

/// 查找跳到落在折叠段里的命中：借**单一真源** `fold_manually_open` 请求展开（#704）。
///
/// 只改信号、不改 DOM：下一帧 `fold_ops` 幂等地摘掉成员 wrap 的 `--folded`，随后
/// [`scroll_to_pending_find_hit`] 补做被 `display: none` 吞掉的那次滚动。
///
/// 同一跳（`query` + 命中 id）只请求一次 —— 见模块文档「两条语义」。
pub(super) fn request_fold_expand_for_find_hit(
    mount_state: RwSignal<Option<TuiMountState>>,
    fold_manually_open: RwSignal<HashSet<String>>,
    snap: &FindOverlaySnapshot,
    reveal_memo: StoredValue<String>,
    pending_scroll: StoredValue<Option<String>>,
) {
    if !snap.open {
        return;
    }
    let Some(hit_id) = snap.current_id.as_deref() else {
        return;
    };
    let jump_key = format!("{}\u{1}{hit_id}", snap.query);
    if reveal_memo.get_value() == jump_key {
        return;
    }
    reveal_memo.set_value(jump_key);
    // 每一次新跳先作废上一跳的待滚：这一跳本来可见时，查找条自己的
    // `scroll_message_into_view` 已经滚到位，旧标记再把视口拉回去就错了。
    pending_scroll.set_value(None);
    // 段戳只在信号里看（`FoldStamp::member_ids`）：成员 wrap 上只有 `--folded` 类名，
    // 拿不到段键，而展开请求要的正是段键（`data-tui-fold-key` 只在摘要按钮上）。
    let key = mount_state.with_untracked(|st| {
        st.as_ref()
            .and_then(|state| folded_run_key_for_member(&state.folded, hit_id))
            .map(str::to_string)
    });
    let Some(key) = key else {
        return;
    };
    fold_manually_open.update(|set| {
        set.insert(key);
    });
    pending_scroll.set_value(Some(hit_id.to_string()));
}

/// 查找是否仍停在这条命中上（面板开着 + 光标所指就是它）。
///
/// 展开请求可能跨很多帧才落地（live 期间 `fold_ops` 冻结），期间关面板 / 再按 Enter
/// 都会让「这一跳」作废 —— 此时只清标记，不滚。
fn find_still_on_hit(s: &TuiStreamSyncSignals, id: &str) -> bool {
    if !s.find.panel_open.get_untracked() {
        return false;
    }
    let cursor = s.find.cursor.get_untracked();
    s.find
        .match_ids
        .with_untracked(|ids| ids.get(cursor).map(String::as_str) == Some(id))
}

/// 展开请求（#704）落地后的那次滚动：成员 wrap 重新可见才滚得到。
///
/// live 期间 `plan_tui_sync` 冻结 `fold_ops`（正在跑的那一轮不折也不展），此时段仍是
/// folded ⇒ 保留标记，等本轮收口那一帧再滚 —— 不声称「立刻展开」。
pub(super) fn scroll_to_pending_find_hit(s: &TuiStreamSyncSignals) {
    let Some(id) = s.pending_find_scroll.get_value() else {
        return;
    };
    if !find_still_on_hit(s, &id) {
        // 这一跳已不作数（面板关了 / 光标移走了）：只清标记，绝不滚。
        s.pending_find_scroll.set_value(None);
        return;
    }
    let still_folded = s.mount_state.with_untracked(|st| {
        st.as_ref()
            .is_some_and(|state| folded_run_key_for_member(&state.folded, &id).is_some())
    });
    if still_folded {
        return;
    }
    scroll_message_into_view(&id);
    s.pending_find_scroll.set_value(None);
}
