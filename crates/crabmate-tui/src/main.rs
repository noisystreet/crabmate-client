//! `crabmate-tui`：连接远程 `crabmate serve` 的终端客户端（P3：chat / repl / 斜杠）。

mod approval_tty;
mod connect_spec;
mod conv_export;
mod serve;
mod shell_keyring;
mod slash;
mod startup;
mod tool_row;
mod tui_connections;
mod tui_mode;
mod tui_profiles;
mod tui_wiring;
mod turn;
mod workspace_path;

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use crate::serve::{
    ApprovalDecision, ApprovalGate, AutoAllowOnce, ChatStreamOutcome, ClientLlm,
    CommandApprovalData, ServeClient, StreamResume, TermError,
};
use anyhow::{Context, Result, bail};
use clap::parser::ValueSource;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use crabmate_client_api::secrets::SecretSlot;
use crabmate_client_api::session_mode::is_known_mode;
use crabmate_client_api::slash_heads::Head;
use reedline::{DefaultPrompt, DefaultPromptSegment, Reedline, Signal};

use crate::approval_tty::TtyApprovalGate;
use crate::slash::{handle_control_slash, is_control_slash, repl_pre_turn_head};
use crate::tui_wiring::TuiWiring;
use crate::turn::{TurnPrefs, run_turn};

#[derive(Debug, Parser)]
#[command(
    name = "crabmate-tui",
    about = "CrabMate remote terminal client (connects to crabmate serve via HTTP/SSE)",
    version
)]
struct Cli {
    /// Absolute serve root URL (e.g. http://127.0.0.1:8080).
    #[arg(
        long = "api-base",
        env = "CRABMATE_API_BASE",
        global = true,
        hide_env_values = true
    )]
    api_base: Option<String>,

    /// Web API Bearer (`CM_WEB_API_BEARER_TOKEN` on serve). Not the model API_KEY.
    ///
    /// `hide_env_values`：`--help` 默认会把 `env = "..."` 那个变量的**实际值**回显出来，
    /// 而这里（和 `CM_API_KEY`）带的是真凭据——一次 `--help` 截屏或贴进 issue 就等于
    /// 泄露可重放的 token。只隐藏值、保留变量名，用户仍能看出该设哪个环境变量。
    #[arg(
        long = "bearer",
        env = "CM_WEB_API_BEARER_TOKEN",
        global = true,
        hide_env_values = true
    )]
    bearer: Option<String>,

    /// 随每轮 chat 发送的 `client_llm.api_key`（同 WASM UI「设置 → API 密钥」；
    /// 供 serve 无服务端模型 `API_KEY` 时使用，如 bearer 模式个人云）。
    #[arg(
        long = "llm-api-key",
        env = "CM_API_KEY",
        global = true,
        hide_env_values = true
    )]
    llm_api_key: Option<String>,

    /// 模型名覆盖 → `client_llm.model`。
    #[arg(
        long = "llm-model",
        env = "CM_MODEL",
        global = true,
        hide_env_values = true
    )]
    llm_model: Option<String>,

    /// 模型供应商 base URL 覆盖 → `client_llm.api_base`。
    #[arg(
        long = "llm-api-base",
        env = "CM_API_BASE",
        global = true,
        hide_env_values = true
    )]
    llm_api_base: Option<String>,

    /// 不回退读取桌面壳已保存的钥匙串（默认：`--bearer` / `--llm-api-key` 缺省时回退）。
    #[arg(long = "no-keyring", global = true)]
    no_keyring: bool,

    /// Auto-approve non-allowlisted commands (`allow_once`). Dangerous.
    #[arg(long = "yes", global = true)]
    yes: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Probe `GET /health`.
    Connect,
    /// One-shot chat via `POST /chat/stream` (assistant text on stdout).
    Chat {
        /// User message. If omitted, read stdin.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        message: Vec<String>,
        /// Optional conversation id for continuation.
        #[arg(long = "conversation-id")]
        conversation_id: Option<String>,
        /// Skip `/health` probe before chat.
        #[arg(long = "no-probe")]
        no_probe: bool,
    },
    /// Interactive REPL (reedline); keeps `conversation_id` across turns.
    Repl {
        /// Optional conversation id to resume.
        #[arg(long = "conversation-id")]
        conversation_id: Option<String>,
        /// Skip `/health` probe before first turn.
        #[arg(long = "no-probe")]
        no_probe: bool,
    },
    /// Full-screen TUI (ratatui): status bar + streaming transcript + input bar.
    Tui {
        /// Skip `/health` probe before first turn.
        #[arg(long = "no-probe")]
        no_probe: bool,
        /// 额外连接，可重复：`--connect <name>=<url>`。
        ///
        /// 主连接仍是 `--api-base`，它恒为第一条 lane；这里每个 `name=url` 追加一条。
        /// bearer 复用主连接的（一人一机多项目通常同一个 key）。
        #[arg(long = "connect", value_name = "NAME=URL")]
        connect: Vec<String>,
        /// `--ctl-socket <path>`：`crabmatectl` 控制面 unix socket（`/ctl` 用；省略则用
        /// 默认路径 `$XDG_RUNTIME_DIR/crabmate/ctl.sock`，仅当它存在才启用）。不监听 TCP。
        #[arg(long = "ctl-socket", value_name = "PATH")]
        ctl_socket: Option<String>,
        /// 启动时从控制面取第一条**可连**实例当主连接（免去手抄 `--api-base`）。
        ///
        /// 查询失败 / 一条都没就绪时**不**退出，而是进入未连接界面：那里 `/lane` 能
        /// 看清控制面到底说了什么，再 `/lane attach <name>` 连上。
        #[arg(long = "from-ctl")]
        from_ctl: bool,
        /// 启动时连控制面里**指定名字**的实例（免去手抄 `--api-base`）。
        ///
        /// **可重复**：按给出顺序尝试，第一条成功的作主连接，其余作为额外 lane；
        /// 某条取不到地址只报一句并跳过（全部失败才进未连接界面）。名字写错时会把
        /// 控制面现有的名字列出来；没就绪 / 声明已关闭不阻塞启动（要等就起来后
        /// `/lane attach <name>`）。
        ///
        /// 与 `--connect` 不冲突：`--lane` 只认控制面声明过的实例，`--connect` 连手打地址。
        #[arg(long = "lane", value_name = "NAME")]
        lane: Vec<String>,
    },
    /// Probe terminal pixel-graphics support (kitty / sixel / iTerm2 / half-block); no network.
    ///
    /// Environment variables only: no escape-sequence query, no serve connection, no `--api-base`.
    Caps,
}

enum AnyApprovalGate {
    Auto(AutoAllowOnce),
    Tty(TtyApprovalGate),
}

/// 最近一次「serve 侧仍在跑但本端断开」的回合断点（供 `/resume` 续流）。
struct ResumePoint {
    message: String,
    conversation_id: Option<String>,
    job_id: u64,
    after_seq: u64,
}

/// repl 会话内可变的偏好：`client_llm` 覆盖（model/api_base/api_key）+ agent role + session mode。
/// chat 一次性用 `prefs()` 派生；空白值在发送层自动省略。
///
/// `Clone` 用于 TUI 多 lane：每条 lane 持有自己的一份覆盖（`/model` 只影响当前 lane）。
#[derive(Clone)]
struct SessionPrefs {
    api_key: Option<String>,
    model: Option<String>,
    api_base: Option<String>,
    agent_role: Option<String>,
    session_mode: Option<String>,
    /// `/perm <level>` 设置的权限等级意图；`None` = 不表达意图（沿用会话持久值）。
    permission_level: Option<String>,
    /// 状态栏 `think` 开关点出来的思考模式意图（`on` / `off`）；`None` = 不表达意图
    /// （沿用 user-data 已存值）。落盘回包一到就清掉，见 `tui_mode::status_thinking`。
    thinking: Option<String>,
}

impl SessionPrefs {
    fn from_options(
        api_key: Option<String>,
        model: Option<String>,
        api_base: Option<String>,
    ) -> Self {
        Self {
            api_key,
            model,
            api_base,
            agent_role: None,
            session_mode: None,
            permission_level: None,
            thinking: None,
        }
    }

    /// 有任一非空字段时生成随本轮发送的 `client_llm`（空白值不发送）。
    fn client_llm(&self) -> Option<ClientLlm<'_>> {
        client_llm_overrides(
            self.api_key.as_deref(),
            self.model.as_deref(),
            self.api_base.as_deref(),
        )
    }

    /// 随本轮发送的完整偏好（client_llm + agent_role + session_mode + permission_level）。
    fn prefs(&self) -> TurnPrefs<'_> {
        TurnPrefs {
            client_llm: self.client_llm(),
            agent_role: self.agent_role.as_deref(),
            session_mode: self.session_mode.as_deref(),
            permission_level: self.permission_level.as_deref(),
        }
    }
}

impl ApprovalGate for AnyApprovalGate {
    fn decide(&mut self, req: &CommandApprovalData) -> Result<ApprovalDecision, TermError> {
        match self {
            Self::Auto(g) => g.decide(req),
            Self::Tty(g) => g.decide(req),
        }
    }
}

fn make_gate(yes: bool) -> AnyApprovalGate {
    if yes {
        AnyApprovalGate::Auto(AutoAllowOnce)
    } else {
        AnyApprovalGate::Tty(TtyApprovalGate::new())
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if is_interrupted(&e) {
                return ExitCode::from(130);
            }
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// `--api-base` 是不是**命令行**给的（而不是只有 `CRABMATE_API_BASE`）。
///
/// 这个区别决定 `--lane` / `--from-ctl` 能不能压过它：命令行是用户此刻的意图，
/// 环境变量只是这台机器的默认配置 —— 否则「设了 `CRABMATE_API_BASE` 的机器上
/// `--lane` 永远不生效」，而设了它的人往往根本想不起来还有这个变量。
///
/// `--api-base` 是 `global = true`，用户写在子命令前、后都合法，所以两处都要看。
fn api_base_came_from_cli(matches: &clap::ArgMatches) -> bool {
    let from_cli =
        |m: &clap::ArgMatches| m.value_source("api_base") == Some(ValueSource::CommandLine);
    from_cli(matches) || matches.subcommand_matches("tui").is_some_and(from_cli)
}

async fn run() -> Result<()> {
    // `Cli::parse()` 只给出值，不给出「这个值是哪来的」；而 `--api-base` 的**来源**
    // 决定它能否压过 `--lane`，所以这里走 `get_matches` 再手工转回结构体。
    let matches = Cli::command().get_matches();
    let api_base_from_cli = api_base_came_from_cli(&matches);
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    // `caps` 只读环境变量：必须在 `build_client`（要求 `--api-base`）之前返回，
    // 否则一个纯诊断命令还得先有人告诉它服务端地址。
    if matches!(&cli.command, Commands::Caps) {
        print!(
            "{}",
            tui_mode::term_image::TermImageCaps::probe().describe()
        );
        return Ok(());
    }
    let bearer = shell_keyring::resolve_bearer(cli.bearer.as_deref(), cli.no_keyring);
    // Bearer 的来源与值在同一处定下来：设置面板「连接」栏只报来源（值本身逆推不出
    // 是显式给的、钥匙串来的，还是压根没带），所以不能在构造 `ServeClient` 时才决定。
    let bearer_source =
        shell_keyring::bearer_source(cli.bearer.as_deref(), Some(bearer.as_deref().unwrap_or("")));
    // `tui` 允许**没有主连接**（起来后在未连接界面里 `/lane attach|attach-url`）；
    // 其余子命令仍然必须有 `--api-base`，缺了就在这里失败。子命令那四项在这里取出来，
    // 是为了让 `startup::resolve_startup_links` 不必知道整个 `Cli`。
    let no_lanes: &[String] = &[];
    let (is_tui, from_ctl, lanes, ctl_socket_arg) = match &cli.command {
        Commands::Tui {
            from_ctl,
            lane,
            ctl_socket,
            ..
        } => (true, *from_ctl, lane.as_slice(), ctl_socket.as_deref()),
        _ => (false, false, no_lanes, None),
    };
    let links = startup::resolve_startup_links(
        cli.api_base.as_deref(),
        api_base_from_cli,
        is_tui,
        from_ctl,
        lanes,
        ctl_socket_arg,
    )?;
    let client = match links.primary_url() {
        Some(base) => Some(startup::build_client(
            base,
            bearer.as_deref(),
            bearer_source,
        )?),
        None => None,
    };
    let Cli {
        llm_api_key,
        llm_model,
        llm_api_base,
        no_keyring,
        yes,
        command,
        ..
    } = cli;
    let llm_key = resolve_llm_key(llm_api_key.as_deref(), no_keyring);
    let mut overrides = SessionPrefs::from_options(llm_key, llm_model, llm_api_base);
    match command {
        Commands::Connect => run_connect(startup::require_client(&client)?).await,
        Commands::Chat {
            message,
            conversation_id,
            no_probe,
        } => {
            run_chat(
                startup::require_client(&client)?,
                message,
                conversation_id,
                no_probe,
                yes,
                &overrides,
            )
            .await
        }
        Commands::Repl {
            conversation_id,
            no_probe,
        } => {
            run_repl(
                startup::require_client(&client)?,
                conversation_id,
                no_probe,
                yes,
                &mut overrides,
            )
            .await
        }
        Commands::Tui {
            no_probe,
            connect,
            ctl_socket,
            ..
        } => {
            startup::run_tui_cmd(
                client.as_ref(),
                startup::TuiBearer {
                    token: bearer.as_deref().unwrap_or_default(),
                    source: bearer_source,
                },
                no_probe,
                no_keyring,
                yes,
                &mut overrides,
                TuiWiring {
                    connect: &connect,
                    ctl_socket: ctl_socket.as_deref(),
                    links: &links,
                },
            )
            .await
        }
        // 已在 `run` 开头提前返回（这里只是让 match 穷尽）。
        Commands::Caps => Ok(()),
    }
}

/// 三个 `client_llm` 覆盖中任一非空才构造；全空返回 `None`（不发送 `client_llm` 整块）。
fn client_llm_overrides<'a>(
    api_key: Option<&'a str>,
    model: Option<&'a str>,
    api_base: Option<&'a str>,
) -> Option<ClientLlm<'a>> {
    let llm = ClientLlm {
        api_key,
        model,
        api_base,
    };
    let any = [api_key, model, api_base]
        .into_iter()
        .any(|v| v.is_some_and(|s| !s.trim().is_empty()));
    any.then_some(llm)
}

/// `--llm-api-key` / `CM_API_KEY` 缺省（未提供）时回退读桌面壳钥匙串的 `client_llm` 密钥槽。
fn resolve_llm_key(llm_api_key: Option<&str>, no_keyring: bool) -> Option<String> {
    let fell_back = !no_keyring && llm_api_key.is_none();
    let value = shell_keyring::with_shell_keyring_fallback(llm_api_key, no_keyring, || {
        shell_keyring::keyring_secret(SecretSlot::ClientLlm.keyring_account())
    });
    if fell_back && value.is_some() {
        eprintln!(
            "[crabmate-tui] client_llm API key 未提供，已回退读取桌面壳钥匙串（--no-keyring 可关闭）"
        );
    }
    value
}

async fn run_connect(client: &ServeClient) -> Result<()> {
    client.probe_health().await?;
    println!("ok: {}", client.config().api_base);
    Ok(())
}

async fn run_chat(
    client: &ServeClient,
    message: Vec<String>,
    conversation_id: Option<String>,
    no_probe: bool,
    yes: bool,
    overrides: &SessionPrefs,
) -> Result<()> {
    maybe_probe(client, no_probe).await?;
    let text = resolve_message(message)?;
    if text.trim().is_empty() {
        bail!("empty message");
    }
    let mut gate = make_gate(yes);
    let prefs = overrides.prefs();
    let outcome = run_turn(
        client,
        &text,
        conversation_id.as_deref(),
        prefs,
        None,
        &mut gate,
    )
    .await?;
    // 单轮 chat：Ctrl+C 取消后保持 SIGINT 语义（130），而不是静默 0 退出。
    if outcome.cancelled_by_user {
        return Err(TermError::Interrupted.into());
    }
    finish_turn_stdout(&outcome);
    Ok(())
}

async fn run_repl(
    client: &ServeClient,
    conversation_id: Option<String>,
    no_probe: bool,
    yes: bool,
    overrides: &mut SessionPrefs,
) -> Result<()> {
    ensure_tty()?;
    maybe_probe(client, no_probe).await?;
    print_repl_banner(client, conversation_id.as_deref());
    let mut conversation_id = conversation_id;
    let mut resume: Option<ResumePoint> = None;
    let mut editor = Reedline::create();
    let prompt = DefaultPrompt::new(
        DefaultPromptSegment::Basic("crabmate> ".to_string()),
        DefaultPromptSegment::Empty,
    );
    loop {
        match editor.read_line(&prompt) {
            Ok(Signal::Success(line)) => {
                if !dispatch_repl_line(
                    client,
                    &line,
                    &mut conversation_id,
                    &mut resume,
                    overrides,
                    yes,
                )
                .await?
                {
                    break;
                }
            }
            Ok(other) => {
                // Ctrl+C / Ctrl+D / future Signal variants → clean exit
                let _ = other;
                eprintln!();
                break;
            }
            Err(e) => bail!("reedline: {e}"),
        }
    }
    Ok(())
}

fn ensure_tty() -> Result<()> {
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        return Ok(());
    }
    bail!("repl/tui requires interactive stdin/stdout TTY")
}

fn print_repl_banner(client: &ServeClient, conversation_id: Option<&str>) {
    eprintln!(
        "crabmate-tui repl → {}  (/help · Ctrl+C / Ctrl+D / /quit|/exit)",
        client.config().api_base
    );
    if let Some(cid) = conversation_id {
        eprintln!("conversation_id={cid}");
    }
}

/// 返回 `false` 表示用户请求退出。
async fn dispatch_repl_line(
    client: &ServeClient,
    line: &str,
    conversation_id: &mut Option<String>,
    resume: &mut Option<ResumePoint>,
    overrides: &mut SessionPrefs,
    yes: bool,
) -> Result<bool> {
    let text = line.trim();
    if text.is_empty() {
        return Ok(true);
    }
    // 仅形如 `/resume` `/model` 等控制输入才拦截；普通消息即使首词为 model/resume 也要发给模型。
    match repl_pre_turn_head(text) {
        Some(Head::Resume) => {
            return resume_turn(client, conversation_id, resume, overrides, yes).await;
        }
        Some(Head::Model) => {
            handle_model_slash(text, overrides);
            return Ok(true);
        }
        Some(Head::Mode) => {
            handle_mode_slash(text, overrides);
            return Ok(true);
        }
        Some(Head::Role) => {
            handle_role_slash(text, overrides);
            return Ok(true);
        }
        Some(Head::Perm) => {
            // 与全屏 TUI / Desktop chip 同一语义：先写本地 override（下一条消息即可生效），
            // 有已持久化会话再落盘（`POST /conversation/state`）。
            let level = handle_perm_slash(text, overrides);
            if let (Some(level), Some(cid)) = (level.as_deref(), conversation_id.as_deref()) {
                persist_permission_level(client, cid, level).await;
            }
            return Ok(true);
        }
        _ => {}
    }
    if is_control_slash(text) {
        return match handle_control_slash(client, text, conversation_id).await {
            Ok(keep) => Ok(keep),
            Err(e) => {
                eprintln!("error: {e:#}");
                Ok(true)
            }
        };
    }
    let mut gate = make_gate(yes);
    let prefs = overrides.prefs();
    match run_turn(
        client,
        text,
        conversation_id.as_deref(),
        prefs,
        None,
        &mut gate,
    )
    .await
    {
        Ok(outcome) => {
            after_turn_outcome(&outcome, text, conversation_id, resume);
            finish_turn_stdout(&outcome);
            if let Some(cid) = outcome.conversation_id {
                *conversation_id = Some(cid);
            }
            Ok(true)
        }
        Err(e) if is_interrupted(&e) => Err(e),
        Err(e) => {
            eprintln!("error: {e:#}");
            if capture_resume_point(resume, text, conversation_id.as_deref(), &e) {
                eprintln!("hint: /resume 可续传该回合（serve 端 job 仍在跑时）");
            }
            Ok(true)
        }
    }
}

/// 回合正常返回后的断点处置：Ctrl+C **cancel 未送达**（job 可能仍在跑）时把断点更新为
/// 本回合，允许 `/resume`；其余（正常完成 / cancel 已送达 / 无 job）清空断点。
fn after_turn_outcome(
    outcome: &ChatStreamOutcome,
    text: &str,
    conversation_id: &Option<String>,
    resume: &mut Option<ResumePoint>,
) {
    if cancel_failed_keeps_resume(outcome.cancelled_by_user, outcome.cancel_acknowledged)
        && let Some(job_id) = outcome.job_id
    {
        *resume = Some(ResumePoint {
            message: text.to_string(),
            conversation_id: conversation_id.as_deref().map(str::to_string),
            job_id,
            after_seq: outcome.last_event_id,
        });
        eprintln!("hint: cancel 未送达，job 可能仍在 serve 上跑；可 /resume 续传");
        return;
    }
    *resume = None;
}

/// Ctrl+C 取消请求未送达（cancel 失败）时保留续流点。
fn cancel_failed_keeps_resume(cancelled_by_user: bool, cancel_acknowledged: bool) -> bool {
    cancelled_by_user && !cancel_acknowledged
}

/// `/resume`：用记录的断点重发 `stream_resume:{job_id,after_seq}` 续流。
async fn resume_turn(
    client: &ServeClient,
    conversation_id: &mut Option<String>,
    resume: &mut Option<ResumePoint>,
    overrides: &SessionPrefs,
    yes: bool,
) -> Result<bool> {
    let Some(point) = resume.take() else {
        eprintln!("nothing to resume (上次回合已正常跑完，或从未产生可续断点)");
        return Ok(true);
    };
    let mut gate = make_gate(yes);
    let prefs = overrides.prefs();
    let stream_resume = StreamResume {
        job_id: point.job_id,
        after_seq: point.after_seq,
    };
    match run_turn(
        client,
        &point.message,
        point.conversation_id.as_deref(),
        prefs,
        Some(stream_resume),
        &mut gate,
    )
    .await
    {
        Ok(outcome) => {
            after_turn_outcome(&outcome, &point.message, conversation_id, resume);
            finish_turn_stdout(&outcome);
            if let Some(cid) = outcome.conversation_id {
                *conversation_id = Some(cid);
            }
            Ok(true)
        }
        Err(e) if is_interrupted(&e) => Err(e),
        Err(e) => {
            eprintln!("error: {e:#}");
            if capture_resume_point(resume, &point.message, point.conversation_id.as_deref(), &e) {
                eprintln!("hint: /resume 可再试");
            }
            Ok(true)
        }
    }
}

/// 错误为 `TermError::InterruptedStream`（网络中断但 serve 侧 job 仍在跑）时记录续流点。
fn capture_resume_point(
    resume: &mut Option<ResumePoint>,
    message: &str,
    conversation_id: Option<&str>,
    err: &anyhow::Error,
) -> bool {
    let Some(TermError::InterruptedStream {
        job_id, after_seq, ..
    }) = err.root_cause().downcast_ref::<TermError>()
    else {
        return false;
    };
    *resume = Some(ResumePoint {
        message: message.to_string(),
        conversation_id: conversation_id.map(str::to_string),
        job_id: *job_id,
        after_seq: *after_seq,
    });
    true
}

/// 取斜杠后的参数（trim；无参为空串）。
fn slash_arg(text: &str) -> String {
    text.split_whitespace()
        .skip(1)
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

fn clear_word(arg: &str) -> bool {
    matches!(arg, "off" | "none" | "clear")
}

/// `/model [name]`：查看或设置 repl 会话内的 `client_llm.model` 覆盖（`off`/`none`/`clear` 清除）。
fn handle_model_slash(text: &str, overrides: &mut SessionPrefs) {
    let arg = slash_arg(text);
    if arg.is_empty() {
        match overrides
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(model) => println!("model override: {model}"),
            None => println!("model override: (none — 使用 serve 默认模型；/model <name> 设置)"),
        }
        return;
    }
    if clear_word(&arg) {
        overrides.model = None;
        println!("model override cleared");
        return;
    }
    overrides.model = Some(arg);
    println!(
        "model override: {}",
        overrides.model.as_deref().unwrap_or_default()
    );
}

/// `/mode ask|plan|act`：查看或设置本轮 `session_mode`（`off` 清除；无效值给出提示）。
fn handle_mode_slash(text: &str, overrides: &mut SessionPrefs) {
    let arg = slash_arg(text);
    if arg.is_empty() {
        match overrides.session_mode.as_deref() {
            Some(m) if !m.trim().is_empty() => println!("session mode: {m}"),
            _ => println!("session mode: (serve 默认；/mode ask|plan|act 设置)"),
        }
        return;
    }
    if clear_word(&arg) {
        overrides.session_mode = None;
        println!("session mode cleared");
        return;
    }
    if !is_known_mode(&arg) {
        eprintln!("invalid session mode '{arg}'; 可选 ask / plan / act（off 清除）");
        return;
    }
    overrides.session_mode = Some(arg);
    println!(
        "session mode: {}",
        overrides.session_mode.as_deref().unwrap_or_default()
    );
}

/// `/role <id>`：查看或设置本轮 `agent_role`（`off` 清除）。可用 role 见 `/status`。
fn handle_role_slash(text: &str, overrides: &mut SessionPrefs) {
    let arg = slash_arg(text);
    if arg.is_empty() {
        match overrides.agent_role.as_deref() {
            Some(r) if !r.trim().is_empty() => println!("agent role: {r}"),
            _ => println!("agent role: (serve 默认；/role <id> 设置，可用列表见 /status)"),
        }
        return;
    }
    if clear_word(&arg) {
        overrides.agent_role = None;
        println!("agent role cleared");
        return;
    }
    overrides.agent_role = Some(arg);
    println!(
        "agent role: {}",
        overrides.agent_role.as_deref().unwrap_or_default()
    );
}

/// `/perm [<level>]`：查看或设置本轮权限等级意图（`off` 清除）。
///
/// 与 `/mode` `/role` 同一套机制：只写客户端 override，随**下一条**消息发送；服务端仍按
/// min 链（`ceiling → role → session_mode → permission_level`）决定实际档位，所以这里
/// 允许设一个高于生效档的值——「我选了不受限，但仍被只读钳制」由 `GET /permission` 的
/// 投影显示。
///
/// 不校验档位名：可选集由服务端 `GET /permission` 的 `available` 决定，客户端写死词表
/// 只会在服务端新增档位时误拒；未知值由服务端按无效请求拒绝，报错比本地拦截更准确。
///
/// 返回**要落盘的档**（`Some` = 调用方应 `POST /conversation/state`）。查询与清除返回
/// `None`：清除只清本地 override，不动服务端持久值（Desktop chip 同样没有「清除」语义）。
fn handle_perm_slash(text: &str, overrides: &mut SessionPrefs) -> Option<String> {
    let arg = slash_arg(text);
    if arg.is_empty() {
        match overrides.permission_level.as_deref() {
            Some(p) if !p.trim().is_empty() => println!("permission level intent: {p}"),
            _ => println!(
                "permission level: (不表达意图 — 沿用会话持久值；/perm <level> 设置，可选档位见状态栏或 Desktop 设置)"
            ),
        }
        return None;
    }
    if clear_word(&arg) {
        overrides.permission_level = None;
        println!("permission level intent cleared");
        return None;
    }
    overrides.permission_level = Some(arg.clone());
    println!("permission level intent: {arg}");
    Some(arg)
}

/// 把权限等级意图落到服务端会话（`POST /conversation/state`）。
///
/// 拼 patch 与结局分类都在 [`crate::serve::write_permission_level`]：全屏 TUI 走的是同一个
/// 函数，这里只管把结局打印出来 —— 这条路由的 404 有两义，判别分成两份就会漂移。
///
/// 失败**不回滚**本地 override：意图仍会随下一条消息发送，那时服务端还有一次机会。
async fn persist_permission_level(client: &ServeClient, conversation_id: &str, level: &str) {
    use crabmate_client_api::conversation_state::ConversationStateOutcome;
    let outcome = match crate::serve::write_permission_level(client, conversation_id, level).await {
        Ok(outcome) => outcome,
        Err(e) => {
            println!("permission level write failed: {e}");
            return;
        }
    };
    match outcome {
        ConversationStateOutcome::Ok(view) => println!(
            "permission level saved: {level} (effective: {})",
            view.permission.level
        ),
        ConversationStateOutcome::NotFound => println!(
            "permission level: conversation not found on serve — the intent applies with the next message"
        ),
        ConversationStateOutcome::Unsupported => println!(
            "permission level: this serve has no /conversation/state — the intent applies with the next message"
        ),
        ConversationStateOutcome::Failed { status, code } => {
            let detail = code.unwrap_or_else(|| format!("HTTP {status}"));
            println!("permission level write failed: {detail}");
        }
    }
}

async fn maybe_probe(client: &ServeClient, no_probe: bool) -> Result<()> {
    if no_probe {
        return Ok(());
    }
    client
        .probe_health()
        .await
        .context("serve health probe failed")
}

fn finish_turn_stdout(outcome: &ChatStreamOutcome) {
    // 一次性输出：写失败只可能是终端已关闭，报错同样无处可写。
    let _ = writeln!(io::stdout());
    if let Some(cid) = outcome.conversation_id.as_deref() {
        let _ = writeln!(io::stderr(), "conversation_id={cid}");
    }
}

fn resolve_message(parts: Vec<String>) -> Result<String> {
    if !parts.is_empty() {
        return Ok(parts.join(" "));
    }
    std::io::read_to_string(io::stdin()).context("read message from stdin")
}

fn is_interrupted(err: &anyhow::Error) -> bool {
    err.root_cause()
        .downcast_ref::<TermError>()
        .is_some_and(|t| matches!(t, TermError::Interrupted))
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;

#[cfg(test)]
mod connect_spec_tests;
