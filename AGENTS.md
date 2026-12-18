# `gemini-harness` — Project Agent Instructions

## Stack & Layout
- **Rust 2024** (`Cargo.toml`, v0.3.1): `axum` 0.8, `tokio`, `tokio-tungstenite`, `rusqlite` (bundled SQLite with WAL + FTS5), `rust-embed` (`web/` embedded into the binary), `clap`, `ignore`, `regex`, `sha2`, `similar`, `windows-sys` (Job Objects), `winresource` (`build.rs`).
- **Web UI** (`web/index.html`, `web/styles.css`, `web/app.js`): Vanilla ES module pure-black Antigravity dark UI (`#070708` canvas, `#111114` chrome, `#15151a` composer, crisp hairline borders, zero glow). Do not alter the established dark theme palette or add frontend build steps unless requested.
- **Browser Engine & WebExtension Bridge** (`src/browser/bridge.js` v6, `src/browser/backend.rs`, `src/browser/firefox_ext.rs`, `src/browser/mod.rs`, `firefox-ext/`, `selectors.json`): Real Firefox profile driver prioritizing **Firefox Nightly** / **Firefox Developer Edition** (fallback to standard Firefox), launched with `-profile -no-remote` (no `--remote-debugging-port` or `--marionette` bot flags) and persistent `"Gemini Harness"` container tab. `bootstrap_firefox_profile()` packs `<profile>/extensions/gemini-harness-bridge@local.xpi` (stored ZIP with `manifest.json`, `bridge.js`, `content.js`, and `background.js` carrying the active port + launch token) so Nightly/Dev Edition auto-loads the extension and connects to `/ws/firefox-bridge?token=...` using CSP-safe `bridge_call` RPC (zero `eval`/`new Function`). Keep profiles isolated per `--account` under `%LOCALAPPDATA%\gemini-harness\profiles\`.

## Key Architecture & Safety Invariants
1. **Thought Quarantine**: `<model-thoughts>` content is extracted via `extractThoughtsFromResponse` onto `MessageRecord.thoughts` and streamed via `ServerEvent::ThinkingDelta`, while `extractResponseElement` strips `exclude_containers` before `parse_response` runs so decoy tool blocks inside model thoughts are never executed.
2. **Self-Repo Protection**: `src/workspace.rs` fingerprints `gemini-harness` (`Cargo.toml` + `selectors.json`). `evaluate_safety_with_policy` requires Danger Guard approval for `write_file`, `edit_file`, and `run_command` inside `gemini-harness` whenever `allow_self_edit` is `false`.
3. **Headless Send Verification & Temp `.md` Transport**: `BrowserManager::send_message` pastes via `pasteTextAtomic` (with `insert_text` / `insertTextFallback` fallback), clicks Send (or dispatches `Enter` if the Send button wasn't clicked), and verifies `user_query_count > prev_user_count || response_count > prev_count || is_streaming`. `[TOOL_RESULTS]` exceeding `prompt_upload_threshold_bytes` (`1_024`) use an RAII `TempPayloadGuard` `<data_dir>/tmp/turn_<session_short>_<seq>.md` upload (up to `max_uploaded_tool_result_bytes`, deleted right after `send_message`, with atomic paste fallback); stale `tmp/turn_*.md` (>10m) are swept on startup.
4. **Localhost Security**: Every `/api/*` and `/ws` endpoint must pass `validate_host`, `validate_origin`, and `is_authenticated` (per-launch 256-bit token via `HttpOnly; SameSite=Strict` cookie, `Authorization: Bearer` header — including `sessionStorage` `gh_launch_token` fallback from `/#token=...` — or validated `/ws?token=...` query parameter); `/ws/firefox-bridge` validates `Host` and `?token=` via `constant_time_eq`.
5. **Embedded Web Assets**: `rust-embed` embeds `web/` at compile time (`src/server/mod.rs`), so recompile after modifying `web/*`.

## Verified Commands
- Format: `cargo fmt --all`
- Lint: `cargo clippy --all-targets`
- Unit & Mock Extension E2E tests: `cargo test --all-targets`
- JS syntax checks: `node --check firefox-ext/background.js`, `node --check firefox-ext/content.js`, `node --check web/app.js`
- Check / Dev run: `cargo check --all-targets` / `cargo run -- --no-browser`

## Continuation & Tool-Loop Discipline
- **Always emit `request_continue` if work remains:** Never stop mid-task with a status update when more edits, tests, or git steps remain. If a turn runs near a limit or needs another step without running a mutating tool, emit `{"tool": "request_continue", "reason": "..."}` so the harness automatically continues execution.
- **Use exact declared tool names:** Only emit tools listed in `KNOWN_TOOLS` (`run_command`, `read_file`, `write_file`, `edit_file`, `multi_edit_file`, `file_outline`, `git_status`, `git_diff`, `run_verify`, `list_dir`, `search_files`, `attach_file`, `send_file`, `request_continue`, `ask_user`, `invoke_subagent`). Never invent alias tool names like `replace_in_file`.

## Status
- Verified `v0.3.1` + `v0.4` Steps 1–5 (`docs/v0.4-plan.md`) + **P0 / P0.5** (JSON-aware fence parser, turn recovery, Firefox-only real-profile `.xpi` WebExtension bridge prioritizing Firefox Nightly / Developer Edition, CSP-safe `bridge_call` RPC, default-browser `--app` launch, and instant extension auto-attach / Re-check).
- Latest verification: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets` (27/27 passing: 5 lib + 21 unit + 1 mock E2E), `node --check` (`firefox-ext/background.js`, `firefox-ext/content.js`, `web/app.js`), and release EXE build (`target/release/gemini-harness.exe`).
- Helper build-swap script: `scripts/switch-build.ps1` (do not run unprompted when release EXE builds are gated).
