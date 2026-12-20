//! 左栏 lane 行的右键菜单（「断开连接」）。
//!
//! 与 TUI 的 `/lane detach` 同一个动作：**只摘本窗口这条连接**（serve 进程与 ctl 声明
//! 都不动）。语义按已拍板的 `docs/design/desktop_single_window_lanes.md` §8.3 —— 关闭 =
//! 复用用户中止链路，不引入第三种关闭语义；**最后一条 lane 不能断**（提示写明）。
//!
//! 菜单本身照抄会话行那一套（`sidebar_nav/context_menus.rs`）：同一组 class
//! `session-ctx-layer` / `session-ctx-backdrop` / `session-ctx-menu` / `session-ctx-item`，
//! 以及同一个 `FocusableRoleMenu` 壳 —— 所以不需要新 CSS，Esc / 点空白关闭 / 焦点归位都是
//! 现成的。菜单项的触发走 `lane_actions::detach_lane`（thread_local，闭包里不捕获 `Rc`）。
//!
//! 单独成文件是行数门禁的缘故：`lanes.rs` 与 `rail/mod.rs` 都在 920 行帽的下方不远。

use leptos::prelude::*;

use crate::app::focusable_menu::FocusableRoleMenu;
use crate::i18n::{self, Locale};

/// 右键菜单的落点 + 它属于哪一条 lane（`index` 与左栏行、`LaneSet` 的下标同一个）。
#[derive(Clone, Copy)]
pub(super) struct LaneCtxMenu {
    pub index: usize,
    pub x: f64,
    pub y: f64,
}

/// 行上的 `on:contextmenu` 收口：压掉原生菜单、把落点夹在视口内、置上菜单状态。
///
/// `stop_propagation` 是必须的：`nav-rail-scroll` 那层也挂了 `on:contextmenu`（开自己的
/// 菜单），不拦住会一次点出两个菜单。
pub(super) fn open_lane_ctx_menu(
    menu: RwSignal<Option<LaneCtxMenu>>,
    index: usize,
    ev: &web_sys::MouseEvent,
) {
    ev.prevent_default();
    ev.stop_propagation();
    let (x, y) = crate::app::session::ops::clamp_session_ctx_menu_pos(ev.client_x(), ev.client_y());
    menu.set(Some(LaneCtxMenu { index, x, y }));
}

/// lane 行的右键菜单层（**放在 lane 分组之外**：它按视口定位，不跟着行滚）。
#[component]
pub(super) fn LaneContextMenuLayer(
    menu: RwSignal<Option<LaneCtxMenu>>,
    locale: RwSignal<Locale>,
) -> impl IntoView {
    let menu_style = Memo::new(move |_| {
        menu.get()
            .map(|m| format!("left:{}px;top:{}px;", m.x, m.y))
            .unwrap_or_default()
    });
    view! {
        <Show when=move || menu.get().is_some()>
            <div class="session-ctx-layer">
                <div
                    class="session-ctx-backdrop"
                    aria-hidden="true"
                    on:click=move |_| menu.set(None)
                ></div>
                <FocusableRoleMenu
                    class="session-ctx-menu"
                    menu_style=menu_style
                    on_escape=Callback::new(move |_| menu.set(None))
                >
                    <button
                        type="button"
                        class="session-ctx-item"
                        role="menuitem"
                        data-testid="ctx-lane-disconnect"
                        on:click=move |_| {
                            // 先关菜单再动手：那条 lane 可能正被摘掉，菜单挂在它上面不合适。
                            let Some(m) = menu.get() else {
                                return;
                            };
                            menu.set(None);
                            crate::app::lane_actions::detach_lane(m.index);
                        }
                    >
                        {move || i18n::lane_ctx_disconnect(locale.get())}
                    </button>
                </FocusableRoleMenu>
            </div>
        </Show>
    }
}
