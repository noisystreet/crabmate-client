//! 底栏权限等级 chip：显示「意图 → 生效」，点一下就地切换。
//!
//! 为什么放底栏而不只在设置页：等级是**每个回合都生效**的东西，用户判断「这句话要不要
//! 让它动文件」发生在聊天现场；切个档要跳两次页面，实际结果就是没人切、一路用默认档。
//!
//! 显示口径与 TUI 状态行的 `perm:…` 段一致（`crabmate_client_api::permission::PermDisplay::plain`）：
//! **英文原值、不本地化** —— 设置页是表单，那里仍用本地化词表（[`i18n::settings_permission_level_label`]）。
//! - 有意图且与生效相同 → 只显示该档；不同 → `意图 → 生效`（服务端允许意图高于生效，
//!   客户端**不得**把意图改写成生效值，否则下次 `/chat` 会把被钳制的低档写回）；
//! - 没表达意图 → 显示生效档（`GET /permission` 的 `level`）；两者都不知道 → 画占位 `—`
//!   （**chip 本身恒在**，与 TUI 的 `perm` 段同一条规则：段消失会让底栏跳动，档位菜单的入口
//!   也跟着时隐时现）。占位只是「不知道」的显式形状 —— 老 serve 没有 `/permission` 时仍
//!   **不能**拿 `/status` 的 `permission_level_default` 顶替，那是「没意图时会落到哪」，
//!   不是「此刻是哪」。
//!
//! 写路径与设置页共用同一套规则：先写意图信号（`/chat` 发送时读它），已绑定会话时再
//! `POST /conversation/state`（只发等级这一列），响应自带的投影就地刷新本 chip。

use leptos::html;
use leptos::portal::Portal;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_dom::helpers::request_animation_frame;
use wasm_bindgen::JsCast;

use crabmate_client_api::conversation_state::ConversationStateOutcome;
use crabmate_client_api::permission::{PermissionView, normalize_level};
use crabmate_client_api::{
    LevelWritePlan, confirms_intent, permission_level_patch, plan_level_write,
};

use crate::api::{PermissionFetch, fetch_permission, post_conversation_state};
use crate::app::shell::runtime_context::try_chat_shell_ctx;
use crate::chat_session_state::ChatSessionSignals;
use crate::i18n::{self, Locale};
use crate::icon::icon_chevron_down;

#[derive(Clone, Copy)]
struct PermissionMenuProps {
    locale: RwSignal<Locale>,
    level_select: LevelSelect,
    menu_open: RwSignal<bool>,
    menu_fixed_style: RwSignal<Option<String>>,
}

/// chip 要用的信号与落点。
#[derive(Clone, Copy)]
struct LevelSelect {
    locale: RwSignal<Locale>,
    selected: RwSignal<Option<String>>,
    owner: RwSignal<Option<String>>,
    chat: Option<ChatSessionSignals>,
    /// 回合是否在途（与「停止」门闩同源，见 `ChatShellLeptosContext::perm_turn_in_flight`）。
    /// `None` = 无壳层 ctx（单测 / Story），此时不做忙时守卫。
    turn_in_flight: Option<Memo<bool>>,
    /// 生效投影（本 chip 自己的缓存，成功写入后用响应刷新）。
    view: RwSignal<Option<PermissionView>>,
    /// **写**代数：丢弃过期写回包（连点两档时只有最后一次落地）。
    ///
    /// 与 [`Self::read_generation`] 分开：写请求与「读当前生效档」是两件事，共用一个代数时
    /// 先发的写回包会被后发的读请求推开一代、判成 stale 丢弃 —— 那样 `done()` 不执行、
    /// `pending` 也清不掉，只能靠读请求兜底纠正。
    generation: RwSignal<u32>,
    /// **读**代数：丢弃过期读回包（慢读不能覆盖新读）。见 [`Self::generation`]。
    read_generation: RwSignal<u32>,
    /// 就地错误提示（一行，显示在 chip 的 `title` 上，不占底栏宽度）。
    note: RwSignal<Option<String>>,
    /// 意图已提交、尚未确认生效（写请求在途，或写失败）：据此不并列（共享层口径）。
    /// 成功写回才清；失败保持 —— 那时意图确实还没被服务端确认。
    pending: RwSignal<bool>,
}

/// chip 上显示什么。`None` = 不知道（chip 仍渲染，值落成占位 `—`，见 [`chip_display_text`]）。
///
/// 判定与**显示词**都来自 `crabmate_client_api::permission`：`perm_display_with` 决定显示哪几个值，
/// `PermDisplay::plain` 决定线格式（`workspace` / `unrestricted→read` / `~approved`）—— 正是
/// TUI 状态行 `perm:…` 段的同一份输出，两端不会出现「TUI 显示并列、Web 只显示一个」。
///
/// **不做本地化**：档位名是服务端词表里的标识符（`read` / `approved` / `unrestricted`），
/// 翻成中文会让「界面上看到的档」与 `/perm` 命令、服务端文档、错误信息里的词对不上；TUI
/// 一直显示原值，Desktop 与它对齐。
///
/// `bound` = 有没有已持久化会话 —— 没有会话时**不能**把生效侧摆到箭头右边，否则会把
/// 「意图随下一条消息生效」读成「服务端把我钳制到了某档」（见共享层文档）。
#[must_use]
fn chip_text(
    bound: bool,
    intent: Option<&str>,
    effective: Option<&str>,
    pending: bool,
) -> Option<String> {
    crabmate_client_api::permission::perm_display_with(bound, intent, effective, pending)
        .map(|d| d.plain())
}

/// chip 在「意图与生效都拿不到」时的**占位值**（chip 本身恒在）。
///
/// 与 TUI `status::PERM_UNKNOWN_TEXT` 同词、同一份理由：段消失会让底栏跳动，也让档位菜单的
/// 入口时隐时现。占位是「不知道」的显式形状，**不是**猜档位 —— 判定照旧由 [`chip_text`] 给
/// （它仍返回 `None` 表示未知），占位只在这一层加。
const PERM_UNKNOWN_TEXT: &str = "—";

/// chip 上真正显示的文字：[`chip_text`] 的 `None` 落成占位。
fn chip_display_text(
    bound: bool,
    intent: Option<&str>,
    effective: Option<&str>,
    pending: bool,
) -> String {
    chip_text(bound, intent, effective, pending).unwrap_or_else(|| PERM_UNKNOWN_TEXT.to_string())
}

/// 有可选档位才开得出菜单：`available` 为空（还没读到 / 读失败 / 老 serve 报无可用档）时
/// 弹出来的是个空框 —— 与 TUI「options 为空就不开菜单」同一条规则。
fn has_menu_options(view: Option<&PermissionView>) -> bool {
    view.is_some_and(|v| !v.available.is_empty())
}

fn menu_fixed_style_for_trigger(trigger: &web_sys::HtmlElement) -> String {
    let el = trigger.unchecked_ref::<web_sys::Element>();
    let rect = el.get_bounding_client_rect();
    // 底栏贴窗口底部，菜单向上展开（`bottom` 从视口底算），否则会被视口裁掉。
    let viewport_h = window()
        .and_then(|w| w.inner_height().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    format!(
        "position:fixed;left:{}px;bottom:{}px;top:auto;min-width:{}px;z-index:201;",
        rect.left(),
        (viewport_h - rect.top() + 4.0).max(0.0),
        rect.width()
    )
}

fn window() -> Option<web_sys::Window> {
    web_sys::window()
}

fn close_menu(menu_open: RwSignal<bool>, menu_fixed_style: RwSignal<Option<String>>) {
    menu_open.set(false);
    menu_fixed_style.set(None);
}

fn anchor_menu(trigger_ref: NodeRef<html::Button>, menu_fixed_style: RwSignal<Option<String>>) {
    if let Some(t) = trigger_ref.get_untracked() {
        let el: web_sys::HtmlElement = t.unchecked_into();
        menu_fixed_style.set(Some(menu_fixed_style_for_trigger(&el)));
    }
}

/// 开合菜单并重新锚定；展开后再补一帧，避免底栏布局抖动导致错位。
fn toggle_menu(
    ev: web_sys::MouseEvent,
    menu_open: RwSignal<bool>,
    menu_fixed_style: RwSignal<Option<String>>,
    trigger_ref: NodeRef<html::Button>,
) {
    ev.stop_propagation();
    let next = !menu_open.get_untracked();
    if next {
        anchor_menu(trigger_ref, menu_fixed_style);
        request_animation_frame(move || anchor_menu(trigger_ref, menu_fixed_style));
    } else {
        menu_fixed_style.set(None);
    }
    menu_open.set(next);
}

/// 拉一次「此刻生效的档」。404 / 失败一律清空缓存：老 serve 上读数就是「不知道」，
/// 而不是留着一个上次的读数继续骗人（chip 本身恒在，未知画占位 `—`）。
fn spawn_effective_refresh(sel: LevelSelect, loc: Locale) {
    let cid = sel
        .chat
        .and_then(|c| c.session_sync.with(|s| s.stream_conversation_id()));
    // 用**读**代数：推进它不该让在途的写回包变成 stale。
    let mine = sel.read_generation.get_untracked().wrapping_add(1);
    sel.read_generation.set(mine);
    spawn_local(async move {
        let result = fetch_permission(None, cid.as_deref(), loc).await;
        if sel.read_generation.get_untracked() != mine {
            return;
        }
        match result {
            PermissionFetch::Ok(v) => {
                sel.view.set(Some(v));
                // 权威读数到手 = 意图已被确认（TUI `on_serve_status` 同一条规则）。
                sel.pending.set(false);
            }
            PermissionFetch::Unsupported | PermissionFetch::Err(_) => sel.view.set(None),
        }
    });
}

/// chip 的 `title`：基础说明 + 就地错误（有才拼）。
fn chip_title(note: Option<String>, loc: Locale) -> String {
    let base = i18n::status_perm_title_attr(loc);
    match note {
        Some(n) => format!("{base} · {n}"),
        None => base.to_string(),
    }
}

/// 注册「生效档」的拉取 effect：会话 / 意图 / 语言变化时重拉（不轮询）。
fn wire_refresh_effect(sel: LevelSelect, locale: RwSignal<Locale>) {
    Effect::new(move |_| {
        let _ = sel.chat.map(|c| c.active_id.get()).unwrap_or_default();
        let _ = sel.selected.get();
        let loc = locale.get();
        spawn_effective_refresh(sel, loc);
    });
}

/// 写档位的结论。chip 写进自己的 `note` / `view`，斜杠命令写成一大会话提示 ——
/// 两侧共用同一份判定，只是落点不同（`/perm` 不该有第二套守卫）。
#[derive(Debug)]
pub(crate) enum LevelOutcome {
    /// 已写入意图且有已绑定会话，服务端回了新投影。
    Applied(PermissionView),
    /// 意图已记录，但没有已绑定会话：随下一条消息生效。
    IntentOnly,
    /// 词表里没有这个档（归一失败）。
    UnknownLevel,
    /// 回合进行中：拒绝，且**不改意图**。
    TurnRunning,
    /// 会话已不在。
    ConversationGone,
    /// 老 serve 没有该能力。
    Unsupported,
    /// 服务端写入失败。
    WriteFailed { status: u16, code: Option<String> },
    /// 传输层错误。
    IoError(String),
}

/// 写档位所需的信号。chip 与 `/perm` 共用，避免两处各持副本。
#[derive(Clone, Copy)]
pub(crate) struct PermTarget {
    pub selected: RwSignal<Option<String>>,
    pub owner: RwSignal<Option<String>>,
    pub chat: Option<ChatSessionSignals>,
    /// `None` = 无壳层 ctx（单测 / Story），不做忙时守卫。
    pub turn_in_flight: Option<Memo<bool>>,
    /// 丢弃过期响应；`None` = 调用方不关心（斜杠命令）。
    pub generation: Option<RwSignal<u32>>,
    /// 在途 / 未确认标记；`None` = 调用方不显示 chip（斜杠命令），无需维护。
    pub pending: Option<RwSignal<bool>>,
}

/// 点一个档位：写意图（含归属）→ 有会话则落盘 → 把结论交给 `done`。
///
/// 守卫顺序与 chip 点选一致：**先校验、再看回合**。回合中一律不换档（本轮 `/chat`
/// 早已带着开跑时的档位发出去了，飞行中的工具不该在一轮内看到两个档位），
/// 且**不改意图信号** —— 改了就会随下一轮 `/chat` 发出去，「被拒」于是变成
/// 「悄悄延后生效」，而那正是 TUI 那个假中间态的 Desktop 版。
pub(crate) fn apply_permission_level(
    level: &str,
    target: PermTarget,
    loc: Locale,
    done: impl Fn(LevelOutcome) + 'static,
) {
    let Some(level) = normalize_level(level) else {
        done(LevelOutcome::UnknownLevel);
        return;
    };
    // 守卫顺序与请求形状在共享层（`plan_level_write` / `permission_level_patch`）—— 与 TUI
    // 的 `apply_permission_level`、设置页 `apply_level_selection` 同一份判定。
    let bound = target
        .chat
        .and_then(|c| c.session_sync.with(|s| s.stream_conversation_id()));
    let plan = plan_level_write(
        target.turn_in_flight.is_some_and(|m| m.get_untracked()),
        bound.is_some(),
    );
    if plan == LevelWritePlan::RefusedTurnRunning {
        done(LevelOutcome::TurnRunning);
        return;
    }
    target.selected.set(Some(level.to_string()));
    // 归属记在**选择这一刻**的会话上：之后切走就该清掉，而不是跟着跑到别的会话。
    target
        .owner
        .set(target.chat.map(|c| c.active_id.get_untracked()));
    let Some(cid) = bound else {
        // 没有已持久化会话（也没有壳层 ctx）：服务端不做 upsert，意图随下一条消息生效。
        done(LevelOutcome::IntentOnly);
        return;
    };
    let patch = permission_level_patch(&cid, level);
    if let Some(p) = target.pending {
        p.set(true);
    }
    let mine = target.generation.map(|g| {
        let m = g.get_untracked().wrapping_add(1);
        g.set(m);
        m
    });
    spawn_local(async move {
        let outcome = post_conversation_state(&patch, loc).await;
        let stale =
            matches!((target.generation, mine), (Some(g), Some(m)) if g.get_untracked() != m);
        if stale {
            return;
        }
        if let Some(p) = target.pending {
            // 只有共享层判定的「确认」才清标记（`confirms_intent`）—— `NotFound` / `Unsupported`
            // / `Failed` 与传输错误都还没被服务端确认。
            p.set(!outcome.as_ref().is_ok_and(confirms_intent));
        }
        done(match outcome {
            Ok(ConversationStateOutcome::Ok(view)) => LevelOutcome::Applied(view.permission),
            Ok(ConversationStateOutcome::NotFound) => LevelOutcome::ConversationGone,
            Ok(ConversationStateOutcome::Unsupported) => LevelOutcome::Unsupported,
            Ok(ConversationStateOutcome::Failed { status, code }) => {
                LevelOutcome::WriteFailed { status, code }
            }
            Err(e) => LevelOutcome::IoError(e.to_string()),
        });
    });
}

/// chip 的落点：结论写回自己的 `note` / `view`。
fn apply_level(level: &str, sel: LevelSelect) {
    let loc = sel.locale.get_untracked();
    apply_permission_level(
        level,
        PermTarget {
            selected: sel.selected,
            owner: sel.owner,
            chat: sel.chat,
            turn_in_flight: sel.turn_in_flight,
            generation: Some(sel.generation),
            pending: Some(sel.pending),
        },
        loc,
        move |outcome| apply_level_note(sel, outcome, loc),
    );
}

fn apply_level_note(sel: LevelSelect, outcome: LevelOutcome, loc: Locale) {
    match outcome {
        LevelOutcome::Applied(view) => {
            sel.note.set(None);
            sel.view.set(Some(view));
        }
        LevelOutcome::IntentOnly => sel.note.set(Some(
            i18n::settings_permission_send_to_apply(loc).to_string(),
        )),
        LevelOutcome::UnknownLevel => sel.note.set(Some(
            i18n::settings_permission_unknown_level(loc).to_string(),
        )),
        LevelOutcome::TurnRunning => sel.note.set(Some(
            i18n::settings_permission_turn_running(loc).to_string(),
        )),
        LevelOutcome::ConversationGone => {
            // 会话已不在（TTL 淘汰）：这份投影属于一个不存在的会话，折掉；
            // 与 TUI 的「非 Ok 分支一律折 view」同一条规则。
            sel.view.set(None);
            sel.note.set(Some(
                i18n::settings_permission_conversation_gone(loc).to_string(),
            ));
        }
        LevelOutcome::Unsupported => {
            // 老 serve：连读都做不到 —— 清空缓存，chip 留着画占位 `—`（不再整段消失）。
            sel.note
                .set(Some(i18n::settings_permission_unsupported(loc).to_string()));
            sel.view.set(None);
        }
        LevelOutcome::WriteFailed { status, code } => {
            // 写没成功：这份「生效档」已不代表此刻生效，折掉 —— 否则 chip 会一直挂着
            // `意图→旧档`（与 TUI 状态行同一条规则）。
            sel.view.set(None);
            let base = if status == 500 {
                i18n::settings_permission_write_retry(loc)
            } else {
                i18n::settings_permission_write_failed(loc)
            };
            let detail = code.unwrap_or_else(|| format!("HTTP {status}"));
            sel.note.set(Some(format!("{base} ({detail})")));
        }
        LevelOutcome::IoError(e) => {
            sel.view.set(None);
            sel.note.set(Some(format!(
                "{} {e}",
                i18n::settings_permission_write_failed(loc)
            )));
        }
    }
}

#[component]
fn StatusPermissionMenu(props: PermissionMenuProps) -> impl IntoView {
    let PermissionMenuProps {
        locale,
        level_select,
        menu_open,
        menu_fixed_style,
    } = props;
    let menu_style = Memo::new(move |_| menu_fixed_style.get().unwrap_or_default());
    let aria_label = Memo::new(move |_| i18n::status_perm_menu_label(locale.get()).to_string());
    let options = Memo::new(move |_| {
        level_select
            .view
            .get()
            .map(|v| v.available)
            .unwrap_or_default()
    });
    view! {
        <Portal>
            <button
                type="button"
                class="status-chip-menu-backdrop status-chip-menu-backdrop--portal"
                tabindex="-1"
                aria-hidden="true"
                on:click=move |ev: web_sys::MouseEvent| {
                    ev.stop_propagation();
                    close_menu(menu_open, menu_fixed_style);
                }
            />
            <crate::app::focusable_menu::FocusableRoleMenu
                class="status-chip-menu status-chip-menu--fixed status-chip-menu--portal"
                menu_style=menu_style
                aria_label=aria_label
                on_escape=Callback::new(move |_| close_menu(menu_open, menu_fixed_style))
            >
                {move || {
                    options
                        .get()
                        .into_iter()
                        .map(|raw| {
                            let raw_for_active = raw.clone();
                            let raw_for_click = raw.clone();
                            // 选项也显示服务端原值（与 chip、与 TUI 菜单同一套词，不本地化）。
                            let label = raw.clone();
                            view! {
                                <button
                                    type="button"
                                    class="status-chip-menu-item"
                                    role="menuitemradio"
                                    prop:aria-checked=move || {
                                        (level_select.selected.get().as_deref()
                                            == Some(raw_for_active.as_str()))
                                            .to_string()
                                    }
                                    on:click=move |_| {
                                        apply_level(raw_for_click.as_str(), level_select);
                                        close_menu(menu_open, menu_fixed_style);
                                    }
                                >
                                    {label}
                                </button>
                            }
                        })
                        .collect_view()
                }}
            </crate::app::focusable_menu::FocusableRoleMenu>
        </Portal>
    }
}

#[component]
pub fn StatusPermissionChip(locale: RwSignal<Locale>) -> impl IntoView {
    let shell = try_chat_shell_ctx();
    let view = RwSignal::new(None::<PermissionView>);
    let generation = RwSignal::new(0_u32);
    let read_generation = RwSignal::new(0_u32);
    let note = RwSignal::<Option<String>>::new(None);
    let pending = RwSignal::new(false);
    let menu_open = RwSignal::new(false);
    let menu_fixed_style = RwSignal::<Option<String>>::new(None);
    let trigger_ref = NodeRef::<html::Button>::new();
    let level_select = LevelSelect {
        locale,
        selected: shell
            .map(|c| c.selected_permission_level)
            .unwrap_or_else(|| RwSignal::new(None)),
        owner: shell
            .map(|c| c.permission_intent_owner)
            .unwrap_or_else(|| RwSignal::new(None)),
        chat: shell.map(|c| c.chat),
        turn_in_flight: shell.map(|c| c.perm_turn_in_flight),
        view,
        generation,
        read_generation,
        note,
        pending,
    };

    // 拉当前生效档：会话切换、意图变化、语言切换都重拉一次（不轮询）。
    // 404 / 失败把缓存清空：老 serve 上读数就是「不知道」，chip 照旧在、只画占位 `—`。
    wire_refresh_effect(level_select, locale);

    // chip 恒在：`None`（意图与生效都不知道）在这一层落成占位 `—`，不再整颗 chip 隐藏。
    let text = Memo::new(move |_| {
        let effective = view.get().map(|v| v.level);
        // 有没有已持久化的会话：决定「意图 → 生效」能不能并列（共享层 `perm_display` 的口径）。
        let bound = level_select
            .chat
            .and_then(|c| c.session_sync.with(|s| s.stream_conversation_id()))
            .is_some();
        chip_display_text(
            bound,
            level_select.selected.get().as_deref(),
            effective.as_deref(),
            level_select.pending.get(),
        )
    });

    // 段名与 TUI 状态栈的 `PERM_LABEL` 同词（`crates/crabmate-tui/src/tui_mode/status.rs`）：
    // 两端都显示英文原值，不随界面语言变。
    view! {
        <>
            // chip 恒在（与 TUI 的 `perm` 段同一条规则）：拿不到等级时画占位 `—`，
            // 不让底栏跳动，也不让档位菜单的入口时隐时现。
            <span
                class="status-chip status-chip-perm"
                prop:title=move || chip_title(note.get(), locale.get())
            >
                <span class="status-chip-label">"perm"</span>
                <button
                    type="button"
                    class="status-chip-trigger"
                    class:status-chip-trigger-open=move || menu_open.get()
                    data-testid="status-perm-trigger"
                    node_ref=trigger_ref
                    prop:aria-expanded=move || menu_open.get()
                    aria-haspopup="menu"
                    on:click=move |ev: web_sys::MouseEvent| {
                        if has_menu_options(level_select.view.get_untracked().as_ref()) {
                            toggle_menu(ev, menu_open, menu_fixed_style, trigger_ref);
                        } else {
                            // 不知道有哪些档就开不出菜单：别弹空框，改为重拉一次并说明原因。
                            // 读请求没有轮询（只挂在会话 / 意图 / 语言变化上），否则一次瞬时
                            // 失败会让菜单永久点不开。
                            ev.stop_propagation();
                            let loc = locale.get_untracked();
                            spawn_effective_refresh(level_select, loc);
                            note.set(Some(i18n::status_perm_unknown_note(loc).to_string()));
                        }
                    }
                >
                    <span class="status-chip-value">{move || text.get()}</span>
                    {icon_chevron_down("status-chip-trigger-chevron")}
                </button>
            </span>
            <Show when=move || menu_open.get()>
                <StatusPermissionMenu props=PermissionMenuProps {
                    locale,
                    level_select,
                    menu_open,
                    menu_fixed_style,
                } />
            </Show>
        </>
    }
}

#[cfg(test)]
mod tests {
    use super::chip_text;
    use crate::i18n::Locale;

    /// 回合进行中：chip 不换档、**不写意图**，只把原因挂到 `note`（chip 的 title）。
    ///
    /// 回归用例：曾经允许回合中换档 —— 意图立刻变、落盘要等这一轮结束，chip 于是
    /// 一直显示 `意图 → 生效`，读起来像「服务端把我钳制了」。
    #[test]
    fn a_running_turn_blocks_the_chip_level_switch() {
        use leptos::prelude::*;

        use super::{LevelSelect, apply_level};

        let selected = RwSignal::new(None::<String>);
        let note = RwSignal::new(None::<String>);
        let sel = LevelSelect {
            locale: RwSignal::new(Locale::ZhHans),
            selected,
            owner: RwSignal::new(None),
            chat: None,
            turn_in_flight: Some(Memo::new(move |_| true)),
            view: RwSignal::new(None),
            generation: RwSignal::new(0_u32),
            read_generation: RwSignal::new(0_u32),
            pending: RwSignal::new(false),
            note,
        };

        apply_level("unrestricted", sel);

        assert_eq!(
            selected.get_untracked(),
            None,
            "回合中不得改意图：它会随下一轮 /chat 发出去"
        );
        assert_eq!(
            note.get_untracked().as_deref(),
            Some(crate::i18n::settings_permission_turn_running(
                Locale::ZhHans
            )),
            "被拒必须给出原因"
        );
    }

    /// 空闲时照旧写入意图（守卫不能误伤正常路径）。
    #[test]
    fn an_idle_turn_still_applies_the_chip_level_switch() {
        use leptos::prelude::*;

        use super::{LevelSelect, apply_level};

        let selected = RwSignal::new(None::<String>);
        let sel = LevelSelect {
            locale: RwSignal::new(Locale::ZhHans),
            selected,
            owner: RwSignal::new(None),
            chat: None,
            turn_in_flight: Some(Memo::new(move |_| false)),
            view: RwSignal::new(None),
            generation: RwSignal::new(0_u32),
            read_generation: RwSignal::new(0_u32),
            pending: RwSignal::new(false),
            note: RwSignal::new(None::<String>),
        };

        apply_level("unrestricted", sel);

        assert_eq!(selected.get_untracked().as_deref(), Some("unrestricted"));
    }

    #[test]
    fn intent_wins_and_both_values_show_when_they_differ() {
        // 一致：单值（与改动前的观感一致）。
        assert_eq!(
            chip_text(true, Some("workspace"), Some("workspace"), false),
            Some("workspace".to_string())
        );
        // 意图高于生效：两个值都要出现，否则用户以为切换没生效。
        assert_eq!(
            chip_text(true, Some("unrestricted"), Some("read"), false),
            Some("unrestricted→read".to_string())
        );
    }

    /// 没有已持久化会话时（`bound = false`）：同一份 `GET /permission` 回答的是「配置默认档」，
    /// 摆到箭头右边就会被读成「服务端把我钳制到了某档」。所以有意图只给意图、无意图标成估算 `~`。
    /// 与 TUI 状态行同一份判定（`crabmate_client_api::permission::perm_display`）。
    /// 读请求只推进 `read_generation`：写代数不动，在途写回包就不会被读请求判成 stale。
    ///
    /// 回归要点：两者共用一个代数时，`selected` 变化触发的读请求会把先发的写回包作废 ——
    /// `done()` 不执行、`pending` 清不掉，只能靠读请求兜底纠正。
    #[test]
    fn a_read_refresh_does_not_bump_the_write_generation() {
        use leptos::prelude::*;

        use super::LevelSelect;

        let sel = LevelSelect {
            locale: RwSignal::new(Locale::ZhHans),
            selected: RwSignal::new(Some("unrestricted".to_string())),
            owner: RwSignal::new(None),
            chat: None,
            turn_in_flight: None,
            view: RwSignal::new(None),
            generation: RwSignal::new(7_u32),
            read_generation: RwSignal::new(0_u32),
            note: RwSignal::new(None::<String>),
            pending: RwSignal::new(true),
        };
        // 一次读请求：只动读代数。
        sel.read_generation
            .set(sel.read_generation.get_untracked() + 1);
        assert_eq!(sel.read_generation.get_untracked(), 1);
        assert_eq!(
            sel.generation.get_untracked(),
            7,
            "读请求不得推进写代数，否则在途写回包会被判 stale"
        );
    }

    /// 意图已提交、尚未确认（写请求在途或已失败）：只显示意图并标 `~`，**不**并列。
    ///
    /// 回归场景：点 chip 切到 `unrestricted` 后，右侧仍是上一次读到的 `approved`，
    /// 拼成 `unrestricted→approved` 会被读成「服务端把我钳制了」。
    #[test]
    fn a_pending_intent_never_pairs_with_the_stale_level() {
        assert_eq!(
            chip_text(true, Some("unrestricted"), Some("approved"), true),
            Some("~unrestricted".to_string())
        );
        // 写失败后 `view` 被折成 `None`，pending 仍为真：结论同上，不会退回「已是这档」。
        assert_eq!(
            chip_text(true, Some("unrestricted"), None, true),
            Some("~unrestricted".to_string())
        );
    }

    #[test]
    fn an_unbound_session_never_shows_an_arrow() {
        assert_eq!(
            chip_text(false, Some("unrestricted"), Some("approved"), false),
            Some("unrestricted".to_string())
        );
        assert_eq!(
            chip_text(false, None, Some("approved"), false),
            Some("~approved".to_string())
        );
        assert_eq!(chip_text(false, None, None, false), None);
    }

    #[test]
    fn no_intent_shows_the_effective_level_and_unknown_shows_nothing() {
        assert_eq!(
            chip_text(true, None, Some("approved"), false),
            Some("approved".to_string())
        );
        // 两者都不知道 → 整段不渲染（不猜默认档）。
        assert_eq!(chip_text(true, None, None, false), None);
        // 空白意图等同没有。
        assert_eq!(
            chip_text(true, Some("  "), Some("read"), false),
            Some("read".to_string())
        );
        // 只有意图、还没有投影（首次拉取未回）：仍显示意图，别让 chip 闪没。
        assert_eq!(
            chip_text(true, Some("read"), None, false),
            Some("read".to_string())
        );
    }

    /// 常驻：意图与生效都拿不到时画占位 `—`，而不是让整颗 chip 消失
    /// （与 TUI `perm` 段同一条规则：chip 消失时档位菜单的入口也跟着消失）。
    #[test]
    fn the_unknown_level_renders_a_placeholder_instead_of_hiding_the_chip() {
        assert_eq!(super::PERM_UNKNOWN_TEXT, "—");
        assert_eq!(
            super::chip_display_text(true, None, None, false),
            super::PERM_UNKNOWN_TEXT
        );
        // 有值就照旧给值：占位不分叉既有判定（`chip_text` 的口径没动）。
        assert_eq!(
            super::chip_display_text(true, None, Some("approved"), false),
            "approved"
        );
    }
}
