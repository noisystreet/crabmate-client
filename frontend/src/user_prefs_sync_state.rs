//! `/user-data/prefs` 同步显式状态机：区分「加载尝试已结束」与「允许写入服务端」。

use serde_json::Value;

/// 与服务端对齐过的那一版 prefs：值 + `revision` + **它属于哪条连接**（#856）。
///
/// 一个窗口的多条 lane 共用同一份对齐点（窗口级，见 `PrefsSyncSignals`），而
/// `If-Match` 会发给「这一刻的前台 lane」。少了归属判断，切到另一台 serve 后第一次
/// 写就会拿上一台的 `revision` 去撞它：新 serve 回 409 `USER_DATA_CONFLICT`（还要走
/// 一轮重读合并），老 serve 连 `If-Match` 这个预检头都不放行 ⇒ `fetch` 直接 reject
/// （右下角 `偏好保存失败：fetch: JsValue(...)`）。
///
/// 老 serve 的 `GET` 不带 `revision` ⇒ 根本不发 `If-Match`，这条保护本来是有的；
/// 跨 serve 复用的对齐点把它绕过去了。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrefsServerHead {
    /// 连接指纹（`api::user_data::prefs_conn_key`，基址指纹）—— 这一版属于哪台 serve。
    pub conn: String,
    /// 那一版的 value（`revision` 已摘掉，`#851`）；409 重读合并时的 base。
    pub value: Value,
    /// 这一版的 `revision`；**`None` = 老 serve 的 `GET` 本来就没有这个字段** ⇒ 写的时候
    /// 不带 `If-Match`（与 `#851` 之前一致）。
    ///
    /// 用 `Option` 而不是「没有就不存对齐点」：老 serve 上若因为「没 revision」而不记 head，
    /// 每次写之前都要先读一次才能「对齐」—— 白多一发 GET。
    pub revision: Option<u64>,
}

/// 对齐点是否属于这条连接；不属于就当**没有**（⇒ 先读一次，不带 `If-Match`）。
#[must_use]
pub fn aligned_head(head: Option<PrefsServerHead>, conn: &str) -> Option<PrefsServerHead> {
    head.filter(|h| h.conn == conn)
}

/// 一次成功的写之后，新的对齐点该是什么（`#856`）。
///
/// - 拿到写后 `ETag` ⇒ 记下 `(值, 新 revision, 这条连接)`；
/// - **拿不到 `ETag`、而这次是条件写**（`sent_if_match`）：说明这台 serve 有 `revision`
///   （`GET` 给过），只是写后的版本头没暴露给 JS（CORS `expose_headers` 缺 `etag` /
///   被代理剥了）⇒ 返回 `None` 把对齐点清掉：下一发先重读一次再把 `revision` 补回来，
///   别让乐观锁静默失效；
/// - 这次本来就没带 `If-Match`（老 serve，或者此前没对齐）⇒ 照存（`revision = None`）：
///   下一发仍是无条件写（与 `#851` 之前一样），但**不必每次写前都白读一次**。
#[must_use]
pub fn head_after_write(
    conn: &str,
    value: Value,
    revision_after: Option<u64>,
    sent_if_match: bool,
) -> Option<PrefsServerHead> {
    if revision_after.is_none() && sent_if_match {
        return None;
    }
    Some(PrefsServerHead {
        conn: conn.to_string(),
        value,
        revision: revision_after,
    })
}

/// `GET /user-data/prefs` 与防抖 `PUT` 的生命周期。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UserPrefsSyncPhase {
    /// 尚未发起 GET（首启 Effect 将转入 [`Loading`]）。
    #[default]
    Pending,
    /// 首启或重试 GET 进行中。
    Loading,
    /// GET 成功；允许防抖 PUT。
    Ready,
    /// GET 失败；禁止 PUT（避免默认值覆盖服务端偏好）。
    LoadFailed,
    /// 最近一次 PUT 失败；仍允许后续防抖重试。
    SaveFailed,
}

impl UserPrefsSyncPhase {
    #[must_use]
    pub const fn allows_persist(self) -> bool {
        matches!(self, Self::Ready | Self::SaveFailed)
    }

    #[must_use]
    pub const fn load_attempt_finished(self) -> bool {
        !matches!(self, Self::Pending | Self::Loading)
    }
}

#[must_use]
pub const fn user_prefs_allows_persist(phase: UserPrefsSyncPhase) -> bool {
    phase.allows_persist()
}

#[must_use]
pub const fn user_prefs_load_attempt_finished(phase: UserPrefsSyncPhase) -> bool {
    phase.load_attempt_finished()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_failed_blocks_persist() {
        assert!(!UserPrefsSyncPhase::LoadFailed.allows_persist());
        assert!(!user_prefs_allows_persist(UserPrefsSyncPhase::Loading));
    }

    #[test]
    fn ready_and_save_failed_allow_persist() {
        assert!(UserPrefsSyncPhase::Ready.allows_persist());
        assert!(UserPrefsSyncPhase::SaveFailed.allows_persist());
    }

    #[test]
    fn pending_and_loading_block_initialized_gate() {
        assert!(!user_prefs_load_attempt_finished(
            UserPrefsSyncPhase::Pending
        ));
        assert!(!user_prefs_load_attempt_finished(
            UserPrefsSyncPhase::Loading
        ));
        assert!(user_prefs_load_attempt_finished(UserPrefsSyncPhase::Ready));
        assert!(user_prefs_load_attempt_finished(
            UserPrefsSyncPhase::LoadFailed
        ));
        assert!(user_prefs_load_attempt_finished(
            UserPrefsSyncPhase::SaveFailed
        ));
    }

    #[test]
    fn persist_gate_by_phase() {
        for (phase, persist) in [
            (UserPrefsSyncPhase::Pending, false),
            (UserPrefsSyncPhase::Loading, false),
            (UserPrefsSyncPhase::LoadFailed, false),
            (UserPrefsSyncPhase::Ready, true),
            (UserPrefsSyncPhase::SaveFailed, true),
        ] {
            assert_eq!(user_prefs_allows_persist(phase), persist, "phase {phase:?}");
        }
    }

    fn head(conn: &str, revision: Option<u64>) -> PrefsServerHead {
        PrefsServerHead {
            conn: conn.to_string(),
            value: serde_json::json!({"theme": "dark"}),
            revision,
        }
    }

    /// 对齐点按**连接**归属：同一台照用，另一台当没有（#856）。
    #[test]
    fn head_is_only_usable_for_its_own_connection() {
        let mine = head("fp-a", Some(7));
        assert_eq!(
            aligned_head(Some(mine.clone()), "fp-a"),
            Some(mine.clone()),
            "同一台 serve：带着自己的 revision 写"
        );
        assert_eq!(
            aligned_head(Some(mine), "fp-b"),
            None,
            "换了 serve：拿上一台的 revision 去撞只会 409 / 预检被拒"
        );
        assert_eq!(aligned_head(None, "fp-a"), None);
        // 老 serve（GET 没有 `revision`）：同一台照用，只是不带 `If-Match`。
        let old = head("fp-a", None);
        assert_eq!(aligned_head(Some(old.clone()), "fp-a"), Some(old));
    }

    /// 写成功之后的对齐点：拿到 `ETag` 记新 revision；条件写却读不到 `ETag` 就清掉
    /// （下一发重读补回来）；老 serve 的无条件写照存，免得每次写前白读一次。
    #[test]
    fn head_after_write_covers_etag_present_missing_and_old_serve() {
        let v = serde_json::json!({"theme": "dark"});
        assert_eq!(
            head_after_write("fp-a", v.clone(), Some(8), true),
            Some(head("fp-a", Some(8))),
            "新 serve：写后 ETag 就是新 revision"
        );
        assert_eq!(
            head_after_write("fp-a", v.clone(), None, true),
            None,
            "条件写却读不到 ETag（etag 没 expose）：清掉对齐点，下一发重读补 revision"
        );
        assert_eq!(
            head_after_write("fp-a", v, None, false),
            Some(head("fp-a", None)),
            "老 serve：本来就没带 If-Match，照存（下次仍是无条件写，但不多读一次）"
        );
    }
}
