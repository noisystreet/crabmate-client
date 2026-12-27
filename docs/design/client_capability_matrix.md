# Client surface capability matrix

> **Audience**: contributors aligning Desktop / Android / Web / TUI.  
> **Not**: HTTP/SSE contracts (Server) or crate-extract planning ([`client_shared_logic.md`](./client_shared_logic.md)).  
> **Maintenance**: a PR that changes a surface’s user-visible capability **must** update the matching cell here in the same change.

## Surfaces (columns)

| Column | What it is |
|--------|------------|
| **Desktop** | Linux Tauri shell + packaged `frontend/` WASM |
| **Android** | Tauri shell + **same** WASM; extra Kotlin / FGS |
| **Web** | Same WASM hosted by `crabmate-web` (or equivalent) in a normal browser |
| **TUI** | `crabmate-tui` (HTTP/SSE serve client in `src/serve`; not the WASM UI) |

Desktop, Android, and Web share one UI crate. Do not treat them as three independent products. TUI is a separate client. Execution stays on a running `crabmate serve`.

## Cell vocabulary

| Token | Meaning |
|-------|---------|
| **yes** | Shipped on this surface |
| **reduced** | Shipped with a documented downgrade (see Notes) |
| **no** | Intentional non-goal — do not “align” other surfaces to match |
| **planned** | Written in a design doc; not shipped |

Blank cells are forbidden.

## Matrix

### Connect and shell

| Capability | Desktop | Android | Web | TUI | Notes |
|------------|---------|---------|-----|-----|-------|
| Connect to remote `serve` (`/health`, Bearer) | yes | yes | yes | yes | WASM: connect page + hash handoff. TUI: `--api-base` / `--bearer` / startup profiles in `tui-connections.toml`. |
| Show which `serve` this screen is on | yes | reduced | yes | yes | 注 10（见文末「表格长备注」） |
| Show the thinking mode in the status area | yes | yes | yes | yes | 注 9（见文末「表格长备注」） |
| Multiple simultaneous `serve` connections (lanes) | yes | no | no | yes | 注 3（见文末「表格长备注」） |
| Packaged UI after connect | yes | yes | yes | no | TUI has no WebView. |
| Tray + single-instance | yes | no | no | no | Desktop lifecycle only. |
| Stream FGS + approval notification | no | yes | no | no | [ADR-0002](../adr/0002-android-approval-notification-foreground-keepalive.md). |
| Extra CORS Origin for browser | no | no | yes | no | Official shell Origins are default on Server; Web needs `CM_WEB_CORS_ALLOWED_ORIGINS`. |

### Auth and secrets

| Capability | Desktop | Android | Web | TUI | Notes |
|------------|---------|---------|-----|-----|-------|
| Web API Bearer (≠ model `API_KEY`) | yes | yes | yes | yes | Official shells: memory + keyring/Keystore, **no** plaintext `localStorage`. |
| Persist Bearer on device | yes | yes | reduced | reduced | Web: weak `localStorage` with an explicit warning. TUI: flags/env; missing `--bearer` falls back to the desktop shell keyring slot `com.crabmate.credentials` / `tauri_connect_web_api_bearer` (read-only; `--no-keyring` disables). |
| Model `client_llm` key on device | yes | yes | reduced | reduced | Chat sends `client_llm.{api_key,model,api_base}` over HTTPS; do not `PUT /user-data/secrets/client-llm` from UI. TUI: `--llm-api-key` / `--llm-model` / `--llm-api-base` (`CM_API_KEY` / `CM_MODEL` / `CM_API_BASE`); missing API key falls back to the shell `client_llm` keyring slot, and the full-screen settings panel can **write/clear the same slot** (`com.crabmate.credentials` / `tauri_client_llm_api_key`) — `--no-keyring` disables both the fallback read and the panel write. |
| GitHub Device Flow | yes | yes | reduced | no | Native shells: Keystore/keyring slot + `X-CrabMate-GitHub-Token`. Browser: HttpOnly cookie path. |

### Chat and tools

| Capability | Desktop | Android | Web | TUI | Notes |
|------------|---------|---------|-----|-----|-------|
| Full-screen TUI (ratatui) | no | no | no | yes | 注 1（见文末「表格长备注」） |
| `POST /chat/stream` + command approval | yes | yes | yes | yes | Android: notification keep-alive. TUI: repl TTY prompt; full-screen approval overlay (Enter/once · a/always · Esc/n/deny) or `--yes`; `Ctrl+E` expands the overlay to the whole command (wrapped by display width, scrollable with arrows/PgUp/PgDn/Home/End), collapsed it is one truncated line. |
| Clarification questionnaire (`clarification_questionnaire` → next request's `clarify_questionnaire_answers`) | yes | yes | yes | yes | 注 6（见文末「表格长备注」） |
| Stop in-flight turn (`POST …/cancel`) | yes | yes | yes | yes | WASM Stop POSTs cancel; if `job_id` is not in yet, SSE stays open until `x-stream-job-id`. TUI: first Ctrl+C cancels the turn (`x-stream-job-id` → `POST …/cancel`) and returns to the prompt; a second Ctrl+C force-quits. Full-screen `tui` uses the same semantics through an external-cancel channel (raw mode has no SIGINT); while an approval overlay is open the first Ctrl+C only denies that command (the turn keeps running) and a following Ctrl+C cancels it. `serve` without the cancel route degrades to a local interrupt. |
| Tool-card compact/detail | yes | yes | yes | reduced | TUI one-line rows use the shared `crabmate-tool-card` note dedup, `tool_human_name` label and the same `tool_card_compact_text` as Desktop (updated with ✓/✗); detail is the same `tool_detail_text` (#733); it opens in an overlay with diff fences coloured by the shared `split_detail_segments`, **or inline under the row when small** (shared `inline_ok`, #849). `/detail [n]`, the `Ctrl+G` row cursor + `Enter`, or a left click open it (row uids); a row with a file path takes `o` → `/editor` (#845). Desktop's inline expand stays WASM-only.
| Chat image attach / lightbox | yes | yes | yes | no | |
| Ask / Plan / Act in composer | yes | yes | yes | yes | TUI: `/mode ask|plan|act` sets `session_mode`; `/role <id>` sets `agent_role` for later turns. |
| Control slashes (not sent to the model) | yes | yes | yes | reduced | 注 5（见文末「表格长备注」） |
| `/btw` side question (model-side; serve short-circuits) | yes | yes | yes | yes | Not a control slash: the line is sent to `POST /chat/stream` and serve answers without tools, **without** persisting it to the conversation or growing context. Web: composer slash menu + reserved slash head. TUI: passes through as a normal turn; repl `/help` documents it. `POST /chat/async` rejects it with 400 `ASYNC_BUILTIN_UNSUPPORTED`. |
| Web session list + resume by `server_conversation_id` | yes | yes | yes | reduced | TUI: repl `/conv list` / `use` / `delete`; full-screen `tui` shows the list in a sidebar (Tab → ↑/↓ select, Enter use, n new, r refresh, `Delete` asks first and `Shift+Delete` deletes without asking — a running turn refuses the delete). No full WASM session CRUD/export. Deleting a session best-effort sends `DELETE /conversation/{id}` (idempotent 204) when a server id is bound; failure never blocks the local sidebar delete and is silent. |
| Switch session while a turn is running | yes | yes | yes | yes | 注 14（见文末「表格长备注」） |
| Export session as JSON / Markdown | yes | yes | yes | yes | Display projection only (`projection=display`), **not** the CLI/TUI `projection=raw` file (that one feeds `tool-replay`). Desktop: native save dialog. Android: SAF picker over the chunked base64 bridge, 16 MiB decoded cap; JSON keeps `application/json`, Markdown `text/markdown`; a picker cancel is silent and a write failure is reported in-app (issue #29). Web: browser download. TUI: `/conv export`. |
| In-app stream resume after background | yes | yes | reduced | yes | 注 13（见文末） |
| Per-turn inject / trim transcript notes | yes | yes | yes | partial | 注 12（见文末） |
| Fold a finished turn's process rows into one summary row | yes | yes | yes | yes | 注 15（见文末「表格长备注」） |
| Permission-level projection (`GET /permission`) | reduced | reduced | reduced | reduced | 注 2（见文末「表格长备注」） |

### Settings (serve user-data, Desktop-aligned)

| Capability | Desktop | Android | Web | TUI | Notes |
|------------|---------|---------|-----|-----|-------|
| Settings panel editing serve user-data files | yes | yes | yes | reduced | 注 4（见文末「表格长备注」） |

### Workspace and IDE

| Capability | Desktop | Android | Web | TUI | Notes |
|------------|---------|---------|-----|-----|-------|
| `GET`/`POST /workspace` (set root) | yes | yes | yes | yes | TUI: `/workspace` `/cd`. |
| File tree + editor view | yes | no | reduced | reduced | 注 8（见文末「表格长备注」） |
| Read workspace file in a read-only view | yes | reduced | yes | yes | 注 7（见文末「表格长备注」） |
| Edit and save a workspace file | yes | no | reduced | reduced | Desktop / Web: the CodeMirror tab saves via `POST /workspace/file`; Web is wide-viewport only. Android: locked off with the editor (注 8). TUI: `/editor --edit` (vim Normal / Insert), `:w` / `Ctrl+S`, `update_only = true`; no tabs, no registers / macros / visual / `:s` — 注 7. |
| Open tree file in editor | yes | no | reduced | no | Right-click a file row in the workspace tree → *Open in editor*, or **double-click the row** (same entry point, TUI's gesture); reuses the write-tool-card `nonce` / path bridge, so from the chat layout it enters the editor view first and then opens the tab. Offered only by the chat layout's tree menu (the editor has no tree of its own — the right column's tree is the only one), and hidden when narrow / Android remote / no editor view — the same gate the write-tool-card *Open this file* affordance uses. Web: same WASM, wide viewport only. |
| Save file to this device | yes | yes | yes | no | Desktop: native save dialog. Android: SAF `ACTION_CREATE_DOCUMENT` (not the share sheet; Xiaomi/MIUI often has no Files target), and the outcome comes back to the UI (`saved` / `cancelled` / `failed`) instead of a cancel looking like success. Web: browser download. Bytes via `GET /workspace/file/download` (PDF/binary). `GET /workspace/file/raw` is chat images only. Open IDE tab uses the buffer as UTF-8. Needs current `serve`. |
| Save folder to this device | yes | yes | yes | no | Right-click a folder (or empty tree area = workspace root) → zip via `GET /workspace/dir/archive` (16 MiB uncompressed / 256 files on Server). Same save dialogs as files. Needs Server **#898**. |
| Rename file in tree | yes | yes | yes | reduced | Inline rename → `POST /workspace/file/move`. Directories are not renamed. 409 prompts overwrite (warns if the destination IDE tab is dirty). Needs Server **#898**. TUI: `/mv <from> <to>` hits the same endpoint, but **not** from the tree — it is a composer command, and `overwrite` is always `false` (no confirm modal), so a 409 prints the serve text instead of asking. |
| Changelog modal (read-only) | yes | reduced | yes | reduced | TUI: `/changelog` prints the same change set into the transcript (no modal — it is a line list from the shared `parse_changelist_markdown`). Split into a **file list** (added / modified / deleted / unmarked, scrollable) above the raw summary, so a large change set stays readable on a phone. Android: list/summary only; do not unlock IDE to “match Desktop”. Restore/rollback: **planned**, blocked on Server. |
| Git clone UI | yes | yes | yes | no | |
| Drop local files onto tree (`PUT …/file/raw`) | yes | yes | yes | no | Needs a `serve` newer than crates.io **0.4.0**. |

### Coding-agent extras (not full IDE)

| Capability | Desktop | Android | Web | TUI | Notes |
|------------|---------|---------|-----|-----|-------|
| Open write-tool-card path in IDE | yes | no | reduced | no | 注 11（见文末） |
| Open changelog path in IDE | yes | no | reduced | no | #320 / Wave 2.1: each changelog file row is a link on a wide viewport — it opens that tab via the workspace tree's `nonce` / path bridge and closes the modal first (its overlay is `z-index: 60`, so leaving it open reads as “nothing happened”). Narrow / Android shows plain text; a **deleted** path is never a link. The list is parsed from the changelog Markdown until Server ships structured changelog (`domain/changelist.rs` fails closed to summary-only). DOM guard: `e2e/specs/mock-changelist-files.spec.ts` (narrow stays host-tested). |
| Session restore / accept-reject hunks | planned | planned | planned | no | Server contract first; no fake buttons. |
| Show branch + uncommitted badge (`GET /workspace/git`) | yes | yes | yes | reduced | Topbar badge beside the workspace title on every shell — one component, no platform gate and no media query, so Android/narrow gets it too (CSS ellipsis handles width; this cell used to say `no`, a doc bug). Click = refresh (`?refresh=true`). TUI appends it to the workspace name in the sidebar title and the narrow `ws` segment — `client(main ●3)` — one join point, 26 cols. **Not** the session changelog (different question). 404 renders nothing. DOM: `e2e/specs/mock-workspace-git-badge.spec.ts`. |
| Commit / open PR from review | planned | no | planned | no | Wave 3.2 / 3.3; Android stays list-oriented. |

## Out of this matrix

- Per-route API inventory (`GET /workspace/file`, …) — follow Server OpenAPI / pin.
- Shared crate modules — [`client_shared_logic.md`](./client_shared_logic.md).
- Manual Desktop/Android clicks — [`shell_smoke_runbook.md`](./shell_smoke_runbook.md).
- Server in-process `crabmate chat|repl|tui` — Server docs; official remote terminal is `crabmate-tui`.

## 表格长备注

长备注从上面的表里移出：表格单元格内不能折行，留在表内会让整行超宽。

### 注 1 · Full-screen TUI (ratatui)

`crabmate-tui tui`: status bar + session sidebar + streaming transcript + composer. A submit while a turn is running is **queued** and sent once that turn completes cleanly (Esc clears the queue; a cancelled or failed turn puts the text back into the composer instead of sending it), and each conversation keeps its own composer draft across session switches — `/conv new` starts empty — the table is persisted per serve to `$XDG_STATE_HOME/crabmate/tui-drafts.json` (`CM_TUI_DRAFTS_FILE` overrides) on every session switch and on exit, so a draft left on a switched-away conversation comes back
after a restart — entries are keyed by `api_base`, so the same conversation id on two serves never crosses, a corrupt file silently falls back to empty, and a crash loses at most what was typed since the last switch (no per-keystroke writes); on exit **every** lane's current draft is written back to the session index (one shared time budget, split across the lanes left), not just the focused lane's.
M1: stream + Ctrl+C cancel; M2: session sidebar with use/new + `/status` serve-default linkage (`/conv new` also writes the shared session index — reuse-or-insert a blank row, bind the first turn's id back into it, reclaim the row when leaving it unsent, and name it from the first message — so a TUI-created session appears in Web / Desktop too); M3: approval overlay (Esc=deny), thinking fold (Ctrl+E), one-line tool summaries (a single call's full output is `/detail [n]`: a read-only overlay you can scroll with ↑↓/PgUp/PgDn/Home/End and close with Esc or `q`, fed from a row → text side table
capped at 64K chars per tool and 4M in total with the oldest evicted first — only tools run **in this process** carry it, so a replayed history row answers with one line saying so, and the TUI's own truncation is labelled in the footer), and a turn's `Thinking` / tool rows folded into one `Process` summary on turn end and after a history replay — `/fold [n|all|close]` toggles a run open (`▾ `) or
closed (`▸ `), the summary row itself always stays, so an opened run can be folded back; `n` counts from the bottom, `all` / `close` move every run, and `Ctrl+G` puts a cursor on the summaries **from any focus** (`↑/↓` between them, `Enter` to toggle — `Space` and `Alt+Enter` stay typed input, `Esc` to leave, or just left-click one, which also pulls focus back to the composer) so a run is picked by looking rather than by knowing an index; entering the mode drops the `/find` anchor and closes the `/` menu so the arrows have exactly one host, and `/fold <n>` moves the cursor to the run it just
toggled; `/find` search, paged scroll, multi-line input (Alt+Enter, and a **pasted block lands whole** — bracketed paste is enabled, so newlines inside a paste never turn into submits and a pasted `Tab` never moves focus; `CM_TUI_PASTE=off` opts out), the current workspace name shown in the session/workspace column titles (via `GET /workspace`) — and once those columns are hidden, a `ws <basename>`
segment in the bottom status bar (`ws 未设置` when no root is set) is the only place the workspace stays visible, so a narrow / split terminal no longer needs a `/workspace` round-trip to answer 「where am I」, and inline Markdown styling for assistant text (bold/italic/code/link/strike; code fences stay plain), **links open on `Ctrl+click`** — the hit ranges come from the same wrapping pass that draws the text (`render_body` writes `body_links` row-aligned with `body_rows_log`, so a wrapped label is clickable on every row) and only `http`/`https` are accepted; an SSH session copies the link
instead of launching a browser that would appear on the remote host, a missing opener falls back the same way, and every outcome writes one transcript line because a silent failure reads as 「the click did nothing」 — a plain click still means 「back to the composer」, a bare `http(s)://…` in prose is registered as a link whose label *is* the address — the `[url](url)` shape, so nothing on screen
changes and the hot zone appears (trailing punctuation trimmed, a bare `https://` with no body left as text, inline code / fenced blocks left literal), and links inside table cells are clickable too (a cell cut down to the column width clips the spans past `…` instead of leaving a hotspot over characters that were never drawn). This is deliberately **not** OSC 8: mouse reporting (1000/1002/1006) already takes every click before the terminal's link handler sees it, so an in-app hit table is the only route that works regardless of terminal; M4: **workspace directory tree browse** in the
**right-hand column, shown by default on wide terminals** (Desktop-style; Ctrl+W focuses it for ↑/↓ navigation, expand/collapse directories on demand via `GET /workspace[?path=]`, Enter on a file inserts its workspace-relative path into the composer, → only expands, Home/End/PgUp/PgDn jump or page, `r` refreshes while keeping expanded folders and restores the cursor once their listings reload, `w` returns
to the sessions list), and the tree is **mouse-operable** (a click focuses the column and lands the cursor, then toggles a directory row / selects a file row, the wheel moves the cursor over the tree once it has focus (elsewhere it scrolls the chat), a click outside the tree returns focus to the composer; `CM_TUI_MOUSE=off` restores the terminal's native drag-select copy). **Since #508, refined after it** each tree row is coloured by a **language / asset palette modelled on Material Icon Theme** — Rust, Python, JS, TS, Go, JVM, C-family, scripts, web, config, lock, data, doc, image, media
(plus the directory `accent`, and the body colour for unknown types), each with a dark and a light variant because the hue identifies the file, not the theme — and carries a 2-column marker grouped by coarse kind (`{` code, `=` config / lock, `"` doc, `*` image / media, `·` other; directories keep the fold arrow, so one column never carries two meanings). Those colour slots are **terminal-only
scales** — no CSS token and no Desktop theme changed — markers are plain single-width ASCII on purpose (Nerd Font glyphs cannot be probed, and some terminals render them two cells wide, which would shift the column against its row-based click map — for those terminals the row prefix width is a policy, not a measurement: `CM_TUI_ICON_WIDTH=2` (`wide` also accepted) makes the budget count a glyph as two columns, and `ws_row_text` / `ws_row_clipped` share that one prefix width so the hint row cannot claim a name fits while the screen has already clipped it), they survive `NO_COLOR` as markers
while the colour goes away, and `CM_TUI_FILE_ICONS=off` drops back to plain colour. Classification reads the name first (`CMakeLists.txt` is config, not a `.txt` doc; `Cargo.lock` is a lock file, not config), then the extension; `16`-colour terminals fall back to the nearest named colour, and `NO_COLOR` wipes the palette while the markers stay. The **session column is mouse-operable too**: one click
selects that session and switches to it (the same `use_selected` path as `Enter`, so a running turn still refuses the switch and a row without a `server_conversation_id` still answers with its hint), a click on the column title or the bottom hint row only takes focus, a click anywhere in the column cancels a pending delete confirmation (same rule as moving the focus), and the **wheel deliberately leaves the list alone** — its window follows the selected row, so scrolling could only mean "move the selection", which with click-to-switch would change sessions on a stray tick — it keeps scrolling
the transcript instead. **Since #422** the last turn can be re-run: `/conv retry` has the Server truncate the conversation to just before that user message (`POST /chat/branch`), cuts the transcript at the same point and re-sends the same text, while `/conv edit` only puts that text back in the composer and branches **on submit** (opening it and changing your mind costs nothing). The user ordinal
is counted from the paged history with the first-turn workspace-context injection skipped; a conversation whose history has archived turns refuses rather than guessing (a wrong ordinal truncates someone else's history), `NotFound` unbinds the conversation, and `Conflict` says to refresh without touching the transcript. Running turn / queued message / a branch already in flight are each refused with a reason, and a branch reply that lands after a session switch is discarded. **Since #423** the session column filters by title: `/conv filter <term>` (also `/conv list <term>`) keeps only rows
whose title contains it — case-insensitive, empty titles matching `(untitled)` — and no term or `off` restores the full list. The header reads `会话 [visible/total] · filter: term`, an empty result renders a `（无匹配）` placeholder rather than a blank column, `↑↓` and mouse clicks walk only the visible rows (the click hit test maps through the filter), and `/conv use` or a new session clears the
filter so a switched-to row is never invisible. Entry is a command on purpose: `n` / `r` / `w` are already bare-letter keys in that column, so typing-as-filter would silently change what they mean (the hint line switches to the clearing command while a filter is on). `/copy [assistant|user]` (alias `/yank`, or **Ctrl+Y** from any focus) puts the **latest non-empty message of that kind** on the clipboard as original Markdown, and `/copy code [n]` puts the **n-th fenced code block counted from the end** of that reply (default `1` = the last one; the receipt names the language tag and which
block, and the source comes from the raw markdown after the same `normalize_markdown_for_render` the renderer uses, so what lands on the clipboard is the code itself — no gutter, no `…` truncation, and a fence still open mid-turn copies up to what is on screen): SSH sessions go through **OSC52** (the only route that reaches the local clipboard when the client runs on a remote host), local sessions
prefer
`wl-copy` → `xclip` → `xsel` and fall back to OSC52, tmux gets the passthrough wrapper (server-side `allow-passthrough on` required) while **screen refuses OSC52 outright — external tools only there** — payloads above ~64 KiB base64 are flagged as possibly truncated rather than reported as a clean copy, a tool that cannot run (no `DISPLAY` / no wl service) falls back to OSC52 once, and `CM_TUI_CLIPBOARD=off\|osc52\|tool` forces a route. When the serve workspace is not set (empty root path) the right sidebar shows an explicit "not set" hint. `p` in the workspace tree opens the **project pool
picker** in both cases (`GET /workspace/projects`; `POST /workspace/projects` switches and refreshes the tree — TUI only, no new serve contract): with no root it picks a first project, with one already set it switches to another serve project. `/workspace [path]` (alias `/cd`) does the same switch **by path** from the composer — `GET /workspace` shows the current root, `POST /workspace` sets it, and
`/workspace off` (also `none` / `clear` / `default`) restores the serve default by sending an empty path — the command form is needed because a bare `/workspace` means "query". The client applies **no allowlist**: it posts the path verbatim, with one exception — `~` / `~/…` is expanded client-side against the **client's** `HOME` (only equivalent when TUI and serve share a machine; `CM_TUI_EXPAND_TILDE=off` hands `~` to serve instead), and `~user` is refused without sending a request — and otherwise only reports the Server's `ok` / `error`, so whether a directory outside the project pool is
accepted is a **serve-side policy** decision, not a client one (the pool gates only the `…/projects` picker); both paths end in the same reset (tree + expanded set cleared, root re-fetched) and neither touches the conversation. Sidebar columns are **runtime-resizable and remembered** — drag either divider (the panes now draw a border line each; a press on it starts the drag, a `Drag` recomputes the
width from the pointer column rather than accumulating deltas, and a lane click is only ever a press, so dragging through the connection list does not switch lanes), the result is clamped per column and against the terminal budget (the right column yields first, the chat column is floored at 40 cells), and releasing persists it to the local `$XDG_STATE_HOME/crabmate/tui-panes.json` (**only the column that was dragged**: the other may be squeezed by the budget rule, and that squeeze is a display-layer conclusion, not a preference) so the next start restores it; the widths are hidden on narrow
terminals rather than at a fixed 120-column rule; switching sessions **replays** that session's history from `GET /conversation/messages` (newest page, then `/older` prepends earlier pages through `before_index` — 80 per page — shifting the tool-call map and the search anchor with the rows, re-scanning an active `/find` search over the prepended page, and staying pinned when the viewport was
already at the top — a further PgUp at the top keeps paging silently), and **startup adopts the Server's `active_session_id`** — the first sessions refresh selects that row and replays it, once only and only while the transcript is still empty (an explicit conversation id still wins, and a sidebar refresh never re-replays), so opening a terminal lands on the conversation that was last in use instead of an empty screen over a full history list; that conversation is **rebound** by the replay (`/conv new` starts a fresh one) and the loading line names it, a failed fetch keeps the current screen
and rolls the binding back, and `/older` (alias `/history`) prepends the next page of earlier messages (`before_index` from the reply's `window_start_index`; the completion line names `/older` instead of implying the conversation starts there, and a reply that lands after a session switch is dropped). `/background [path]` paints a full-screen background **under** the transcript: kitty graphics
(real
pixels, `z=-1` so text stays on top) on kitty / Ghostty / Konsole / Warp, and per-cell background colours (the image downsampled to `columns × rows`, a mosaic that needs no terminal protocol) everywhere else — 256 colours are the only prerequisite, off by default, `off` clears it, and cells whose background is not one of the two theme fills (bubbles, borders, search hits, selections) are left alone. `crabmate-tui caps` prints that probe (`TERM` / `TERM_PROGRAM` / `CM_TUI_IMAGE` → picked tier); it reads environment variables only (no active query) and deliberately under-reports inside tmux /
screen, where `CM_TUI_IMAGE=kitty` is the explicit override. Transcript Markdown images still degrade to `[图] alt` — only the background draws real pixels. The status bar also carries a **context-window usage** segment (`ctx 116.9k / 1000k (11.7%)`), measured server-side from `tiktokenPromptTokens`（`RUN_FINISHED` / `conversation_saved`） (not a local estimate), with the denominator taken from the
local `context_tokens` setting first and `max_input_tokens` only as a fallback; a per-`conversation_id` watermark keeps it monotonic so the wobble from L5-skill reselection does not flicker, and the segment is always rendered — before any measurement it shows the placeholder `—` rather than disappearing. The palette otherwise follows the Desktop theme name from the serve prefs, overridable with `CM_TUI_THEME`; the **default** preset is `shadcn-transparent`, which sets `bg` + `chrome_bg` to `Color::Reset` so the UI draws on the terminal's own background (cells have no alpha, so there is no
half-transparent variant; unknown preset names are ignored, and `default-dark` restores the solid dark look). **Multiple serves in one process**: `--connect <name>=<url>` (repeatable; the main `--api-base` connection is the first lane **when there is one** — `tui` also starts with no connection and lets `/lane attach` / `/lane attach-url` add the first, named after the ctl instance whose `base_url`
matches it (falling back to `local` when the control plane is absent or that URL is undeclared, so `/lane attach <instance>` hits it), and its bearer is reused) adds more lanes, and the left column's lower half lists every connection as a stack of full-width tinted bars (`连接 [n/8] ▲k` header, then exactly one row per connection — active lane on the selection colour, no extra marker column — stacked downward), taking a **fixed half of the left column** regardless of how many lanes exist, **even when there is only one** — with a single lane the pane used to be hidden, which left “which serve
am I on” and “does this client support more than one” invisible. Switching is `Alt+←/→`, `Ctrl+N` (the same hotkey as `Alt+→`, not a second "next" rule), `Alt+1..8` (**straight to lane n**, absolute and never wrapping — an out-of-range number leaves the view alone and writes one line, since `Alt+digit` is exactly the chord a terminal or tmux likes to swallow, and a silent no-op reads as "my key was
never delivered"), or a click anywhere inside a block, and it only switches the view: running turns, drafts and scroll positions stay in their own lane. Each row's single status symbol is `·` idle, `●` running, `▲` waiting for an approval decision, or `×` **already asked to quit** (ranked above the other two, since the wait between `/quit` and the process actually exiting can span a whole turn) — so a request made on one lane cannot go silent while you work in another. Each row also carries that serve's **current workspace tail** (`name · project`, from `GET /workspace`; the full path stays in
the right column's title, and a row too narrow for 4 spare columns drops the tail rather than squeezing it) — `POST /workspace` is **one workspace per instance** (a different path on a bound instance answers `409 WORKSPACE_ALREADY_SET`), so without it you cannot tell whether two lanes point at the same project, which is the usual way to switch to the wrong one. That 409 is classified separately
in `crabmate-client-api` (`classify_workspace_set_failure` → `WorkspaceSetErrorKind::AlreadySet`, keyed on the **top-level** `code`, never on the message text) and reported as "already bound elsewhere; start another lane", not as a retryable "switch failed". Runtime lane **creation is wired through the control plane**, and so is local lane *closing* (`/lane detach`, which drops this process's connection only — declarations and serve processes are untouched): `--ctl-socket <path>` (or the default `$XDG_RUNTIME_DIR/crabmate/ctl.sock`, auto-enabled only when it already exists) gives `/ctl` — a
read-only instance list, counting an instance as connectable **only when `observed == ready`** (never `state` — `stale` would dial a dead port) — and `/lane`, whose `list` subcommand is that same query while `attach <name>` connects an already-ready instance and `new <name> [workspace] [profile=<name>]` writes a declaration through the socket's `add` (the `profile` is a **name** for a
`profiles.toml` preset: forwarded as-is, never inline config and never pre-read by the client, so a typo comes back as the Server's own error), polls `list` every 300 ms until the instance is ready (20 s cap; a timeout says "still starting, check `/ctl`" instead of "failed"), then connects — no process restart. While that poll runs the row already exists as `◌ <name>` (a declaration written, not yet a connection): it becomes a real lane on success, `✗ <name>` with the Server's own reason on failure, and stays `◌` with a `超时` note on a timeout — and because it is not in `lanes`, it sits
*below* the connections and is **not** clickable, so a click can never switch to the wrong lane. The declaration is written by `crabmatectl` alone: the client never touches `instances.toml`, which `--watch` also writes, and it never spawns `crabmatectl` itself. The workspace for `new` is the explicit argument or the current lane's serve workspace (`add.workspace` is mandatory over the socket; port
binding only works
for TOML declarations), and `created: false` for an already-declared instance is an idempotent hit rather than a failure. An attached lane reuses the **launch-time** prefs (a `/model` override stays with its own lane), runs the same first refresh as startup, and attaching a name that is already connected — or a **different name on a `base_url` some lane already holds** (`same_api_base`: trailing slash and case are cosmetic, `localhost` and `127.0.0.1` stay two Origins) — only switches to it, so one `serve` never ends up as two lanes. `/lane detach [<name>]` drops only the local connection (no
argument targets the lane you are in, so its name need not be looked up first): the `LaneApp` is dropped, which closes the worker's job channel (its thread and runtime wind down), the removed lane's late events are discarded by `LaneId`, the last lane cannot be detached, and an unknown name lists the ones that do exist. `/quit` is the **process-level** verb (it ends the client from any lane — a
request pending behind a running turn takes effect as soon as that turn settles, instead of waiting for you to switch back; dropping one connection is `/lane detach`), and on the way out **every** lane's composer draft is written back to the session index — one shared time budget split across the lanes left, so a dead `serve` cannot starve the rest — not just the focused lane's. Declaration-level closing is wired too: `/lane close <name>` (alias `disable`) flips the declaration to `enabled = false` through the socket and `/lane open <name>` (alias `enable`) undoes it, so closing a lane no
longer means reaching for `crabmatectl`, and readiness reads `enabled` **before** `observed` (#373) — otherwise a just-closed instance answers "not ready yet", because the Server reports `starting` for a declaration that has no state record — the declaration, its hand-written `env` / `config` and the client's own connection story stay separate (`/lane detach` is still the local half, and `remove` is
still not wired because it would hard-delete those hand-written keys). **Since #497** the same socket also carries `status` (one lane's detail, answered with the same `status_row` the list parses, so the shared crate gained a parser rather than a second shape — TUI `/lane status <name>`, aliases `show` / `info`) and `restart` (TUI `/lane restart <name>`: **synchronous** down → up → ready, up to 50 s, so it runs on the shell-level ctl thread with a 50 s + margin read timeout and says it is waiting; the Server's `notes` — dropped `env`, profile drift, `enabled = false` — are printed, failures by
`code`, and no auto-reconnect: the hint names `/lane detach` + `/lane attach`). Three Server semantics are reported rather than re-derived: `changed: false` is an idempotent hit ("it already was like that", not a failure), `enable` also clears the `down` marker (`cleared_down`), and a half-done `enable` still answers `ok` with a `warning` that is surfaced — otherwise it reads as "the declaration
is enabled, the instance never starts". When the client is connected to the named lane it detaches it after the declaration is off (the instance is about to be stopped, so the connection is a dead SSE); the **only** exception is the last remaining lane, where the consequence is spelled out instead so the UI keeps something to draw. A cap of **8 lanes** is enforced on both paths (`MAX_LANES`): launching past it fails fast instead of silently connecting the first eight, while `/lane attach` / `/lane new` on a running client only answers in the lane that asked (and both still switch to an
already-connected lane at the cap, since that adds nothing). **`F4` jumps to the next lane waiting for an approval** (ring search from the lane after the current one; nobody waiting leaves the view alone and says so), so a background overlay no longer has to be hunted for with `Alt+←/→`. **Not done yet**: no waiting-to-bind marker on a row whose workspace came back empty. The **left column's lane
header** carries the cap and the global approval count: `连接 [n/8] ▲k` (`▲k` only while some lane waits — never `▲0`, and the header truncates as one string, so no segment count can drift). These two numbers used to live in a separate `lanes` segment of the status stack — the same readings in the opposite corner of the screen — which is why they now sit where `/lane attach` and `F4` act (an approval request in a non-active lane still waits in that lane's own overlay).

### 注 2 · Permission-level projection (`GET /permission`)

Desktop / Android / Web: permission block in **Settings → Tools** — current level (+ `level_source`), server ceiling (+ `ceiling_source`), the selectable set (`available`), and why it was narrowed (`clamped_by`, in the fixed `ceiling → role → session_mode` order; unknown axes dropped). Served by `crabmate-client-api::permission` (vocabulary + `paths::permission`, see [`client_shared_logic.md`](./client_shared_logic.md) §4.16). **Reduced**: the ceiling itself has no write route (`available` is listed, the ceiling is not writable) — the selector only picks among the served `available`. A serve
without the route answers 404 and is reported as *not supported* instead of as an error (that 404 **is** the capability probe; `/status` succeeds on old and new serve alike and cannot tell them apart). `agent_role` / `conversation_id` are not sent yet, so the figure is the static projection, not the per-turn one. **Now also writable, one idle-time route**: the block carries a level selector
(options = the served `available` only), and picking one sets the intent signal shared with the chat sender (`ChatShellLeptosContext`), then — when a conversation is already bound — `POST /conversation/state` persists it and the response's own projection refreshes the block. With no bound conversation the pick is local only and says so ("applies to your next message"): the Server deliberately does not upsert an empty conversation row. **A pick is refused while a turn is running**: the chip and the settings selector both read `ChatShellLeptosContext::perm_turn_in_flight` (the same predicate as
the stop gate, `turn_lifecycle_stream_turn_busy`), because the running turn keeps the level it started with — one turn never sees two levels. Still `reduced`, not `yes`, because the ceiling itself has no write route and the per-turn figure is not shown. The **status bar** carries the same control as a chip (`perm 意图 → 生效`, menu reusing the mode menu's portal): it shows `intent → effective`
only when
they differ, renders nothing when neither is known (never falling back to `/status`'s `permission_level_default`), and is cleared when you switch conversations — the intent remembers which local conversation it was picked for.
TUI: `perm` is the **second row** of the status stack (right after `view`, the same order the Desktop chips use) and it is
**always present** — when neither the intent nor the effective level is known it draws a placeholder `—`
(`status::PERM_UNKNOWN_TEXT`) instead of vanishing, so a refresh never shifts the stack by a row and the level picker keeps a
clickable entry; the value itself is still never guessed (no fallback to a configured default). Its *priority* stays in the
`serve` / `ws` tier, so the one-line narrow bar can still drop it before `ctx` / `find`. It shows `intent→effective` when the
two differ (same rule as the Desktop chip) and the effective wire level otherwise. **The
`intent→effective` form only appears when a `conversation_id` is bound**: without one the `/permission` request is bare and the Server answers “config default + no session intent” (`level_source: config`), so pairing it with the intent would show a normal “applies with the next message” pick as “the Server clamped me” — and the menu cursor would sit on a level the (not yet existing) conversation does not
have. No bound conversation therefore renders the intent alone, or `~<level>` (the same estimate mark the `ctx` baseline uses) when no intent is expressed — the segment stays clickable, since that is the only way to open the picker in a brand-new conversation. It rides the same worker job as the serve defaults (`/status`); a read that yields no projection **keeps the last known one**, so one transient 404 / timeout no longer blanks the safety readout, and a turn end refetches while the projection is unknown (a switch still clears it, so a level never follows you into another conversation). A
level is still never guessed when nothing was ever read. **Writable and persisted from the terminal too**: clicking the `perm` segment opens a modal menu of the served `available` (↑↓ / Enter / Esc, or click an item), and `/perm [<level>]` (repl and full-screen `tui`, `off` clears) is the keyboard form of the same path — both write the intent (rides the next turn's `permission_level`, **not**
validated client-side) and, when a `conversation_id` is bound, `POST /conversation/state` right away, so a pick survives a restart exactly like the Desktop chip's. With no bound conversation the pick stays local and says “applies with the next message”. **A pick is refused while a turn is running** (「a turn is running — switch after it finishes」): the running turn keeps the level it started with, so one turn never sees two levels — the same guard `/workspace` uses. Details (ceiling / `available` / `clamped_by`) stay on Desktop **Settings → Tools**.

### 注 3 · Multiple simultaneous `serve` connections (lanes)

Two different shapes, same idea. TUI: `--connect`, startup profiles in `tui-connections.toml` (no `--api-base`: the first profile becomes the primary lane; each profile is probed at startup and an unreachable one only warns), `/lane attach\|new\|attach-url\|close\|open`, `MAX_LANES = 8` — an in-window lane list, and a lane no longer has to come from the command line: `tui` starts with **no** connection at all (unconnected screen: `/lane` lists declared instances, `/lane attach <name>` picks one, `--from-ctl` lets the startup pick the first `ready` one,
`--lane <name>` picks one by name) while `/lane attach-url name=url` (alias `/connect`) dials an address the control plane never declared. Same de-dup / cap / failure messages on both paths. Desktop: **one window per connection** (opening, registry,
focus-switching and approval notifications in [`desktop_multi_window.md`](./desktop_multi_window.md)); clicking a rail row switches windows, and the left nav rail lists every connection below the session list (one row per window, `▲` while that window waits for an approval, single connection included — it is a navigator, not an in-window lane view; the rail is the **only** list, the status-stack
connection chip is gone); **Settings → Connection → New connection window** opens a window that starts on the connect page so the new connection picks its own serve there. Not an in-window lane list on Desktop by design: the WASM state is 12 `thread_local` singletons, so a single window would have to partition all of them by connection — multiple WebView windows give each its own JS heap for free (§9.2 / §9.4 of [`tui_multi_server.md`](./tui_multi_server.md) recommended exactly this route before it existed). Web browser tabs are explicitly out (§9.7). Do **not** "align" this by adding a lane
list to a single window (§9.4.2). Android stays single-connection: no window manager to open a second one. Each window **reports its own** turn state and unread mark to the shell (`report_connection_status` / `report_connection_unread`, combined by `crabmate-client-api::connections`), so a rail row's `●` / `▲` / `·` glyph and its `•` follow that window instead of sitting at the registration
defaults;
the `context` / `busy` tail used to be permanently empty (#399; fixed in #414): each window now reports the context text (the same short `62%` the status stack derives) plus a `busy` flag through `report_connection_metrics`, the shell keeps `started_at` and derives the seconds, and a 1 s ticker broadcasts `connections_changed` **only while some connection is in flight** — the start instant of *another* window's turn exists nowhere in the client, so the shell has to own the clock, and idle costs nothing; a dropped stop signal is cleared by the `Idle` status edge instead of leaving a counter
that only grows. **Since #415** the own row also carries a rename entry (right-click opens a one-item menu → a small modal, `Shift+F10` / the menu key as the keyboard route; empty restores `host:port`) — only the own row, because the command resolves the registry by the **caller's window label**, so renaming another window's entry is an absent capability rather than a missing button, and no menu
opens there; the name is display-only (`key` / window label / session bindings untouched) and does **not** survive a restart, which the modal states. **Since #455** the rail also carries a second group — the instances `crabmatectl` declares but that are not connected yet — fed by a read-only `ctl_list_instances` query; every connected row gained a Close button, and a `ready` declared instance gets a Connect button (the existing `open_connection`). **Since #497** every declared row also carries a Restart button (all states, since `failed` / `stale` is exactly what needs one): the shell's
`ctl_restart_instance` is a synchronous op, so the row disables while it runs, then the group re-fetches — with the Server's `notes` and `restarted` / `pid` printed in one notice line, because a silent restart that dropped a declaration's `env` reads as “it worked” while behaviour quietly changed. Three states are rendered rather than one boolean (`ready` connectable / `starting` 「启动中」 / everything
else carrying the Server's own `last_error`), `enabled = false` declarations and instances already open in a window are omitted, and the group header's 「⟳」 re-fetches because that channel is a query with no push. Close *is* the disconnect — closing the window is the only way to drop a connection (no keepalive state, see §14 of that file).

**Since #561 the Desktop shape moved to route B: one window, N lanes.** The "one window per connection"
paragraph above describes route A, which is kept as a *historical* capability (the shell commands and the
registry stay registered; the UI no longer opens windows). 「连接」 now means **create a lane in the current
window**: the container holds one runtime per lane (signals + wiring + chat shell), each lane mounts its own
`app_body` subtree through `mount_to` so its `provide_context` belongs to that lane, and switching only swaps
a `lane-slot--active` class — never rebuilds, so in-flight streams, drafts and scroll positions stay put.
Storage follows the lane (`<injected key>-l<n>`), since `localStorage` belongs to the origin, not the view.
Keys are the TUI's table (`Alt+←/→`, `Ctrl+N`, `Alt+1..8`, `F4` jumps to the next lane waiting on an
approval). **Closing a lane is wired**: right-click a lane row → 「断开连接」 — the TUI's `/lane detach`
counterpart (same user-abort chain for an in-flight turn → drop the lane → fix the active pointer; the **last
lane refuses** with a spelled-out notice, and the status bar says which lane went).
**Degradation (route B, deliberate)**: the left rail's lane list covers **this window only** — how
many lanes other windows hold is not visible here; switch windows first. The WASM `thread_local` singletons
are still keyed by connection through `ScopeHolder`, which is what makes the single-window shape possible.

**Two #561 decisions landed with it.** *Cap*: `MAX_LANES = 8`, the same constant the TUI uses
(`lane_attach::MAX_LANES`), checked before every `new_lane`. *One lane per serve*: `new_lane` asks the
container for an existing lane with the same `api_base_authority` first and **switches to it** instead of
mounting a second one — without that, the settings-page button clicked twice produced two lanes against the
same serve (identical session bucket and credential slot), which reads exactly like “switching does nothing”
and sends the next person hunting for a scope bug. *Wide screen only*: the rail's lane group **and** the
settings-page “new lane” button are gated on `is_narrow_viewport`, so a phone-sized viewport keeps the
single-connection semantics the Android column above promises — the frontend is one WASM build for both
shells and the shell injects no platform flag, so the viewport breakpoint (`MOBILE_LAYOUT_BREAKPOINT_PX`) is
the single source rather than a platform check.

Each lane row's tail is the TUI's sequence (`lane_row::tail_parts`: context → elapsed → unread dot),
and the elapsed seconds come from a **per-lane** start (#577) driven by one window-level 1 s ticker
that stops when nothing is in flight — a background lane's counter keeps running after you switch
away, which is the whole point of the reading. The shell's `busy_secs` (per window label, one clock
for N lanes) is no longer what the rail shows; it stays for the cross-window row.

### 注 4 · Settings panel editing serve user-data files


Full-screen `tui` `/settings` / F6: edit **model name / API Base / temperature (`0.0..=2.0`) / context length (`0..=10_000_000`) / thinking mode (server/on/off) / Agent role / session mode / readonly tool TTL cache switch / theme (its own「外观」partition: Enter opens the candidate list, ↑/↓ picks — the Desktop slug table minus `system`) / **session store SQLite switch** (`POST /config/session/conversation-store`; the row refuses to edit when the server has no SQLite path configured) / **MCP `global_enabled` + `tool_timeout_secs`** (the server list is a read-only count; entries are copied back
verbatim because they carry `env` / `headers` / `bearer`)** in a partition panel; rows show three layers (local override `*` > serve user-data > `/status` defaults; blank = follow server). **API Base** edits through the same **gateway presets** as Web (`server` / ollama / deepseek / minimax / zhipu / moonshot / custom URL — same table as `client_llm_presets.rs`, cross-crate sync notes on both
copies; TUI only writes `api_base`). **API key** is edited in the same panel but only goes to the local keyring slot (see the auth Notes above; `--no-keyring` rejects the write). F2 (or S) saves with GET→merge→PUT into the same `/user-data/llm-overrides` (`client_llm.{model,api_base,temperature,llm_context_tokens,llm_thinking_mode}`) and `/user-data/prefs` (`cm_role`/`session_mode`/`disable_readonly_tool_ttl_cache`/`theme`) the Desktop/Web settings use, preserving non-managed keys (`executor_llm` / `saved_models` / locale / …), so values survive restarts and are shared across shells. Per turn:
top-level `temperature`; `client_llm.llm_thinking_mode=on|off`; `client_llm.llm_context_tokens` as a number (only when > 0); top-level `readonly_tool_ttl_cache_secs: 0` when the cache switch is off. A running turn opens the panel read-only; Esc closes (dirty edits confirm first). 连接 / 快捷键 / 本地行为 are **read-only** sections whose values *are* the facts (#433): 连接 reports this
connection's
`api_base`, the lane name with its 1-based position, and where the Web Bearer came from (`--bearer` / keychain slot / not provided — the value never reaches the screen), plus serve default model and effective permission level; 快捷键 is generated from one hotkey table (`tui_mode/hotkey_docs.rs`, indexed by an exhaustive `TopHotkey::doc_index`) so a new top-level hotkey shows up in the panel and in `/help` without editing either, and rows wrap at ` · ` instead of being cut at 80 columns; 本地行为 lists key storage + save semantics + markdown preview and the effective `CM_TUI_*` switches (mouse
capture / bracketed paste / copy route / loop mode / colour depth / image pick / reduced motion / tilde expansion), each probed through the runtime's own predicate once per process, with 「改需重启」 stated once. Enter only prints a hint. The panel is also **mouse-operable and walkable sideways**: `←→` (or `Tab` / `Shift+Tab`) switches section, a left click on the nav rail jumps straight to that
section, a click on a field row's label only lands the cursor while a click on its value column opens that field's editor, a theme candidate is picked by clicking it, and the wheel is `↑↓` (no wrap) — or walks the theme candidate list while it is open. The row-to-field map is produced by the same pass that draws the lines — wrapped values and the inserted dropdown included — and dropped on a resize until the next frame, so a click cannot land one row off. Gates are the keyboard's: confirming-close / saving ignore clicks, a mid-edit click explains itself instead of doing nothing, a read-only
panel only warns. There is deliberately **no hover highlight**: mouse reporting is 1000/1002/1006 without any-event, so pointer moves are never reported.

### 注 5 · Control slashes (not sent to the model)


**Heads and capabilities are two tables**: `slash_heads` owns the canonical name + aliases, while `slash_caps::supported(Surface)` owns which surface actually has a handler — the heads Desktop / Web handle are `help` / `?` / `status` / `settings` / `model` / `mode` / `role` / `perm` / `workspace` / `cd` / `version` / `skills` / `context` / `config` / `agent` / `export` (this cell is derived from that table, not written by hand). `resume` / `conv` / `quit` are still TUI-only commands — Web reaches the same state through its auto-resume, the session sidebar or closing the window, so typing them
there is sent to the model as plain text (never read the shared constants as a shared command set). `status` / `mode` / `role` / `perm` are commands on **both** surfaces now (#444 PR-A), and on Web each is an alias rather than a second implementation: `/role` → the existing `/agent set`, `/status` → the existing `/config` read-only summary, `/mode` / `/perm` write the same status-bar signals — the
permission write keeps the chip's in-flight guard, so a command can never be looser than a click (`/mode off` and a permission reset stay in the settings page, which is the one place that owns the server-backed defaults). `/settings` follows the same principle with no alias behind it: the page already existed behind the toolbar button, so the command just writes `#/settings/<section>` — the same hash route the button uses — and `/settings llm` lands directly on that section (no argument means the button's default, Appearance). Web-only: `clear` / `api-key` / `api-base` (they edit this browser
/ shell's own state or this transcript). Two semantics stay **deliberately un-unified** (#444): Web's `/clear` has no TUI counterpart because the TUI transcript is replayed from serve, so a local clear would come back on the next session switch — the TUI `/help` points at `/conv new` instead, and history stays on serve; and `/model` means 「persist on this device」 on Web but 「override this
process only」 in the TUI, which both `/help` texts now state outright. `version` / `skills` / `context` / `config` / `agent` / `export` are shared heads — Web and the full-screen TUI both implement them, and `/export` is the same command name on both surfaces (TUI also keeps `/conv export`), sharing one projection.

TUI (full-screen): `/conv list\|use\|new\|export` `/version` `/skills` `/context` `/config reload` `/agent list` `/export` `/mv <from> <to>` `/changelog` `/resume` `/copy` `/quit` and more; the line-mode repl additionally has `/conv delete` and `/version` (its other shared heads answer 「only in the full-screen
TUI」 instead of being sent to the model). Both Web and the full-screen TUI list them in a `/` completion menu (↑↓ select, Tab/Enter accept, Esc close); the TUI builds its own candidate list (builtin + `GET /skills`) so it never offers a command without a handler. The line-mode repl has no menu.

### 注 6 · Clarification questionnaire (`clarification_questionnaire` → next request's `clarify_questionnaire_answers`)


The Server may answer a turn with a 1–12 question form; the answers ride the **next** request, so this is not a blocking gate like approval. Web / Desktop / Android: the composer's form (required fields validated, one stub user bubble). TUI (#424): the question set was previously **dropped on the floor** — `SseClarifyTraceHooks::default()` registers no hook, so the event fell through to `Skip` and the user only saw the tool row. Now it becomes a modal form (`Tab`/`↑↓` question, `Enter` submit, `Esc` collapse). It opens **when the turn ends**, not when the event arrives: the Server emits it
right after a tool succeeds, while the turn is still streaming, and an overlay at that moment would cover the transcript being written. Submitting goes through the same `start_turn` path with one extra field (`start_turn_with_clarify`), so there is no second send route. Three deliberate behaviours: (a) required-field failure jumps the cursor to **that** question and names it (a 12-question form
cannot just say "something is missing"); (b) `Esc` collapses but **does not** discard the drafts — it says so plainly, because silence reads as "already submitted"; (c) `kind: choice` only renders a 「选择题」 badge and is still answered as text — the 0.8.0 contract has no options list, so inventing candidate keys would be a fabricated affordance. Shared required-check/serialisation lives in `crabmate-client-api::clarify_form` (Web and TUI use the same one), and the pending-form *type* is the same one object too (Web re-exports it, so a new contract field cannot land on one side only); the
`choice` badge text stays in the renderer, because the shared crate must not pick a UI language for the i18n-capable Web. Guard rails around the modal: submitting while a turn is running is refused (two SSE streams on one lane would overwrite `cancel` / `sent_turn` and the first `TurnDone` would clear `running` under the second), the overlay opens only when no turn is running — including after a
queued
message has already started the next one — and starting a normal turn drops the stale form, since answers only ride the next request (the same promise `Esc` makes). Text mode (`chat` / `repl`) prints one line saying it cannot answer rather than dropping the event silently; a zero-question questionnaire is ignored instead of opening an empty form; and `intro` is clamped to two rows so a long preamble cannot push the last question out of view.

### 注 7 · Read workspace file in a read-only view


TUI: `/editor [--md|--src] [--edit|--ro] [<rel>]` swaps the chat column for a file view (read-only until edit mode) and `/chat` (or `Esc` with an empty composer) returns; a bare `/editor` still opens the view with a 「未选文件」 placeholder, so the tree's double-click/`Enter` always has a view to open into; while the view is on, `Enter` on a tree file opens it instead of inserting the path. Source view: line numbers, tab expansion, **syntax colours** (comment / string / number / keyword / type / function, for Rust / C++ / Python / JSON / TOML / Markdown — unknown extensions
stay body-coloured; the lexer's per-line start state is cached by content revision instead of rescanned per frame, find hits win over syntax colour, and `NO_COLOR` drops all six slots), the mouse wheel (3 lines a tick, over the chat column), `PgUp`/`PgDn` · `Alt+↑/↓` · `Ctrl+Home`/`Ctrl+End`; `.md` / `.markdown` files instead open as a **markdown preview** (no line-number gutter — fences vanish, code blocks gain a language label, blank runs fold, one source line wraps into several, so numbers would point at the wrong place), rendered by the chat pane's `assistant_styled` →
`wrap_styled_rows` → `styled_row_spans` with its own cache (width + palette + content revision) and scroll counted in rendered rows; `--src` forces the source view, `--md` forces the preview on any file; a preview past 4 000 source lines stops there and says so, and links are styled but **not** clickable; state is per lane and guarded by `ws_generation`, so switching workspaces cannot paint one lane's file under another's title. Editing is opt-in: `/editor --edit` (or an edit key — `i` `a` `o` `x` `dd` — while the view is on) enters vim-modal editing, `:w` / `Ctrl+S` saves through
`POST /workspace/file` with `update_only = true`, `:wq` saves then leaves, `:q!` discards, and `:q` / `/editor --ro` refuse a dirty buffer and say why. A truncated file cannot enter edit mode. Downgrades: 注 8. Find **inside the open file** is `Ctrl+F` and is separate state from the transcript's `/find` (two searches that must not clear each other): `Enter` / `Shift+Enter` walk the next / previous match, `Esc` only leaves find (the view stays), and while the file has content the hint line carries `n / N` or 「无匹配」 — matches are counted per **source line** in the source view and
per **wrapped physical row** in the preview. `Ctrl+Y` (or `/copy path`) puts the open file's relative path on the clipboard (the content itself stays terminal-native selection). With more than one lane the second title row adds `lane <name>`; with one it is omitted (it would only repeat 「the one you are on」). `GET /workspace/file` (UTF-8 JSON); 20 000-line cap, announced on the hint line. Not verified in a real terminal.
### 注 8 · File tree + editor view

The editor (tabs, find bar, CodeMirror) replaces **only the chat column's body** — right column and session rail stay mounted (the composer is hidden — the file column owns it, same as the TUI `/editor` — except while a clarification is pending or a turn is streaming, so the stop button stays reachable), so a running turn keeps streaming while you read code; switching is the
`view` chip in the status stack (`chat` / `file`, the TUI's words) or `Ctrl+T` (a plain browser tab keeps `Ctrl+T` for itself); **double-clicking a file row opens it in the editor** through the same bridge as the context menu's *Open in editor* (it switches the layout first, so doing it from chat view is fine), while `Enter` / `Space` keep inserting the path — and narrow /
Android-remote falls back to inserting, since there is no editor to open into. Android / narrow: **locked off** ([`chat_ui_todo.md`](./chat_ui_todo.md), [`coding_agent_client.md`](./coding_agent_client.md)); Web: same WASM, wide viewport only. TUI: full-screen `tui` gets the directory tree in the right column (Ctrl+W; expand/collapse on demand; Enter on a file inserts its
relative path into the composer — or opens it in the `/editor` view when that view is on — that view is the one editable file surface per lane (注 7) — and TUI has no tabs at all: no multi-tab editing.

### 注 9 · Show the thinking mode in the status area

Desktop / Android / Web: the `思考` switch chip (`role="switch"`, two-state, click toggles). TUI: a `think` segment sharing one row with `mode` (left `mode`, right `think`, half each), and it is a **switch too** — click its half (the stack row's right half on a wide terminal, the bar columns on a narrow one) to flip it, same two-state rule as Desktop. Both sides read the **same** `llm_thinking_mode` field and normalize it identically (`on` → 开, everything else **including** `server` → 关), so one setting never gives two answers; the true three-state value stays visible in the `F6` settings
panel. TUI writes back the same way the panel does (`SaveLlm` → `PUT /user-data/llm-overrides`), so Desktop / Web see the flip after a refresh; the click sets a local intent first so the bar flips and the next turn already carries the new value. Unknown (user-data not fetched yet) renders nothing rather than 关 — 「不知道」 must not read as 「关掉了」; once it *is* fetched the segment is always
drawn (following `server` shows 关), because a switch that comes and goes is a switch you cannot find.

### 注 10 · Show which `serve` this screen is on

**Desktop: the left nav rail's「连接」pane** — the status stack no longer carries a connection **list** chip (it does keep one read-only `serve` chip: this window's `host:port`, the full base in `title`), so this list has exactly one home (below the session list). One row per window: glyph `·●▲×` + name (or `host:port` when unnamed) + its `context / busy / •` tail; the pane header carries the row count (`连接 [n]` — TUI's `连接 [n/8] ▲k` minus the cap, since desktop windows have none). A row click switches to that window; with a **single** connection the click opens **Settings → Connection**
instead — that was the old single chip's job and it is the only route to change the base URL. Empty base = same-Origin draws no rows. Android / Web **reduced**: no second window to switch to, so the rail pane is not rendered at all; read the base URL in **Settings → Connection**, which is also the only route to the exact URL on touch (no hover for `title`).
### 注 11 · Open write-tool-card path in IDE

Wave 2.2: the write-path tool card ends with the workspace-relative path itself as a link (`path` tools / `copy_file`·`move_file` destination / `apply_patch` diff header), with the full path in `title` for a truncated row. The row never prints the same path twice: when the path appears as a whole token in the compact one-line summary it is dropped from that summary, so the row reads *title + path link* rather than *title + path + path*. Wide layout only; path captured at SSE time into a runtime overlay — cards after reload/hydration render no link (no fake links). Web: same WASM, wide viewport
only.

**Same card, diff hunk (#323)** — the expanded detail renders the `files[].unified_diff` that Server already puts in the **first line** of the write tool output (`crabmate_tool_output` · `preview: workspace_write_diff`); the AG-UI face never ships `structured_preview`, so that first line is the only source. Add / remove / context / hunk lines get their own colour, anything past 40 lines folds into a native `<details>`, and a fenced block that is not a diff stays verbatim. Wide and narrow alike: the block scrolls inside the card's own box, so nothing unlocks the IDE layout on Android.

### 注 12 · Per-turn inject / trim transcript notes

WASM: Server `timeline_log` `context_inject` / `context_trim`; **hidden by default**; Settings → Appearance. Markdown / JSON export **follows the same toggle** (omitted when off, written as an assistant section when on). TUI (#478): one `System` line per turn reports a compaction (`上下文已压缩：312.4k → 251.1k`, rewritten with a count when a turn trims twice, after-only when no watermark exists yet), while `context_inject` only produces the skill row — there is deliberately no toggle, since Desktop's equivalent note is off by default.

### 注 13 · In-app stream resume after background

TUI: repl records a dropped run's `x-stream-job-id` + `last_event_id` and `/resume` re-attaches with `stream_resume:{job_id,after_seq}`; the full-screen `tui` keeps the same kind of resume point (a transport interruption, or Ctrl+C whose cancel request was not acknowledged) and `/resume` in the composer re-sends the same message with `stream_resume`, without echoing the user line again — `/conv new` drops the point because the transcript is no longer the one that broke,
while switching sessions **keeps** it with that session: the whole conversation (including the resume point) parks in a
per-lane slot, so `/resume` still applies after coming back (注 14). The full-screen client does **not** auto-resume (its event loop has no retry loop); only the line modes
retry automatically. Ctrl+C stops the run; if the cancel request is not acknowledged the job may stay alive and `/resume` still applies. Cleanly finished turns are not resumable.

### 注 14 · Switch session while a turn is running

All four shells let you leave a streaming conversation and come back to it; the full-screen TUI used to refuse the switch
outright (`回合进行中：结束后再切换会话`) because its transcript was a single `Vec` on the lane. It now parks the
conversation it is leaving — transcript, in-flight `StreamCancel`, resume point, turn start time — in a per-lane slot
(`tui_mode/parked.rs`), and returning to it re-attaches that slot instead of re-fetching `GET /conversation/messages`
(the slot already holds the newest content, including a live stream).

Two rules make the split safe. First, every turn event carries its **session** (`UiEvent::Turn { session, ev }`, applied by
`LaneTx::with_session` in `tui_mode/lane_route.rs`), so a delta that arrives after the switch is written back into its own
slot and never into whatever is on screen; an event for a session no longer in memory is dropped rather than re-routed. The
wrapper keeps `UiEvent`'s 25+ variants and their 70+ dispatch sites untouched. Second, the session list (and its cursor)
stays with the connection, not the conversation — it is one fact per `serve`, so parking must not take the sidebar with it.

Sending a new turn in another session first stops the parked one (`abandon_parked_turns`: drop the approval overlay, one
`StreamCancel` cancel, no connection-level `JobCancel`). This is Desktop's rule too — `reset_abort_state_for_new_attach`
calls `ac.abort()` and bumps `attach_generation`, i.e. one turn at a time per connection — and it matters more for the TUI
because its worker is serial: without it the new turn would queue behind a run the user can no longer see.

### 注 15 · Fold a finished turn's process rows into one summary row

WASM (Desktop / Android / Web), issue #691. Once the conversation holds no `Loading` row — the closest thing to TUI's
`fold_after_turn`, since Desktop has no turn object — each run of **≥ 2 consecutive** process rows (a tool row, or a
`turn-think-*` / `turn-commentary-*` row) collapses into one summary row reading `12 步 · 12 个工具 · 完成`. A
think-only run says `N 段思考`, a tool-only run says `N 个工具`; the tail is `完成` / `有失败` / `已中断`, judged from
that run's own facts (a `Loading` member vetoes the fold) and — **only for a run with no tool rows**, which has no facts
of its own — from the turn outcome (issue #705). A turn the user stopped through Stop leaves an **anchor** (session id +
the message id of its last row at abort time) in a bounded list (16): runs inside that turn read `N 段思考 · 已中断`, an
earlier turn's run keeps `完成`, the next turn does not clear the old label, and a **second** abort adds its own anchor
instead of replacing the first. A reload drops the anchors (the same known limit as the sticky expand state).

Members stay in the DOM and are only hidden (`.chat-tui-turn-wrap--folded`, deliberately separate from
`chat-tui-turn--hidden`, which `reconcile_answer_hidden` owns), so expanding restores the rows verbatim. The summary row
itself always stays — that is what makes a run foldable again by clicking it. A run the user opened is **sticky**: later
turn ends do not re-fold it until it is clicked closed, and closing it re-arms the automatic fold. Final answers, user
messages and system notes never join a run.

Scroll position needs no re-anchor pass of its own: the browser's native scroll anchoring (`overflow-anchor: auto` on
`.messages-inner`) compensates when a fold **above** the viewport shrinks the content — `scrollTop` follows the shrink
exactly. That is guarded by `e2e/specs/scroll-anchor-fold-offset.spec.ts` (Chromium, runs in CI without a serve) and was
additionally verified on WebKit with the same probe. Only a fold that removes rows from **inside** the viewport moves
what is on screen, and that content was going away anyway.

Fold state is per-run (`{first_id}#{occurrence}` — the composite key exists because models reuse one `tool_call_id`
across turns, and a bare id made one run's expansion suppress another's fold) and is **not** carried across a reload:
hydration rewrites tool-row ids (`turn-tool-{id}`), so the plan simply re-folds on load.

Deliberately not the same as TUI's (注 1): no `/fold` slash command and no cursor mode over the summaries. The summary is
a native `<button>`, so Tab + Enter/Space toggles it — there is simply no dedicated hotkey — and the counts are
steps/tools rather than the tool's name. The TUI also keeps a per-run re-anchor log, which the browser's own anchoring
makes unnecessary here.
