//! 跨端快捷键的**键位契约**（纯逻辑，无 IO）。
//!
//! 为什么需要它（#649）：TUI 的键位判定（`tui_mode/hotkeys.rs`）与 Desktop 的六处
//! `window keydown` 监听各写一遍，**说明文案**更是三份（TUI `hotkey_docs.rs`、Desktop
//! `i18n/settings.rs` 的一句手写文案、README / 设计文档），于是同一个动作在两端是不同键、
//! 而 Desktop 设置页的「快捷键」段落只写了 `Esc` / `End` / `Tab` 三条 —— 已与真实绑定脱钩。
//!
//! 本模块只共享**「意图 + 键位 + 在哪儿按 + 哪些端有」**这四件事：
//!
//! - **不共享事件类型**。这里既没有 `crossterm::event::KeyEvent` 也没有
//!   `web_sys::KeyboardEvent`：前者会把 crossterm 拖进 WASM 依赖图，后者被
//!   `scripts/check-boundaries.sh` 明令禁止（本 crate 必须保持无 `web-sys`）。两端各写
//!   一个很薄的映射把原生事件归一成 [`Chord`]（TUI 在 `hotkeys.rs`，Desktop 在 dispatcher）。
//! - **不共享措辞**。人读文案一端一个语言环境（TUI 中文常量、Desktop `i18n`），且终端独占
//!   条目（滚轮、退格关预览）根本没有 Web 对应物。表只回答「哪些 (键位, 分组, 端) 存在」，
//!   措辞由各自端的 `Intent → String` 映射补齐 —— 漏写一条就是说明里少一行，而不是键位漂移。
//! - **不共享分发顺序**。TUI 的焦点是 `Focus` 枚举、Desktop 是 DOM 焦点 + 输入框判定，
//!   两者都靠本表做「这个键属于哪个 [`Scope`]」的判定，但「先问谁」各留端。
//!
//! 表的不变量（各有单测钉住）：同一 `(键位, 分组)` 在**同一个端**上只能有一条（同意图
//! 重复也算错 —— 否则查表结果取决于数组顺序）；每条绑定至少有一个端（否则它是死条目）；
//! 每个 [`IntentKind`] 至少出现在表里一次（否则「加了意图忘了给键位」会静默变成「按了没
//! 反应」）；`Alt+1..8` 的序号必须与键位字符一致；表里不得出现 [`Mods::META`]，字母必须小写。
//!
//! `Esc` 只登记一条 `Global`（[`Intent::DismissTopLayer`]）：两端都是用 `Esc` **逐层**关闭，
//! 但「层的顺序」各端自定（Desktop 是审批 → 确认 → 新文件 → 其余，TUI 是浮层 → 焦点），
//! 表不表达顺序。给每个分组各补一条 `Esc` 只会让说明页看着更全，却让人以为分层也一样。
//!
//! 同键不同义 / 同义不同键是**允许**的，并且正是这张表要显式记录的东西：`Ctrl+W` 在
//! [`Scope::Chat`] 是「进工作区树」（TUI）、在 [`Scope::Editor`] 是「关闭当前标签」
//! （Desktop IDE）；输入框换行在 TUI 是 `Alt+Enter`、在 Desktop 是 `Shift+Enter`
//! （终端收不到 `Shift+Enter`）。两处差异都落在同一条意图的两行上，看表即知分叉在哪。

use std::fmt;

/// 快捷键**在哪儿生效**。
///
/// 分组语义是「在哪儿按」而不是「谁实现」：`F4`（跳到在等审批的连接）的实现跨到外壳层，
/// 但它属全局。TUI 的 `HotkeyGroup` 是**说明页的三个分组加一个编辑器组**，本枚举比它多一个
/// [`Scope::SessionList`] —— 前者决定说明怎么分行，后者决定分发怎么判焦点，两者不必等数
/// （理由见该变体）。Desktop 的 dispatcher 另有一套优先级（modal → panel → editor → global
/// → chat），优先级各留端，但组名同源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// 任何焦点都能按（输入框 / 会话栏 / 工作区树下）。
    Global,
    /// 对话区：输入框 + transcript。
    Chat,
    /// 会话列表 / 左栏焦点（TUI 会话栏；Desktop 焦点不在文本输入框时）。
    ///
    /// 与其它组不同，它不是「对话区的一部分」而是**焦点相位**：`Delete` 删会话在 TUI 要求
    /// 焦点在左栏（`Focus::Sidebar`，`sidebar_keys.rs`），在 Desktop 要求焦点不在文本输入
    /// （`session_delete_hotkey.rs`）。把它塞进 [`Scope::Chat`] 会让 PR-2 接到「输入框焦点」
    /// 的分发上，于是输入框里按 `Delete` 变成删会话。
    ///
    /// TUI 的 `HotkeyGroup` 只有四组，没有这一组 —— 前者是**说明页怎么分行**，后者是
    /// **分发怎么判焦点**，两者不必等数：说明页可以把它并进「对话」显示，分发不能。
    SessionList,
    /// 设置面板内（与 Desktop 设置页同一批字段）。
    Panel,
    /// 编辑器 / 文件视图内。
    Editor,
}

impl Scope {
    /// 全部组，**顺序即说明里的显示顺序**（两端同序，便于逐行对照）。
    pub const ALL: [Scope; 5] = [
        Scope::Global,
        Scope::Chat,
        Scope::SessionList,
        Scope::Panel,
        Scope::Editor,
    ];

    /// 分组裸名（中文，作为两端 i18n 的 key；终端直接显示）。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Scope::Global => "全局",
            Scope::Chat => "对话",
            Scope::SessionList => "列表",
            Scope::Panel => "面板",
            Scope::Editor => "编辑器",
        }
    }
}

/// 绑定的**适用端**。三端共用一份 WASM，所以 Desktop 与 Android / Web 浏览器同属
/// [`Surface::Desktop`]；浏览器会吞掉少数组合键（`Ctrl+W/N/T/O`），那是运行时折损，
/// 不影响「这个键位属于桌面壳」这一事实。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Surface {
    /// `frontend`（Desktop 壳 / Android / Web 浏览器）。
    Desktop,
    /// `crates/crabmate-tui`（远程终端）。
    Tui,
}

/// 端的集合（[`Surface`] 的组合）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Surfaces(u8);

impl Surfaces {
    const DESKTOP_BIT: u8 = 1 << 0;
    const TUI_BIT: u8 = 1 << 1;

    /// 没有任何端（构造错误，表里不该出现；由单测钉住）。
    pub const NONE: Self = Self(0);
    /// 仅桌面壳（含 Android / 浏览器）。
    pub const DESKTOP: Self = Self(Self::DESKTOP_BIT);
    /// 仅终端。
    pub const TUI: Self = Self(Self::TUI_BIT);
    /// 两端都有（同一键位、同一意图）。
    pub const BOTH: Self = Self(Self::DESKTOP_BIT | Self::TUI_BIT);

    /// 该端是否在集合内。
    #[must_use]
    pub const fn contains(self, surface: Surface) -> bool {
        let bit = match surface {
            Surface::Desktop => Self::DESKTOP_BIT,
            Surface::Tui => Self::TUI_BIT,
        };
        self.0 & bit != 0
    }

    /// 空集合（表里意味着「这条绑定永远不会命中」）。
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl fmt::Display for Surfaces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = self.contains(Surface::Desktop);
        let t = self.contains(Surface::Tui);
        let text = match (d, t) {
            (true, true) => "desktop+tui",
            (true, false) => "desktop",
            (false, true) => "tui",
            (false, false) => "none",
        };
        f.write_str(text)
    }
}

/// 归一化之后的**键**（与任一端的事件类型无关）。
///
/// 命名对齐两端最常见的写法：DOM 的 `KeyboardEvent.key` 给 `"ArrowLeft"` / `"F4"` /
/// `"1"`，crossterm 给 `KeyCode::Left` / `F(4)` / `Char('1')`，两边都能在 O(1) 里映射到
/// 同一变体。字母、数字一律走 [`Key::Char`]（小写归一由各端映射负责，见 `lookup` 的说明）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// 字符键（字母 / 数字 / 标点）。字母**必须小写**归档。
    Char(char),
    /// 功能键 `F1`..`F12`。
    F(u8),
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Esc,
    Delete,
    Backspace,
    Tab,
    /// `Shift+Tab`（crossterm 的 `BackTab`、DOM 的 `Tab` + `shiftKey`）。
    BackTab,
    /// 空格。
    ///
    /// 表里目前没有登记它：Desktop 的 `status/context.rs` 用 `Enter` / 空格激活 chip，
    /// 而 TUI 的芯片是纯展示 —— 两侧语义不一致，进表之前先确认要统一成哪个动作。
    Space,
}

/// 修饰键集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Mods(u8);

impl Mods {
    pub const NONE: Self = Self(0);
    pub const ALT: Self = Self(1 << 0);
    pub const CTRL: Self = Self(1 << 1);
    pub const SHIFT: Self = Self(1 << 2);
    /// macOS 的 `Cmd`（DOM `metaKey`）。
    ///
    /// **只给端的归一阶段用，[`BINDINGS`] 里不得出现它**（有单测守着）。策略是：Desktop
    /// 适配器把 `Cmd` 当 `Ctrl`（与 `ide_hotkeys.rs` 现状 `meta_key() || ctrl_key()` 一致），
    /// 于是表里只有 [`Mods::CTRL`] —— 否则同一个动作在 mac 上要写两行，而两行迟早只改一行。
    ///
    /// 代价要在 PR-3 的适配器里处理：macOS 上折成 `Ctrl` 之后，`Alt+1..8` 之外的
    /// `Ctrl+N`（`NextLane`）会与系统的 `Cmd+N`「新窗口」撞车，lane 键必须在归一阶段单独放行
    /// （`Cmd+数字` / `Cmd+N` 不折、不 `preventDefault`），不能与系统快捷键抢。
    pub const META: Self = Self(1 << 3);

    /// 组合两个修饰键集合。
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// 是否**包含**给定的全部修饰键（不是全等）。
    ///
    /// 表内比较一律用全等（[`Chord`] 的 `Eq`），本方法给两处用：单测拿它守住
    /// [`BINDINGS`] 里不出现 [`Mods::META`]（含「`CTRL|META`」这种组合，全等查不出来），
    /// 以及端在归一阶段判断「按下的是不是只有 Ctrl」。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// 一次按键 = 键 + 修饰键集合（**精确**匹配，不做「至少含 Ctrl」这类放宽）。
///
/// 精确匹配是两端现成的口径：`Alt+Shift+→` 不算切 lane（会和窗口管理器 / 「按词选择」
/// 撞车），`Ctrl+数字` 也不是直达连接。放宽任一条，都会让别的组合键悄悄变成某个动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: Key,
    pub mods: Mods,
}

impl Chord {
    /// 构造一个按键组合。
    #[must_use]
    pub const fn new(key: Key, mods: Mods) -> Self {
        Self { key, mods }
    }

    /// 无修饰键的单键。
    #[must_use]
    pub const fn bare(key: Key) -> Self {
        Self::new(key, Mods::NONE)
    }
}

/// 快捷键对应的**动作**（跨端权威语义）。
///
/// 变体命名取「用户做的事」，不取实现（`NextLane` 而不是 `SwitchLanePlusOne`）；
/// 带数据的只有 [`Intent::GotoLane`]，因为「直达第 n 条」的 n 是键位的一部分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Intent {
    /// 打开 / 关闭设置面板（Desktop 是设置页路由）。
    SettingsPanel,
    /// 右栏底部状态栈展开 / 折叠（窄屏没有状态栈，切换无效果也不报错）。
    StatusStack,
    /// 切到下一条**在等审批**的连接（后台连接的审批浮层画不到屏幕上，这是唯一线索）。
    NextPendingApproval,
    /// 切到下一条连接 / lane（循环）。`Ctrl+N` 与 `Alt+→` 是**同一个**意图。
    NextLane,
    /// 切到上一条连接 / lane（循环）。
    PrevLane,
    /// 直达第 n 条连接（1-based，序号与左栏列表自上而下一致；越界不切）。
    GotoLane(u8),
    /// 主区视图切换（聊天 ⇄ 文件 / 编辑器）。
    ToggleView,
    /// 复制：聊天视图里是最近一条助手回复，文件视图里是当前文件路径。
    ///
    /// 登记在 [`Scope::Global`]：TUI 只有一个 `TopHotkey::Copy`（`hotkeys::of` 的顶层表），
    /// handler 内部按 `editor.open` 分流成两种含义（`hotkey_docs.rs` 的
    /// `ctrl_y_documents_both_views` 钉的就是这两行措辞）。所以「两种含义」是**视图分流**，
    /// 不是两个 scope —— 拆成两条会让分发代码以为要按焦点查两次。
    CopyReplyOrPath,
    /// 重新打开收起过的澄清问卷（没答完等于没回答）。
    ReopenClarify,
    /// 取消正在跑的回合（再按一次强退）。
    CancelTurn,
    /// 思考内容展开 / 折叠。
    ToggleThinking,
    /// 提交输入（与 `Enter` 同义，多行编辑里更好按）。
    SubmitInput,
    /// 输入框内换行（`Enter` 是提交）。
    NewlineInComposer,
    /// 焦点进入工作区目录树。
    FocusWorkspaceTree,
    /// 文件内查找（**不是** transcript 的 `/find`）。
    FindInFile,
    /// 保存当前文件。
    SaveActiveFile,
    /// 保存全部文件。
    SaveAllFiles,
    /// 关闭当前标签。
    CloseActiveTab,
    /// 跳到指定行。
    GotoLine,
    /// 保存设置面板的暂存改动。
    SaveSettings,
    /// 设置面板分区：下一个。
    NextSection,
    /// 设置面板分区：上一个。
    PrevSection,
    /// 设置面板：编辑当前字段。
    EditField,
    /// 列表内上下移动一行。
    MoveRow,
    /// 预览向前翻页。
    PageForward,
    /// 预览向后翻页。
    PageBack,
    /// 关闭文件预览。
    ClosePreview,
    /// 删除当前选中的会话（先确认）。
    DeleteSession,
    /// 免确认删除当前选中的会话。
    DeleteSessionImmediately,
    /// 滚动到对话顶部。
    ScrollTranscriptStart,
    /// 滚动到对话底部。
    ScrollTranscriptEnd,
    /// 关闭最上层浮层（菜单 / 查找栏 / 设置 / 对话框），按层退。
    DismissTopLayer,
}

/// [`Intent`] 的**无载荷投影**：用来做「每个意图都有键位」的穷尽检查。
///
/// 单列一个枚举是为了 [`IntentKind::ALL`] 能是一个定长数组 —— `Intent` 带 `GotoLane(u8)`
/// 载荷，没法列出「全部变体」。`Intent::kind` 是穷尽 match：加一个新意图不补投影，
/// 编译就过不去，于是「加了意图忘了给键位」从静默失效变成构建失败。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntentKind {
    SettingsPanel,
    StatusStack,
    NextPendingApproval,
    NextLane,
    PrevLane,
    GotoLane,
    ToggleView,
    CopyReplyOrPath,
    ReopenClarify,
    CancelTurn,
    ToggleThinking,
    SubmitInput,
    NewlineInComposer,
    FocusWorkspaceTree,
    FindInFile,
    SaveActiveFile,
    SaveAllFiles,
    CloseActiveTab,
    GotoLine,
    SaveSettings,
    NextSection,
    PrevSection,
    EditField,
    MoveRow,
    PageForward,
    PageBack,
    ClosePreview,
    DeleteSession,
    DeleteSessionImmediately,
    ScrollTranscriptStart,
    ScrollTranscriptEnd,
    DismissTopLayer,
}

impl IntentKind {
    /// 全部意图投影，顺序与 [`Intent`] 声明一致。
    pub const ALL: [IntentKind; 32] = [
        IntentKind::SettingsPanel,
        IntentKind::StatusStack,
        IntentKind::NextPendingApproval,
        IntentKind::NextLane,
        IntentKind::PrevLane,
        IntentKind::GotoLane,
        IntentKind::ToggleView,
        IntentKind::CopyReplyOrPath,
        IntentKind::ReopenClarify,
        IntentKind::CancelTurn,
        IntentKind::ToggleThinking,
        IntentKind::SubmitInput,
        IntentKind::NewlineInComposer,
        IntentKind::FocusWorkspaceTree,
        IntentKind::FindInFile,
        IntentKind::SaveActiveFile,
        IntentKind::SaveAllFiles,
        IntentKind::CloseActiveTab,
        IntentKind::GotoLine,
        IntentKind::SaveSettings,
        IntentKind::NextSection,
        IntentKind::PrevSection,
        IntentKind::EditField,
        IntentKind::MoveRow,
        IntentKind::PageForward,
        IntentKind::PageBack,
        IntentKind::ClosePreview,
        IntentKind::DeleteSession,
        IntentKind::DeleteSessionImmediately,
        IntentKind::ScrollTranscriptStart,
        IntentKind::ScrollTranscriptEnd,
        IntentKind::DismissTopLayer,
    ];
}

impl Intent {
    /// 无载荷投影（**穷尽 match**：新增变体不补这里编译失败）。
    #[must_use]
    pub const fn kind(self) -> IntentKind {
        match self {
            Intent::SettingsPanel => IntentKind::SettingsPanel,
            Intent::StatusStack => IntentKind::StatusStack,
            Intent::NextPendingApproval => IntentKind::NextPendingApproval,
            Intent::NextLane => IntentKind::NextLane,
            Intent::PrevLane => IntentKind::PrevLane,
            Intent::GotoLane(_) => IntentKind::GotoLane,
            Intent::ToggleView => IntentKind::ToggleView,
            Intent::CopyReplyOrPath => IntentKind::CopyReplyOrPath,
            Intent::ReopenClarify => IntentKind::ReopenClarify,
            Intent::CancelTurn => IntentKind::CancelTurn,
            Intent::ToggleThinking => IntentKind::ToggleThinking,
            Intent::SubmitInput => IntentKind::SubmitInput,
            Intent::NewlineInComposer => IntentKind::NewlineInComposer,
            Intent::FocusWorkspaceTree => IntentKind::FocusWorkspaceTree,
            Intent::FindInFile => IntentKind::FindInFile,
            Intent::SaveActiveFile => IntentKind::SaveActiveFile,
            Intent::SaveAllFiles => IntentKind::SaveAllFiles,
            Intent::CloseActiveTab => IntentKind::CloseActiveTab,
            Intent::GotoLine => IntentKind::GotoLine,
            Intent::SaveSettings => IntentKind::SaveSettings,
            Intent::NextSection => IntentKind::NextSection,
            Intent::PrevSection => IntentKind::PrevSection,
            Intent::EditField => IntentKind::EditField,
            Intent::MoveRow => IntentKind::MoveRow,
            Intent::PageForward => IntentKind::PageForward,
            Intent::PageBack => IntentKind::PageBack,
            Intent::ClosePreview => IntentKind::ClosePreview,
            Intent::DeleteSession => IntentKind::DeleteSession,
            Intent::DeleteSessionImmediately => IntentKind::DeleteSessionImmediately,
            Intent::ScrollTranscriptStart => IntentKind::ScrollTranscriptStart,
            Intent::ScrollTranscriptEnd => IntentKind::ScrollTranscriptEnd,
            Intent::DismissTopLayer => IntentKind::DismissTopLayer,
        }
    }
}

/// 一条键位绑定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub chord: Chord,
    pub intent: Intent,
    pub scope: Scope,
    pub surfaces: Surfaces,
}

/// 表内构造器（让 [`BINDINGS`] 一条一行，读起来像一张表）。
const fn b(chord: Chord, intent: Intent, scope: Scope, surfaces: Surfaces) -> Binding {
    Binding {
        chord,
        intent,
        scope,
        surfaces,
    }
}

/// `Alt+1..8` 的上限，与两端 `MAX_LANES` 同值（更靠后的数字键不必认）。
pub const MAX_LANE_SHORTCUT: u8 = 8;

/// 全部键位绑定（**唯一来源**）。
///
/// 阅读方式：同一 [`Intent`] 出现多行 = 该动作有多个键位（可能是别名如 `Alt+→` /
/// `Ctrl+N`，也可能是端特例如两种换行键）；同一 [`Chord`] 出现多行 = 不同 [`Scope`]
/// 下同键不同义（`Ctrl+W`）。两种都不算冲突，由单测按 `(键位, 分组, 端)` 判唯一。
pub const BINDINGS: &[Binding] = &[
    // ---- Global：任何焦点都能按 ----
    //
    // 键位选择的理由（原记在 TUI 的 `hotkeys.rs`，随「表是唯一来源」搬到这里，
    // 否则接入之后那份理由就没人读了）：
    // - **F 系分工**：F2 = 面板内保存、F3 = 状态栈、F4 = 跳到在等审批的连接、F6 = 设置、
    //   F7 = 重开澄清问卷。F5 的通用语义是「刷新」，不占它 —— 占了用户会以为「按了没反应」。
    // - **`Ctrl+T` 切视图**不挂 F 系（理由同上），也不碰 `Ctrl+B` / `Ctrl+A`：那是
    //   tmux / screen 的前缀键，在复用器里根本到不了这里。
    // - **`Ctrl+N` 与 `Alt+→` 是同一条实现**（同一个 `switch_lane(1)`）：两个键给同一结果，
    //   才不必记两套语义。
    // - **`Alt+方向` / `Alt+数字` 精确匹配 ALT**：裸方向键归输入框与列表，`Alt+Shift+数字`
    //   是另一回事。上限 8 与两端的 `MAX_LANES` 同值，更靠后的数字键不必认。
    b(
        Chord::bare(Key::F(6)),
        Intent::SettingsPanel,
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::bare(Key::F(3)),
        Intent::StatusStack,
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::bare(Key::F(4)),
        Intent::NextPendingApproval,
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Left, Mods::ALT),
        Intent::PrevLane,
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Right, Mods::ALT),
        Intent::NextLane,
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('n'), Mods::CTRL),
        Intent::NextLane,
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('1'), Mods::ALT),
        Intent::GotoLane(1),
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('2'), Mods::ALT),
        Intent::GotoLane(2),
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('3'), Mods::ALT),
        Intent::GotoLane(3),
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('4'), Mods::ALT),
        Intent::GotoLane(4),
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('5'), Mods::ALT),
        Intent::GotoLane(5),
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('6'), Mods::ALT),
        Intent::GotoLane(6),
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('7'), Mods::ALT),
        Intent::GotoLane(7),
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('8'), Mods::ALT),
        Intent::GotoLane(8),
        Scope::Global,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('t'), Mods::CTRL),
        Intent::ToggleView,
        Scope::Global,
        Surfaces::BOTH,
    ),
    // `Ctrl+Y`：TUI 侧是**与焦点无关**的顶层热键（`hotkeys::of` 命中后，handler 再按
    // `editor.open` 分流「复制回复 / 复制路径」），所以登记在 Global 而不是 Chat/Editor
    // 两个 scope —— 各挂一条会让人以为要在两处分别分发，而 TUI 只有一处判定。
    b(
        Chord::new(Key::Char('y'), Mods::CTRL),
        Intent::CopyReplyOrPath,
        Scope::Global,
        Surfaces::BOTH,
    ),
    // F7：重开澄清问卷。同样是焦点无关的顶层键（问卷被 Esc 收起后仍要能叫回来）。
    b(
        Chord::bare(Key::F(7)),
        Intent::ReopenClarify,
        Scope::Global,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::Esc),
        Intent::DismissTopLayer,
        Scope::Global,
        Surfaces::BOTH,
    ),
    // ---- Chat：输入框 + transcript ----
    b(
        Chord::new(Key::Char('c'), Mods::CTRL),
        Intent::CancelTurn,
        Scope::Chat,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Char('e'), Mods::CTRL),
        Intent::ToggleThinking,
        Scope::Chat,
        Surfaces::BOTH,
    ),
    b(
        Chord::bare(Key::Enter),
        Intent::SubmitInput,
        Scope::Chat,
        Surfaces::BOTH,
    ),
    // `Ctrl+O`：TUI 的「提交入力」（多行编辑里更好按）。浏览器把 `Ctrl+O` 留给「打开文件」，
    // 桌面壳虽然能 preventDefault，但没有必要为此新增一个习惯 —— 所以只在 TUI 上绑。
    b(
        Chord::new(Key::Char('o'), Mods::CTRL),
        Intent::SubmitInput,
        Scope::Chat,
        Surfaces::TUI,
    ),
    // 换行：终端收不到 `Shift+Enter`（`Enter` 带 SHIFT 与不带同码），浏览器 `Alt+Enter`
    // 又常被输入法 / 窗口管理器吃掉。同一意图两行，两端都说清楚「这里的换行是哪个键」。
    b(
        Chord::new(Key::Enter, Mods::ALT),
        Intent::NewlineInComposer,
        Scope::Chat,
        Surfaces::TUI,
    ),
    b(
        Chord::new(Key::Enter, Mods::SHIFT),
        Intent::NewlineInComposer,
        Scope::Chat,
        Surfaces::DESKTOP,
    ),
    b(
        Chord::new(Key::Char('w'), Mods::CTRL),
        Intent::FocusWorkspaceTree,
        Scope::Chat,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::Home),
        Intent::ScrollTranscriptStart,
        Scope::Chat,
        Surfaces::DESKTOP,
    ),
    b(
        Chord::bare(Key::End),
        Intent::ScrollTranscriptEnd,
        Scope::Chat,
        Surfaces::DESKTOP,
    ),
    // 删会话是**焦点相位**而不是「对话区」：TUI 要求焦点在左栏（`sidebar_keys.rs` 的
    // `Focus::Sidebar`），Desktop 要求焦点不在文本输入框（`session_delete_hotkey.rs` 先问
    // `keyboard_event_target_is_text_entry`）。标成 `Chat` 会让 PR-2 接到输入框的分发上，
    // 于是输入框里按 `Delete` 变成删会话。
    b(
        Chord::bare(Key::Delete),
        Intent::DeleteSession,
        Scope::SessionList,
        Surfaces::BOTH,
    ),
    b(
        Chord::new(Key::Delete, Mods::SHIFT),
        Intent::DeleteSessionImmediately,
        Scope::SessionList,
        Surfaces::BOTH,
    ),
    // ---- Panel：设置面板内 ----
    b(
        Chord::bare(Key::F(2)),
        Intent::SaveSettings,
        Scope::Panel,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::Tab),
        Intent::NextSection,
        Scope::Panel,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::BackTab),
        Intent::PrevSection,
        Scope::Panel,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::Enter),
        Intent::EditField,
        Scope::Panel,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::Up),
        Intent::MoveRow,
        Scope::Panel,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::Down),
        Intent::MoveRow,
        Scope::Panel,
        Surfaces::TUI,
    ),
    // ---- Editor：编辑器 / 文件视图内 ----
    b(
        Chord::new(Key::Char('f'), Mods::CTRL),
        Intent::FindInFile,
        Scope::Editor,
        Surfaces::BOTH,
    ),
    // 同键不同义：`Ctrl+W` 在 Chat 是「进工作区树」（TUI），在 Editor 是「关闭标签」（Desktop）。
    b(
        Chord::new(Key::Char('w'), Mods::CTRL),
        Intent::CloseActiveTab,
        Scope::Editor,
        Surfaces::DESKTOP,
    ),
    b(
        Chord::new(Key::Char('s'), Mods::CTRL),
        Intent::SaveActiveFile,
        Scope::Editor,
        Surfaces::DESKTOP,
    ),
    b(
        Chord::new(Key::Char('s'), Mods::CTRL.union(Mods::SHIFT)),
        Intent::SaveAllFiles,
        Scope::Editor,
        Surfaces::DESKTOP,
    ),
    b(
        Chord::new(Key::Char('g'), Mods::CTRL),
        Intent::GotoLine,
        Scope::Editor,
        Surfaces::DESKTOP,
    ),
    b(
        Chord::bare(Key::PageDown),
        Intent::PageForward,
        Scope::Editor,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::PageUp),
        Intent::PageBack,
        Scope::Editor,
        Surfaces::TUI,
    ),
    b(
        Chord::bare(Key::Backspace),
        Intent::ClosePreview,
        Scope::Editor,
        Surfaces::TUI,
    ),
];

/// 查表：按键 + 分组 + 端 → 绑定。
///
/// 修饰键**精确匹配**（[`Chord`] 的 `Eq` 是全等比较），所以 `Alt+Shift+→` 查不到
/// [`Intent::NextLane`]。字母大小写由各端映射归一（DOM 的 `ev.key()` 在按下 Shift 时给
/// 大写，表里一律小写），本函数不做 `eq_ignore_ascii_case` —— 那会让 `Ctrl+Shift+N`
/// 悄悄命中 `Ctrl+N`。
#[must_use]
pub fn lookup(chord: Chord, scope: Scope, surface: Surface) -> Option<&'static Binding> {
    BINDINGS
        .iter()
        .find(|b| b.chord == chord && b.scope == scope && b.surfaces.contains(surface))
}

/// 某一分组在某端的全部绑定（说明页 / 设置页「快捷键」栏按它生成，[`Scope::ALL`] 决定顺序）。
///
/// 返回迭代器而不是 `Vec`：调用方要么直接遍历拼行，要么自己 `collect`，本层不做分配。
pub fn bindings_for(scope: Scope, surface: Surface) -> impl Iterator<Item = &'static Binding> {
    BINDINGS
        .iter()
        .filter(move |b| b.scope == scope && b.surfaces.contains(surface))
}

#[cfg(test)]
#[path = "keymap_tests.rs"]
mod tests;
