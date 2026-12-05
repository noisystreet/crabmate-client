# crabmate-client

**English** | [简体中文](./README.zh-CN.md)

<p align="center">
  <a href="https://github.com/noisystreet/crabmate-client/actions/workflows/ci.yml"><img src="https://github.com/noisystreet/crabmate-client/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/actions/workflows/code-complexity.yml"><img src="https://github.com/noisystreet/crabmate-client/actions/workflows/code-complexity.yml/badge.svg?branch=main" alt="code-complexity" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/actions/workflows/dependency-security.yml"><img src="https://github.com/noisystreet/crabmate-client/actions/workflows/dependency-security.yml/badge.svg?branch=main" alt="Dependency security" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/actions/workflows/e2e-playwright.yml"><img src="https://github.com/noisystreet/crabmate-client/actions/workflows/e2e-playwright.yml/badge.svg?branch=main" alt="E2E Playwright" /></a>
  <br />
  <a href="https://github.com/noisystreet/crabmate-client/stargazers"><img src="https://img.shields.io/github/stars/noisystreet/crabmate-client?style=flat&logo=github" alt="GitHub stars" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/commits/main"><img src="https://img.shields.io/github/last-commit/noisystreet/crabmate-client?logo=github" alt="Last commit" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/issues"><img src="https://img.shields.io/github/issues/noisystreet/crabmate-client" alt="Issues" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/pulls"><img src="https://img.shields.io/github/issues-pr/noisystreet/crabmate-client" alt="Pull requests" /></a>
  <a href="https://github.com/noisystreet/crabmate-client/blob/main/LICENSE"><img src="https://img.shields.io/github/license/noisystreet/crabmate-client" alt="License" /></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/rust-1.85%2B-orange?logo=rust" alt="Rust 1.85+" /></a>
</p>

Official **Client** repository (path A): Desktop Linux / Android Tauri shells, shared `crabmate-connect`, and business UI in `frontend/`.
Connects to a compatible **`crabmate serve`** (local or remote). Does **not** spawn or embed the Agent process.

> **Server / contract source of truth**: [noisystreet/CrabMate](https://github.com/noisystreet/CrabMate) (local checkout is often `../crabmate_agent`)
> **Decision**: [client_shell_split.md](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_shell_split.md)
> **Contract pinning**: [client_contract_versioning.md](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_contract_versioning.md)

## Layout

```text
.
├── crates/crabmate-client-api/ # Shared pure logic (URL / auth / secrets / approval / workspace / sessions / chat body / hash / health JSON; no IO)
├── crates/crabmate-tool-card/  # Tool-card compact/detail (in-repo path after W2; not git-pinned to Server)
├── crates/crabmate-connect/   # Connect-page logic (path dep in this repo; do not path back to Server)
├── crates/crabmate-tui/       # Binary crabmate-tui (chat / repl / full-screen tui; HTTP/SSE serve client in src/serve)
├── desktop-tauri/             # Desktop Linux (Tauri 2)
├── mobile-tauri/              # Android (Tauri 2)
├── web-host/                  # Binary crabmate-web (loopback static UI host)
├── frontend/                  # Business UI (Leptos CSR + WASM; contracts via crates.io crabmate)
├── e2e/                       # Playwright (browser UI; mock SSE in CI)
├── scripts/                   # check / connect sync / shell smoke / Playwright
└── .github/workflows/         # CI (check + frontend tests + Playwright + desktop deb + dependency-security)
```

## Relationship to the Server repo

| Topic | Status |
|-------|--------|
| Shell + connect + business UI | Maintained **here** |
| Contract crate | `crabmate` `e3f56e6e` (Server main rev, `protocol` feature) — transition git-rev pin (see [contract_pin.md](docs/design/contract_pin.md)) |
| Server `serve` | Server repo; start locally or remotely — shell does not spawn it |
| Server `frontend/` / Playwright | UI and Playwright live **here**; after Server Phase C, Server has no `frontend/` sources |

## Quick start

Prerequisite for every target: a running **`crabmate serve`** (API-only by default). Official shell Origins are allowed by default on current Server (`tauri://localhost`, `http://tauri.localhost`) — no `CM_WEB_CORS_ALLOWED_ORIGINS` needed for Desktop/Android.

```bash
# Terminal A — Server (no --with-web needed for the shell)
crabmate serve --host 127.0.0.1 --port 8080
```

### Desktop

```bash
# Terminal B — this repo
make frontend           # sync UI into desktop-tauri/dist via prepare-sidecar
make desktop-dev
```

On the connect page, enter the server URL and optional Web API Bearer (**not** the model `API_KEY`). The shell loads **local** `index.html` and points API calls at `serve`. Workspace file upload / download / rename and chat image attachments are documented in [docs/design/tauri_gui_mvp_design.md](./docs/design/tauri_gui_mvp_design.md).

### Web UI in the system browser

Not Tauri: a tiny loopback static server opens the default browser. Still **not** `crabmate serve` — start API separately and allow the page Origin on CORS.

```bash
# Terminal A — API (allow the web-host Origin; Server ≥ v0.2.0 allows Tauri Origins only)
CM_WEB_CORS_ALLOWED_ORIGINS=http://127.0.0.1:4173 crabmate serve --host 127.0.0.1 --port 8080

# Terminal B — this repo
make web-release
sudo dpkg -i web-host/target/debian/crabmate-web_*.deb
crabmate-web --api-base http://127.0.0.1:8080
# or without installing:
#   cargo run --release --manifest-path web-host/Cargo.toml -- --root frontend/dist --api-base http://127.0.0.1:8080
```

Default listen is `127.0.0.1:4173`. `--no-open` skips `xdg-open`. Bearer: `--bearer` / `CM_WEB_API_BEARER_TOKEN` (plain browser stores it in `localStorage`). The `.deb` adds a **CrabMate Web** menu entry using the same icon as Desktop. A second launch on the same port reopens the browser instead of failing.

### Playwright / browser E2E

Playwright runs against the **client self-hosted** web UI: a pure-API `serve` plus `crabmate-web` (loopback static host, default `127.0.0.1:4173`). The script starts both and allows the web Origin via `CM_WEB_CORS_ALLOWED_ORIGINS`; no `serve --with-web` is needed (Server stays API-only).

```bash
make frontend
./scripts/e2e-playwright.sh
# or run a single spec: ./scripts/e2e-playwright.sh specs/mock-overlay-timing.spec.ts
```

### Android

```bash
make apk
# or: ./mobile-tauri/scripts/build-apk.sh
# to build UI as well: CM_MOBILE_BUILD_FRONTEND=1 make apk
```

The in-app status elements (run indicator, agent role, session mode, context chip) now live in a collapsible vertical stack docked at the bottom of the right workspace column, below the panel body, instead of the old bottom bar; when the column is collapsed the stack keeps its DOM but is visually hidden, and a floating mini run-dot on the rail (or the mini dot in the mobile top bar) shows the run state and reopens the column on click. The Android shell starts with this stack hidden; it can still be enabled from the side toolbar. Foreground keep-alive and approval notifications during
`/chat/stream` are covered by [ADR-0002](docs/adr/0002-android-approval-notification-foreground-keepalive.md).

## Remote terminal (crabmate-tui)

Start `crabmate serve`, then:

```bash
make tui
./crates/crabmate-tui/target/debug/crabmate-tui --api-base http://127.0.0.1:8080 --bearer "$CM_WEB_API_BEARER_TOKEN" chat "hello"
./crates/crabmate-tui/target/debug/crabmate-tui --api-base http://127.0.0.1:8080 repl   # interactive REPL
./crates/crabmate-tui/target/debug/crabmate-tui --api-base http://127.0.0.1:8080 tui    # full-screen TUI
./crates/crabmate-tui/target/debug/crabmate-tui tui --from-ctl                          # no URL: first connectable ctl instance
./crates/crabmate-tui/target/debug/crabmate-tui tui --lane work                         # no URL: that named ctl instance
./crates/crabmate-tui/target/debug/crabmate-tui tui --lane work --lane api              # repeatable: several declared instances
./crates/crabmate-tui/target/debug/crabmate-tui tui   # no URL: first profile in tui-connections.toml
./crates/crabmate-tui/target/debug/crabmate-tui caps   # terminal pixel-graphics / colour depth probe (needs no server)
```

`tui` is the only subcommand that starts **without** a connection: `crabmate-tui tui` (no `--api-base`) opens an **unconnected screen** — `/lane` lists the instances a `crabmatectl supervise --socket` control plane declares, `/lane attach <name>` connects one, and `/lane attach-url <name>=<url>` dials an address directly (no declaration and **no control plane** needed, so any serve — a VPS, a throwaway one — works). `--from-ctl` does the lookup for you at startup: it uses the first instance the control plane reports as `ready` as the primary lane, and falls into the same unconnected screen
when nothing is ready yet. `--lane <name>` runs the same lookup but picks the instance **by name** instead of taking the first
ready one, and a name the control plane does not declare comes back with the names it does have — which is the whole point
of not remembering a URL. Repeat it to connect several declared instances: the first one that resolves becomes the primary
lane and the rest are extra lanes, and a name that fails only costs one line of warning. Names must be unique — they share
one namespace with `--connect` and with the instance name `--api-base` resolves to — so a duplicate aborts startup instead
of silently dropping one. `--lane` / `--from-ctl` outrank
`CRABMATE_API_BASE` (an environment default is not a choice), while an explicit `--api-base` still wins. Neither blocks
startup: once it is ready, `/lane attach <name>` connects. `chat` / `repl` / `connect` still require `--api-base`.

Connection profiles can also live in `$XDG_CONFIG_HOME/crabmate/tui-connections.toml` (`CM_TUI_CONNECTIONS` overrides the
path). Each `[[server]]` entry has `name`, `api_base`, and optional `model` / `llm_api_base`; a `bearer` key is rejected —
credentials still come from `--bearer` / env / the OS keychain. With no explicit primary, the first profile becomes the primary
lane and the rest are extra lanes; an explicit `--api-base` / `--lane` / `--from-ctl` keeps the primary and every profile
becomes an extra lane. Lane names and serve URLs must be unique, and a malformed file aborts startup instead of silently
dropping lanes. Each profile's `/health` is probed concurrently at startup with a 5s cap; an unreachable one only prints a
warning and the others still start (`--no-probe` disables every probe).

A bearer-mode `serve` without a server-side model `API_KEY` returns `LLM_API_KEY_REQUIRED`; pass a client-owned key with `--llm-api-key` (or `CM_API_KEY` / `CM_MODEL` / `CM_API_BASE`). Missing `--bearer` / `--llm-api-key` falls back to the Desktop shell's saved secrets in the same OS keyring (read-only; `--no-keyring` disables it). The Web Bearer is looked up in the Desktop main window's per-window slot first, then in the pre-per-window slot.

`caps` prints what the terminal reports for colour depth and pixel graphics (`kitty` / `sixel` / `iterm2` / `halfblock` / `none`). It reads environment variables only — no escape-sequence query, no `serve` connection — and it **under-reports on purpose**: inside tmux / screen the pixel protocols are not selected unless you force one with `CM_TUI_IMAGE=kitty` (also `none` / `halfblock` / `sixel` / `iterm2`).

Inside the full-screen `tui`, `/background <path>` paints a background **behind** the transcript, in one of two tiers. With the kitty graphics protocol (kitty, Ghostty, Konsole, Warp) it draws real pixels under the text — `z-index < 0` is the only way to sit below text — dimmed to 35%. Everywhere else, including sixel / iTerm2 terminals and the whole VTE family (xfce4-terminal, GNOME Terminal), it falls back to **per-cell background colours**: the image is downsampled to `columns × rows` and each cell's `bg` takes its share. That is a coarse mosaic (one cell = one pixel) but needs no protocol
at all, so it works on any 256-colour terminal. Off by default; `/background` with no argument reports the current image and `off` clears it. Markdown images inside the transcript still degrade to `[图] alt` — only the background is real pixels for now.

Inside the full-screen `tui`, **Ctrl+Y** (or `/copy [assistant|user]`) puts the **latest** message's original Markdown on the clipboard. The route is picked for you: an SSH session (`SSH_CONNECTION` / `SSH_TTY` / `SSH_CLIENT`) uses **OSC52** — the clipboard is executed by your local terminal, the only way to bring text back when the client runs on a remote host — while a local session prefers `wl-copy` → `xclip` → `xsel` (they report an exit code) and falls back to OSC52 once when the tool exists but cannot run (no `DISPLAY`, no wl service). **Inside tmux you need `set -g allow-passthrough
on`**, otherwise the sequence is dropped by the multiplexer; **screen cannot forward OSC52 at all**, so there only the three external tools work (`CM_TUI_CLIPBOARD=tool` forces them). OSC52 has neither chunking nor a receipt, so a single payload above ~64 KiB (base64) makes the result line say it may be truncated instead of claiming a clean copy. `CM_TUI_CLIPBOARD=off|osc52|tool` forces a route. The
mouse is on by default, so the terminal's native drag-select is taken; `CM_TUI_MOUSE=off` gives it back. A pasted block lands in the composer **whole** — bracketed paste is enabled, so a newline inside a paste is not a submit and a pasted `Tab` does not move focus (content is capped at 32K characters per paste, with a transcript line when it truncates); `CM_TUI_PASTE=off` restores the per-key path. Redraws are event-driven by default (blocks for input, wakes at the animation frame rate while a turn is generating, and re-checks the terminal size once a second) so an idle client does not write
to the terminal at all; the previous fixed 50 ms poll is still selectable with `CM_TUI_LOOP=interval`.

The default theme is **transparent** (`shadcn-transparent`): it keeps the `shadcn-dark` palette but sets both background slots (`bg` and `chrome_bg`) to `Color::Reset`, so the transcript and the chrome bars draw on whatever the terminal paints behind them — the terminal-native look, with your wallpaper showing through once the terminal itself has opacity enabled. A cell has no alpha, so this is all-or-nothing rather than a half-transparent overlay; on a terminal without its own transparency you simply get the terminal's default background, and the layout reads through characters and borders
instead of filled bands. An explicit serve-side theme pref still wins; `CM_TUI_THEME` overrides it locally (`crabmate-light` / `shadcn-light` / `shadcn-dark` / `material-dark` / `high-contrast-dark` / `shadcn-transparent` / `default-dark`, unknown names ignored), and `CM_TUI_THEME=default-dark` restores the previous solid dark look.

Release package (binary only, no menu icon or config files):

```bash
make tui-release
sudo dpkg -i crates/crabmate-tui/target/debian/crabmate-tui_*.deb
```

No Rust toolchain? The same binary-only `.deb` is also attached to each `v*` GitHub Release (built by CI), ready to download and `dpkg -i`.

Keybindings, layout, and the settings panel: [docs/design/remote_cli_tui.md](./docs/design/remote_cli_tui.md).

Wide terminals (≥120 columns) have **no bottom status bar**: the run indicator and the `serve` / `model` / `role` / `mode` segments move into a **vertical stack at the bottom of the right column** (the same shape as Desktop's right-column stack), handing that row back to the transcript; `F3` collapses it to the run indicator alone. The conversation id is not shown (Desktop has no such chip either, and the left column's `*` already marks the active conversation). Narrow terminals (<120 columns) hide both columns and have nowhere to put the stack, so they keep the single-row bottom bar.

The session column on the left is mouse-driven too: one click selects that session and switches to it (the same path as `Enter`, so a running turn still refuses the switch and an unbound row still says why), a click on the column title or the bottom hint row only takes focus, and the wheel deliberately leaves the list alone — it keeps scrolling the transcript, because the list's window follows the selected row, so scrolling there could only mean "move the selection", which would switch sessions. The right-hand workspace tree is also mouse-driven: click a directory row to expand or collapse it,
click a file row to select it (Enter still inserts its path), scroll the wheel over it to move the cursor once the tree has focus (over the transcript the wheel scrolls the chat), and click outside the tree to put focus back in the composer. Mouse capture is on by default; set `CM_TUI_MOUSE=off` to keep the terminal's native drag-select copy instead.

On a **GNOME Wayland** session `xfce4-terminal` runs under **XWayland** by default, and a full-screen TUI started there
shows **no fcitx5 candidate window**. opencode reproduces it the same way, so it is not this client; kitty and GNOME
Terminal (both Wayland-native) are unaffected, and so is `GDK_BACKEND=wayland xfce4-terminal`. This is a terminal-side
XWayland/IME limitation — use a Wayland-native terminal, or force xfce4-terminal onto Wayland.

## Personal cloud (remote API-only)

Expose only `api.…` → Caddy → loopback `serve` (no `--with-web`); the shell uses packaged UI against `https://api.…/` + Bearer. Steps: [`docs/design/personal_cloud_runbook.md`](docs/design/personal_cloud_runbook.md). VPS/systemd/Caddy: Server [`个人VPS部署指南.md`](https://github.com/noisystreet/CrabMate/blob/main/docs/个人VPS部署指南.md).

## Docs

| Doc | Contents |
|-----|----------|
| [AGENTS.md](./AGENTS.md) | Agent constraints, commands, doc-sync rules (English only) |
| [CHANGELOG.md](./CHANGELOG.md) | User/maintainer-facing changes (Keep a Changelog; English) |
| [README.zh-CN.md](./README.zh-CN.md) | Chinese README |
| [docs/TESTING.md](./docs/TESTING.md) | pre-commit / shell smoke / CI |
| [docs/design/tauri_gui_mvp_design.md](./docs/design/tauri_gui_mvp_design.md) | Shell architecture (path A) |
| [docs/design/shell_smoke_runbook.md](./docs/design/shell_smoke_runbook.md) | Desktop/Android manual smoke |
| [docs/design/remote_cli_tui.md](./docs/design/remote_cli_tui.md) | Remote terminal crabmate-tui |
| [docs/design/client_shared_logic.md](./docs/design/client_shared_logic.md) | Shared pure logic extract (WASM / connect / tui) |
| [docs/design/client_capability_matrix.md](./docs/design/client_capability_matrix.md) | Desktop / Android / Web / TUI capability matrix |
| [docs/design/coding_agent_client.md](./docs/design/coding_agent_client.md) | Coding-agent client plan (review / revert; Waves 1–3) |
| [docs/design/tui_usability.md](./docs/design/tui_usability.md) | TUI usability plan (align with Desktop chat) |
| [docs/design/tui_settings_panel.md](./docs/design/tui_settings_panel.md) | TUI settings panel (align with Desktop settings) |
| [docs/design/display_crate_sink.md](./docs/design/display_crate_sink.md) | Display-crate sink checklist (consumer side) |
| [docs/design/icon_unification.md](./docs/design/icon_unification.md) | Icon unification (shared `Icon` component / `--icon-*` tokens) |
| [docs/design/markdown_render_todo.md](./docs/design/markdown_render_todo.md) | Markdown rendering follow-ups |
| [docs/design/chat_ui_todo.md](./docs/design/chat_ui_todo.md) | Chat UI follow-ups (composer / transcript / a11y) |
| [docs/design/ui_issue_todo.md](./docs/design/ui_issue_todo.md) | UI issue backlog (shell-wide) |
| [docs/design/contract_pin.md](./docs/design/contract_pin.md) | Contract git tag / rev pinning |
| [frontend/README.md](./frontend/README.md) | UI build (trunk) |

Before commit: `pre-commit run --all-files` or `make check`. CI: `.github/workflows/ci.yml` (includes **frontend wasm**, **frontend/TUI unit tests**, **desktop / web / tui release .deb**); dependency audit: `.github/workflows/dependency-security.yml` (`make dependency-security`); desktop shell smoke: `./scripts/smoke-desktop-shell.sh` (local, not in CI).

## Conventions

- `crabmate-connect`: in-repo `path = "../../crates/crabmate-connect"`; shells must enable `features = ["tauri"]` (default features have no Tauri)
- `frontend` contracts: git tag / `rev`; do not `path` back to the Server tree
- Secret boundary matches Server ADR §2.3: cross-origin traffic accepts only Web Bearer + CORS

## License

Apache-2.0 (see [LICENSE](./LICENSE))
