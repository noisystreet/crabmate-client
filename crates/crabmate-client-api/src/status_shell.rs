//! `GET /status?view=shell` 的**客户端投影**（纯解析，无 IO、无文案）。
//!
//! 键名只有这一个出处。线形状权威仍是契约类型 `crabmate::cm_api_contract::StatusShellView`：
//! `projection_matches_every_contract_field` 用**契约实例**序列化出来的 JSON 喂进来逐字段
//! 断言，所以契约字段改名会让这条转红 —— 而不是让某一端静默少一段（TUI 手写 key 时代的
//! 真实症状：`/agent list` 说「该 serve 未提供 `agent_role_ids`」、设置面板把「未提供」
//! 显示成「关」，读起来像服务端配置问题）。
//!
//! **入站宽容**（与契约的「响应体不 `deny_unknown_fields`」同一取舍）：缺字段、类型不符
//! 一律当「这个 serve 没给」，不报错 —— 老 serve 与未来新字段都不能让 `/status` 整块拿不到。

use std::collections::BTreeMap;

use serde_json::Value;

/// 壳层需要的 `/status` 子集。
///
/// **`Option` 的语义是刻意的**：`None` = 这个 serve 没给这个字段（老版本），与「给了
/// `false` / 空串」不是一回事。`conversation_store_sqlite_active` 尤其 —— 面板上「未提供」
/// 与「关」对用户意味着完全不同的操作（关能点、未提供不能点），所以投影**不**套用契约的
/// `#[serde(default)]`，`default_session_mode` 也**不**套它的 `default = "act"`：没给就是没给。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusShellProjection {
    /// serve 当前模型（`trim` 后非空才有）。
    pub model: Option<String>,
    /// 配置的默认 agent role。
    pub default_agent_role_id: Option<String>,
    /// 配置的默认会话模式。
    pub default_session_mode: Option<String>,
    /// 服务端配置的 role 名单（老 serve 没有 = 空 vec；`/agent list` 据此说「未提供」）。
    pub agent_role_ids: Vec<String>,
    /// 新会话 system-only 用量基线（按 role；`""` 是默认档）。
    pub baseline_prompt_tokens_by_role: BTreeMap<String, u32>,
    /// 会话存储是否走 SQLite（`None` = 老 serve 没这个字段）。
    pub conversation_store_sqlite_active: Option<bool>,
    /// 是否配置了 SQLite 路径（`Some(false)` = 开关该置灰）。
    pub conversation_store_sqlite_path_configured: Option<bool>,
}

/// 把 `GET /status?view=shell` 的 JSON 收成 [`StatusShellProjection`]。
#[must_use]
pub fn project_status_shell(v: &Value) -> StatusShellProjection {
    let text = |key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    StatusShellProjection {
        model: text("model"),
        default_agent_role_id: text("default_agent_role_id"),
        default_session_mode: text("default_session_mode"),
        agent_role_ids: string_list(v, "agent_role_ids"),
        baseline_prompt_tokens_by_role: baseline_by_role(v),
        conversation_store_sqlite_active: v
            .get("conversation_store_sqlite_active")
            .and_then(Value::as_bool),
        conversation_store_sqlite_path_configured: v
            .get("conversation_store_sqlite_path_configured")
            .and_then(Value::as_bool),
    }
}

/// 解析字符串数组字段（`agent_role_ids`）；缺失 / 非数组 / 非字符串项一律跳过，其余 `trim`
/// 后保留（空白项也跳过）。
fn string_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// 解析 `tiktoken_new_session_baseline_by_agent_role`（role → tokens）；非对象 / 非数字 /
/// 超出 `u32` 的项跳过。
fn baseline_by_role(v: &Value) -> BTreeMap<String, u32> {
    v.get("tiktoken_new_session_baseline_by_agent_role")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, val)| {
                    val.as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .map(|n| (k.clone(), n))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::project_status_shell;

    /// 缺字段 = 没给（不是「给了空值」）：老 serve 的每一档都要保持 `None` / 空 vec。
    #[test]
    fn missing_fields_stay_unset() {
        let p = project_status_shell(&json!({}));
        assert_eq!(p, super::StatusShellProjection::default());
        assert!(p.model.is_none() && p.agent_role_ids.is_empty());
        assert_eq!(p.conversation_store_sqlite_active, None);
    }

    /// 空白串当「没给」；`false` 是**给了**（`Some(false)`）—— 这两件事在面板上不同。
    #[test]
    fn blank_text_is_unset_but_false_is_a_value() {
        let p = project_status_shell(&json!({
            "model": "   ",
            "default_session_mode": "",
            "conversation_store_sqlite_active": false,
            "conversation_store_sqlite_path_configured": false
        }));
        assert_eq!(p.model, None);
        assert_eq!(p.default_session_mode, None);
        assert_eq!(p.conversation_store_sqlite_active, Some(false));
        assert_eq!(p.conversation_store_sqlite_path_configured, Some(false));
    }

    /// 脏数据不进状态行：非字符串 / 空白项跳过，数字型以外的基线值跳过（不 panic 不猜测）。
    #[test]
    fn junk_entries_are_skipped() {
        let p = project_status_shell(&json!({
            "agent_role_ids": ["coder", " writer ", 3, "", null],
            "tiktoken_new_session_baseline_by_agent_role": {
                "": 9000, "coder": 12000, "bad": "x", "neg": -1
            }
        }));
        assert_eq!(
            p.agent_role_ids,
            vec!["coder".to_string(), "writer".to_string()]
        );
        assert_eq!(p.baseline_prompt_tokens_by_role.get("coder"), Some(&12_000));
        assert_eq!(p.baseline_prompt_tokens_by_role.get(""), Some(&9_000));
        assert_eq!(p.baseline_prompt_tokens_by_role.len(), 2, "非数字项要跳过");
    }

    /// **键名单源**：用契约类型实例序列化出来的 JSON 投影，每个字段都要命中自己的槽。
    /// 契约字段改名 / 挪位时这条转红（TUI 手写 key 时代是静默变空）。
    #[test]
    fn projection_matches_every_contract_field() {
        use crabmate::cm_api_contract::StatusShellView;

        let view: StatusShellView = serde_json::from_value(json!({
            "status": "ok",
            "model": "gpt-x",
            "api_base": "http://127.0.0.1:8080",
            "agent_role_ids": ["coder", "writer"],
            "default_agent_role_id": "coder",
            "default_session_mode": "plan",
            "tiktoken_new_session_baseline_by_agent_role": {"": 1200, "coder": 1500},
            "conversation_store_sqlite_active": true,
            "conversation_store_sqlite_path_configured": true
        }))
        .expect("契约字段齐全时应当解析成功");
        let wire = serde_json::to_value(&view).expect("serialize");

        let p = project_status_shell(&wire);
        assert_eq!(p.model.as_deref(), Some("gpt-x"));
        assert_eq!(p.default_agent_role_id.as_deref(), Some("coder"));
        assert_eq!(p.default_session_mode.as_deref(), Some("plan"));
        assert_eq!(
            p.agent_role_ids,
            vec!["coder".to_string(), "writer".to_string()]
        );
        assert_eq!(p.baseline_prompt_tokens_by_role.get("coder"), Some(&1500));
        assert_eq!(p.conversation_store_sqlite_active, Some(true));
        assert_eq!(p.conversation_store_sqlite_path_configured, Some(true));
    }
}
