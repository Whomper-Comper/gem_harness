# `gemini-harness` — Antigravity-Style Gemini Web Harness

A single-binary Rust local agentic coding and automation harness backed by your authenticated `https://gemini.google.com` web session over Chrome DevTools Protocol (CDP), paired with a dedicated Antigravity-style dark IDE Web UI.

## Key Features

- **Antigravity-Style Local Web UI** (`http://127.0.0.1:3141`, or standalone borderless window with `--app`):
  - Clean chat stream with collapsible `<details>` tool-execution cards, live streaming command output, inline colorized unified diffs, and 1-click **Revert** via pre-edit SQLite snapshots.
  - Hides Turn-1 system bootstrap boilerplate and automatic `[TOOL_RESULTS]` replies from the default stream while keeping them inspectable in the **Raw Protocol** inspector tab.
- **Toggleable Headless / Visible Chrome**:
  - Uses a persistent browser-specific `--user-data-dir` under `%LOCALAPPDATA%\gemini-harness\profiles\` (never sharing Chrome/Edge profiles, preserving Windows App-Bound Encryption).
  - Spawns Chrome directly without `--enable-automation` for smoother Google Sign-In.
  - Flip **Show Browser** ON anytime to sign into `accounts.google.com`, handle verification/CAPTCHA yourself, or switch models; flip it OFF to return to `--headless=new` while preserving the active `gemini.google.com/app/...` URL.
- **Full Structured Tool Loop**:
  - `run_command` (Windows Job Object process-tree kill on timeout/stop, closed stdin, live streaming stdout/stderr, full output logs)
  - `read_file`, `write_file`, `edit_file` (CRLF-safe matching preserving original line endings, unique-match guard, pre-edit snapshots & diffs)
  - `list_dir`, `search_files` (`.gitignore`-aware pure Rust via `ignore` + `regex`)
  - `attach_file` (uploads local files directly into `gemini.google.com` via CDP file-chooser interception / `DOM.setFileInputFiles`)
  - `send_file` (delivers previewable/downloadable artifacts to the local Web UI)
- **Hybrid Automatic + Danger Guard & Localhost Security**:
  - Default **Full Auto + Danger Guard** (with live UI toggle to **Safe Auto**): pauses with interactive **Approve & Run / Deny** cards whenever Gemini sets `"dangerous": true` / `[DANGEROUS]` or local safety rules catch destructive commands or workspace escapes.
  - Local server enforces per-launch 256-bit random session token (`HttpOnly; SameSite=Strict` cookie + Bearer auth) plus strict `Host` and `Origin` header validation to block CSRF, DNS rebinding, and Cross-Site WebSocket Hijacking.

## Quick Start

```powershell
cargo run --release
```

On startup, open the tokenized URL printed in your terminal (or pass `--app` to open a standalone Chrome app window automatically):

```powershell
cargo run --release -- --app --workspace "C:\path\to\your\project"
```

### CLI Options

| Flag                    | Description                                                        |
| ----------------------- | ------------------------------------------------------------------ |
| `--port <PORT>`         | Local Web UI port (default `3141`)                                 |
| `-w, --workspace <DIR>` | Initial workspace root directory (default current directory)       |
| `--headed`              | Start Chrome visibly instead of headless                           |
| `--headless`            | Explicitly force headless mode on startup                          |
| `--chrome <PATH>`       | Custom path to Chrome/Edge executable                              |
| `--profile-dir <DIR>`   | Custom persistent Chrome user-data directory                       |
| `--safe-auto`           | Default to Safe Auto mode (confirm non-allowlisted shell commands) |
| `--app`                 | Open the local Web UI in a standalone Chrome `--app` window        |
| `--no-browser`          | Start the local server without auto-spawning Chrome                |

## Updating `gemini.google.com` Selectors

DOM selectors live in [`selectors.json`](selectors.json) (and can also be overridden at `%LOCALAPPDATA%\gemini-harness\selectors.json`) so Google UI changes can be patched without recompiling Rust.

## Tests

```powershell
cargo test
```

Includes unit tests (`tests/unit_tests.rs`) for the tool parser, safety guard, CRLF-safe file edits/revert, and localhost server security, plus a full headless-Chrome CDP integration test (`tests/mock_gemini_e2e.rs`) against a local mock Gemini web page.
