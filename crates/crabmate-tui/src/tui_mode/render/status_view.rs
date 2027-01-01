//! 状态栏 / 状态栈的**显示快照**：`LaneApp::status_info` 组装好、渲染层只读的一份值。
//!
//! 从 `render.rs` 拆出来：它是纯数据 + 口径文档，与「怎么画」无关；而 `render.rs` 正贴着
//! 920 行的文件门禁 —— `ws` 段（#425）加一个字段就撞线，抬门禁是最差的选项。
//! `render.rs` 用 `pub use` 转出，`render::StatusInfo` 这条既有路径不变。

/// 状态行展示信息（mod 层组装好的显示值，含 override 标记）。
///
/// 派生 `Default` 是给测试 fixture 用的：它们的任务是"其余字段取中性值"，
/// 每加一个字段就让十来处 `StatusInfo { .. }` 各补一行，pure noise（而且 fn-nloc
/// 把整个 `mod tests` 当一个函数，补一行就可能越界）。
#[derive(Clone, Default)]
pub struct StatusInfo {
    pub api_base: String,
    /// 生效模型；本地 override 时带 `*` 后缀。
    pub model: Option<String>,
    pub role: Option<String>,
    pub mode: Option<String>,
    /// 思考模式，**已按 Desktop 状态栏开关的口径归一化**（`开` / `关`）；线格式
    /// （`on` / `off` / `server`）不漏到渲染层，两端对 `server` 同判（Desktop 只认 `on`）。
    /// `None` = 未拉到 user-data（**不是**「关」）——画成「关」等于把「不知道」说成「关掉了」。
    pub thinking: Option<String>,
    pub running: bool,
    pub cancel_sent: bool,
    /// 生成中 spinner 帧号（事件循环按时间推进；空闲 / 取消中不显示）。
    pub spinner: usize,
    /// transcript 回看行数（>0 时显示 ↑N）。
    pub view_offset: usize,
    /// 活跃搜索词（/find）。
    pub search_term: Option<String>,
    /// 搜索命中逻辑行数。
    pub search_total: usize,
    pub context: String,
    /// `perm` 段的**显示文本**，已由共享层 `permission::perm_display_with` 合成（线格式、无
    /// 本地化）：`workspace` / `unrestricted→read` / `~approved` 都是它的输出。
    ///
    /// `None` = 意图与生效都不知道（老 serve 没有 `/permission`、这次读失败、刚切会话还没重
    /// 拉）。**不要**回落到 `permission_level_default` 之类的配置值来填这个空：那是
    /// 「没会话意图时会落到哪」，不是「此刻是哪」，两者在角色上限收窄时并不相同。
    ///
    /// `None` 时 `perm` 段**仍常驻**，值是占位 `—`（`status::PERM_UNKNOWN_TEXT`）：可见的
    /// 「不知道」好过整段消失（后者既让状态栈跳行，也让档位菜单的入口时隐时现）。
    ///
    /// 为什么只留一个字符串而不是「意图 / 生效 / pending」三个字段：合成是共享层的**一件
    /// 事**（`perm_display_with` —— 有已持久化会话才并列成 `意图→生效`，意图在途时只显示
    /// 意图并加 `~`），拆成三个字段就得在每个消费点重算一遍，那正是这次收掉的那份重复。
    pub permission: Option<String>,
    /// 主区是不是只读文件视图（`st.editor.open`）：`bool` 无「不知道」态，`Default` = 聊天。
    pub editor_open: bool,
    /// 窄屏工作区指示（issue #425）：左右栏一藏，右栏标题里的工作区名就没有第二处可看。
    ///
    /// `None` = 不显示 —— 宽屏走这一支（标题已经交代了，且状态栈 9 段行预算正好用满）。
    /// `Some(text)` = 要显示的文本，未设置时是 [`WS_UNSET_TEXT`](super::status::WS_UNSET_TEXT)。
    /// 「什么时候才有值」由 `status::narrow_workspace_text` 一处决定，`Default` = `None`
    /// 因此既有 fixture 全部保持「宽屏」形态。
    pub workspace: Option<String>,
}
