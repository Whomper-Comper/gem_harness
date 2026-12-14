# `gemini-harness` — Project Agent Instructions

## Stack & Layout
- **Rust 2024** (`Cargo.toml`, v0.2.1): `axum` 0.8, `tokio`, `tokio-tungstenite`, `rusqlite` (bundled SQLite), `rust-embed` (`web/` embedded into the binary), `clap`, `ignore`, `regex`, `similar`, `windows-sys` (Job Objects).
- **Web UI** (`web/index.html`, `web/styles.css`, `web/app.js`): Vanilla ES module pure-black Antigravity dark UI (`#070708` canvas, `#111114` chrome, `#15151a` composer, crisp hairline borders, zero glow). Do not alter the established dark theme palette or add frontend build steps unless requested.
- **CDP Bridge** (`src/browser/bridge.js`, `src/browser/mod.rs`, `src/browser/cdp.rs`, `selectors.json`): Injected into `gemini.google.com` over Chrome DevTools Protocol. Never pass `--enable-automation` when launching Chrome so Google Sign-In works cleanly; keep profiles isolated per executable and `--account` under `%LOCALAPPDATA%\gemini-harness\profiles\`, and auto-reattach CDP targets if a tab closes or switches during Google Account sign-in.

## Key Architecture & Safety Invariants
1. **Thought Quarantine**: `<model-thoughts>` content is extracted via `extractThoughtsFromResponse` onto `MessageRecord.thoughts` and streamed via `ServerEvent::ThinkingDelta`, while `extractResponseElement` strips `exclude_containers` before `parse_response` runs so decoy tool blocks inside model thoughts are never executed.
2. **Self-Repo Protection**: `src/workspace.rs` fingerprints `gemini-harness` (`Cargo.toml` + `selectors.json`). `evaluate_safety_with_policy` requires Danger Guard approval for `write_file`, `edit_file`, and `run_command` inside `gemini-harness` whenever `allow_self_edit` is `false`.
3. **Headless Send Verification & Temp `.md` Transport**: `BrowserManager::send_message` pastes via `pasteTextAtomic` (with `cdp.insert_text` fallback), clicks Send (or dispatches trusted CDP `Enter` if the Send button wasn't clicked), and verifies `user_query_count > prev_user_count || response_count > prev_count || is_streaming`. `[TOOL_RESULTS]` exceeding `prompt_upload_threshold_bytes` (`1_024`) use an RAII `TempPayloadGuard` `<data_dir>/tmp/turn_<session_short>_<seq>.md` upload (up to `max_uploaded_tool_result_bytes`, deleted right after `send_message`, with atomic paste fallback); stale `tmp/turn_*.md` (>10m) are swept on startup.
4. **Localhost Security**: Every `/api/*` and `/ws` endpoint must pass `validate_host`, `validate_origin`, and `is_authenticated` (per-launch 256-bit token via `HttpOnly; SameSite=Strict` cookie or `Bearer` header).
5. **Embedded Web Assets**: `rust-embed` embeds `web/` at compile time (`src/server/mod.rs`), so recompile after modifying `web/*`.

## Verified Commands
- Format: `cargo fmt --all`
- Lint: `cargo clippy --all-targets`
- Unit & Headless Chrome E2E tests: `cargo test --all-targets`
- Check / Dev run: `cargo check --all-targets` / `cargo run -- --no-browser`

## Continuation & Tool-Loop Discipline
- **Always emit `request_continue` if work remains:** Never stop mid-task with a status update when more edits, tests, or git steps remain. If a turn runs near a limit or needs another step without running a mutating tool, emit `{"tool": "request_continue", "reason": "..."}` so the harness automatically continues execution.
- **Use exact declared tool names:** Only emit tools listed in `KNOWN_TOOLS` (`run_command`, `read_file`, `write_file`, `edit_file`, `multi_edit_file`, `file_outline`, `git_status`, `git_diff`, `run_verify`, `list_dir`, `search_files`, `attach_file`, `send_file`, `request_continue`, `ask_user`). Never invent alias tool names like `replace_in_file`.

## Status
- Verified Build 2 (`v0.2.3`) implementation (`cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`: 18/18 passing, `node --check` on `web/app.js`, `web/icons.js`, `web/highlight.js`).
- Helper build-swap script: `scripts/switch-build.ps1` (do not run unprompted when release EXE builds are gated).
