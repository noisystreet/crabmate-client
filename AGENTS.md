# AGENTS.md

## Project Identity

- Project: `crabmate-client`
- Purpose: Official Client (Desktop Linux / Android Tauri shells + `crabmate-connect` + business UI `frontend/`); connects to a running `crabmate serve`; does **not** maintain the Server
- Tech stack: Rust, Tauri 2, Leptos CSR (WASM)
- Target: Desktop Linux, Android; shells load packaged `frontend/dist`; API calls go to remote `serve` (Server defaults CORS for `tauri://localhost` + `http://tauri.localhost`; set `CM_WEB_CORS_ALLOWED_ORIGINS` only for extra browser Origins, including `http://127.0.0.1:4173` when using `make web-release`)

## Directory Overview

```text
.
├── crates/crabmate-client-api/ # shared pure logic (URL / auth / secrets / approval / workspace / sessions / chat body / hash handoff / health JSON; no IO)
├── crates/crabmate-tool-card/  # tool-card compact/detail (W2: in-repo path; not git-pinned to Server)
├── crates/crabmate-connect/
├── crates/crabmate-tui/        # binary crabmate-tui (remote terminal HTTP/SSE serve client in src/serve)
├── desktop-tauri/
├── mobile-tauri/
├── web-host/                # binary crabmate-web (loopback static UI host)
├── frontend/                # Business UI; contract crabmate + protocol (crates.io semver or git rev pin)
├── e2e/                     # Playwright (browser UI)
├── fixtures/                # golden JSONL fixtures (sse_ag_ui / turn_web_v2_stored_sync)
├── .github/                 # workflows/ (ci, code-complexity, dependency-security, e2e-playwright, release) + dependabot / PR template
├── scripts/                 # one script per gate (check-*.sh, lizard / fn-param / fn-nloc ratchets, ktlint-android) + release / pack helpers, smoke-desktop-shell, e2e-playwright, set-version; rust-pkg-dirs.txt = package list single source
├── docs/
│   ├── TESTING.md
│   ├── design/
│       ├── tauri_gui_mvp_design.md
│       ├── contract_pin.md
│       ├── personal_cloud_runbook.md
│       ├── client_capability_matrix.md # Desktop / Android / Web / TUI capability cells
│       ├── remote_cli_tui.md   # remote crabmate-tui (HTTP/SSE; not in-process Agent)
│       ├── client_shared_logic.md  # extract shared pure logic across WASM / connect / tui
│       ├── coding_agent_client.md  # coding-agent review/revert plan (Waves 1–3)
│       └── shell_smoke_runbook.md
│   └── adr/                  # ADRs 0001–0005 (see Documentation Rules table)
├── CHANGELOG.md             # Release notes (English)
├── README.md                # English (default)
├── README.zh-CN.md          # Simplified Chinese
└── AGENTS.md                # Agent / contributor constraints (English only)
```

## Hard Constraints

- **Forbidden**: `path = "../crabmate_agent/..."` or any Cargo path dependency back into the Server monorepo tree
- **Forbidden**: shell spawning / bundling a `crabmate serve` sidecar
- Contract crate: **`crabmate`** with `default-features = false, features = ["protocol"]` (see `frontend/Cargo.toml`). Pin it **either** to crates.io semver (default)
  or — while Server has not published the needed version — to an immutable `git = <url>, rev = <sha>`; every manifest must carry the *same* pin line,
  and `path =` / `tag =` are forbidden (`tag` is movable, so not reproducible). Current pin: **crates.io `crabmate` `0.11.0`**
  with `default-features = false, features = ["protocol"]` — the semver shape, in force since 2026-12-27 because Server `v0.11.0` shipped
  (commit `1f5e13ba`, whose `src/` is byte-identical to the published crate). That release is **additive only** on the `protocol` face:
  `cm_api_contract::error_codes` gains `USER_DATA_CONFLICT` / `INVALID_IF_MATCH` (Server #1621, user-data optimistic locking), so no Client code had to
  change. The previous pin `0.10.0` (2026-12-10 … 2026-12-27, `f486b05d`) carried `UserPrefs.show_turn_context_inject` (Server PR #1598) plus the
  `GET /workspace/git` file list, and adds two fields to `WorkspaceGitStatusResponse` (`files: Option<…>`, `untracked_mode`, the latter mandatory), so a
  Client constructing that struct must fill both; a response from an **older** serve lacks `untracked_mode` and no longer deserializes — if you touch that
  path, treat it as "badge unavailable".
  History: the git-rev pin `e3f56e6e` held 2026-11-21 … 2026-12-10 (Server #1463, first `GET /workspace/git`); the semver pin `0.9.1` before it removed the
  `PlanStepV1` acceptance/retry/transition fields and the `AcceptanceSpec` kernel from the `protocol` face (no SSE / HTTP wire change) and dropped
  `cm_turn_layout::try_split_combined_post_tool_answer`, whose marker-split rule now lives in the Web UI; `0.8.0` held 2026-11-01 … 2026-11-11, then two
  transition git revs (`630cd3b0`, then `817157e0` = contract tag `client-contract-v0.3.0`) until `0.9.0` shipped (2026-11-15 … 2026-11-19, carrying
  `StatusShellView.context_budget` and the estimate-only `used_input_tokens`). Do not pin old package names (`crabmate-sse-protocol`, …) and do not
  enable `server`.
- Playwright E2E CI checkouts Server `serve` at git rev **`1f5e13ba95d1716bd2f0acd16116bbe41b74438e`** (= Server `v0.11.0`, the commit crates.io
  `crabmate 0.11.0` was published from — see `docs/design/contract_pin.md`)
- `crabmate-connect` is in-repo path only (`crates/crabmate-connect`); default features have **no** Tauri. Desktop/Android enable `features = ["tauri"]`
- `crabmate-client-api` is in-repo path only (`crates/crabmate-client-api`); no Tauri / `web-sys` / `reqwest` / `tokio`.
  Its **one allowed cross-crate edge** is `crabmate-client-api` → `crabmate-tool-card` (in-repo path): `tool_card_input` maps
  `sse_dispatch::ToolResultInfo` → `ToolCardInput` so both ends stop hand-copying the fields (#737 ③). The direction is
  deliberate — `crabmate-tool-card` stays `serde_json`-only and must never gain the contract crate, so the reverse edge is not allowed
- `crabmate-tool-card` is in-repo path only (`crates/crabmate-tool-card`); do not git-pin Server `crabmate-tool-card`;
  its deps stay `serde_json`-only (see the edge above)
- Boundary rules above are **mechanically enforced** by `scripts/check-boundaries.sh` (pre-commit hook + `scripts/check.sh`): client-api dependency purity, `crabmate-connect` default features stay Tauri-free, a single contract-pin shape (crates.io semver or git rev, byte-identical across all manifests), and version consistency across all Rust packages plus the shells' `tauri.conf.json` top-level `version`
- Complexity **gates**: `lizard` CCN>10 fails globally (zero rule, no per-module caps); function params ≤ 9 (`fn-param-ratchet`); function nloc ≤ 200 and Rust file ≤ 920 lines (`fn-nloc-ratchet`) — enforced by pre-commit + `scripts/check.sh`
- Layout **size** gate (`#597`, slimmed by `#748`): `scripts/layout_budget.txt` holds a few **ceilings** —
  `<dir> max=<n> scope=<recursive|direct>`, actual `.rs` lines must be **<=** `max` (shrinking is free; only an
  overshoot fails, and then you raise `max` in the same PR and say why in the PR body; a `scope=recursive`
  entry may not be an ancestor of another) — **plus the `frontend/src/app` domain list**: one bare path per
  direct subdirectory, so a new domain dir is a decision (an entry that has a ceiling counts as registered).
  `frontend/src/app/*.rs` stays frozen file-by-file in `scripts/layout_root_flat.txt` (a new root file fails;
  a listed one that vanished fails too). What remains is the part that earns its keep: the 920-line file cap
  had become the de-facto module-split rule (26 files sat at 850-920; `tui_mode/worker.rs` and
  `tui_mode/mod.rs` were **exactly** 920), so the flat-root freeze plus the domain list keep new code landing
  in a domain dir. The per-directory **equality** budget from `#597` was dropped in `#748` (80 of 141 commits
  edited it, and no commit record shows it ever stopped a design; it also failed when a domain shrank).
  `--print-baseline` re-lists the measured numbers, `--print-candidates` lists dirs >= 3,000 lines. Enforced by
  `scripts/check-layout-budget.sh` (hook + `scripts/check.sh`)
- Package versions move in **lockstep** across all Rust packages **and the shells' `tauri.conf.json`**, which Tauri stamps the .deb / APK version from; bump via `bash scripts/set-version.sh <semver>` (never hand-edit one Cargo.toml or one tauri.conf.json version)
- Package list **single source**: `scripts/rust-pkg-dirs.txt` — consumed by the `Makefile` `fmt` / `clippy` / `clean` loops, `scripts/check.sh`, and `scripts/check-boundaries.sh`; adding a package only touches this file (plus Makefile `test-*` grouping / CI cache if needed)
- Responsive breakpoint **single source**: `MOBILE_LAYOUT_BREAKPOINT_PX` in `frontend/src/app_prefs.rs`; `@media` cannot use `var()`, so CSS repeats the value under constraint — narrow `max-width: N` pairs with complementary `min-width: N + 1` (never cross-written) and other breakpoints are registered in `scripts/check-css-breakpoints.sh`; enforced by that hook + `scripts/check.sh`
- Class-name **contract gate**: every class name a consumer emits (this repo's Rust / HTML) must have a rule in the same scope's CSS (frontend / connect; third-party vendor JS runtime classes are out of contract) — intentional hooks / layer names go into `scripts/css_contract_allowlist.txt` with a `# reason`, and a stale entry (rule added, consumer gone, scope typo) fails too; enforced by `scripts/check-css-contract.sh` (hook + `scripts/check.sh`)
- Design-token **gate**: inside `frontend/styles` + `frontend/themes`, every `var(--x)` must reference a token defined in that same range, and a `var()` fallback must not contain a color literal (the fallback never applies when the token exists and renders a fixed light color when it is missing) — runtime-injected properties (Rust `style.setProperty`, Android IME, inline `style="--x: ..."`) go into `scripts/css_tokens_allowlist.txt` with a `# reason`, and a stale entry (token now defined, reference gone) fails too; a theme file (`frontend/themes/*.css`, excluding `*.example.css`) must also
  explicitly cover every token any other theme covers (union rule — otherwise the missing theme silently inherits the default dark value), with deliberately per-theme tokens (font family, radius scale) listed under `THEME_IDENTITY_TOKENS` in `scripts/css_tokens_check.py`; enforced by `scripts/check-css-tokens.sh` (hook + `scripts/check.sh`)
- CSS literal **budget gate**: in `frontend/styles/*.css` (excluding `tokens.css`, whose job is to hold literals) each file's count of `font-size` literals, of color literals (`#hex` / `rgb()` / `hsl()` / `white` / `black`), and of `border-radius` literals (`px` / `rem` / `em` / `%`; a bare `0` does not count, but a `var(--radius-x, 5px)` fallback does) must **equal** its per-file budget in `scripts/css_literals_budget.txt` — one more fails, and cleaning one up without lowering the budget fails too (the budget is ratcheted, not a floor); a stale entry (file gone / out of scope / all three
  counts 0) fails as well; enforced by `scripts/check-css-literals.sh` (hook + `scripts/check.sh`)
- Design-token **mirror gate**: color tokens have one source, `:root` in `frontend/styles/tokens.css`, but five surfaces cannot reference CSS variables and must restate the values — `mobile-tauri/src-tauri/gen/android/**/res/values/colors.xml` (the `cm_<token>` mirrors, one-to-one with `--<token>`, no other literal colors allowed), `res/values*/themes.xml` (no color literal; `Theme.crabmate_mobile` must reference `@color/cm_bg` for its four background slots and declare `android:windowLightStatusBar` / `android:windowLightNavigationBar` `= false` — the background is always the dark `--bg` token
  while `DayNight`'s light variant defaults to dark icons, invisible on a dark bar), the boot backgrounds of `frontend/index.html` / `crates/crabmate-connect/assets/connect.html` (must equal `--bg`), and the desktop WebView background `BOOT_SHELL_BG` in `desktop-tauri/src-tauri/src/desktop_main_window.rs` (must equal `--bg` — the window is created invisible and only shown after page load, but a
  resize / compositor repaint briefly exposes that layer), and the TUI terminal palette `crates/crabmate-tui/src/tui_mode/palette.rs` (each theme `const` must equal its declared source — `tokens.css` for the dark baseline, `themes/<x>.css` for the others — but **only** the slots whose struct field doc names a `--token`: `fg` / `muted` / `accent` / `info` / `bg` / `border` / `notice`. `hit` / `chrome_bg` / `selection_bg` / `overlay_bg` / `code_bg` / `ok` / `err` are **terminal-only** scales and are deliberately not bound to a CSS token — the Web semantic colors are too desaturated to survive a
  16-color downgrade at terminal font sizes. The two light themes take `bg` from `--surface-hover` instead of `--surface`; that deviation is registered per-const in `TUI_SLOT_TOKEN_OVERRIDE`, never loosened into an approximate match) — plus two holes that would otherwise fail silently: every `@color/<name>` referenced from a `themes.xml` must actually be declared in `colors.xml` (a typo like
  `cm_textt`
  only surfaces at AAPT build time), and hand-written Kotlin under `.../java/edu/crabmate` (the `ktlint-android.sh` scope, generated sources excluded) may only consume `R.color.cm_*` — any other color resource bypasses the mirror chain, since its value is written by hand; all seven rules are exact-equality with **no allowlist**, and each boot-background and native-window-background declaration must match exactly once so a rename/relocation fails instead of silently disabling the check; enforced by `scripts/check-token-mirrors.sh` (hook + `scripts/check.sh`)
- TUI palette **usage gate**: inside `crates/crabmate-tui/src/tui_mode/**/*.rs` (except `palette.rs` itself) no `Color::<Named>` (`Black` / `Red` / … / `White` / `DarkGray` / `Light*`) and no literal `Color::Rgb(0x…)` — colors must come from a `Palette` slot (`pal.fg` / `pal.muted` / `pal.notice` / `Palette::tone_style` / `Palette::notice_style`). Reason: a named color never passes through `Palette::resolve_with`, so it ignores the theme **and** survives `mono()` (which only resets the 13 slots) — i.e. it stays colored under `NO_COLOR` / `TERM=dumb`, the opposite of what `palette.rs` promises;
  `Color::Reset` stays allowed (its meaning is "no color"), and `Color::Rgb(p[0], …)` from background-image pixels is not a theme color. Opt out in place with `palette-gate: allow <reason>` on the line or the line above — an `allow` with an empty reason does **not** excuse it; known blind spot: `#[cfg(test)]` bodies and `*_tests.rs` / `tests.rs` files are not scanned (the exemption keys on the file name, not on how the module is mounted:
  `#[path]`-mounted modules carry no `#[cfg(test)]` of their own), so tests may construct fixtures with named colors; enforced by `scripts/check-tui-palette-usage.sh` (hook + `scripts/check.sh`)
- Storage-scope **gate**: the connection-bound `localStorage` key names (`crabmate-api-base-url` / `crabmate-api-bearer-token` / `crabmate-llm-thinking-mode`) and the shell-injected identifier global `__CM_CONN_KEY__` may appear **only** in `frontend/src/api/storage_scope.rs`; everything else takes the constants from there and goes through the scoped read/write in `api::browser`. Reason: `localStorage` belongs to the **origin**, not to the WebView instance, so Desktop's connection windows (all `tauri.localhost`) share one namespace — a key name defined twice drifts into a half-migrated state
  (**one key scoped, another not**), whose only symptom is "a setting followed me to the other serve", visible in multi-window sessions alone. Shell and frontend must also agree on `__CM_CONN_KEY__` (desktop injects it with `WebviewWindowBuilder::initialization_script`; a typo looks exactly like "the multi-window overwrite is back"). Application-level preferences (locale, theme, pane widths, drafts)
  are deliberately **not** scoped and stay out of this list. No allowlist; enforced by `scripts/check-storage-scope.sh` (hook + `scripts/check.sh`)
  The same gate covers the two-level anchor `crabmate-conn-fp`, which records which connection the window-level key
  currently belongs to — without it the app would borrow the other serve's setting instead of starting from defaults.
- Active-scope **gate**: reading `connection_scope::ACTIVE` (the *foreground* lane's scope) must stay an explicit,
  registered decision — inside `frontend/src/api/**` the zero-arg readers (`active_holder` / `bearer` / `is_active`)
  are only allowed for entries in `scripts/active_scope_allowlist.txt` (reason required; a stale entry fails too),
  and every file's count of zero-arg wrappers (`api_base_url` / `api_url` / `prepare_api_auth` / `auth_headers` /
  `web_api_bearer_token`) **plus zero-arg reads of `active_holder`** must **equal** its line in
  `scripts/active_scope_budget.txt` — one more fails (a background-lane path must take a `holder`), and one fewer
  fails as well (the budget ratchets down, it is not a floor). A lane-scoped async refresh takes its lane's
  `LaneFetch` (`api/lane_fetch.rs`: scope + per-lane generation) instead of reading `ACTIVE` or a module-level
  `static` counter — take a ballot, and only the newest ballot resets the loading flag
  (`docs/design/desktop_single_window_lanes.md` §7.1). Reason: a request that resolves its base URL / Bearer through `ACTIVE` is served by whichever lane
  happens to be in front, which is exactly the 2026-11-22 report where switching lanes showed the other serve's
  data. `python3 scripts/active_scope_check.py --print-baseline` re-lists current values; enforced by
  `scripts/check-active-scope.sh` (hook + `scripts/check.sh`)
- Icons **gate**: frontend icons must come from one template source and one size source — no literal `<svg` in `frontend/src/**/*.rs` except `frontend/src/icon.rs` (use the `Icon` component / `icon_*` helpers), and inside `frontend/styles/*.css` any `svg` type-selector rule's `width` / `height` (incl. `min-` / `max-`) must be `var(--icon-*)` (three tiers in `tokens.css`); opt out in place with `icon-gate: allow <reason>` on the rule's line (Rust) or in the rule's leading comment (CSS); known blind spot: it does **not** verify that a class name and the `<svg>` element are the same element, so
  `.container svg` still counts as evidence for `.container` — that regression class (e.g. the 2026-09-25 `workspace-tree-chevron` one) needs code review; enforced by `scripts/check-icons.sh` (hook + `scripts/check.sh`)
- Modal shell **gate**: `role="dialog"` / `role="alertdialog"` and `aria-modal` may only be emitted by the shared shell — no such literal in `frontend/src/**/*.rs` except `frontend/src/app/focusable_menu.rs` (which owns `FocusableModalPanel` with `dialog_role` / `labelledby` / `testid` / `stop_pointerdown` / `on_escape`); the imperative equivalent (`set_attribute("role", "dialog")`) is caught too, passing `dialog_role="dialog"` to the shell is not; opt out in place with `modal-gate: allow <reason>` on the offending line (the image lightbox builds DOM imperatively and is the one current
  exemption); enforced by `scripts/check-modal-shell.sh` (hook + `scripts/check.sh`)
- Frontend **domain layer** (`frontend/src/domain/**`): per-domain **pure rules** only — state transitions over `ChatSession` /
  `StoredMessage` and similar data. It must stay free of `web-sys` / `js-sys` / leptos signals / IO, and must not read the clock or
  generate ids: the caller injects them (`crate::session_ops` does the Web-side injection and re-exports the rules, so call sites
  do not move). Reason: that is what lets `make test-frontend` (`cargo test --lib` on the **host** target, not wasm) cover them —
  the two regenerate / retry rules had **zero** coverage for as long as they read `js_sys` inline. DOM, logging, clipboard and
  async timing belong to the call site — including the `web_sys::console` debug lines that used to sit inside a hydration closure
  (the rule now returns what it restored and the call site logs it). Enforced by `scripts/check-domain-purity.sh` (hook +
  `scripts/check.sh`): a banned token in that tree fails, with `domain-gate: allow <reason>` as the in-place opt-out.
  Known non-goals: stream-overlay flush, hydration nonce gating and `spawn_local` snapshots stay at the wiring (signals + timing),
  and rules the TUI shares (`crabmate-client-api`) are not duplicated here
- XML comment **gate**: no `--` inside the body of any XML comment across the repo (pruned of build output / deps) — XML 1.0 §2.5 forbids it and aapt2 fails resource merging with `注释中不允许出现字符串 "--"`; the usual trap is writing a CSS custom property (`--bg`) or a CLI flag (`--release`) inside a comment — drop the dashed prefix or use plain words; `mobile-tauri/src-tauri/gen/android/**/res/**` is committed Tauri mobile resource source and **is** scanned; enforced by `scripts/check-xml-comments.sh` (hook + `scripts/check.sh`)
- Toolchain **single source**: the `channel` in `rust-toolchain.toml`, and every `.github/workflows/*.yml` must pin the same compiler via `dtolnay/rust-toolchain@master` + `with: toolchain: <same version>` (never a floating `@stable` / `@beta` / `@nightly`); enforced by `scripts/check-toolchain-pin.sh` (hook + `scripts/check.sh`). Reason: the cargo hooks run the **same** commands as CI's `check` job, so a floating CI toolchain means the local clippy can be older and silently miss a newly added lint — the 2026-11-13 case was `needless_bool` on clippy 1.100 passing under a local 1.98, i.e. green
  pre-commit and a red PR. rustup resolves the file from any sub-package, so do not add a per-package `rust-toolchain.toml`
- Dependency **lockstep** across the 8 per-package lockfiles: a crate declared **directly** by more than one package must carry the *same* `version` req in
  every manifest, and one manifest may not declare the same crate twice with different reqs (`dependencies` / `dev-dependencies` / `build-dependencies` /
  `target.'cfg(..)'.dependencies`); enforced by `scripts/check-dep-lockstep.sh` (hook + `scripts/check.sh`). The contract crate `crabmate` is exempt —
  its byte-identical pin is `check-boundaries.sh`'s job. Patch-level drift inside a lockfile is **reported only, never fatal**: the eight packages target
  different platforms (wasm32 / Android / desktop), so `cargo update` lands on different patches, and failing on that would turn every dependency bump into
  an 8-lockfile edit. Reason: the **declaration** dimension is what a human can get wrong, and it is what duplicates a whole HTTP / TLS stack inside one
  binary (`reqwest` 0.12 in one package, 0.13 in another); cross-lockfile differences in *transitive* trees are normal — measured 50+ crates differ
  (`windows-sys` has four versions across packages), so "same crate, same major, repo-wide" would red 50+ crates at once and the gate would lose meaning
- Tauri IPC **contract** gate: the set of `#[tauri::command]` names the shells declare (desktop / mobile / `crabmate-connect`) must **equal** the set
  the frontend actually calls (`scripts/tauri_ipc_check.py`). Reason: a shell-only command is IPC surface nobody uses — it can rot unnoticed and it widens
  what a WebView may invoke; a frontend-only name fails at runtime as "the click did nothing". Frontend command names must therefore be **string literals**
  at the single entry point (`tauriInvoke("cmd", …)`), and the `__TAURI__` / `__TAURI_INTERNALS__` probe plus the `invoke` itself live **only** in
  `frontend/src/tauri_shell.rs`, handed to other modules through `globalThis.__CM_SHELL_INVOKE__` (module evaluation happens at wasm instantiation, before
  any UI code, so ordering is not a concern; if that module is not linked the global is undefined and callers degrade as "no shell"). The connect page's
  plain JS (`crates/crabmate-connect/assets/*.html`) is scanned too. Exemptions go to `scripts/tauri_ipc_allowlist.txt` with a `# reason` (an empty reason
  is not an exemption, and a stale entry fails just like the CSS allowlists). Enforced by `scripts/check-tauri-ipc.sh` (hook + `scripts/check.sh`)
- Web Bearer ≠ model `API_KEY`（Web Bearer：官方壳仅内存 + 本机钥匙串/Android Keystore，**禁止**明文 `localStorage`；model keys 同样走钥匙串/Keystore；chat 经 HTTPS 发送 `client_llm.api_key` — do not `PUT /user-data/secrets/client-llm` from the UI；plain browser may keep weak localStorage with an explicit warning）
- **Split decision / contracts / SSE / CORS** are authoritative in the Server repo; this repo documents shell behavior and links out
- Scratch drafts go in **`agent_space/`** (gitignored); **do not** treat `agent_space/` as committed documentation
- **EN/ZH doc sync**: when bilingual pairs exist, **update both sides in the same change** (never one side only). Current pair: `README.md` ↔ `README.zh-CN.md`. Facts, commands, paths, and constraints must match; wording may be localized; content drift is forbidden. `AGENTS.md` is English-only (no `AGENTS.zh-CN.md`)

**Cargo commands are per-package — there is no root `Cargo.toml`.** Each Rust package is its own single-package workspace with its own `Cargo.lock` (`desktop-tauri/src-tauri`, `mobile-tauri/src-tauri`, `crates/{crabmate-client-api,crabmate-tool-card,crabmate-connect,crabmate-tui}`, `web-host`, `frontend`); ADR-0004 deliberately does not merge them. A bare `cargo <cmd>` at the repo root fails with `could not find Cargo.toml`, and `cargo test -p <name>` does not work either (there is no shared workspace to select from) — run it inside the package directory, or pass `--manifest-path
<pkg>/Cargo.toml`, which is what the `Makefile` `fmt` / `clippy` loops already do. Repo-level entries: `make test` (every group) and `make test-<group>` (`test-client-api` / `test-frontend` / `test-tauri` / `test-tui` / `test-web-host` / `test-tool-card`). `scripts/check.sh` and pre-commit do **not** run `cargo test`, so `make test` is the only test entry point.

## Required Commands

```bash
make help
make frontend                # trunk → frontend/dist
make check                   # scripts/check.sh — aligned with the local hooks but WITHOUT typos / e2e format+lint / commit-msg (pre-commit is a superset)
make dependency-security     # cargo audit + cargo deny (all workspaces; not in pre-commit)
make ktlint-android          # hand-maintained Android Kotlin only (`edu/crabmate`)
make test
make desktop-dev
make desktop-release         # .deb (auto trunk --release UI)
make web-release             # crabmate-web .deb (trunk --release + loopback static host)
make tui-release             # crabmate-tui .deb (binary only; no icon, no config)
bash scripts/check-no-main-path.sh
bash scripts/check-boundaries.sh         # mechanical boundary rules (client-api purity / connect default features / contract pin shape / version sync incl. shell tauri.conf.json)
bash scripts/check-css-breakpoints.sh    # responsive breakpoints must match MOBILE_LAYOUT_BREAKPOINT_PX (single source)
bash scripts/check-css-contract.sh       # consumer class names need CSS rules in the same scope, or an allowlist entry
bash scripts/check-css-tokens.sh         # var(--x) must be defined in styles/themes; no color literal in var() fallback; themes must cover the same tokens
bash scripts/check-css-literals.sh       # per-file font-size / color / border-radius literal budget in frontend/styles must match the ratchet
bash scripts/check-token-mirrors.sh      # Android res + boot pages + the desktop window bg + TUI palette must mirror tokens.css (exact-equality, no allowlist)
bash scripts/check-tui-palette-usage.sh  # tui_mode must not hard-code named / literal colors outside palette.rs
bash scripts/check-storage-scope.sh      # connection-scoped localStorage keys live only in api/storage_scope.rs; __CM_CONN_KEY__ must match shell ↔ frontend
bash scripts/check-domain-purity.sh      # frontend/src/domain stays free of DOM / signals / clock / ids (host-testable rules)
bash scripts/check-icons.sh              # no literal <svg> outside icon.rs; svg rule sizes must be var(--icon-*)
bash scripts/check-modal-shell.sh        # role / aria-modal only emitted by app/focusable_menu.rs
bash scripts/check-xml-comments.sh       # no `--` inside XML comment bodies (XML 1.0 §2.5; aapt2 fails resource merging)
bash scripts/check-changelog-style.sh    # `[Unreleased]` entries ≤ 100 chars; released sections are frozen
bash scripts/check-md-line-length.sh     # every Markdown line <= MAX_COLS display cols (currently the longest existing line, ratcheting down to 160; only fenced code blocks exempt)
bash scripts/check-toolchain-pin.sh      # rust-toolchain.toml channel must equal every workflow's pinned toolchain
bash scripts/check-dep-lockstep.sh       # direct deps share one version req across the 8 packages; patch drift is reported, not fatal
bash scripts/check-tauri-ipc.sh          # shell #[tauri::command] set must equal the frontend call sites (dead / unknown commands fail)
bash scripts/ensure-tauri-dist-stubs.sh  # desktop/mobile dist stubs for tauri codegen
bash scripts/set-version.sh 0.5.1        # bump all Rust package versions (+ Cargo.locks + shell tauri.conf.json) in one step
bash scripts/lizard-rust.sh              # any function with CCN>10 fails (global zero rule; no per-module caps)
bash scripts/fn-param-ratchet.sh         # function param cap: lizard max params <= 9
bash scripts/fn-nloc-ratchet.sh          # function nloc <= 200 and Rust file <= 920 lines
bash scripts/check-layout-budget.sh      # size ceilings (<= max) + app/ domain list + flat-file freeze (#597, #748)
bash scripts/dependency-security.sh      # cargo audit + cargo deny; not in pre-commit / check.sh
bash scripts/ktlint-android.sh           # needs java; `--format` to fix
make smoke-desktop-shell        # or ./scripts/smoke-desktop-shell.sh; needs a usable crabmate serve binary + xvfb; not in CI
bash scripts/probe-desktop-shell.sh   # headless probe of the REAL shell (xvfb + injected self-check; panic in the probe log -> exit 1); not in CI
make e2e-playwright              # or ./scripts/e2e-playwright.sh; needs frontend/dist + serve; pre-commit only runs its format/lint
```

## GitHub Flow

Delivery model: branch from `main`, open a PR, merge back after checks are green. `main` stays releasable — no direct pushes for feature work, keep branches short-lived and PRs small.

- **Start from an Issue**: new plans, designs and non-trivial refactors need a tracking Issue first (`gh issue create`) stating the problem, the intended scope and the explicit non-goals. Trivial fixes (typo, one-line bug fix) may skip it. Contract-level decisions (SSE / CORS / Bearer / API base / error codes) are authoritative in the **Server** repo — file there when the change is contract-level, and link it from the Client Issue.
- **Link the PR to its Issue**: the PR body references the tracking Issue — `Closes #123` when the PR completes it, `Refs #123` when it only advances it (keep the Issue open in that case). Do not widen scope inside a PR; file a follow-up Issue instead.
- **Issue / PR templates**: `.github/ISSUE_TEMPLATE/` (`bug_report.md` / `feature_request.md` / `config.yml`) and `.github/pull_request_template.md`. `gh issue create` / `gh pr create` do **not** pick them up on their own — pass `-T/--template` or write the body in the same structure, otherwise the surface / Server-dependency fields get dropped. Contract-level defects belong in the **Server** repo (the templates say so in their comments).
- **Branch naming**: `type/short-slug`, where `type` is one of the `commit-msg` types (`feat` / `fix` / `refactor` / `docs` / `test` / `chore` / `ci` / `build` / `style` / `perf` / `revert`). Include the Issue number when one exists (`feat/842-ltm-hybrid-retrieval`). `main` is the only long-lived branch; delete the branch after merge.
- **Tidy history before opening the PR**: squash WIP / "fix review" / typo commits into the commit they belong to (`git rebase -i origin/main`) **before** `gh pr create`, so the PR is a small set of intentional commits (usually one; split by theme only when it helps review) and each commit passes the gate on its own. Rewriting the history of an already-open PR branch still needs owner approval (see the `--force-with-lease` rule below)
- **Rebase before push**: `git fetch origin main` → `git rebase origin/main`, then re-run the gate. A `--force-with-lease` needed by the rebase requires explicit owner approval.

## Release & versioning

- **Version lockstep**: every Rust package carries the same version, and each shell's `tauri.conf.json` repeats it (Tauri stamps the .deb / APK from there); bump via `bash scripts/set-version.sh <semver>` — never hand-edit one `Cargo.toml` or one shell `tauri.conf.json` (see **Hard Constraints**).
- **Tag format**: `v*` (e.g. `v0.5.1`). `.github/workflows/release.yml` builds the **real** UI (`trunk build --release`) and produces the desktop / web / tui `.deb` artifacts plus the GitHub Release.
- **Only tag a commit that is on `main`**: the workflow's `guard` job fails the run when the tag commit is not reachable from `origin/main` (`push tags only after merge`). Merge first, then tag.
- **Release notes come from `CHANGELOG.md`**: move `[Unreleased]` into the version section **before** tagging — the notes are extracted from that section.
- **The contract pin is not a Client release decision**: `docs/design/contract_pin.md` pins the Server contract, and the policy authority is the Server repo (`docs/design/client_contract_versioning.md`).

## Documentation Rules

When updating docs:

1. **Bilingual pairs**: changing `README.md` requires `README.zh-CN.md` (and vice versa); any future `*.zh-CN.md` pairs follow the same rule. `AGENTS.md` stays English-only
2. **Same PR / same intent**: do not leave “translate later” half-updated docs
3. **CHANGELOG**: user-facing changes go under `[Unreleased]` in English (no separate `CHANGELOG.zh-CN.md`)

| Change type | Update where |
|-------------|--------------|
| User-visible shell behavior / startup | **`README.md` + `README.zh-CN.md`** (must sync), plus `desktop-tauri/` / `mobile-tauri/` READMEs |
| Agent / contributor constraints | **`AGENTS.md`** (English only) |
| UI build / trunk | `frontend/README.md` |
| Shell architecture / lifecycle / connect model | `docs/design/tauri_gui_mvp_design.md` |
| Desktop multi-window / multi-connection (open / registry / focus / approval notify / per-window allowlist + bearer) | `docs/design/desktop_multi_window.md` |
| Single-window multi-lane, route B (tag switching only — no split view; lane container / keep-alive / left-rail lane rows) | `docs/design/desktop_single_window_lanes.md` (Proposed) |
| Android stream FGS / approval notifications | `docs/adr/0002-android-approval-notification-foreground-keepalive.md` (Accepted) |
| Chat cards for file-backed context inject / skill path | `docs/adr/0003-chat-file-context-inject-cards.md` (Proposed — no fake cards without Server metadata; slash skill path is Client-only) |
| Shared pure logic extract (WASM / connect / tui) | `docs/design/client_shared_logic.md` |
| Multi-client repo maintenance (single-workspace trade-off, boundary guards, version bump) | `docs/adr/0004-multi-client-repo-maintenance.md` (Proposed) |
| Status bar conversation-context watermark (same-口径 fill + drop after compaction; late visibility is deliberate) | `docs/adr/0005-status-bar-context-watermark.md` (Accepted) |
| Context-usage visualization page (status-bar *Conversation* chip → read-only full-screen rectangular stacked bar; no protocol change) | `docs/design/context_usage_visualization.md` |
| Desktop / Android / Web / TUI capability alignment | `docs/design/client_capability_matrix.md` (update the cell in the same PR as the capability) |
| Chat UI follow-ups (composer / transcript / a11y) | `docs/design/chat_ui_todo.md` |
| Coding-agent client (review / revert loop; not full IDE) | `docs/design/coding_agent_client.md` (Wave 1 checkboxes stay in `chat_ui_todo.md`; restore/changelog JSON authority is Server) |
| TUI usability plan (align with Desktop chat) | `docs/design/tui_usability.md` |
| Session switch while a turn is running (TUI: event session tag + parked slot) | `docs/design/tui_session_switch.md` |
| TUI settings panel (align with Desktop settings) | `docs/design/tui_settings_panel.md` |
| TUI multi-server / multi-lane parallel agents | `docs/design/tui_multi_server.md` |
| Display-crate sink checklist (consumer side) | `docs/design/display_crate_sink.md` |
| Icon unification (shared `Icon` component / `--icon-*` tokens) | `docs/design/icon_unification.md` |
| Markdown rendering follow-ups | `docs/design/markdown_render_todo.md` |
| UI issue backlog (shell-wide) | `docs/design/ui_issue_todo.md` |
| Manual shell smoke steps | `docs/design/shell_smoke_runbook.md` |
| Debugging the desktop shell headless (xvfb + shell-injected self-check probe; single-instance / embedded-asset / WebKit-cache traps; why a Chromium-green suite can still be broken on the desktop) | `docs/design/desktop_shell_debugging.md`; runnable as `scripts/probe-desktop-shell.sh` |
| Personal cloud (shell → remote API-only) | `docs/design/personal_cloud_runbook.md`; VPS/Caddy authority is Server |
| Frame coalescing / scheduling contract (one lane, focus-aware channel, cancel, `flush_now`) | `docs/design/frame_scheduling.md` |
| Shell smoke / pre-commit / CI commands | `docs/TESTING.md` |
| Issue / PR templates | `.github/ISSUE_TEMPLATE/` (`bug_report.md` / `feature_request.md` / `config.yml`) + `.github/pull_request_template.md`; keep the three issue files and the PR template consistent in the same PR |
| Dependency audit (`cargo audit` / `cargo deny`) | `deny.toml`; CI `.github/workflows/dependency-security.yml`; not in pre-commit |
| Cross-package dependency lockstep (manifest reqs + lockfile report) | `scripts/check-dep-lockstep.sh`; rationale in `AGENTS.md` Hard Constraints |
| User/maintainer release notes | 注 1（见文末） |
| Contract pin tag / rev | `docs/design/contract_pin.md`; policy authority is Server |
| SSE / CORS / Bearer / API base / `CM_WEB_*` / error codes + `request_id` / contract semver | **Server** `docs/`; this repo only links |
| `client-contract-v*` release policy | **Server** `docs/design/client_contract_versioning.md` (linked below); this repo only pins the shape in `docs/design/contract_pin.md` |
| Path A progress checkboxes | Server `docs/design/client_shell_split_todo.md` |

## Coding Rules

- Follow existing shell code style
- **New code lands in a domain directory** — `frontend/src/app/<domain>/`, not a new flat file with a `_toolbar` / `_parts` suffix; the `frontend/src/app` domain list lives in `scripts/layout_budget.txt` (a new domain dir is a decision) and `frontend/src/app/*.rs` only shrinks (`#597`)

### Before committing

- **Review your own diff before committing**: read `git diff` / `git diff main...HEAD` the way a reviewer would, and fix what you find — correctness first (wrong signal, byte-level change to fixture/protocol text, dropped frames, off-by-one), then leftovers (dead helper, unused import, comment that no longer matches the code, scope creep). Important defects are fixed **in the same change**; anything out of scope goes to the PR body's follow-ups rather than being fixed quietly
- Run the gate first, then commit: `pre-commit run --all-files`; if `pre-commit` is not installed, fall back to `bash scripts/check.sh`
- Re-run until green — **forbidden**: `git commit --no-verify`
- `pre-commit run --all-files` skips the `commit-msg` stage, so a green manual run does not validate the commit subject — the type is only checked when you actually `git commit`
- Hook prerequisites: the three complexity hooks (`lizard-rust` / `fn-param-ratchet` / `fn-nloc-ratchet`) need `pip install lizard`; `ktlint-android` needs a local JDK 17+ (the first run downloads the pinned ktlint CLI); `taplo` hooks self-skip when taplo is absent
- Cargo hooks and CI run whatever `rust-toolchain.toml` pins; if that toolchain is not installed yet, rustup downloads it on the first `cargo` call (slow once, then cached). Do not "fix" a clippy failure by `rustup default`-ing a different version locally — the point of the pin is that both sides see the same lints
- Covered by pre-commit: every `check-*.sh` gate, `cargo fmt` + per-package clippy (incl. frontend wasm32), the three complexity ratchets, ktlint, typos, and the e2e format/lint (`e2e-format` / `e2e-lint`)
- Not covered by pre-commit (run separately or in CI): `cargo test`, the desktop shell smoke (`./scripts/smoke-desktop-shell.sh`), the Playwright run itself (`./scripts/e2e-playwright.sh`; only its format/lint is gated), `make dependency-security`

### Commit subjects

- Format: `<type>(<optional scope>): <中文简述> / <English brief>`
- Types are enforced by the `commit-msg` hook; keep its `conventional-pre-commit` `args` in `.pre-commit-config.yaml` in sync with this list: `feat`, `fix`, `refactor`, `docs`, `test`, `chore`, `ci`, `build`, `style`, `perf`, `revert`
- Scope follows the shell / area touched, e.g. `desktop`, `mobile`, `connect`, `docs`
- The bilingual half is human-enforced; examples:

  ```text
  docs(desktop): 对齐路径 A 薄壳说明 / align thin-shell docs with path A
  chore: 增加 pre-commit 与 check 脚本 / add pre-commit and check script
  ```

## Server doc index (read-only links)

- [client_shell_split.md](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_shell_split.md)
- [client_contract_versioning.md](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_contract_versioning.md)
- [client_turn_smoke_runbook.md](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_turn_smoke_runbook.md) (host + contracts; shell steps follow this repo’s `shell_smoke_runbook`)
- [SSE协议.md](https://github.com/noisystreet/CrabMate/blob/main/docs/SSE协议.md)
- [配置说明.md](https://github.com/noisystreet/CrabMate/blob/main/docs/配置说明.md)
- [client_ui_runtime_split.md](https://github.com/noisystreet/CrabMate/blob/main/docs/design/client_ui_runtime_split.md)
- [个人VPS部署指南.md](https://github.com/noisystreet/CrabMate/blob/main/docs/个人VPS部署指南.md)

## 表格长备注
### 注 1 · User/maintainer release notes

`CHANGELOG.md` (English; Keep a Changelog; move Unreleased into a version section on release). **Entry style**: one `[Unreleased]` entry ≤ 100 characters — a single sentence of what changed; the why / cost / mechanisms / alternatives / verification counts go to the PR body, durable rationale goes to `docs/design/`. Released sections are **frozen** (they are the published release notes `release.yml` extracts verbatim): never rewrite them, add a `**Summary**` paragraph above a long section instead. Enforced by `scripts/check-changelog-style.sh` (hook + `scripts/check.sh`; `[Unreleased]` only)
