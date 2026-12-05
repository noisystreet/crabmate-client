//! 连接清单 profile 的**纯数据模型**（无 IO）。
//!
//! 为什么放在 `crabmate-client-api`：连接身份 [`crate::connections::ConnectionKey`] 已经
//! 双端共用；profile 若只在 TUI 里定义，将来 Desktop / Web 想读同一份清单就必然复制一份
//! 字段与校验规则 —— 本仓已为「靠注释对齐」付过代价（见 `docs/design/client_shared_logic.md`
//! §2）。这里只回答「一条 profile 合法吗、归一成什么」。
//!
//! **IO 不进来**：TOML 读取、路径解析、`CM_TUI_CONNECTIONS` 都属于 TUI 包；client-api 的
//! 纯度门禁也不允许。密钥同样不进来 —— 文件里出现 `bearer` 由调用方拒绝，不进这个模型。

use std::fmt;

use serde::Deserialize;

use crate::serve_identity::same_api_base;
use crate::url::normalize_api_base;

/// 配置文件里的一条**原始** profile（字段尚未校验）。
///
/// 单独留一个「原始」结构而不是直接给 [`ServerProfile`] 加 `Deserialize`：语义校验
/// （`api_base` 是不是绝对 URL）不该发生在反序列化里 —— 那样报错只剩 serde 的通用文案，
/// 指不出是哪个字段。这里的职责只有「把字段收齐」，归一化与校验统一走
/// [`ServerProfileDraft::into_profile`]。
///
/// 未知字段（例如误写的 `bearer`）serde 默认忽略；「拒绝密钥进文件」是调用方的责任，
/// 因为只有它知道文件路径与提示措辞。
/// 未知字段（例如误写的 `bearer`）由调用方在反序列化前拦截；这里用
/// `deny_unknown_fields` 兜住字段名拼错 —— 静默忽略一个拼错的 `model` 会让
/// 「钉住模型」失效，而这正是 profile 存在的理由。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerProfileDraft {
    /// lane 名字；留空时回落成 `api_base`（与 `--connect name=url` 的省略规则一致）。
    #[serde(default)]
    pub name: String,
    /// `serve` 根地址，必须是绝对 `http(s)` URL。
    #[serde(default)]
    pub api_base: String,
    /// 可选的模型名，落到该 lane 的 `SessionPrefs.model`。
    #[serde(default)]
    pub model: Option<String>,
    /// 可选的模型供应商 base URL，落到该 lane 的 `SessionPrefs.api_base`。
    ///
    /// 注意与 [`Self::api_base`] 不是一回事：后者是 `serve` 地址。
    #[serde(default)]
    pub llm_api_base: Option<String>,
}

/// 一条已校验、已归一化的连接 profile。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerProfile {
    pub name: String,
    /// 去尾 `/` 后的 `serve` 根地址。
    pub api_base: String,
    pub model: Option<String>,
    pub llm_api_base: Option<String>,
}

/// profile 校验失败的原因。
///
/// 文案用英文：本 crate 是共享层，面向用户的措辞由调用方按端补（TUI 是中文）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerProfileError {
    /// `api_base` 为空或不是绝对 `http(s)` URL。
    InvalidApiBase { profile: String, value: String },
    /// `llm_api_base` 给了值，但不是绝对 `http(s)` URL。
    InvalidLlmApiBase { profile: String, value: String },
    /// 归一化后的名字重复；启动时 lane 名字必须唯一。
    DuplicateName(String),
    /// 两条 profile 指向同一个 `serve`（归一化后 `api_base` 相同）。
    ///
    /// `lane_attach::decide_attach` 的判据是「同 `api_base` = 同一条 lane」；启动装配若
    /// 放过去，会对同一台 serve 各开一条 SSE、各读一份会话。
    DuplicateApiBase {
        profile: String,
        existing: String,
        api_base: String,
    },
}

impl fmt::Display for ServerProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidApiBase { profile, value } => write!(
                f,
                "profile `{profile}` has an invalid api_base `{value}`: expected an absolute http(s) URL"
            ),
            Self::InvalidLlmApiBase { profile, value } => write!(
                f,
                "profile `{profile}` has an invalid llm_api_base `{value}`: expected an absolute http(s) URL"
            ),
            Self::DuplicateName(name) => write!(
                f,
                "duplicate profile name `{name}`: names must be unique in the connections file"
            ),
            Self::DuplicateApiBase {
                profile,
                existing,
                api_base,
            } => write!(
                f,
                "profiles `{existing}` and `{profile}` point at the same api_base `{api_base}`: each serve may appear only once"
            ),
        }
    }
}

impl std::error::Error for ServerProfileError {}

impl ServerProfileDraft {
    /// 校验并归一化成一条可用 profile。
    ///
    /// 归一化规则：
    /// - `api_base` / `llm_api_base` 去首尾空白与尾 `/`（复用 [`normalize_api_base`]）；
    /// - `name` 去空白，留空时回落成**归一化后**的 `api_base`，与 `--connect name=url`
    ///   省略名字时一致（用原始值回落会让 `http://h:1/` 与 `http://h:1` 得到两个名字）；
    /// - `model` / `llm_api_base` 空白视同未设置。
    pub fn into_profile(self) -> Result<ServerProfile, ServerProfileError> {
        let api_base = normalize_api_base(&self.api_base);
        if api_base.is_empty() {
            return Err(ServerProfileError::InvalidApiBase {
                profile: trimmed_or(&self.name, || self.api_base.trim().to_string()),
                value: self.api_base.trim().to_string(),
            });
        }
        let name = trimmed_or(&self.name, || api_base.clone());
        let llm_api_base = match normalize_optional(self.llm_api_base) {
            Some(raw) => {
                let normalized = normalize_api_base(&raw);
                if normalized.is_empty() {
                    return Err(ServerProfileError::InvalidLlmApiBase {
                        profile: name,
                        value: raw,
                    });
                }
                Some(normalized)
            }
            None => None,
        };
        let model = normalize_optional(self.model);
        Ok(ServerProfile {
            name,
            api_base,
            model,
            llm_api_base,
        })
    }
}

/// 逐条校验并检查名字 / `api_base` 唯一；返回顺序与输入一致。
///
/// 两项唯一性都在**归一化之后**检查：`" a "` 与 `"a"` 是同一个名字，`http://h:1/` 与
/// `http://h:1` 是同一台 serve。`api_base` 去重与 `lane_attach::decide_attach` 同源 ——
/// 启动装配若放两条指向同一 serve 的 lane 过去，会各开一条 SSE、各读一份会话。
pub fn build_server_profiles(
    drafts: impl IntoIterator<Item = ServerProfileDraft>,
) -> Result<Vec<ServerProfile>, ServerProfileError> {
    let mut profiles: Vec<ServerProfile> = Vec::new();
    for draft in drafts {
        let profile = draft.into_profile()?;
        if profiles
            .iter()
            .any(|p: &ServerProfile| p.name == profile.name)
        {
            return Err(ServerProfileError::DuplicateName(profile.name));
        }
        if let Some(existing) = profiles
            .iter()
            .find(|p| same_api_base(&p.api_base, &profile.api_base))
        {
            return Err(ServerProfileError::DuplicateApiBase {
                profile: profile.name,
                existing: existing.name.clone(),
                api_base: profile.api_base,
            });
        }
        profiles.push(profile);
    }
    Ok(profiles)
}

/// 去空白；空串时用 `fallback`。
fn trimmed_or(value: &str, fallback: impl FnOnce() -> String) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback()
    } else {
        trimmed.to_string()
    }
}

/// 可选字段归一化：去空白，空串视同未设置。
fn normalize_optional(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str, api_base: &str) -> ServerProfileDraft {
        ServerProfileDraft {
            name: name.to_string(),
            api_base: api_base.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn normalizes_bases_and_trims_optional_fields() {
        let profile = ServerProfileDraft {
            name: "  proj-a  ".to_string(),
            api_base: "  http://127.0.0.1:8081/  ".to_string(),
            model: Some("  deepseek-chat  ".to_string()),
            llm_api_base: Some(" https://api.deepseek.com/v1/ ".to_string()),
        }
        .into_profile()
        .expect("合法 profile");
        assert_eq!(profile.name, "proj-a");
        assert_eq!(profile.api_base, "http://127.0.0.1:8081");
        assert_eq!(profile.model.as_deref(), Some("deepseek-chat"));
        assert_eq!(
            profile.llm_api_base.as_deref(),
            Some("https://api.deepseek.com/v1")
        );
    }

    #[test]
    fn blank_name_uses_the_normalized_base() {
        let profile = draft("   ", "http://127.0.0.1:8082/")
            .into_profile()
            .expect("名字可省略");
        assert_eq!(profile.name, "http://127.0.0.1:8082");
        assert_eq!(profile.api_base, "http://127.0.0.1:8082");
    }

    #[test]
    fn duplicate_api_base_is_rejected_even_with_different_names() {
        let err = build_server_profiles([draft("a", "http://h:1"), draft("b", "http://h:1/")])
            .expect_err("同一台 serve 只能出现一次");
        assert!(
            matches!(err, ServerProfileError::DuplicateApiBase { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn blank_optionals_become_none() {
        let profile = ServerProfileDraft {
            name: "a".to_string(),
            api_base: "http://h:1".to_string(),
            model: Some("   ".to_string()),
            llm_api_base: Some("".to_string()),
        }
        .into_profile()
        .expect("空白可选字段视同未设置");
        assert_eq!(profile.model, None);
        assert_eq!(profile.llm_api_base, None);
    }

    #[test]
    fn rejects_non_absolute_api_base() {
        for bad in ["", "   ", "127.0.0.1:8081", "ws://a:1", "/relative"] {
            let err = draft("p", bad).into_profile().expect_err("应拒绝");
            assert!(
                matches!(err, ServerProfileError::InvalidApiBase { .. }),
                "{bad:?} -> {err:?}"
            );
        }
    }

    #[test]
    fn rejects_non_absolute_llm_api_base() {
        let draft = ServerProfileDraft {
            name: "p".to_string(),
            api_base: "http://h:1".to_string(),
            llm_api_base: Some("api.deepseek.com/v1".to_string()),
            ..Default::default()
        };
        assert_eq!(
            draft.into_profile(),
            Err(ServerProfileError::InvalidLlmApiBase {
                profile: "p".to_string(),
                value: "api.deepseek.com/v1".to_string(),
            })
        );
    }

    #[test]
    fn duplicate_names_are_rejected_after_trim() {
        let err = build_server_profiles([
            draft(" proj-a ", "http://h:1"),
            draft("proj-a", "http://h:2"),
        ])
        .expect_err("重名应拒绝");
        assert_eq!(err, ServerProfileError::DuplicateName("proj-a".to_string()));
    }

    #[test]
    fn keeps_input_order() {
        let profiles = build_server_profiles([draft("a", "http://h:1"), draft("b", "http://h:2")])
            .expect("不重名");
        let names: Vec<&str> = profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
    }
}
