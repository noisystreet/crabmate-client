//! 变更集正文的过渡期解析（#320）已下沉共享层：`crabmate_client_api::changelist`。
//!
//! 下沉理由（issue #845 项 3）：解析规则只读 `&str`、纯函数，而现在**两个消费者**都要它
//! （Web 的变更集弹窗 + TUI 的 changelog 只读视图）—— 各写一份必然漂移。这里只转发，
//! 调用点与 `domain` 的纯度门禁都不受影响。
pub use crabmate_client_api::changelist::{
    ChangelistFile, ChangelistFileKind, parse_changelist_markdown,
};
