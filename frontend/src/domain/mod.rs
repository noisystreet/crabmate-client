//! 逐域**纯规则层**（#598）。
//!
//! 只依赖数据类型本身（`crate::storage` 的 `ChatSession` / `StoredMessage` 等）与
//! **纯**共享 crate（`crabmate_client_api`），**不碰** leptos 信号 / `web_sys` /
//! `js_sys` / `crate::api`（HTTP、IO）。因此可以直接在 host target
//! `cargo test` —— `make test-frontend` 跑的就是 `cd frontend && cargo test --lib`。
//!
//! # 为什么要这一层
//!
//! 这些规则原先写在 `crate::session_ops` 里，与 `window.alert` / 下载 / 剪贴板等 DOM
//! 副作用同处一个 848 行的文件，于是规则本身只能靠整页 e2e（63 文件 / 13.6k 行）兜。
//! 搬到本层后每条规则都有了便宜的 host 单测。
//!
//! # 边界（勿破）
//!
//! - **副作用留在调用侧**：DOM、日志、剪贴板、下载一律不进本层；
//! - **异步时序不进本层**：水合 nonce 门闩、`spawn_local` 快照属于接线职责；
//! - **时间 / 随机源由调用方注入**：本层不读时钟、不生成 id —— 否则又变成不可测；
//! - 本层的纯度由 `scripts/check-domain-purity.sh` 机械校验（DOM / 信号 / IO / 时钟 / 随机源一律失败，
//!   `domain-gate: allow <理由>` 是唯一的就地豁免）；
//! - 各端调用点**不用改**：`crate::session_ops` 对**签名未变**的规则用 `pub use` 转发；对改为
//!   注入时间 / id 的规则（`truncate_at_user_message_and_prepare_regenerate` 等）保留**同名薄包装**
//!   并在那层注入 Web 的时钟与 id 源。两条路都不动调用点。
//!
//! # 迁移方式
//!
//! 一个域试点成功后再复制下一个，**不整块重写** `app_signals` / `Effect` 接线
//! （Leptos 的 owner 与 `Rc` 捕获约束会惩罚大爆改，见 `crate::app` 的实测记录）。

pub mod session;
// 第五个域（#801）：流式 live 正文的**归属**判据 —— 用身份（接管方行 id）而不是
// 文本相等决定「这条 live 行的 answer 段该不该藏」。状态机写 claim、渲染读 claim，
// 两边都不比文本，所以可 host 单测。
pub mod answer_claim;
// 第二个域（#606）：工作区目录树的纯规则。DOM 簿记（拖拽深度、刷新 nonce、
// `subtree_loading` 标志）**不在**这里——那些是 UI 状态，留在 `app/workspace/`。
pub mod workspace;
// 第三个域（#320）：变更集正文的**过渡期**解析。服务端给出结构化 changelog 后整体删除，
// 口径与降级契约见模块文档——这里的标题字面量是服务端内部字符串，不是契约。
pub mod changelist;

// 第四个域（#691）：一轮结束后把过程行折成一条摘要的**纯规则**。渲染、增量同步与
// 「用户展开过就别折」的信号状态留在 `app/chat/transcript/`；本层只回答「哪些段该折、
// 每段几步几个工具、收尾词是什么」，因此可 host 单测。
//
// `allow(dead_code)`：① 刀只落规则、② 刀才接渲染侧消费者，在此之前整个模块没有调用点，
// CI 的 `-D warnings` 会把它全判成死代码。**② 刀接线时删掉这一行属性**，让守卫重新生效。
#[allow(dead_code)]
pub mod transcript_fold;
