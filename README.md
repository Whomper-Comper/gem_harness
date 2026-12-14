# `gemini-harness` — Antigravity-Style Gemini Web Harness (v0.2.1)

A single-binary Rust local agentic coding and automation harness backed by your authenticated `https://gemini.google.com` web session over Chrome DevTools Protocol (CDP), paired with a dedicated Antigravity-style pure-black dark IDE Web UI.

## Key Features

- **Antigravity-Style Local Web UI** (`http://127.0.0.1:3141`, or standalone borderless window with `--app`):
  - Clean chat stream with collapsible `<details>` tool-execution cards, live streaming command output, Markdown tables, inline colorized unified diffs, and 1-click **Revert** via pre-edit SQLite snapshots.
  - **Live Reasoning & Thought Dropdowns**: Dual-channel DOM extraction streams live `<model-thoughts>` reasoning into an expandable `Thinking…` card while keeping decoy tool blocks inside thoughts strictly quarantined from the tool parser, then auto-collapses into `Thought process` above each assistant reply.
  - Hides Turn-1 system bootstrap boilerplate and automatic `[TOOL_RESULTS]` replies from the default stream while keeping them inspectable in the **Protocol** inspector tab.
- **Bottom-Bar Model, Reasoning Effort & Quota Controls**:
  - **Model Picker Pill**: Inspect and switch active Gemini models (`2.5 Pro`, `2.5 Flash`, `Deep Think`, etc.) directly from the composer bar over CDP.
  - **Reasoning Effort Pill**: Set per-session `Fast`, `Balanced`, or `Deep Think` directives injected into Turn-1 `<reasoning_directive>` and synced with Gemini's reasoning toggle.
  - **Quota Tracker & Cooldowns**: Tracks rolling 3h / 24h requests across `Pro`, `Thinking`, and `Fast` tiers, session user vs. tool-loop turns, estimated tokens, plan presets (`Free`, `AI Pro`, `AI Ultra`), and live rate-limit cooldown countdowns.
- **Workspace Switcher & Self-Repo Protection**:
  - Top-bar workspace breadcrumb displays git branch/dirty status and a `Protected Repo` badge when inspecting `gemini-harness` itself.
  - Launching inside `gemini-harness` without `--workspace` or `--allow-self-edit` automatically falls back to your most recent external workspace or an isolated scratch sandbox (`%LOCALAPPDATA%\gemini-harness\workspaces\scratch`).
  - Mutating tools (`write_file`, `edit_file`, `run_command`) targeting `gemini-harness` require explicit Danger Guard approval unless unlocked via `--allow-self-edit` or the Workspace modal toggle.
  - 1-click recent workspace switching plus **Create New Project** (`git init` + starter `AGENTS.md`).
- **Global & Workspace `AGENTS.md` Rules Inspector**:
  - Automatically discovers, deduplicates, and merges `~/.antigravity/AGENTS.md`, `~/.antigravity/rules/*.md`, `~/.gemini/GEMINI.md`, `%LOCALAPPDATA%\gemini-harness\AGENTS.md`, and workspace `AGENTS.md` / `.antigravity/rules/*.md` (supporting YAML frontmatter `name`, `enabled`, `always_apply`).
  - Built-in **Rules** modal lets you inspect active instruction layers and edit/save Global or Workspace `AGENTS.md` live.
- **Local Composer Slash Commands**:
  - `/model [query]`, `/think <fast|medium|deep>`, `/quota`, `/rules`, `/workspace`, `/browser`, and `/new`.
- **Toggleable Headless / Visible Chrome, Multi-Account Profiles & Reliable Dispatch**:
  - Persistent browser-specific `--user-data-dir` under `%LOCALAPPDATA%\gemini-harness\profiles\` (preserving Windows App-Bound Encryption) without `--enable-automation`.
  - **Multi-Account Switcher**: Pass `--account <name>` or switch/add accounts live from Settings or the alert banner (`GET /api/browser/accounts`, `POST /api/browser/accounts/switch`); each account gets an isolated Chrome profile (`profiles/accounts/<name>/`) and CDP automatically reattaches across tab/auth redirects.
  - Fast atomic composer paste (`pasteTextAtomic` with `Input.insertText` fallback), direct `DOM.setFileInputFiles` upload fast-path, auto-deleting temp `.md` `[TOOL_RESULTS]` transport for oversized tool replies (`TempPayloadGuard`), and strict dispatch verification (`user_query_count` / `response_count` / `is_streaming`) with trusted CDP `Enter` fallback.
  - Flip **Show Browser** ON anytime from the top bar, sidebar, or Settings to sign into `accounts.google.com` or inspect the live page; flip OFF to return to `--headless=new` while preserving the active `gemini.google.com/app/...` URL.
- **Full Structured Tool Loop**:
  - `run_command` (Windows Job Object process-tree kill on timeout/stop, closed stdin, live streaming stdout/stderr, full output logs)
  - `read_file`, `write_file`, `edit_file` (CRLF-safe matching preserving original line endings, unique-match guard, pre-edit snapshots & diffs)
  - `list_dir`, `search_files` (`.gitignore`-aware pure Rust via `ignore` + `regex`)
  - `attach_file` (uploads local files directly into `gemini.google.com` via CDP file-chooser interception / `DOM.setFileInputFiles`)
  - `send_file` (delivers previewable/downloadable artifacts to the local Web UI)
- **Hybrid Automatic + Danger Guard & Localhost Security**:
  - Default **Full Auto + Danger Guard** (with live UI toggle to **Safe Auto**): pauses with interactive **Approve & Run / Deny** cards whenever Gemini sets `"dangerous": true` / `[DANGEROUS]` or local safety rules catch destructive commands, workspace escapes, or protected self-repo edits.
  - Local server enforces per-launch 256-bit random session token (`HttpOnly; SameSite=Strict` cookie + Bearer auth) plus strict `Host` and `Origin` header validation to block CSRF, DNS rebinding, and Cross-Site WebSocket Hijacking.

## Quick Start

```powershell
cargo run --release
```

Open the tokenized URL printed in your terminal, or pass `--app` to launch a standalone Chrome app window automatically:

```powershell
cargo run --release -- --app --workspace "C:\path\to\your\project"
```

### CLI Options

| Flag                    | Description                                                                 |
| ----------------------- | --------------------------------------------------------------------------- |
| `--port <PORT>`         | Local Web UI port (default `3141`)                                          |
| `-w, --workspace <DIR>` | Initial workspace root directory (defaults to recent workspace or scratch)  |
| `--headed`              | Start Chrome visibly instead of headless                                    |
| `--headless`            | Explicitly force headless mode on startup                                   |
| `--chrome <PATH>`       | Custom path to Chrome/Edge executable                                       |
| `--profile-dir <DIR>`   | Custom persistent Chrome user-data directory                                |
| `--account <NAME>`      | Named Google account profile slot (`default` or isolated `accounts/<name>`) |
| `--safe-auto`           | Default to Safe Auto mode (confirm non-allowlisted shell commands)          |
| `--app`                 | Open the local Web UI in a standalone Chrome `--app` window                 |
| `--gemini-url <URL>`    | Custom target URL (default `https://gemini.google.com/app`)                 |
| `--no-browser`          | Start the local server without auto-spawning Chrome                         |
| `--allow-self-edit`     | Explicitly unlock mutating edits inside the `gemini-harness` repo itself    |

## Updating `gemini.google.com` Selectors

DOM selectors live in [`selectors.json`](selectors.json) (and can also be overridden at `%LOCALAPPDATA%\gemini-harness\selectors.json`) so Google UI changes can be patched without recompiling Rust.

## Tests

```powershell
cargo test --all-targets
```

Includes unit tests (`src/*` and `tests/unit_tests.rs`) for workspace self-repo fingerprinting, `AGENTS.md` frontmatter merging, quota tier/cooldown parsing, tool parsing, self-repo safety policy, CRLF-safe file edits/revert, and localhost server security, plus a full headless-Chrome CDP integration test (`tests/mock_gemini_e2e.rs`) covering model switching, dual-channel `<model-thoughts>` extraction, decoy tool quarantine, 3-turn tool execution, file upload, and quota accounting.
