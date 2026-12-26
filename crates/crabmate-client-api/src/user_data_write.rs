//! `/user-data/prefs` 与 `/user-data/workspaces/current/sessions` 的**乐观写**客户端侧纯逻辑
//! （issue #851）。
//!
//! 与 [`crate::conversation_state`] 同一形状：只收「两端必须逐字一致」的判定，不碰 IO。
//!
//! Server 侧契约（Server #1621 / PR #1632）：
//!
//! - `GET` 的 body 带 `revision: u64`，响应头 `ETag: "<revision>"` 与它同值；
//! - `PUT` 可带 `If-Match: "<revision>"`：不符回 **409 + `USER_DATA_CONFLICT`**（**不写盘**，
//!   响应里**没有** ETag —— 新值是「不知道」的，所以冲突之后只能重读一次）；
//!   缺省或 `*` = 无条件写（旧 Client 行为不变）；形状非法回 400 + `INVALID_IF_MATCH`；
//! - 成功 204，响应头 `ETag` 是**写后**的新 revision（不必再 GET）。
//!
//! 本模块回答三件事：
//!
//! 1. [`parse_etag`]：`ETag` → `revision`（只认单个强 ETag 的引号数字；弱 ETag / `*` / 别的
//!    一律 `None` —— 拿不到就退回无条件写或重读，**绝不能**自己造一个 `If-Match`）；
//! 2. [`classify_user_data_write`]：一次 PUT 的响应 → [`UserDataWriteOutcome`]；
//! 3. [`next_retry`]：冲突之后「再试 / 收手」——重试上限与退避单源，两端不各写一个数。
//!
//! 上游「怎么合并本地改动」的**策略**不在这里：`prefs` 的按字段合并由
//! [`overlay_local_changes`] 提供（各端自己持有基线），这里只保证「什么算冲突、冲突之后
//! 还能不能再试」两端一致。
//!
//! ## 范围：只有 `prefs`（`#851` 的决定）
//!
//! `PUT /user-data/workspaces/current/sessions` **有意不纳乐观锁**，三个理由：
//!
//! 1. **整表数组没有逐字段合并语义**：`sessions` 是数组 + `active_session_id`，能谈的只有
//!    「按 `id` / `updated_at` 取新」这种行级策略 —— 那是要单独设计 + 测试的东西；
//! 2. **revision 是按工作区桶的**（路径里的 `current` 由 serve 决定）：切工作区后手里的
//!    revision 属于旧桶，必 409；拿它重试就是**把旧桶的会话表写进新桶**，比覆盖更危险；
//! 3. **三个写点都是 fire-and-forget**（`session_storage.rs` 两处 + `root_actions.rs`，
//!    其中流结束那条带 `keepalive`）：409 没有可落脚的可见错误位，悄悄失败只会让
//!    「侧栏索引停止保存」比现在的覆盖更难查。
//!
//! 所以这几条路由维持无条件写；要动它先定上面三条的口径（见 issue #851）。

use serde_json::Value;

use crate::messages::{api_error_code, top_level_error_code};

/// `USER_DATA_CONFLICT` 的线值（与 Server `cm_api_contract/error_codes.rs` 的常量同形，
/// 那边是一组 `&str` 常量而不是枚举，跨仓没有可 import 的类型 —— 与 `conversation_state` 同）。
const CODE_USER_DATA_CONFLICT: &str = "USER_DATA_CONFLICT";

/// 一次冲突之后最多**再**写几次（不含首次）——两端同一个数。
pub const MAX_CONFLICT_RETRIES: u8 = 2;

/// 重试前的退避基数（毫秒）：第 n 次重试等 `n × 基数`。
///
/// 为什么这么小：这不是网络重试，而是「另一个写入者刚落盘」的竞争 —— 它几乎总是毫秒级
/// 的窗口，等久了只会让用户盯着一块不动的界面。
pub const CONFLICT_BACKOFF_MS: u32 = 250;

/// `ETag` → `revision`。
///
/// 只认**单个强 ETag** 的引号数字（`"7"`）：弱 ETag（`W/"7"`）、`*`、裸数字、空串、
/// 非数字一律 `None`。Server 对弱 ETag / 列表回 400 `INVALID_IF_MATCH`，所以自己认下来
/// 就等于把「版本必须相等」这层保护换成一次 400。
#[must_use]
pub fn parse_etag(raw: &str) -> Option<u64> {
    let text = raw.trim();
    // 弱 ETag 与列表都不认（不剥 `W/` 前缀去「救」它：那正是 Server 会拒绝的形状）。
    // 按字节比前缀，不用 `text[..2]`：非 ASCII 的 ETag 会让那次切片直接 panic。
    let bytes = text.as_bytes();
    if text.is_empty()
        || text == "*"
        || (bytes.len() >= 2 && (bytes[0] | 0x20) == b'w' && bytes[1] == b'/')
    {
        return None;
    }
    let inner = text.strip_prefix('"').and_then(|s| s.strip_suffix('"'))?;
    if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    inner.parse::<u64>().ok()
}

/// 一次带 `If-Match` 的写到底成了没有。
///
/// 变体划分的依据是**调用方要做不同的事**（与 `ConversationStateOutcome` 同一口径）：
/// 成功要记下新 revision；冲突要「重读 → 合并 → 再试」；其余一律按失败提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserDataWriteOutcome {
    /// 2xx：写成功。`revision` 取自响应的 `ETag`（写后值）；拿不到就是 `None` ——
    /// 下次写只能不带 `If-Match`（或先 GET 一次），别拿旧值硬撞。
    Ok { revision: Option<u64> },
    /// 409 + `USER_DATA_CONFLICT`：别人的写先落盘了。**不写盘**，且响应里没有新 revision
    /// → 调用方只能重读（GET）拿到最新值再决定合并，然后才有资格重试。
    Conflict,
    /// 其余失败（400 `INVALID_IF_MATCH` / 500 写盘失败 / 401 / 非结构化 409 / 读不出 code）。
    Failed { status: u16, code: Option<String> },
}

/// 把一次 PUT 的响应收敛成 [`UserDataWriteOutcome`]。
///
/// 判别顺序：
///
/// 1. **2xx 先看 ETag**：拿到 `revision` 就带出来（`None` 不是失败 —— 老 serve 不发 ETag）。
/// 2. **409 必须同时是 `USER_DATA_CONFLICT`** 才算冲突：旧 serve 的 409 可能是别的事
///    （例如别的接口语义），拿它当冲突去重试只会把一个真失败重放三遍。
/// 3. 其余一律 [`UserDataWriteOutcome::Failed`]，`code` 能取就带上
///    （400 → 我们自己发的 `If-Match` 有问题，重试永远同一个结果；500 → 可再试）。
///
/// `code` 两种形状都认：这两条路由的 409 现在是**顶层** `ApiError`（`{code, message}`），
/// 而受保护路由惯用的是嵌套 `{error:{code,…}}`。两种形状里的 code 字符串语义相同，
/// 所以这里都读；但**只用来比对这一个常量**，不外溢成通用的错误文案回退。
#[must_use]
pub fn classify_user_data_write(
    status: u16,
    etag: Option<&str>,
    body: &str,
) -> UserDataWriteOutcome {
    let revision = etag.and_then(parse_etag);
    if (200..300).contains(&status) {
        return UserDataWriteOutcome::Ok { revision };
    }
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let code = parsed
        .as_ref()
        .and_then(|v| api_error_code(v).or_else(|| top_level_error_code(v)))
        .map(str::to_string);
    if status == 409 && code.as_deref() == Some(CODE_USER_DATA_CONFLICT) {
        return UserDataWriteOutcome::Conflict;
    }
    UserDataWriteOutcome::Failed { status, code }
}

/// 把**本地改动**叠到刚重读到的值上（`#851`）—— 冲突重试要用的那一步合并。
///
/// - `base`：上次与服务端对齐的那一版（基线）；
/// - `local`：本地现在的值；
/// - `fresh`：409 之后重读到的值（别人的改动在里面）。
///
/// 逐键判定「本地改过没有」：`local[k] != base[k]` ⇒ 这个键是**本地改的**，用 `local[k]`；
/// 否则用 `fresh[k]`（别人改的保留）。本地删掉的键（`base` 有、`local` 无）保持删除，
/// 本地新加的键保留，本地没碰的键取 `fresh`。
///
/// 为什么必须有 `base`：没有它就只能「整份本地覆盖」，那你只是把一次 409 换成一次**静默
/// 覆盖**（别人的改动照样没了）。`base` 就是「哪些键是我改的」这个问题的唯一答案。
///
/// 非对象（或任一侧不是对象）时退回 `local`：形状对不上就别猜字段级合并。
#[must_use]
pub fn overlay_local_changes(base: &Value, local: &Value, fresh: &Value) -> Value {
    let (Value::Object(b), Value::Object(l), Value::Object(f)) = (base, local, fresh) else {
        return local.clone();
    };
    let mut out = serde_json::Map::new();
    let keys: std::collections::BTreeSet<&String> =
        b.keys().chain(l.keys()).chain(f.keys()).collect();
    for k in keys {
        let local_v = l.get(k);
        // 「本地改过」= 与基线不同（含「本地删了」「本地新加」两种边界）。
        let merged = if local_v != b.get(k) {
            local_v
        } else {
            f.get(k)
        };
        if let Some(v) = merged {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

/// 冲突之后的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryAction {
    /// 可以再试：先等 `after_ms`（重读与合并都在等待之后做，别把 409 的余温当新鲜值）。
    Retry { after_ms: u32 },
    /// 收手：次数用尽（或调用方算出来不该再试），把冲突如实告诉用户。
    GiveUp,
}

/// `attempts_done` = 已经**失败并重试过**几次（首次写之前是 0）。
#[must_use]
pub fn next_retry(attempts_done: u8) -> RetryAction {
    if attempts_done >= MAX_CONFLICT_RETRIES {
        RetryAction::GiveUp
    } else {
        RetryAction::Retry {
            after_ms: CONFLICT_BACKOFF_MS * u32::from(attempts_done + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CONFLICT_BACKOFF_MS, MAX_CONFLICT_RETRIES, RetryAction, UserDataWriteOutcome,
        classify_user_data_write, next_retry, parse_etag,
    };

    #[test]
    fn etag_takes_only_a_strong_quoted_revision() {
        assert_eq!(parse_etag("\"7\""), Some(7));
        assert_eq!(
            parse_etag(" \"0\" "),
            Some(0),
            "0 是合法 revision（新文件）"
        );
        // 弱 ETag / `*` / 裸数字 / 空 / 非数字：一律不认（认了就是把保护换成一次 400）。
        assert_eq!(parse_etag("W/\"7\""), None);
        assert_eq!(parse_etag("w/\"7\""), None);
        assert_eq!(parse_etag("*"), None);
        assert_eq!(parse_etag("7"), None);
        assert_eq!(parse_etag("\"\""), None);
        assert_eq!(parse_etag("\"7"), None);
        assert_eq!(parse_etag("\"abc\""), None);
        assert_eq!(parse_etag("\"-1\""), None);
        assert_eq!(parse_etag(""), None);
        // 非 ASCII：不能因为按字节切片前缀而 panic。
        assert_eq!(parse_etag("中"), None);
        assert_eq!(parse_etag("\"中\""), None);
    }

    #[test]
    fn a_2xx_write_carries_the_new_revision_from_the_etag() {
        assert_eq!(
            classify_user_data_write(204, Some("\"8\""), ""),
            UserDataWriteOutcome::Ok { revision: Some(8) }
        );
        // 老 serve 不发 ETag：仍是成功，只是拿不到新版本（下一次写只能不带 If-Match）。
        assert_eq!(
            classify_user_data_write(204, None, ""),
            UserDataWriteOutcome::Ok { revision: None }
        );
        // ETag 有但不是强 ETag：同样当没拿到，别拿它去拼 If-Match。
        assert_eq!(
            classify_user_data_write(200, Some("W/\"8\""), ""),
            UserDataWriteOutcome::Ok { revision: None }
        );
    }

    /// 409 只有在带 `USER_DATA_CONFLICT` 时才是冲突：旧 serve 的 409 可能是别的事，
    /// 拿它当冲突去重试等于把一个真失败重放三遍。
    #[test]
    fn only_a_409_with_the_conflict_code_is_a_conflict() {
        // 这两条路由的 409 是顶层 ApiError（`{code, message}`）。
        let top = r#"{"code":"USER_DATA_CONFLICT","message":"用户数据已被其他请求更新"}"#;
        assert_eq!(
            classify_user_data_write(409, None, top),
            UserDataWriteOutcome::Conflict
        );
        // 嵌套形状同样认（同一字符串语义）。
        let nested = r#"{"error":{"code":"USER_DATA_CONFLICT","message":"…"}}"#;
        assert_eq!(
            classify_user_data_write(409, None, nested),
            UserDataWriteOutcome::Conflict
        );

        // 409 但没有 code（老 serve 的别的事）→ 失败，不是冲突。
        assert_eq!(
            classify_user_data_write(409, None, ""),
            UserDataWriteOutcome::Failed {
                status: 409,
                code: None
            }
        );
        // 409 但别的 code。
        assert_eq!(
            classify_user_data_write(409, None, r#"{"code":"SOMETHING_ELSE"}"#),
            UserDataWriteOutcome::Failed {
                status: 409,
                code: Some("SOMETHING_ELSE".to_string())
            }
        );
        // 冲突响应里就算带了 ETag 也不当「新版本」用（Server 现在不带；带了也不该信）。
        assert_eq!(
            classify_user_data_write(409, Some("\"9\""), top),
            UserDataWriteOutcome::Conflict
        );
    }

    /// 400 `INVALID_IF_MATCH` 是我们自己发的 `If-Match` 有问题 —— 重试永远同一个结果。
    #[test]
    fn an_invalid_if_match_is_a_failure_not_a_conflict() {
        let body = r#"{"code":"INVALID_IF_MATCH","message":"If-Match 须是强 ETag"}"#;
        assert_eq!(
            classify_user_data_write(400, None, body),
            UserDataWriteOutcome::Failed {
                status: 400,
                code: Some("INVALID_IF_MATCH".to_string())
            }
        );
        assert_eq!(
            classify_user_data_write(500, None, "disk full"),
            UserDataWriteOutcome::Failed {
                status: 500,
                code: None
            }
        );
    }

    /// 合并只吃「本地改过」的键：别人改的（本地没碰）必须原样保住。
    #[test]
    fn overlay_keeps_the_other_writer_and_takes_only_local_changes() {
        use super::overlay_local_changes;
        use serde_json::json;
        let base = json!({"theme": "dark", "locale": "en", "cm_role": "coder"});
        // 本地只改了 theme；另一个窗口把 locale 改成了 zh、还加了 side_width。
        let local = json!({"theme": "light", "locale": "en", "cm_role": "coder"});
        let fresh = json!({"theme": "dark", "locale": "zh", "cm_role": "coder", "side_width": 320});
        let merged = overlay_local_changes(&base, &local, &fresh);
        assert_eq!(merged["theme"], "light", "本地改的键本地胜出");
        assert_eq!(
            merged["locale"], "zh",
            "别人改的键要被保住（这正是 409 的意义）"
        );
        assert_eq!(merged["side_width"], 320, "别人新加的键保留");
        assert_eq!(merged["cm_role"], "coder");
    }

    /// 本地删掉的键不能因为重读又冒出来；本地新加的键要保留。
    #[test]
    fn overlay_handles_local_deletes_and_additions() {
        use super::overlay_local_changes;
        use serde_json::json;
        let base = json!({"theme": "dark", "side_panel_view": "tasks"});
        // 本地把 side_panel_view 删了（置空 → 键不在），并新加了 bg_decor。
        let local = json!({"theme": "dark", "bg_decor": true});
        let fresh = json!({"theme": "dark", "side_panel_view": "tasks", "locale": "zh"});
        let merged = overlay_local_changes(&base, &local, &fresh);
        assert!(merged.get("side_panel_view").is_none(), "本地删的键不复活");
        assert_eq!(merged["bg_decor"], true, "本地新加的键保留");
        assert_eq!(merged["locale"], "zh", "本地没碰的键取 fresh");
    }

    /// 形状对不上（任一侧不是对象）就退回本地，别猜字段级合并。
    #[test]
    fn overlay_falls_back_to_local_when_shapes_differ() {
        use super::overlay_local_changes;
        use serde_json::json;
        assert_eq!(
            overlay_local_changes(&json!({"a": 1}), &json!([1, 2]), &json!({"a": 2})),
            json!([1, 2])
        );
        assert_eq!(
            overlay_local_changes(&json!("x"), &json!({"a": 1}), &json!({"a": 2})),
            json!({"a": 1})
        );
    }

    /// 重试上限与退避（第 n 次等 n × 基数），到顶就收手。
    #[test]
    fn retry_policy_stops_after_the_cap_with_linear_backoff() {
        assert_eq!(
            next_retry(0),
            RetryAction::Retry {
                after_ms: CONFLICT_BACKOFF_MS
            }
        );
        assert_eq!(
            next_retry(1),
            RetryAction::Retry {
                after_ms: CONFLICT_BACKOFF_MS * 2
            }
        );
        assert_eq!(next_retry(MAX_CONFLICT_RETRIES), RetryAction::GiveUp);
        assert_eq!(next_retry(MAX_CONFLICT_RETRIES + 1), RetryAction::GiveUp);
    }
}
