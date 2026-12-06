//! lane 切换（原 `app/lane_hotkeys.rs`）：`Alt+←→` / `Ctrl+N` / `Alt+1..8` / `F4`。
//!
//! 键位不写在这里：由 `hotkeys::dispatch` 查一次 `keymap`（`Scope::Global` + `Surface::Desktop`），
//! 把 `Intent` 递进来。本文件只管两件事 —— 认领哪些意图（[`owns`]）、认领之后调哪个
//! `LaneSet` 方法（[`apply`]）。
//!
//! **认领即返回 `true`，与是否真的切了无关。** 调用方据此 `preventDefault` ——
//! `Alt+←/→` 在浏览器里是「后退 / 前进」，单 lane 时我们明明不切，也不能让页面被导航走。
//! （越界数字键同理：`Alt+3` 在只有两条 lane 时不该有任何副作用。）

use crabmate_client_api::keymap::{Intent, IntentKind};

use crate::app::app_signals::LaneSet;

/// 这个**动作**归不归 lane 管（按 `IntentKind`；设置页的快捷键说明也用它）。
pub(super) fn owns_kind(kind: IntentKind) -> bool {
    matches!(
        kind,
        IntentKind::NextLane
            | IntentKind::PrevLane
            | IntentKind::GotoLane
            | IntentKind::NextPendingApproval
    )
}

/// 这个意图归不归 lane 管（**纯谓词**，不碰任何状态 —— 守卫用例靠它遍历表）。
pub(super) fn owns(intent: Intent) -> bool {
    owns_kind(intent.kind())
}

/// 执行并认领。`false` = 不归 lane 管（交给下一个 scope）。
pub(super) fn apply(intent: Intent, lanes: &LaneSet) -> bool {
    if !owns(intent) {
        return false;
    }
    match intent {
        Intent::NextLane => lanes.cycle(1),
        Intent::PrevLane => lanes.cycle(-1),
        Intent::GotoLane(n) => lanes.set_active(goto_index(n)),
        Intent::NextPendingApproval => lanes.focus_next_pending_approval(),
        // `owns` 已经把其余意图挡在外面；这一臂只是让 match 穷尽。
        _ => return false,
    };
    true
}

/// `GotoLane` 的 1-based 序号（与左栏自上而下的序号一致）→ `LaneSet::set_active` 的 0-based 下标。
///
/// 单独成函数是为了能被单测钉住：差一错误在这里是静默的（`Alt+3` 切到第 3 条 vs 第 4 条，
/// 两者都不崩）。`saturating_sub` 兜住理论上不会出现的 `0`（表里只有 1..=8）。
pub(super) fn goto_index(n: u8) -> usize {
    usize::from(n).saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goto_number_is_converted_from_one_based_to_zero_based() {
        assert_eq!(goto_index(1), 0);
        assert_eq!(goto_index(2), 1);
        assert_eq!(goto_index(8), 7);
        // 表里不会有 0，但也不该 panic。
        assert_eq!(goto_index(0), 0);
    }

    #[test]
    fn owns_only_the_four_lane_intents() {
        for intent in [
            Intent::NextLane,
            Intent::PrevLane,
            Intent::GotoLane(3),
            Intent::NextPendingApproval,
        ] {
            assert!(owns(intent), "{intent:?} 应当归 lane");
        }
        for intent in [
            Intent::ToggleView,
            Intent::DismissTopLayer,
            Intent::SettingsPanel,
            Intent::StatusStack,
            Intent::CopyReplyOrPath,
        ] {
            assert!(!owns(intent), "{intent:?} 不该归 lane");
        }
    }
}
