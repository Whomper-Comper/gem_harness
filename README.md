# `gemini-harness` — Antigravity-Style Gemini Web Harness (v0.3.1)

A single-binary Rust local agentic coding and automation harness backed by your authenticated `https://gemini.google.com` web session via a real **Firefox** profile (prioritizing Firefox Nightly / Developer Edition) and a local WebExtension `.xpi` bridge (no WebDriver/bot flags), paired with a dedicated Antigravity-style pure-black dark IDE Web UI.

## Key Features

- **Antigravity-Style Local Web UI** (`http://127.0.0.1:3141`, or auto-opened in your default browser with `--app`):
  - Clean chat stream with collapsible `<details>` tool-execution cards, live streaming command output, Markdown tables, syntax-highlighted code blocks (`web/highlight.js`), inline colorized unified diffs, and 1-click **Revert** via pre-edit SQLite snapshots.
  - Tabbed right-hand side panel (**Overview**, **Changes**, **Agents**, **Artifacts**, **Terminal**, **Protocol**) with `Ctrl+Shift+B` toggle / `Ctrl+Shift+M` maximize, plus interactive text/code artifact **Preview**, **Comment in Chat** quoting, and **Export PDF**.
  - Native branding & SVG/PNG/ICO app icons (`build.rs` `winresource`, `/favicon.ico`, `web/icons.js`), non-blocking dark toasts and `<dialog>` modals, vertical tool rail, and `Ctrl+K` command palette.
  - **Live Reasoning & Thought Dropdowns**: Dual-channel DOM extraction streams live `<model-thoughts>` reasoning into an expandable `Thinking…` card while keeping decoy tool blocks inside thoughts strictly quarantined from the tool parser, then auto-collapses into `Thought process` above each assistant reply.
  - Hides Turn-1 system bootstrap boilerplate and automatic `[TOOL_RESULTS]` replies from the default stream while keeping them inspectable in the **Protocol** inspector tab.
- **Bottom-Bar Model, Reasoning Effort & Live Quota Controls**:
  - **Model Picker Pill**: Inspect and switch active Gemini models (`2.5 Pro`, `2.5 Flash`, `Deep Think`, etc.) directly from the composer bar.
  - **Reasoning Effort Pill**: Set per-session `Fast`, `Balanced`, or `Deep Think` directives injected into Turn-1 `<reasoning_directive>` and synced with Gemini's reasoning toggle.
  - **Live Gemini Usage Limits & Activity (`POST /api/quota/refresh`)**: Scrapes actual live usage percentages, plan label, and reset timers directly from Gemini Web's **Settings -> Usage Limits** page (no guessed caps), paired with observed local rolling 3h / 24h counts, session turn/token telemetry, and rate-limit cooldown countdowns.
- **Workspace Switcher, `@file` Auto-Attach & Self-Repo Protection**:
  - Top-bar workspace breadcrumb displays git branch/dirty status and a `Protected Repo` badge when inspecting `gemini-harness` itself.
  - Launching inside `gemini-harness` without `--workspace` or `--allow-self-edit` automatically falls back to your most recent external workspace or an isolated scratch sandbox (`%LOCALAPPDATA%\gemini-harness\workspaces\scratch`).
  - Mutating tools (`write_file`, `edit_file`, `multi_edit_file`, `run_command`) targeting `gemini-harness` require explicit Danger Guard approval unless unlocked via `--allow-self-edit` or the Workspace modal toggle.
  - 1-click recent workspace switching, `library.json` workspace picker, and **Create New Project** (`git init` + starter `AGENTS.md`).
  - **`@file` Fuzzy Autocomplete & Auto-Attach (`src/tools/auto_attach.rs`)**: Type `@` to fuzzy-pick workspace files or reference files/screenshots naturally, with SHA-256 deduplication per thread.
  - **SQLite WAL + FTS5 Search, Knowledge Base & Export**: Full-text session search, `knowledge_items` FTS5 store (`/api/knowledge`), WebSocket sequence-number gap replay, and `/export` + `/handoff` session exports.
- **Global & Workspace `AGENTS.md` Rules Inspector**:
  - Automatically discovers, deduplicates, and merges `~/.antigravity/AGENTS.md`, `~/.antigravity/rules/*.md`, `~/.gemini/GEMINI.md`, `%LOCALAPPDATA%\gemini-harness\AGENTS.md`, and workspace `AGENTS.md` / `.antigravity/rules/*.md` (supporting YAML frontmatter `name`, `enabled`, `always_apply`).
  - Built-in **Rules** modal lets you inspect active instruction layers and edit/save Global or Workspace `AGENTS.md` live.
- **Local Composer Slash Commands**:
  - `/model [query]`, `/think <fast|medium|deep>`, `/quota`, `/rules`, `/workspace`, `/browser`, `/export`, `/handoff`, and `/new`.
- **Real Firefox Profile + `.xpi` WebExtension Bridge, Multi-Account Identity & Reliable Dispatch**:
  - Prioritizes **Firefox Nightly** and **Firefox Developer Edition** (falling back to standard Firefox) with isolated `-profile <dir> -no-remote` profiles under `%LOCALAPPDATA%\gemini-harness\profiles\` and a persistent `"Gemini Harness"` container tab — zero `--remote-debugging-port` or `--marionette` bot flags so Google Sign-In works cleanly.
  - Auto-packages `<profile>/extensions/gemini-harness-bridge@local.xpi` with the active server port and per-launch auth token, connects over `/ws/firefox-bridge?token=...`, auto-attaches on connection/Re-check, and dispatches CSP-safe `bridge_call` RPCs without `eval()` or `new Function()`.
  - **Multi-Account Switcher with Avatar & Email Indicator**: Pass `--account <name>` or switch/add accounts live from Settings or the alert banner (`GET /api/browser/accounts`, `POST /api/browser/accounts/switch`); caches each signed-in Google account's avatar, display name, and email in SQLite and displays it on the topbar browser pill and Settings switcher.
  - Fast atomic composer paste (`pasteTextAtomic` with `insert_text` / `insertTextFallback` fallback), direct `input[type='file']` upload fast-path, auto-deleting temp `.md` `[TOOL_RESULTS]` transport for oversized tool replies (`TempPayloadGuard`), and strict dispatch verification (`user_query_count` / `response_count` / `is_streaming`) with `Enter` fallback.
  - Flip **Show Browser** ON anytime from the top bar, sidebar, or Settings to sign into `accounts.google.com` or inspect the live page; flip OFF to return to headless mode while preserving the active `gemini.google.com/app/...` URL.
- **Full Structured Tool Loop (Batched Parallel Execution)**:
  - `run_command` (Windows Job Object process-tree kill on timeout/stop, partial timeout output preservation, closed stdin, live streaming stdout/stderr, full output logs)
  - `read_file`, `write_file`, `edit_file`, `multi_edit_file`, `file_outline` (CRLF-safe matching preserving original line endings, unique-match guard, BOM/line-range hints, pre-edit snapshots & diffs)
  - `git_status`, `git_diff`, `run_verify` (repo inspection and project verification runner)
  - `list_dir`, `search_files` (`.gitignore`-aware pure Rust via `ignore` + `regex`)
  - `attach_file` (uploads local files directly into `gemini.google.com`) and `send_file` (delivers previewable/downloadable artifacts to the local Web UI)
  - `invoke_subagent` (runs delegated `research` / subagent prompts in secondary browser tabs), `request_continue`, and `ask_user` for controlled multi-step execution
- **`Discord-Antigravity-MCP` Bridge (`src/integrations/discord_bridge.rs`)**:
  - Optional Connect-RPC compatibility (`ListConversations`, `CreateConversation`), 60s `/api/v1/ls-heartbeat`, native `long-work-ping` to `/api/v1/notify`, automatic `claim_task`/`complete_task` scoped strictly to `[Discord Session Context]` prompts, and port `3141` collision guard.
- **Hybrid Automatic + Danger Guard & Localhost Security**:
  - Default **Full Auto + Danger Guard** (with live UI / CLI switches for **Safe Auto**, **Turbo**, and **Dangerous**): pauses with interactive **Approve & Run / Deny** cards whenever Gemini sets `"dangerous": true` / `[DANGEROUS]` or local safety rules catch destructive commands, sensitive files, shell-wrapper escapes, workspace escapes, or protected self-repo edits.
  - Local server enforces per-launch 256-bit random session token (`HttpOnly; SameSite=Strict` cookie + `Authorization: Bearer` / `sessionStorage` `#token=` fallback for `--app` windows + `/ws?token=` auth) plus strict `Host` and `Origin` header validation to block CSRF, DNS rebinding, and Cross-Site WebSocket Hijacking.

## Quick Start

```powershell
cargo run --release
```

Open the tokenized URL printed in your terminal, or pass `--app` to open the Web UI in your default browser automatically:

```powershell
cargo run --release -- --app --workspace "C:\path\to\your\project"
```

To point at a specific Firefox executable or custom profile directory:

```powershell
cargo run --release -- --firefox "C:\Program Files\Firefox Nightly\firefox.exe" --workspace "C:\path\to\your\project"
```

### CLI Options

| Flag                                | Description                                                                 |
| ----------------------------------- | --------------------------------------------------------------------------- |
| `--port <PORT>`                     | Local Web UI port (default `3141`)                                          |
| `-w, --workspace <DIR>`             | Initial workspace root directory (defaults to recent workspace or scratch)  |
| `--headed`                          | Launch Firefox visibly on startup instead of headless                       |
| `--headless`                        | Explicitly force headless mode on startup                                   |
| `--firefox <PATH>` (`--browser-path`)| Custom path to Firefox executable                                          |
| `--profile-dir <DIR>` (`--firefox-profile`)| Custom persistent Firefox profile directory                          |
| `--account <NAME>`                  | Named Google account profile slot (`default` or isolated `accounts/<name>`) |
| `--safe-auto`                       | Default to Safe Auto mode (confirm non-allowlisted shell commands)          |
| `--turbo`                           | Default to Turbo mode (allow working outside the workspace sandbox)         |
| `--dangerous`                       | Default to Dangerous mode (bypass safety prompts and sandbox limits)        |
| `--app`                             | Open the local Web UI in your default browser on startup                    |
| `--gemini-url <URL>`                | Custom target URL (default `https://gemini.google.com/app`)                 |
| `--no-browser`                      | Start the local server without auto-spawning Firefox                        |
| `--allow-self-edit`                 | Explicitly unlock mutating edits inside the `gemini-harness` repo itself    |

## Updating `gemini.google.com` Selectors

DOM selectors live in [`selectors.json`](selectors.json) (and can also be overridden at `%LOCALAPPDATA%\gemini-harness\selectors.json`) so Google UI changes can be patched without recompiling Rust.

## Tests

```powershell
cargo test --all-targets
```

Includes 27 tests across `src/*`, `tests/unit_tests.rs`, and `tests/mock_gemini_e2e.rs` covering workspace self-repo fingerprinting, `AGENTS.md` frontmatter merging, live Gemini Usage Limits parsing, Google account identity caching, parallel batching prompts, secondary-tab `invoke_subagent` protocol, tool parsing & safety hardening, `@file` auto-attach & FTS5 session/knowledge search, Discord-Antigravity-MCP Connect-RPC callbacks, Firefox `.xpi` packaging, CSP-safe `bridge_call` RPC, late extension auto-attach, and localhost server security. See [`docs/v0.4-plan.md`](docs/v0.4-plan.md) for the full v0.4 roadmap.
