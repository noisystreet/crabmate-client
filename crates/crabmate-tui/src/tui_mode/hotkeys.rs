//! 与焦点无关的顶层热键判定。
//!
//! 单独成文件有两个理由：`mod.rs` 贴着 920 行门禁，而 `on_key` 那条 if 链贴着
//! lizard 的 CCN≤10 —— 把「哪个键对应哪个热键」收成一次查表，事件循环层只按结果
//! 分派，新增热键不会再往 if 链上加分支。

use crabmate_client_api::keymap::{Chord, Intent, Key, Mods, Scope, Surface, lookup};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::settings_panel::is_settings_open_key;

/// 与焦点无关的热键（输入框 / 会话栏 / 工作区树下都可用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TopHotkey {
    /// F6：设置面板开关（打开时等同 Esc 的关闭语义，脏字段先确认）。
    /// 面板内保存用 F2，两者分工不同：F2 不再是开关别名。
    Settings,
    /// F3：右栏底部状态栈展开 / 折叠（窄屏没有状态栈，切换无效果也不报错）。
    StatusStack,
    /// Ctrl+Y：复制最近一条助手回复（`yank` 的传统键位，终端一般不截获）。
    Copy,
    /// Ctrl+T：聊天 ↔ 只读文件视图（与 `/editor` / `/chat` 是同一对入口）。
    ///
    /// 必须挂在这张与焦点无关的表里，不能进 `on_input_key`：那里开头就让编辑器视图
    /// 接管滚动键，而「切回聊天」恰恰要在视图开着时能按下去。
    ToggleView,
    /// Alt+→：切到下一条 lane。多 serve 并行时只换视图，不影响任何在跑的回合。
    ///
    /// 单 lane 时是 no-op（外层 `TuiApp::switch_lane` 在 `len <= 1` 直接返回）。
    NextLane,
    /// Alt+←：切到上一条 lane（循环）。
    PrevLane,
    /// F4：切到**下一条在等审批**的 lane（循环，没有就留在原地并提示）。
    ///
    /// 后台 lane 的审批浮层画不到屏幕上（每帧只画当前 lane），左栏那一行的 `▲` 是唯一
    /// 线索；三条以上时靠 [`Self::NextLane`] 逐个试等于让用户自己找。
    NextApproval,
    /// Alt+1..8：**直达**第 n 条 lane（1-based，序号与左栏列表自上而下一致）。
    ///
    /// 与 [`Self::NextLane`] 的区别是「绝对目标」而不是「相对移动」：八条连接时从第 1
    /// 条到第 8 条，按方向键要七次，按这一个键就够。越界**不切视图**，只留一句提示。
    GotoLane(usize),
    /// F7：重新打开收起过的澄清问卷（issue #424）。
    ///
    /// `Esc` 收起的问卷**不会被丢掉**：答案还没提交，只是暂时不挡 transcript。
    /// 没有待填问卷时是 no-op（返回 `false`，交给后续分发）。
    ReopenClarify,
}

/// 判定热键。
///
/// 键位**不在本文件里写死**：查 [`crabmate_client_api::keymap::BINDINGS`]（#649）。本函数
/// 只回答两件事 —— 这个按键在 Global 分组里是不是 TUI 的键、它对应哪个 [`TopHotkey`]；
/// 「为什么是这些键」的理由也在那张表里（挨着条目写），不在这里。
///
/// 旧写法是 10 个臂的 `match (code, modifiers)`（9 条实质 + 兜底），现在整条链没了，
/// **行为不变**：表里那几条与旧臂一一对应，修饰键仍是全等语义（见 [`mods_of`]）。
pub(super) fn of(key: &KeyEvent) -> Option<TopHotkey> {
    // F6 的特例留在这里、不进表：面板开关只排除 `Ctrl`，所以 `Shift+F6` / `Alt+F6` /
    // `Alt+Shift+F6` 都算开；而表的 `Chord` 是精确匹配，表达不了「含 F6 但不含 Control」。
    // 能进表的都进了表。
    if is_settings_open_key(key) {
        return Some(TopHotkey::Settings);
    }
    let chord = chord_of(key)?;
    let binding = lookup(chord, Scope::Global, Surface::Tui)?;
    TopHotkey::from_intent(binding.intent)
}

impl TopHotkey {
    /// 共享层的意图 → 本端的顶层热键。
    ///
    /// `None` 是**有意的**，而且这里**不是**穷尽 match：`Intent` 有三十多个变体，大多数
    /// （`Chat` / `Panel` / `Editor` / `SessionList` 那几组）根本不流经 `of()`，所以尾部
    /// 用 `_ => None` 兜底 —— 写成穷尽 match 只会逼出一串 `_ 分支等价物`。
    ///
    /// 真守着「Global 的键不会被悄悄丢掉」的是单测，不是这个 match：
    /// `every_tui_global_binding_maps_to_a_top_hotkey`（忘了映射就红）与
    /// `every_global_tui_chord_is_reachable`（按不出来就红）。
    ///
    /// 目前表里有、但**故意**不由 `of()` 认领的只有 `Esc`（逐层关闭，各处按层分发）。
    const fn from_intent(intent: Intent) -> Option<Self> {
        match intent {
            Intent::SettingsPanel => Some(Self::Settings),
            Intent::StatusStack => Some(Self::StatusStack),
            Intent::NextPendingApproval => Some(Self::NextApproval),
            Intent::PrevLane => Some(Self::PrevLane),
            Intent::NextLane => Some(Self::NextLane),
            // `n as usize` 而不是 `usize::from(n)`：本函数是 `const fn`，而 `From` 还不是
            // const trait（E0658）。u8 → usize 是无损拓宽，`as` 在这里没有截断风险。
            Intent::GotoLane(n) => Some(Self::GotoLane(n as usize)),
            Intent::ToggleView => Some(Self::ToggleView),
            Intent::CopyReplyOrPath => Some(Self::Copy),
            Intent::ReopenClarify => Some(Self::ReopenClarify),
            _ => None,
        }
    }

    /// [`Self::from_intent`] 的逆向（**单测用**：钉住两个方向一致）。
    ///
    /// `#[cfg(test)]` 是因为非测试构建里没有调用方 —— 与 `hotkey_docs::group_items` 同一
    /// 处置（那个也是「只有单测直接用」）。说明表不用它：那张表的元素本身就是 `Intent`。
    ///
    /// `GotoLane` 的 `usize` → `u8` 用 `try_from`：非 const 就是为了能这么写 —— `as` 会
    /// 掩盖「以后序号超出 u8」这件事，虽然 `MAX_LANE_SHORTCUT = 8` 时不可能。
    #[cfg(test)]
    fn to_intent(self) -> Intent {
        match self {
            Self::Settings => Intent::SettingsPanel,
            Self::StatusStack => Intent::StatusStack,
            Self::NextApproval => Intent::NextPendingApproval,
            Self::PrevLane => Intent::PrevLane,
            Self::NextLane => Intent::NextLane,
            Self::GotoLane(n) => Intent::GotoLane(u8::try_from(n).unwrap_or(1)),
            Self::ToggleView => Intent::ToggleView,
            Self::Copy => Intent::CopyReplyOrPath,
            Self::ReopenClarify => Intent::ReopenClarify,
        }
    }
}

/// crossterm 的按键 → 共享键位（`None` = 不在键位词表里，或带了表表达不了的修饰键）。
///
/// **不做字母小写归一**：旧实现是 `KeyModifiers` 全等比较，`Ctrl+Shift+Y` 给的是
/// `Char('Y')`，本来就不算 `Ctrl+Y`；归一会让它在 CapsLock 下突然生效 —— 那是行为变化。
fn chord_of(key: &KeyEvent) -> Option<Chord> {
    Some(Chord::new(key_of(key.code)?, mods_of(key.modifiers)?))
}

/// `KeyCode` → 共享词表的键。表里没有的键（`Insert`、媒体键…）一律 `None`。
fn key_of(code: KeyCode) -> Option<Key> {
    match code {
        KeyCode::Char(c) => Some(Key::Char(c)),
        KeyCode::F(n) => Some(Key::F(n)),
        KeyCode::Left => Some(Key::Left),
        KeyCode::Right => Some(Key::Right),
        KeyCode::Up => Some(Key::Up),
        KeyCode::Down => Some(Key::Down),
        KeyCode::Home => Some(Key::Home),
        KeyCode::End => Some(Key::End),
        KeyCode::PageUp => Some(Key::PageUp),
        KeyCode::PageDown => Some(Key::PageDown),
        KeyCode::Enter => Some(Key::Enter),
        KeyCode::Esc => Some(Key::Esc),
        KeyCode::Delete => Some(Key::Delete),
        KeyCode::Backspace => Some(Key::Backspace),
        KeyCode::Tab => Some(Key::Tab),
        KeyCode::BackTab => Some(Key::BackTab),
        _ => None,
    }
}

/// `KeyModifiers` → 共享词表的修饰键。
///
/// 表只表达 ALT / CTRL / SHIFT 三个；带其它修饰键（`SUPER` / `HYPER` / `META`）的按键返回
/// `None` —— 旧实现用 `KeyModifiers` 全等比较，同样不认这些组合。放宽成「只看这三个」
/// 会让 `Super+F3` 突然开始切状态栈。
fn mods_of(modifiers: KeyModifiers) -> Option<Mods> {
    let known = KeyModifiers::ALT | KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    if modifiers.bits() & !known.bits() != 0 {
        return None;
    }
    let mut mods = Mods::NONE;
    if modifiers.contains(KeyModifiers::ALT) {
        mods = mods.union(Mods::ALT);
    }
    if modifiers.contains(KeyModifiers::CONTROL) {
        mods = mods.union(Mods::CTRL);
    }
    if modifiers.contains(KeyModifiers::SHIFT) {
        mods = mods.union(Mods::SHIFT);
    }
    Some(mods)
}

// 快捷键的「键位 + 人读措辞」表（面板「快捷键」栏与 `/help` 的单一来源）单独成文件：
// 那张表不带任何单引号，而本文件里的字符字面量会让 `lizard` 的 C 风格词法器把单引号
// 当成未闭合的字符字面量、跨行吞掉花括号，`fn-nloc` 门禁于是把函数跨度算成一整团。
#[path = "hotkey_docs.rs"]
mod docs;
pub(crate) use self::docs::{HotkeyGroup, group_line};
// `group_items` 只有单测直接用到（面板与 `/help` 都走 `group_line`）：放进无条件重导出
// 会让非测试构建报 unused。
#[cfg(test)]
pub(crate) use self::docs::group_items;

// 字符字面量**集中在这一段**，不要写回下面的判定函数体里。
//
// 理由：`lizard` 的 C 风格词法器会把 `KeyCode::Char('x')` 里的单引号算错，一旦这些字面量
// 散落在相邻函数体内，它就把好几个函数并成一个 —— `fn-nloc` 于是报
// `is_ctrl_c` 跨度 240 行（实测：把 `is_ctrl_c`..`is_ctrl_f` 六个函数合并）。
// 常量本身不是函数，引号只在这里出现，函数边界就不会被吃掉。
const KEY_C: KeyCode = KeyCode::Char('c');
const KEY_D: KeyCode = KeyCode::Char('d');
const KEY_E: KeyCode = KeyCode::Char('e');
const KEY_F: KeyCode = KeyCode::Char('f');
const KEY_O: KeyCode = KeyCode::Char('o');
const KEY_W: KeyCode = KeyCode::Char('w');

/// Ctrl+C：取消回合（再按一次强退）。
pub(super) fn is_ctrl_c(key: &KeyEvent) -> bool {
    key.code == KEY_C && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Ctrl+C / Ctrl+D（审批浮层里的"中断式拒绝"；回合取消需在浮层关闭后再按一次）。
pub(super) fn is_ctrl_abort(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KEY_C | KEY_D)
}

/// Ctrl+O：提交输入（与 Enter 同义，多行编辑里更好按）。
pub(super) fn is_ctrl_o(key: &KeyEvent) -> bool {
    key.code == KEY_O && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Ctrl+W：输入焦点下进入左栏工作区目录树。
pub(super) fn is_ctrl_w(key: &KeyEvent) -> bool {
    key.code == KEY_W && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Ctrl+E：思考内容展开 / 折叠。
pub(super) fn is_ctrl_e(key: &KeyEvent) -> bool {
    key.code == KEY_E && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Ctrl+F：`/editor` 视图里的**文件内**查找（聊天区的 `/find` 搜的是 transcript）。
///
/// 不挂进顶层热键表：它只在文件视图里有意义（见 `input_keys::on_editor_key`），而顶层表是
/// 「任何焦点都能按」的。两个同名能力强凑成一个键位，只会让其中一边在另一半场景下按了没反应。
pub(super) fn is_ctrl_f(key: &KeyEvent) -> bool {
    key.code == KEY_F && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// 任意 `Ctrl+<code>`（Home / End 等）。
pub(super) fn is_ctrl(key: &KeyEvent, code: KeyCode) -> bool {
    key.code == code && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Alt+Enter：输入框内换行（Enter 是提交）。
pub(super) fn is_alt_enter(key: &KeyEvent) -> bool {
    key.code == KeyCode::Enter && key.modifiers.contains(KeyModifiers::ALT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crabmate_client_api::keymap::BINDINGS;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn ctrl_y_is_copy() {
        assert_eq!(
            of(&key(KeyCode::Char('y'), KeyModifiers::CONTROL)),
            Some(TopHotkey::Copy)
        );
    }

    /// Ctrl+T 切视图；裸 `t` 必须留给输入框（要能打出这个字母），`Alt+T` 是别的终端语义。
    #[test]
    fn ctrl_t_toggles_the_view() {
        assert_eq!(
            of(&key(KeyCode::Char('t'), KeyModifiers::CONTROL)),
            Some(TopHotkey::ToggleView)
        );
        assert_eq!(of(&key(KeyCode::Char('t'), KeyModifiers::NONE)), None);
        assert_eq!(of(&key(KeyCode::Char('t'), KeyModifiers::ALT)), None);
    }

    #[test]
    fn plain_y_stays_with_the_sidebar() {
        // 裸 `y` 在会话栏是「确认删除」，不能被顶层热键表抢走。
        assert_eq!(of(&key(KeyCode::Char('y'), KeyModifiers::NONE)), None);
    }

    #[test]
    fn f3_toggles_the_stack_and_ctrl_f3_is_left_alone() {
        assert_eq!(
            of(&key(KeyCode::F(3), KeyModifiers::NONE)),
            Some(TopHotkey::StatusStack)
        );
        // 带修饰键的 F3 是别的终端语义，不抢。
        assert_eq!(of(&key(KeyCode::F(3), KeyModifiers::CONTROL)), None);
    }

    /// F4 只认裸键：带修饰键的 F4 属别的终端语义，而裸 `4` 就是输入框里的数字。
    #[test]
    fn f4_jumps_to_the_next_approval() {
        assert_eq!(
            of(&key(KeyCode::F(4), KeyModifiers::NONE)),
            Some(TopHotkey::NextApproval)
        );
        assert_eq!(of(&key(KeyCode::F(4), KeyModifiers::CONTROL)), None);
        assert_eq!(of(&key(KeyCode::Char('4'), KeyModifiers::NONE)), None);
    }

    #[test]
    fn f6_opens_the_settings_panel() {
        assert_eq!(
            of(&key(KeyCode::F(6), KeyModifiers::NONE)),
            Some(TopHotkey::Settings)
        );
    }

    #[test]
    fn f2_and_punctuation_stay_out_of_the_settings_hotkey() {
        // F2 归面板内的「保存」；`Ctrl+,` 在 VTE 系终端与裸逗号同码，索性不绑。
        assert_eq!(of(&key(KeyCode::F(2), KeyModifiers::NONE)), None);
        assert_eq!(of(&key(KeyCode::Char(','), KeyModifiers::CONTROL)), None);
        assert_eq!(of(&key(KeyCode::Char(','), KeyModifiers::NONE)), None);
    }

    #[test]
    fn alt_digits_goto_the_lane_with_that_number() {
        for n in 1..=8u32 {
            let digit = char::from_digit(n, 10).expect("1..=8 都是数字");
            assert_eq!(
                of(&key(KeyCode::Char(digit), KeyModifiers::ALT)),
                Some(TopHotkey::GotoLane(n as usize)),
                "Alt+{digit}"
            );
        }
    }

    /// 只认**裸** Alt+数字：裸数字归输入框（要能打数字），`Ctrl+数字` 是别处的约定，
    /// `Alt+Shift+数字` 又是一种组合，`0` / `9` 超出 `MAX_LANES = 8`。
    /// 放宽任一条，都会让别的键悄悄变成切 lane。
    #[test]
    fn only_bare_alt_digits_one_to_eight_goto_a_lane() {
        for modifiers in [
            KeyModifiers::NONE,
            KeyModifiers::CONTROL,
            KeyModifiers::ALT | KeyModifiers::SHIFT,
        ] {
            assert_eq!(
                of(&key(KeyCode::Char('3'), modifiers)),
                None,
                "{modifiers:?} 不该被当成直达"
            );
        }
        assert_eq!(of(&key(KeyCode::Char('0'), KeyModifiers::ALT)), None);
        assert_eq!(of(&key(KeyCode::Char('9'), KeyModifiers::ALT)), None);
    }

    /// `Ctrl+N` 与 `Alt+→` 返回**同一个**热键，所以下游只有一条「下一条」实现。
    #[test]
    fn ctrl_n_is_the_same_next_lane_as_alt_right() {
        assert_eq!(
            of(&key(KeyCode::Char('n'), KeyModifiers::CONTROL)),
            of(&key(KeyCode::Right, KeyModifiers::ALT)),
        );
        // 裸 `n` 仍然是输入框里的字母。
        assert_eq!(of(&key(KeyCode::Char('n'), KeyModifiers::NONE)), None);
    }

    #[test]
    fn alt_arrows_switch_lanes_but_bare_arrows_do_not() {
        assert_eq!(
            of(&key(KeyCode::Right, KeyModifiers::ALT)),
            Some(TopHotkey::NextLane)
        );
        assert_eq!(
            of(&key(KeyCode::Left, KeyModifiers::ALT)),
            Some(TopHotkey::PrevLane)
        );
        // 裸方向键归输入框光标 / 列表选择，顶层绝不抢。
        assert_eq!(of(&key(KeyCode::Right, KeyModifiers::NONE)), None);
        assert_eq!(of(&key(KeyCode::Left, KeyModifiers::NONE)), None);
        // Shift+Alt+方向也不认：精确匹配修饰键，避免和「按词选择」类终端行为打架。
        assert_eq!(
            of(&key(
                KeyCode::Right,
                KeyModifiers::ALT | KeyModifiers::SHIFT
            )),
            None
        );
    }

    /// 表是唯一来源（正向）：Global + TUI 的每条**该由顶层表认领**的键，都必须映射到
    /// 一个 [`TopHotkey`]。新增一条 Global 键却忘了补 `from_intent`，这里就红 ——
    /// 而不是变成「按了没反应」。
    #[test]
    fn every_tui_global_binding_maps_to_a_top_hotkey() {
        for binding in BINDINGS
            .iter()
            .filter(|b| b.scope == Scope::Global && b.surfaces.contains(Surface::Tui))
        {
            // 只有 `Esc` 故意不归 `of()`（逐层关闭、各处按层分发）。删会话不在这个白名单
            // 里 —— 它挂在 `Scope::SessionList`，本就进不了上面的 filter。
            if matches!(binding.intent, Intent::DismissTopLayer) {
                continue;
            }
            assert!(
                TopHotkey::from_intent(binding.intent).is_some(),
                "{:?} 在表里是 Global+TUI，但 from_intent 没给它 TopHotkey",
                binding.intent
            );
        }
    }

    /// 表是唯一来源（逐条）：Global + TUI 的**每一条 chord**（含别名）都要能按出自己的热键。
    ///
    /// 比「样板键」强的地方：`NextLane` 的 `Ctrl+N` 别名、只有一个键的 `F6` 都在遍历范围内。
    /// 适配器漏一个 `Key` 变体、或表里写了个 `of()` 认不出的键，都会在这里红。
    #[test]
    fn every_global_tui_chord_is_reachable() {
        for binding in BINDINGS
            .iter()
            .filter(|b| b.scope == Scope::Global && b.surfaces.contains(Surface::Tui))
        {
            if matches!(binding.intent, Intent::DismissTopLayer) {
                continue;
            }
            // 双向：chord 能查回这一条，且 `of()` 落到同一意图。
            let hit = lookup(binding.chord, Scope::Global, Surface::Tui).expect("同一张表");
            assert_eq!(hit.intent, binding.intent);
            assert_eq!(
                of(&event_of(binding.chord)),
                TopHotkey::from_intent(binding.intent),
                "{:?} 的 {:?}",
                binding.intent,
                binding.chord
            );
        }
    }

    /// `F6` 单独钉一次：`of()` 走 `is_settings_open_key` 特例，上面那条遍历即使通过，
    /// 也证明不了「表里还有 F6」—— 有人把这条绑定删掉，Desktop 就没有设置面板快捷键了。
    #[test]
    fn the_table_still_binds_f6_to_the_settings_panel() {
        let hit = lookup(Chord::bare(Key::F(6)), Scope::Global, Surface::Tui)
            .expect("表里必须有 F6 → 设置面板");
        assert_eq!(hit.intent, Intent::SettingsPanel);
    }

    /// 共享键位 → crossterm 按键（[`chord_of`] 的逆向，测试用）。
    ///
    /// 有它才能「按表逐条验证」；只喂样板键的话，别名与单条条目都可能坏了而测试仍绿。
    fn event_of(chord: Chord) -> KeyEvent {
        let code = match chord.key {
            Key::Char(c) => KeyCode::Char(c),
            Key::F(n) => KeyCode::F(n),
            Key::Left => KeyCode::Left,
            Key::Right => KeyCode::Right,
            Key::Up => KeyCode::Up,
            Key::Down => KeyCode::Down,
            Key::Home => KeyCode::Home,
            Key::End => KeyCode::End,
            Key::PageUp => KeyCode::PageUp,
            Key::PageDown => KeyCode::PageDown,
            Key::Enter => KeyCode::Enter,
            Key::Esc => KeyCode::Esc,
            Key::Delete => KeyCode::Delete,
            Key::Backspace => KeyCode::Backspace,
            Key::Tab => KeyCode::Tab,
            Key::BackTab => KeyCode::BackTab,
            // 表里没有 `Space` 绑定；用 `unreachable!` 而不是字面量，是为了不把单引号写进
            // 函数体（理由见上面 `KEY_*` 那段的注释）。
            Key::Space => unreachable!("表里没有 Space 绑定"),
        };
        let mut modifiers = KeyModifiers::NONE;
        if chord.mods.contains(Mods::ALT) {
            modifiers |= KeyModifiers::ALT;
        }
        if chord.mods.contains(Mods::CTRL) {
            modifiers |= KeyModifiers::CONTROL;
        }
        if chord.mods.contains(Mods::SHIFT) {
            modifiers |= KeyModifiers::SHIFT;
        }
        key(code, modifiers)
    }

    /// 表是唯一来源（反向）：每个 [`TopHotkey`] 都真能按出来。
    ///
    /// 用「样板键」而不是遍历表：`NextLane` 有两个键（`Alt+→` / `Ctrl+N`），任一能按出来
    /// 就说明映射通着；另一个键通不通由上面那条用例守（它按表逐条验证）。
    #[test]
    fn every_top_hotkey_is_reachable_through_the_table() {
        for hotkey in TopHotkey::ALL {
            assert_eq!(
                of(&sample_key(hotkey)),
                Some(hotkey),
                "{hotkey:?} 沿表查不到"
            );
        }
    }

    /// `from_intent` 与 `to_intent` 必须互为逆：只钉一个方向的话，另一方向改错了没人发现
    /// （说明表走的是 `to_intent`，判定走的是 `from_intent`）。
    #[test]
    fn intent_mapping_round_trips() {
        for hotkey in TopHotkey::ALL {
            assert_eq!(
                TopHotkey::from_intent(hotkey.to_intent()),
                Some(hotkey),
                "{hotkey:?} 往返不一致"
            );
        }
    }

    /// 每个 [`TopHotkey`] 在表里的「样板键」。
    fn sample_key(hotkey: TopHotkey) -> KeyEvent {
        let (code, modifiers) = match hotkey {
            TopHotkey::Settings => (KeyCode::F(6), KeyModifiers::NONE),
            TopHotkey::StatusStack => (KeyCode::F(3), KeyModifiers::NONE),
            TopHotkey::NextApproval => (KeyCode::F(4), KeyModifiers::NONE),
            TopHotkey::PrevLane => (KeyCode::Left, KeyModifiers::ALT),
            TopHotkey::NextLane => (KeyCode::Right, KeyModifiers::ALT),
            TopHotkey::GotoLane(n) => {
                let digit = u32::try_from(n)
                    .ok()
                    .and_then(|n| char::from_digit(n, 10))
                    .unwrap_or('1');
                (KeyCode::Char(digit), KeyModifiers::ALT)
            }
            TopHotkey::ToggleView => (KeyCode::Char('t'), KeyModifiers::CONTROL),
            TopHotkey::Copy => (KeyCode::Char('y'), KeyModifiers::CONTROL),
            TopHotkey::ReopenClarify => (KeyCode::F(7), KeyModifiers::NONE),
        };
        key(code, modifiers)
    }

    /// 表表达不了的修饰键不认（旧实现是 `KeyModifiers` 全等，同样不认）：
    /// `Super+F3` 不能因为适配器只挑三个修饰键就变成「切状态栈」。
    #[test]
    fn modifiers_outside_the_table_are_not_recognised() {
        assert_eq!(
            of(&key(KeyCode::F(3), KeyModifiers::SUPER)),
            None,
            "Super+F3 不是状态栈"
        );
        assert_eq!(
            of(&key(
                KeyCode::F(3),
                KeyModifiers::NONE | KeyModifiers::SUPER
            )),
            None
        );
    }
}
