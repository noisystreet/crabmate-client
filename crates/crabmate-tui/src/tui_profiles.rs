//! 连接清单 profile 到启动 lane 的映射（纯规划，无 IO）。
//!
//! 单独成文件：`startup.rs` 已贴近 920 行/file 上限，而这里回答的只是「哪条 profile
//! 当主连接、其余按什么顺序成为额外 lane、每条的 `model` / `llm_api_base` 从哪来」。
//! IO（读 `tui-connections.toml`）在 [`crate::tui_connections`]，真正的 client 构造在
//! [`crate::startup`]。
//!
//! 规则（issue #353）：
//! - 已有命令行 / 控制面主连接时，profile 全部作为额外 lane；
//! - 没有任何主连接时，**文件第一条**提升为主连接，其余按文件顺序追加；
//! - 逐 lane 初值取「CLI 显式值 ＞ profile 值」：`--llm-model` 是本次运行的临时选择，
//!   不该被文件里的钉点覆盖。

use anyhow::Result;
use crabmate_client_api::ServerProfile;
use futures_util::future::join_all;

use crate::SessionPrefs;
use crate::serve::ServeClient;
use crate::startup::{TuiBearer, build_named_client};

/// 一次启动里 profile 的角色划分。
pub(crate) struct ProfileLanes<'a> {
    /// 被提升为主连接的 profile；`None` = 已有主连接，或根本没有 profile。
    pub(crate) primary: Option<&'a ServerProfile>,
    /// 其余 profile，保持文件顺序。
    pub(crate) extras: Vec<&'a ServerProfile>,
}

/// 没有主连接时把第一条 profile 提升为主连接；已有主连接时全部作为额外 lane。
pub(crate) fn split_profile_lanes(
    has_primary: bool,
    profiles: &[ServerProfile],
) -> ProfileLanes<'_> {
    let Some((first, rest)) = profiles.split_first() else {
        return ProfileLanes {
            primary: None,
            extras: Vec::new(),
        };
    };
    if has_primary {
        ProfileLanes {
            primary: None,
            extras: profiles.iter().collect(),
        }
    } else {
        ProfileLanes {
            primary: Some(first),
            extras: rest.iter().collect(),
        }
    }
}

/// 该 lane 的启动初值：CLI 显式覆盖优先，profile 只补空缺。
///
/// `llm_api_base` 落到 [`SessionPrefs::api_base`]：那是**模型供应商** base（`client_llm`
/// 的 `api_base`），不是这条 lane 连接的 serve 地址。
pub(crate) fn profile_prefs(base: &SessionPrefs, profile: &ServerProfile) -> SessionPrefs {
    let mut prefs = base.clone();
    if prefs.model.is_none() {
        prefs.model = profile.model.clone();
    }
    if prefs.api_base.is_none() {
        prefs.api_base = profile.llm_api_base.clone();
    }
    prefs
}

/// 追加 profile lane 后的结果：额外 lane 列表 + 逐 lane 启动初值。
///
/// 收成结构而不是元组：`Result<(Vec<(String, ServeClient)>, Vec<(String, SessionPrefs)>)>`
/// 会触发 clippy 的 `type_complexity`，而且两个同形元组容易传反。
pub(crate) struct ProfileLaneExtras {
    pub(crate) extras: Vec<(String, ServeClient)>,
    pub(crate) prefs: Vec<(String, SessionPrefs)>,
}

/// 把 profile 追加成额外 lane，并给出逐 lane 的启动初值（含被提升为主连接的那条）。
pub(crate) fn append_profile_lanes(
    mut extras: Vec<(String, ServeClient)>,
    planned: &ProfileLanes<'_>,
    base: &SessionPrefs,
    bearer: TuiBearer<'_>,
) -> Result<ProfileLaneExtras> {
    let mut prefs =
        Vec::with_capacity(planned.extras.len() + usize::from(planned.primary.is_some()));
    if let Some(profile) = planned.primary {
        prefs.push((profile.name.clone(), profile_prefs(base, profile)));
    }
    for profile in &planned.extras {
        extras.push((
            profile.name.clone(),
            build_named_client(&profile.api_base, bearer)?,
        ));
        prefs.push((profile.name.clone(), profile_prefs(base, profile)));
    }
    Ok(ProfileLaneExtras { extras, prefs })
}

/// 需要逐条探测 `/health` 的 profile lane（主连接那条 + 额外 lane），按启动顺序。
///
/// `--connect` / `--lane` 的额外 lane 不在此列：本波只承诺「逐 profile 探测」。
pub(crate) fn profile_probe_targets<'a>(
    planned: &ProfileLanes<'a>,
    profile_primary: Option<&'a ServeClient>,
    extras: &'a [(String, ServeClient)],
) -> Vec<(&'a str, &'a ServeClient)> {
    let mut targets = Vec::new();
    if let (Some(profile), Some(client)) = (planned.primary, profile_primary) {
        targets.push((profile.name.as_str(), client));
    }
    for profile in &planned.extras {
        if let Some((_, client)) = extras.iter().find(|(name, _)| name == &profile.name) {
            targets.push((profile.name.as_str(), client));
        }
    }
    targets
}

/// 逐 profile 探测 `/health`：某条不可达只提示，不阻塞其它 lane（issue #353）。
///
/// 与主连接的 `startup::maybe_probe` 刻意不同：命令行主连接连不上时，这次启动确实没有
/// 目标，直接失败更清楚；配置文件里的一条只是「清单里的一台」，不该拖垮整批。
pub(crate) async fn probe_profile_lanes(targets: &[(&str, &ServeClient)], no_probe: bool) {
    if no_probe || targets.is_empty() {
        return;
    }
    // 并发探测：串行时 8 条 × 请求超时最坏要等几分钟才开始画第一帧。
    let results = join_all(
        targets
            .iter()
            .map(|(name, client)| async move { (*name, client.probe_health().await) }),
    )
    .await;
    for (name, result) in results {
        if let Err(err) = result {
            eprintln!("[crabmate-tui] lane `{name}` 不可达：{err}；其余 lane 照常启动");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::BearerSource;

    fn profile(name: &str, base: &str, model: Option<&str>, llm: Option<&str>) -> ServerProfile {
        ServerProfile {
            name: name.to_string(),
            api_base: base.to_string(),
            model: model.map(str::to_string),
            llm_api_base: llm.map(str::to_string),
        }
    }

    fn bearer() -> TuiBearer<'static> {
        TuiBearer {
            token: "",
            source: BearerSource::Missing,
        }
    }

    #[test]
    fn no_profiles_leaves_the_existing_primary_alone() {
        let planned = split_profile_lanes(true, &[]);
        assert!(planned.primary.is_none());
        assert!(planned.extras.is_empty());
    }

    #[test]
    fn the_first_profile_becomes_primary_without_another_primary() {
        let profiles = [
            profile("a", "http://h:1", None, None),
            profile("b", "http://h:2", None, None),
        ];
        let planned = split_profile_lanes(false, &profiles);
        assert_eq!(planned.primary.map(|p| p.name.as_str()), Some("a"));
        let extras: Vec<&str> = planned.extras.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(extras, ["b"]);
    }

    #[test]
    fn an_existing_primary_makes_all_profiles_extras() {
        let profiles = [
            profile("a", "http://h:1", None, None),
            profile("b", "http://h:2", None, None),
        ];
        let planned = split_profile_lanes(true, &profiles);
        assert!(planned.primary.is_none());
        let extras: Vec<&str> = planned.extras.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(extras, ["a", "b"]);
    }

    #[test]
    fn cli_values_win_and_the_profile_fills_the_gaps() {
        let base = SessionPrefs::from_options(None, Some("cli-model".to_string()), None);
        let p = profile(
            "a",
            "http://h:1",
            Some("profile-model"),
            Some("https://llm.example/v1"),
        );
        let prefs = profile_prefs(&base, &p);
        assert_eq!(prefs.model.as_deref(), Some("cli-model"));
        assert_eq!(prefs.api_base.as_deref(), Some("https://llm.example/v1"));
    }

    #[test]
    fn profile_pins_apply_when_the_cli_is_silent() {
        let base = SessionPrefs::from_options(None, None, None);
        let p = profile(
            "a",
            "http://h:1",
            Some("profile-model"),
            Some("https://llm.example/v1"),
        );
        let prefs = profile_prefs(&base, &p);
        assert_eq!(prefs.model.as_deref(), Some("profile-model"));
        assert_eq!(prefs.api_base.as_deref(), Some("https://llm.example/v1"));
    }

    #[test]
    fn appends_profile_lanes_after_the_cli_extras() {
        let profiles = [
            profile("a", "http://127.0.0.1:1", None, None),
            profile("b", "http://127.0.0.1:2", None, None),
        ];
        let planned = split_profile_lanes(false, &profiles);
        let cli = build_named_client("http://127.0.0.1:3", bearer()).expect("占位 client");
        let base = SessionPrefs::from_options(None, None, None);
        let (extras, prefs) =
            append_profile_lanes(vec![("cli".to_string(), cli)], &planned, &base, bearer())
                .map(|plan| (plan.extras, plan.prefs))
                .expect("profile lane 可构造");
        let names: Vec<&str> = extras.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["cli", "b"]);
        let pref_names: Vec<&str> = prefs.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(pref_names, ["a", "b"]);
    }

    #[test]
    fn probe_targets_cover_the_profile_primary_and_extras_only() {
        let profiles = [
            profile("a", "http://127.0.0.1:1", None, None),
            profile("b", "http://127.0.0.1:2", None, None),
        ];
        let planned = split_profile_lanes(false, &profiles);
        let primary = build_named_client("http://127.0.0.1:1", bearer()).expect("主连接 client");
        let cli = build_named_client("http://127.0.0.1:3", bearer()).expect("占位 client");
        let extra = build_named_client("http://127.0.0.1:2", bearer()).expect("额外 lane client");
        let extras = vec![("cli".to_string(), cli), ("b".to_string(), extra)];
        let targets = profile_probe_targets(&planned, Some(&primary), &extras);
        let names: Vec<&str> = targets.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["a", "b"]);
    }
}
