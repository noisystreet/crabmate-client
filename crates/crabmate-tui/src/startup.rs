//! `crabmate-tui` 的启动装配：主连接从哪来、额外 lane 怎么拼、没连接时进哪块屏。
//!
//! 从 `main.rs` 拆出：那边顶着 `fn-nloc-ratchet` 的 920 行/文件上限，而这一段
//! （`--from-ctl` 解析、Bearer 传递、`--connect` 装配）与子命令分发无关 ——
//! 它只回答「这次启动连谁」，与 chat / repl 的回合逻辑没有交集。
//!
//! [`resolve_startup_api_base`] 刻意不接收 `Cli`：子命令类型留在 `main.rs`，这里只要
//! 五个事实（有没有地址、是不是 `tui`、要不要问 ctl、要按名字挑哪一条、控制面路径），
//! 函数因此可以单测。

use anyhow::{Context, Result, bail};
use crabmate_client_api::ctl::{CtlInstance, LaneReadiness, lane_readiness};

use crate::SessionPrefs;
use crate::connect_spec::parse_connect_spec;
use crate::serve::{BearerSource, ConnectionConfig, ServeClient};
use crate::tui_mode;
use crate::tui_profiles::{
    probe_profile_lanes, profile_lanes, profile_probe_targets, reject_duplicate_bases,
    split_profile_lanes,
};
use crate::tui_wiring::TuiWiring;
use crate::{ensure_tty, maybe_probe};

/// `tui` 启动时要带的两件事：新 lane 复用的 Bearer **值**与它的**来源**。
///
/// 收成一个结构而不是两个参数：`run_tui_cmd` 的实参已经贴着 clippy 的 `too_many_arguments`
/// 上限，而这两项本就是一件事（「连这台 serve 带什么凭据」）。
#[derive(Clone, Copy)]
pub(crate) struct TuiBearer<'a> {
    /// Web API Bearer（`None` / 空串 = 不带）。
    pub(crate) token: &'a str,
    /// 上面那份 Bearer 是哪来的（设置面板「连接」栏只报来源）。
    pub(crate) source: BearerSource,
}

pub(crate) async fn run_tui_cmd(
    client: Option<&ServeClient>,
    bearer: TuiBearer<'_>,
    no_probe: bool,
    no_keyring: bool,
    yes: bool,
    overrides: &mut SessionPrefs,
    wiring: TuiWiring<'_>,
) -> Result<()> {
    ensure_tty()?;
    let TuiWiring {
        connect,
        ctl_socket,
        links,
    } = wiring;
    // 连接清单只在 `tui` 子命令生效；文件不存在回落空清单，语法 / 校验错误直接拒绝启动。
    let profiles = crate::tui_connections::load()?;
    // 没有命令行 / 控制面主连接时，第一条 profile 提升为主连接；其余一律是额外 lane。
    let planned = split_profile_lanes(client.is_some(), &profiles);
    let profile_primary = planned
        .primary
        .map(|profile| build_named_client(&profile.api_base, bearer))
        .transpose()?;
    let primary = client.or(profile_primary.as_ref());
    let primary_name = primary_lane_name(client.is_some(), links.primary_name(), &planned);
    let crate::tui_profiles::ProfileLaneExtras {
        mut extras,
        prefs: lane_prefs,
    } = profile_lanes(&planned, overrides, bearer)?;
    // 已约定的固定顺序：profile（文件顺序）→ `--lane` 余项 → `--connect`。
    extras.extend(build_extra_lanes(connect, &links.extras, bearer)?);
    // 控制面 socket：显式 `--ctl-socket` 优先、否则默认路径存在才启用。
    let ctl_arg = ctl_socket;
    let ctl_socket = crate::serve::resolve_socket_arg(ctl_arg);
    // 命令行层面的错误先拒绝：lane 数量超限、名字重复都与 serve 是否活着无关，
    // 放到健康探测之后只会让人看到「连不上」而不是「你参数写重了」。
    //
    // 无主连接 + 无额外 lane + 无控制面：照样进未连接界面 —— 那块屏里还剩
    // `/lane attach-url`（不经 ctl 就够用）。「没地址就别启动」的判据只在
    // `resolve_startup_links` 里有一处（非 `tui` 子命令），这里不再重复。
    tui_mode::check_lane_capacity(extras.len() + primary.iter().count())?;
    // 主 lane 名字：`--lane` / `--from-ctl` 命中时已经知道，只有 `--api-base` 才要反查；
    // profile 提升上来的那条名字来自文件。
    let lanes = assemble_lanes(primary, primary_name.as_deref(), &extras, ctl_arg)?;
    // 没有主连接时无 `/health` 可探（未连接界面里的 attach 各自探自己的）。
    // 命令行主连接连不上仍然直接失败；profile 的逐条探测只提示，不阻塞其它 lane。
    if let Some(client) = client {
        maybe_probe(client, no_probe).await?;
    }
    let probe_targets = profile_probe_targets(&planned, profile_primary.as_ref(), &extras);
    probe_profile_lanes(&probe_targets, no_probe).await;
    tui_mode::run_tui(
        &lanes,
        (bearer.token, bearer.source),
        overrides,
        &lane_prefs,
        yes,
        no_keyring,
        ctl_socket.as_deref(),
    )
    .await
}

/// 主 lane 名字：已有命令行 / 控制面主连接时沿用链路里的名字；否则取被提升 profile 的。
///
/// 单独成函数只为 `run_tui_cmd` 的 CCN（`lizard` 对 >10 零容忍）。返回 owned 是为了
/// 不把 `links` 与 `profiles` 两个不同来源的借用期纠缠进 `assemble_lanes` 的签名。
fn primary_lane_name(
    has_primary: bool,
    link_name: Option<&str>,
    planned: &crate::tui_profiles::ProfileLanes<'_>,
) -> Option<String> {
    if has_primary {
        link_name.map(str::to_string)
    } else {
        planned.primary.map(|profile| profile.name.clone())
    }
}

/// 额外 lane：`--lane` 里第一条之外的那些 + `--connect name=url`，共用启动时那份 Bearer。
///
/// 抽成函数只为 `run_tui_cmd` 的 CCN（`lizard` 对 >10 零容忍）；它本身没有任何分支
/// 之外的耦合 —— 地址解析、client 构造、错误直上都在这里收口。
pub(crate) fn build_extra_lanes(
    connect: &[String],
    named: &[StartupLink],
    bearer: TuiBearer<'_>,
) -> Result<Vec<(String, ServeClient)>> {
    let mut extras: Vec<(String, ServeClient)> = Vec::with_capacity(connect.len() + named.len());
    // `--lane` 的条目名字与地址都已确定（ctl 实例名 + 就绪的 base_url）。
    for link in named {
        let name = link.name.clone().unwrap_or_else(|| link.url.clone());
        extras.push((name, build_named_client(&link.url, bearer)?));
    }
    for spec in connect {
        let (name, url) = parse_connect_spec(spec)?;
        extras.push((name, build_named_client(&url, bearer)?));
    }
    Ok(extras)
}

/// 用启动时那份 Bearer 建一条已命名 lane 的 client。
pub(crate) fn build_named_client(url: &str, bearer: TuiBearer<'_>) -> Result<ServeClient> {
    let cfg = ConnectionConfig::new(url.to_string(), bearer.token.to_string())
        .with_bearer_source(bearer.source);
    Ok(ServeClient::new(cfg)?)
}

/// 启动时确定的一条连接。
#[derive(Debug)]
pub(crate) struct StartupLink {
    /// 已知的 lane 名字（`--lane` 命中的 ctl 实例名、或 `--from-ctl` 挑到的那条）。
    ///
    /// `None` 只出现在 `--api-base`：那条地址没有声明名，要由
    /// `serve::ctl::primary_binding` 按 `base_url` 反查（反查不到叫 `local`）。
    pub(crate) name: Option<String>,
    /// serve 根地址。
    pub(crate) url: String,
}

/// 启动期解析出来的连接集合：主连接 + `--lane` 里第一条之外的额外 lane。
///
/// 两者都为空 = 未连接界面（只有 `tui` 允许）。
#[derive(Debug, Default)]
pub(crate) struct StartupLinks {
    /// 主连接（`tui` 的第一条 lane）。
    pub(crate) primary: Option<StartupLink>,
    /// `--lane` 里除第一条之外命中的那些，保持命令行顺序。
    pub(crate) extras: Vec<StartupLink>,
}

impl StartupLinks {
    /// 主连接的地址（`chat` / `repl` / `connect` 只用这一个）。
    pub(crate) fn primary_url(&self) -> Option<&str> {
        self.primary.as_ref().map(|l| l.url.as_str())
    }

    /// 主连接已知的名字；`None` = 要按 `base_url` 反查。
    pub(crate) fn primary_name(&self) -> Option<&str> {
        self.primary.as_ref().and_then(|l| l.name.as_deref())
    }
}

/// 装配 `run_tui` 的 lane 列表：主连接（**可能有、也可能没有**）在前，额外 lane 依次追加。
///
/// `primary_name` 已知时直接用（`--lane` / `--from-ctl` 命中的实例名，不必再问一次控制面）；
/// 未知时按 `base_url` 反查（`--api-base`，见 `serve::ctl::primary_binding`，反查不到叫
/// `local`）。没有主连接时列表可能为空 —— 那就是未连接界面。
///
/// 名字必须唯一：`--lane` / `--connect` / `--api-base` 反查共用一个命名空间，重复即报错
/// （见 [`reject_duplicate_names`]）。
pub(crate) fn assemble_lanes<'a>(
    client: Option<&'a ServeClient>,
    primary_name: Option<&str>,
    extras: &'a [(String, ServeClient)],
    ctl_arg: Option<&str>,
) -> Result<Vec<(String, &'a ServeClient)>> {
    let mut lanes: Vec<(String, &'a ServeClient)> = Vec::with_capacity(extras.len() + 1);
    if let Some(client) = client {
        let primary = match primary_name {
            Some(name) => name.to_string(),
            None => crate::serve::primary_binding(ctl_arg, &client.config().api_base).1,
        };
        lanes.push((primary, client));
    }
    for (name, c) in extras {
        lanes.push((name.clone(), c));
    }
    reject_duplicate_names(&lanes)?;
    reject_duplicate_bases(&lanes)?;
    Ok(lanes)
}

/// 名字必须唯一，重复就在启动时**报错**而不是静默去重。
///
/// 去重要挑一条丢掉，而丢哪条取决于命令行顺序 —— 用户看到的「我连的是哪一条」就变成了
/// 一个他无法从命令行读出来的事实。报错则把选择权还给他：改名，或者去掉一条。
///
/// 命名空间是**共用**的：`--lane work`、`--connect work=<url>`、以及 `--api-base` 按
/// `base_url` 反查出来的实例名，最终都落在同一份 lane 列表上。
fn reject_duplicate_names(lanes: &[(String, &ServeClient)]) -> Result<()> {
    let mut seen: Vec<&str> = Vec::with_capacity(lanes.len());
    for (name, _) in lanes {
        if seen.contains(&name.as_str()) {
            bail!(
                "lane 名字重复：`{name}` 出现了不止一次。每条 lane 的名字必须唯一（`--lane` / \
                 `--connect` / `--api-base` 反查共用一个命名空间），请改名或去掉一条"
            );
        }
        seen.push(name.as_str());
    }
    Ok(())
}

/// 启动时确定连哪些 serve。
///
/// 来源与优先级：显式 `--api-base` / `CRABMATE_API_BASE` → `--lane <名字>`（可重复，按顺序）
/// → `--from-ctl` 取第一条可连实例 → 未连接界面。
///
/// `--api-base` 与后面两个的关系取决于它的**来源**（见 [`pick_api_base`]）：命令行显式给的
/// 压过 ctl 查询，只来自 `CRABMATE_API_BASE` 的让位给 `--lane` / `--from-ctl`。
///
/// **没有控制面不是失败**：`--lane` / `--from-ctl` 都只是「顺手替我挑几条」，而那块屏里的
/// `/lane attach-url` 本来就不经 ctl —— 单机、没装 `crabmatectl` 的机器同样得能起来
/// （否则「不设置 `--api-base` 也能启动」只在装了控制面的场景成立）。
pub(crate) fn resolve_startup_links(
    api_base: Option<&str>,
    api_base_from_cli: bool,
    is_tui: bool,
    from_ctl: bool,
    lanes: &[String],
    ctl_socket: Option<&str>,
) -> Result<StartupLinks> {
    // 空白名字视同没给：`--lane " "` 不该变成一次「查一个叫空格的实例」。
    let lanes = trim_lanes(lanes);
    let wants_ctl = from_ctl || !lanes.is_empty();
    if let Some(base) = pick_api_base(api_base, api_base_from_cli, wants_ctl) {
        // 命令行地址定了主连接，`--lane` 就没有位置了 —— 它们只负责「挑哪一条」，
        // 不会变成「外加几条连接」（那是 `--connect` 的活）。提示已在 pick_api_base 打过。
        return Ok(StartupLinks {
            primary: Some(StartupLink {
                name: None,
                url: base,
            }),
            extras: Vec::new(),
        });
    }
    // 只有 `tui` 允许「先起来、后连接」；其余子命令仍必须有地址。
    if !is_tui {
        bail!("missing --api-base / CRABMATE_API_BASE (absolute http(s) URL to crabmate serve)");
    }
    if wants_ctl {
        // 两个开关都给了要把选择说出来：静默丢弃 `--from-ctl` 会让人以为「`--lane` 查不到
        // 时会回退到第一条就绪的那支」，而这里**不回退** —— 回退会让「连的是哪一条」取决于
        // 控制面此刻的排列顺序，正是这个参数想避免的不确定。
        if from_ctl && !lanes.is_empty() {
            eprintln!("[crabmate-tui] --lane 与 --from-ctl 同时给出：以 --lane 为准");
        }
        match crate::serve::resolve_socket_arg(ctl_socket) {
            Some(socket) => return Ok(links_from_ctl(&socket, &lanes)),
            None => eprintln!("{}", ctl_off_note(!lanes.is_empty())),
        }
    }
    Ok(StartupLinks::default())
}

/// 去掉空白名字，保持顺序。
fn trim_lanes(lanes: &[String]) -> Vec<&str> {
    lanes
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect()
}

/// `--api-base` 与 ctl 查询谁赢：`Some(base)` = 用这个地址，`None` = 该去问控制面。
///
/// 三条规则，按「用户此刻的意图」排：
/// 1. 命令行显式 `--api-base` 压过 `--lane` / `--from-ctl`（他刚在命令行说了地址）；
/// 2. 只有 `CRABMATE_API_BASE` 时**让位**给 `--lane` / `--from-ctl` —— 环境变量是这台
///    机器的默认配置，不是这次的选择。反过来（env 赢）会让「设了该变量的机器上 `--lane`
///    永远不生效」，而设它的人往往想不起来还有这个变量；
/// 3. 没要问 ctl 时照旧用地址。
fn pick_api_base(
    api_base: Option<&str>,
    api_base_from_cli: bool,
    wants_ctl: bool,
) -> Option<String> {
    let base = api_base.map(str::trim).filter(|s| !s.is_empty())?;
    if wants_ctl && !api_base_from_cli {
        eprintln!(
            "[crabmate-tui] --lane / --from-ctl 优先于环境变量 CRABMATE_API_BASE（环境变量不算显式选择）"
        );
        return None;
    }
    if wants_ctl {
        eprintln!("[crabmate-tui] --api-base 与 --from-ctl/--lane 同时给出：以 --api-base 为准");
    }
    Some(base.to_string())
}

/// 问一次控制面：给了名字就逐条按名字挑，否则挑第一条可连实例。
///
/// 两条来源共用**同一次**只读 `list`（`--lane work --lane other` 不会查询两遍）；
/// 取不到**都不是**启动失败：进未连接界面比退出去更能说明现状（`/lane` 会把每条实例的
/// 观测态与 `last_error` 摆出来）。
fn links_from_ctl(socket: &std::path::Path, lanes: &[&str]) -> StartupLinks {
    let items = match crate::serve::list_instances(socket) {
        Ok(items) => items,
        Err(e) => {
            let what = if lanes.is_empty() {
                "--from-ctl"
            } else {
                "--lane"
            };
            eprintln!(
                "[crabmate-tui] {what} 查询控制面失败：{}；进入未连接界面",
                e.user_message()
            );
            return StartupLinks::default();
        }
    };
    if lanes.is_empty() {
        links_from_first_ready(&items)
    } else {
        links_from_named(&items, lanes)
    }
}

/// `--from-ctl`：取第一条可连实例。
fn links_from_first_ready(items: &[CtlInstance]) -> StartupLinks {
    match crate::serve::first_ready_base_url(items) {
        Some((name, url)) => {
            eprintln!("[crabmate-tui] --from-ctl：主连接用 ctl 实例 `{name}`（{url}）");
            StartupLinks {
                primary: Some(StartupLink {
                    name: Some(name),
                    url,
                }),
                extras: Vec::new(),
            }
        }
        None => {
            eprintln!(
                "[crabmate-tui] --from-ctl：控制面里没有可连实例，进入未连接界面（`/lane` 看状态）"
            );
            StartupLinks::default()
        }
    }
}

/// `--lane <名字>`（可重复）：按命令行顺序逐条判读，**第一条成功的**作主连接，其余作额外 lane。
///
/// 判读复用 `crabmate-client-api::ctl::lane_readiness` —— 与 `/lane attach` 完全同一口径
/// （`enabled = false` 先于 `observed`、`stale` 不算就绪、失败原因优先用 Server 的
/// `last_error`），否则启动期与运行期会各说一套。
///
/// 某条取不到只报一句并跳过：`--lane a --lane b` 里 `a` 写错了，不该把 `b` 也拖下水。
/// 全部失败时才落回未连接界面。
fn links_from_named(items: &[CtlInstance], lanes: &[&str]) -> StartupLinks {
    let mut links = StartupLinks::default();
    for name in lanes {
        match lane_readiness(items, name) {
            LaneReadiness::Ready(url) => {
                let role = if links.primary.is_none() {
                    "主连接用"
                } else {
                    "额外 lane 用"
                };
                eprintln!("[crabmate-tui] --lane：{role} ctl 实例 `{name}`（{url}）");
                let link = StartupLink {
                    name: Some((*name).to_string()),
                    url,
                };
                if links.primary.is_none() {
                    links.primary = Some(link);
                } else {
                    links.extras.push(link);
                }
            }
            other => eprintln!(
                "[crabmate-tui] --lane {name}：{}；跳过这条",
                lane_note(name, &other, items)
            ),
        }
    }
    if links.primary.is_none() {
        eprintln!("[crabmate-tui] --lane：没有可连的实例，进入未连接界面（`/lane` 看状态）");
    }
    links
}

/// `--lane` 取不到地址时那句话：把「为什么」和「下一步」写清，别让人以为参数写错了。
///
/// 名字不存在时**列出控制面现有的名字** —— 这个参数的全部价值就是不用记东西，
/// 只报一句「不存在」等于让人回去翻 `instances.toml` 或 `crabmatectl list`。
fn lane_note(name: &str, readiness: &LaneReadiness, items: &[CtlInstance]) -> String {
    match readiness {
        // 调用点已单独处理 `Ready`；这里给一句自洽的话，免得将来多一个调用点就变成 panic。
        LaneReadiness::Ready(url) => format!("已就绪：{url}"),
        LaneReadiness::Pending => format!(
            "还没就绪（`starting` / `stale`）；`/ctl` 可复查，就绪后再 `/lane attach {name}`"
        ),
        LaneReadiness::Failed(why) => why.clone(),
        LaneReadiness::Missing => format!("控制面里没有这个实例；{}", known_names(items)),
    }
}

/// 控制面没启用时那句话：只提用户**真正给出**的那个参数。
///
/// 写成一条同时点名两个的提示（早先的 `--lane / --from-ctl`）会让只给了 `--from-ctl`
/// 的人先读到一个自己没写的参数名，然后在自己的命令行里找它。
fn ctl_off_note(named: bool) -> &'static str {
    if named {
        "[crabmate-tui] --lane 需要控制面：未启用；进入未连接界面（`/lane attach-url` 仍可直连）"
    } else {
        "[crabmate-tui] --from-ctl 需要控制面：未启用；进入未连接界面（`/lane attach-url` 仍可直连）"
    }
}

/// 名字列表最多列几个。
///
/// 控制面里的声明数不受 `MAX_LANES` 约束（那是**连着的** lane 上限），十几个项目很常见；
/// 全列出来会把「没有这个实例」冲成一行四五百字符、在窄终端里折成五行。
const KNOWN_NAMES_MAX: usize = 8;

/// 控制面里现有的实例名 —— `--lane` 写错名字时唯一的补救线索。
///
/// 超出 [`KNOWN_NAMES_MAX`] 时只报前几个加总数：这句提示是拿来扫一眼改名字的，
/// 不是让人逐条读的清单（要看全部有 `crabmatectl list`）。
fn known_names(items: &[CtlInstance]) -> String {
    if items.is_empty() {
        return "控制面里没有任何声明（`instances.toml` 为空；先 `crabmatectl start` 或用 `/lane new`）"
            .to_string();
    }
    let shown: Vec<&str> = items
        .iter()
        .take(KNOWN_NAMES_MAX)
        .map(|i| i.name.as_str())
        .collect();
    if items.len() <= KNOWN_NAMES_MAX {
        return format!("现有：{}", shown.join("、"));
    }
    format!(
        "现有：{} 等 {} 条（`crabmatectl list` 看全部）",
        shown.join("、"),
        items.len()
    )
}

/// 构造主连接。`bearer_source` 由调用方在解析 Bearer 的同一处定下 —— 面板要如实回答
/// 「带了没、哪来的」，值本身逆推不出来。
pub(crate) fn build_client(
    api_base: &str,
    bearer: Option<&str>,
    bearer_source: BearerSource,
) -> Result<ServeClient> {
    let bearer = bearer
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
        .to_string();
    Ok(ServeClient::new(
        ConnectionConfig::new(api_base.to_string(), bearer).with_bearer_source(bearer_source),
    )?)
}

/// 除 `tui` 外的子命令都要求真有主连接：缺 `--api-base` 时 `client` 是 `None`。
///
/// 单独成函数是为了让三个调用点报同一句话：它们各自的 `bail!` 迟早会漂成三种措辞。
pub(crate) fn require_client(client: &Option<ServeClient>) -> Result<&ServeClient> {
    client.as_ref().with_context(
        || "missing --api-base / CRABMATE_API_BASE (absolute http(s) URL to crabmate serve)",
    )
}

#[cfg(test)]
mod tests {
    use super::{
        StartupLinks, assemble_lanes, ctl_off_note, known_names, lane_note, resolve_startup_links,
    };
    use crabmate_client_api::ctl::{CtlInstance, LaneReadiness};

    /// 两条都就绪的实例，`zzz` 在前：任何「取第一条可连」的实现都会先拿到它，
    /// 于是「按名字挑」与「挑第一条」在断言上才分得开。
    const TWIN: &[(&str, &str, &str)] = &[
        ("zzz", "ready", "http://127.0.0.1:9/"),
        ("work", "ready", "http://127.0.0.1:8/"),
    ];

    /// 一条只有名字的实例：其余字段缺省，正是「声明在、状态记录还不在」的形状。
    fn inst(name: &str) -> CtlInstance {
        CtlInstance {
            name: name.to_string(),
            ..CtlInstance::default()
        }
    }

    /// `--lane` 在 clap 里是 `Vec<String>`；测试里用这个少写几句 `.to_string()`。
    fn lanes(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_string()).collect()
    }

    /// 起一个只回一次的假控制面（`list`）。
    ///
    /// `items` 是 `(名字, observed, base_url)`，顺序即 `list` 的返回顺序。
    fn with_fake_ctl<T>(
        items: &[(&str, &str, &str)],
        body: impl FnOnce(&std::path::Path) -> T,
    ) -> T {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let json: Vec<String> = items
            .iter()
            .map(|(name, observed, url)| {
                format!(r#"{{"name":"{name}","observed":"{observed}","base_url":"{url}"}}"#)
            })
            .collect();
        let reply = format!("{{\"ok\":true,\"instances\":[{}]}}\n", json.join(","));

        let dir = std::env::temp_dir().join(format!(
            "crabmate-startup-ctl-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let sock = dir.join("ctl.sock");
        let listener = UnixListener::bind(&sock).expect("绑定 socket");
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            let mut line = String::new();
            BufReader::new(&stream)
                .read_line(&mut line)
                .expect("读请求");
            assert_eq!(line.trim(), r#"{"op":"list"}"#);
            (&stream).write_all(reply.as_bytes()).expect("回包");
        });
        let got = body(&sock);
        handle.join().expect("假控制面线程");
        let _ = std::fs::remove_dir_all(&dir);
        got
    }

    // ---- `--api-base` 与 ctl 的优先级 ----

    /// 命令行显式给了 `--api-base`：压过 `--from-ctl`（并打一句提示，别让它静默失效）。
    #[test]
    fn explicit_api_base_wins_over_from_ctl() {
        let got = resolve_startup_links(Some("http://127.0.0.1:8080"), true, true, true, &[], None)
            .expect("显式地址必然成功");
        assert_eq!(got.primary_url(), Some("http://127.0.0.1:8080"));
        // 空白值不算「给了」。
        let got = resolve_startup_links(Some("   "), true, true, false, &[], None).expect("空态");
        assert_eq!(got.primary_url(), None);
    }

    /// `--lane` 同样输给命令行 `--api-base`，且**不会**变成额外的 lane。
    #[test]
    fn explicit_api_base_wins_over_lane() {
        let got = resolve_startup_links(
            Some("http://127.0.0.1:8080/"),
            true,
            true,
            false,
            &lanes(&["work", "other"]),
            None,
        )
        .expect("显式地址必然成功");
        assert_eq!(got.primary_url(), Some("http://127.0.0.1:8080/"));
        assert!(
            got.extras.is_empty(),
            "命令行地址定了主连接，--lane 没有位置"
        );
    }

    /// 只来自 `CRABMATE_API_BASE` 的地址在**没要求走 ctl** 时照旧生效。
    ///
    /// 这条钉住的是「env 让位」的边界：让位只发生在 `--lane` / `--from-ctl` 真的要用
    /// 控制面的时候，不是把环境变量整个忽略掉。
    #[test]
    fn env_api_base_is_still_used_when_no_ctl_is_asked() {
        let got =
            resolve_startup_links(Some("http://127.0.0.1:6666"), false, true, false, &[], None)
                .expect("没有 ctl 意图就该直接用地址");
        assert_eq!(got.primary_url(), Some("http://127.0.0.1:6666"));
    }

    /// 地址只来自 `CRABMATE_API_BASE` 时，`--lane` **压过**它并连到 ctl 里那条。
    ///
    /// 这是「设了 `CRABMATE_API_BASE` 的机器上 `--lane` 仍可用」的回归测试：让 env 赢
    /// 会让这个参数在那类机器上静默失效，而设了它的人通常想不起来还有这个变量。
    #[test]
    fn api_base_from_env_yields_to_lane() {
        let got = with_fake_ctl(TWIN, |sock| {
            resolve_startup_links(
                Some("http://127.0.0.1:6666"),
                false,
                true,
                false,
                &lanes(&["work"]),
                sock.to_str(),
            )
            .expect("有就绪实例就该成功")
        });
        assert_eq!(got.primary_url(), Some("http://127.0.0.1:8/"));
    }

    // ---- 未连接 / 非法组合 ----

    /// 非 `tui` 子命令没有「未连接界面」这一档：缺地址就是失败。
    #[test]
    fn non_tui_subcommands_still_require_the_address() {
        let err = resolve_startup_links(None, false, false, false, &[], None)
            .expect_err("chat / repl / connect 必须有地址")
            .to_string();
        assert!(err.contains("missing --api-base"), "{err}");
        // `--from-ctl` / `--lane` 只属于 `tui`，救不了它们。
        assert!(resolve_startup_links(None, false, false, true, &[], Some("/tmp/x.sock")).is_err());
        assert!(
            resolve_startup_links(
                None,
                false,
                false,
                false,
                &lanes(&["work"]),
                Some("/tmp/x.sock"),
            )
            .is_err()
        );
    }

    /// **没有控制面也能进未连接界面**：那块屏里的 `/lane attach-url` 不经 ctl。
    ///
    /// 这条是「不设置 `--api-base` 也能启动」的回归测试 —— 早先的实现要求 ctl socket
    /// 存在才允许空态，于是没装 `crabmatectl` 的机器仍然起不来。
    #[test]
    fn tui_without_any_address_enters_the_unconnected_screen() {
        let got = resolve_startup_links(None, false, true, false, &[], None)
            .expect("没有 ctl 不该是启动失败");
        assert_eq!(got.primary_url(), None);
    }

    /// 空白名字视同没给：`--lane "   "` 不该变成一次实例查询 ——
    /// 尤其不该去读默认 socket（那会让这条用例依赖本机是否正跑着 ctl）。
    #[test]
    fn blank_lane_counts_as_not_given() {
        let got = resolve_startup_links(None, false, true, false, &lanes(&["   "]), None)
            .expect("空白名字不是启动失败");
        assert_eq!(got.primary_url(), None);
    }

    /// `--from-ctl` / `--lane` 撞上一个连不上的 socket：说一句，然后进未连接界面 —— 不退出。
    #[test]
    fn ctl_lookups_on_a_dead_socket_fall_into_the_unconnected_screen() {
        let cases: [(bool, Vec<String>); 2] = [(true, Vec::new()), (false, lanes(&["work"]))];
        for (from_ctl, lane_arg) in &cases {
            let got = resolve_startup_links(
                None,
                false,
                true,
                *from_ctl,
                lane_arg,
                Some("/tmp/crabmate-no-such.sock"),
            )
            .expect("ctl 连不上不是启动失败");
            assert_eq!(got.primary_url(), None, "from_ctl={from_ctl}");
            assert!(got.extras.is_empty());
        }
    }

    // ---- 多条 `--lane` ----

    /// 多条 `--lane`：按命令行顺序连，第一条成功的作主连接，其余作额外 lane。
    #[test]
    fn repeated_lanes_connect_in_order() {
        let got = with_fake_ctl(TWIN, |sock| {
            resolve_startup_links(
                None,
                false,
                true,
                false,
                &lanes(&["work", "zzz"]),
                sock.to_str(),
            )
            .expect("两条都该连上")
        });
        assert_eq!(got.primary_url(), Some("http://127.0.0.1:8/"));
        assert_eq!(
            got.extras
                .iter()
                .map(|l| (l.name.as_deref(), l.url.as_str()))
                .collect::<Vec<_>>(),
            vec![(Some("zzz"), "http://127.0.0.1:9/")]
        );
    }

    /// 一条写错不该拖累其余：跳过后，后面那条成为主连接。
    #[test]
    fn a_failed_lane_is_skipped_not_fatal() {
        let got = with_fake_ctl(TWIN, |sock| {
            resolve_startup_links(
                None,
                false,
                true,
                false,
                &lanes(&["nosuch", "work"]),
                sock.to_str(),
            )
            .expect("剩下的那条仍该连上")
        });
        assert_eq!(got.primary_url(), Some("http://127.0.0.1:8/"));
        assert!(got.extras.is_empty());
    }

    /// 全部失败才落回未连接界面。
    #[test]
    fn all_lanes_failing_enters_the_unconnected_screen() {
        let got = with_fake_ctl(TWIN, |sock| {
            resolve_startup_links(
                None,
                false,
                true,
                false,
                &lanes(&["nosuch", "alsonot"]),
                sock.to_str(),
            )
            .expect("全失败也只是一句提示")
        });
        assert_eq!(got.primary_url(), None);
        assert!(got.extras.is_empty());
    }

    /// `--lane` 与 `--from-ctl` 同时给出时**取 `--lane`**，不回退到「第一条就绪」。
    ///
    /// 假控制面里 `zzz` 排第一且 `ready`：若 `--from-ctl` 抢先，这里拿到的是 `zzz`
    /// 的地址，测试立刻红。不回退是有意的 —— 那会让「连的是哪一条」取决于控制面
    /// 此刻的排列顺序，正是这个参数要避免的不确定。
    #[test]
    fn lane_wins_over_from_ctl_when_both_are_given() {
        let got = with_fake_ctl(TWIN, |sock| {
            resolve_startup_links(None, false, true, true, &lanes(&["work"]), sock.to_str())
                .expect("有就绪实例就该成功")
        });
        assert_eq!(got.primary_url(), Some("http://127.0.0.1:8/"));
    }

    /// 主连接的名字在 `--lane` 命中时就是实例名，**不再**二次反查控制面。
    #[test]
    fn a_named_lane_carries_its_name_before_any_lookup() {
        let got = with_fake_ctl(TWIN, |sock| {
            resolve_startup_links(None, false, true, false, &lanes(&["work"]), sock.to_str())
                .expect("有就绪实例就该成功")
        });
        assert_eq!(got.primary_name(), Some("work"));
    }

    /// `--api-base` 的主连接没有名字：交给 `assemble_lanes` 按 `base_url` 反查。
    #[test]
    fn an_api_base_primary_has_no_name_yet() {
        let got =
            resolve_startup_links(Some("http://127.0.0.1:8080"), true, true, false, &[], None)
                .expect("显式地址必然成功");
        assert_eq!(got.primary_name(), None);
    }

    // ---- 纯文案 / 装配 ----

    /// 名字不存在时**列出控制面现有的名字**：`--lane` 的价值就是不用记东西，
    /// 只回一句「不存在」等于让人回去翻 `instances.toml`。
    #[test]
    fn lane_note_lists_existing_names_when_missing() {
        let items = [inst("alpha"), inst("beta")];
        let note = lane_note("gamma", &LaneReadiness::Missing, &items);
        assert!(note.contains("没有这个实例"), "{note}");
        assert!(note.contains("alpha"), "{note}");
        assert!(note.contains("beta"), "{note}");
    }

    /// 控制面里一条声明都没有：说清下一步，而不是只报「不存在」。
    #[test]
    fn known_names_says_so_when_there_is_no_declaration() {
        let note = known_names(&[]);
        assert!(note.contains("没有任何声明"), "{note}");
    }

    /// 声明很多时只列前几条再报总数：这句提示是拿来改名字的，
    /// 全列出来会铺成一行四五百字符、在窄终端折成五行，重点反而找不到。
    #[test]
    fn known_names_caps_a_long_list() {
        let items: Vec<CtlInstance> = (0..20).map(|i| inst(&format!("p{i:02}"))).collect();
        let note = known_names(&items);
        assert!(note.contains("p00"), "{note}");
        assert!(note.contains("p07"), "{note}");
        assert!(!note.contains("p08"), "{note}");
        assert!(note.contains("20 条"), "{note}");
    }

    /// 控制面未启用时的提示只提用户**真正给出**的那个参数 —— 只给了 `--from-ctl`
    /// 的人不该在自己的命令行里找一个没写过的 `--lane`。
    #[test]
    fn ctl_off_note_names_only_the_flag_that_was_given() {
        assert!(ctl_off_note(true).contains("--lane"));
        assert!(ctl_off_note(false).contains("--from-ctl"));
        assert!(
            !ctl_off_note(false).contains("--lane"),
            "{}",
            ctl_off_note(false)
        );
    }

    /// 没就绪指向 `/lane attach`：等是可以的，参数并没有写错。
    #[test]
    fn lane_note_pending_points_at_attach() {
        let note = lane_note("work", &LaneReadiness::Pending, &[inst("work")]);
        assert!(note.contains("还没就绪"), "{note}");
        assert!(note.contains("/lane attach work"), "{note}");
    }

    /// 失败原因逐字透传 `lane_readiness` 的判定文案（`enabled = false` 的回路也走这里）。
    #[test]
    fn lane_note_passes_the_reason_through() {
        let why = "实例 work 的声明已关闭（enabled = false）：先 `/lane open work`";
        assert_eq!(
            lane_note("work", &LaneReadiness::Failed(why.to_string()), &[]),
            why
        );
    }

    /// 建一条只用来占位的 client（`assemble_lanes` 只读它的 `api_base`）。
    fn client_at(url: &str) -> super::ServeClient {
        super::build_client(
            url,
            None,
            crate::shell_keyring::bearer_source(None, Some("")),
        )
        .expect("建 client")
    }

    /// 没有主连接时 lane 列表就是空的 —— 那正是未连接界面的判据。
    #[test]
    fn assemble_lanes_without_a_primary_is_empty() {
        let lanes = assemble_lanes(None, None, &[], None).expect("空列表不该报错");
        assert!(lanes.is_empty());
    }

    /// 已知名字时 `assemble_lanes` 直接用，不再问控制面（`ctl_arg = None` 也不会回落 `local`）。
    #[test]
    fn a_known_primary_name_skips_the_lookup() {
        let client = client_at("http://127.0.0.1:8/");
        let lanes =
            assemble_lanes(Some(&client), Some("work"), &[], None).expect("已知名字不该报错");
        assert_eq!(lanes.len(), 1);
        assert_eq!(lanes[0].0, "work");
    }

    /// 同名**报错**而不是静默去重：去重要挑一条丢，而丢哪条取决于命令行顺序，
    /// 于是「我连的是哪一条」变成一个无法从命令行读出来的事实。
    #[test]
    fn duplicate_lane_names_are_rejected() {
        let extras = vec![
            ("work".to_string(), client_at("http://127.0.0.1:8/")),
            ("work".to_string(), client_at("http://127.0.0.1:7/")),
        ];
        let err = assemble_lanes(None, None, &extras, None)
            .expect_err("同名必须报错")
            .to_string();
        assert!(err.contains("lane 名字重复"), "{err}");
        assert!(err.contains("work"), "{err}");
    }

    /// 主连接与额外 lane 也共用一个命名空间：`--lane work` + `--connect work=…` 要报错。
    #[test]
    fn a_primary_clashing_with_an_extra_is_rejected() {
        let primary = client_at("http://127.0.0.1:8/");
        let extras = vec![("work".to_string(), client_at("http://127.0.0.1:7/"))];
        let err = assemble_lanes(Some(&primary), Some("work"), &extras, None)
            .expect_err("主 lane 与额外 lane 同名必须报错")
            .to_string();
        assert!(err.contains("lane 名字重复"), "{err}");
    }

    /// 名字互不相同时照常装配，顺序保持「主连接在前」。
    #[test]
    fn distinct_names_pass() {
        let primary = client_at("http://127.0.0.1:8/");
        let extras = vec![("other".to_string(), client_at("http://127.0.0.1:7/"))];
        let lanes = assemble_lanes(Some(&primary), Some("work"), &extras, None).expect("不该报错");
        assert_eq!(
            lanes.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            vec!["work", "other"]
        );
    }

    /// `StartupLinks::default()` 就是「未连接界面」：两个字段都空。
    #[test]
    fn default_links_are_the_unconnected_screen() {
        let links = StartupLinks::default();
        assert_eq!(links.primary_url(), None);
        assert_eq!(links.primary_name(), None);
        assert!(links.extras.is_empty());
    }
}
