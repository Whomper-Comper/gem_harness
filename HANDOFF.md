# `gemini-harness` Session Handoff

**Date:** 2026-12-13  
**Repository:** `https://github.com/Whomper-Comper/gem_harness.git` (`main`)  
**Current Version:** `v0.2.1` (Build 0 — fast `.md` payload transport, strict dispatch, multi-account & CDP recovery)  
**Master Roadmap:** [`docs/v0.3-plan.md`](docs/v0.3-plan.md)

---

## 1. Completed & Verified Changes (`v0.2.1` / Build 0)

All changes passed `node --check web/app.js`, `node --check src/browser/bridge.js`, `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings` (0 warnings), and `cargo test --all-targets` (**17/17 passing**: 4 lib tests, 12 unit tests, 1 headless Chrome E2E test).

### Step 0 Transport & Dispatch Hardening (`src/browser/bridge.js`, `src/browser/mod.rs`, `src/agent/loop_runner.rs`, `src/config.rs`, `src/main.rs`)
- **Atomic Composer Paste & Strict Dispatch Verification:**
  - `send_message` in `src/browser/mod.rs` now uses `pasteTextAtomic(text)` first (falling back to `cdp.insert_text` and `insertTextFallback` if needed), reads `{ clickedButton, usedFallback }` from `clickSend()`, and dispatches trusted `cdp.dispatch_enter()` whenever `!click_res.clicked_button`.
  - `verify_dispatch_inner` no longer treats `composerTextLength() == 0` alone as proof of send; it requires `user_query_count > prev_user_count || response_count > prev_count || is_streaming`.
- **Direct Upload Fast-Path:**
  - `upload_files_inner` checks `hasDirectFileInput()` to try `DOM.setFileInputFiles` directly before opening Gemini's `+` file chooser, and polls `getUploadStatus()` every `50ms`.
- **Auto-Deleting Temp `.md` `[TOOL_RESULTS]` Transport:**
  - `HarnessConfig` adds `prompt_upload_threshold_bytes` (`1_024`) and `max_uploaded_tool_result_bytes` (`48_000`), wired into `AgentOrchestrator::with_upload_thresholds` in `src/main.rs`.
  - When `[TOOL_RESULTS]` exceeds `prompt_upload_threshold_bytes`, `execute_loop` formats with `max_uploaded_tool_result_bytes`, writes `<data_dir>/tmp/turn_<session_short>_<seq>.md` guarded by RAII `TempPayloadGuard` (deleted immediately after `send_message` returns or on drop), attaches it, and sends a 1-line stub in Quill — automatically falling back to atomic inline paste if the upload fails.
  - Startup calls `sweep_stale_tmp_payloads(&config.data_dir, Duration::from_secs(600))` to clean up any `tmp/turn_*.md` older than 10 minutes.

### Multi-Account Support & CDP Auto-Reattach (`src/browser/cdp.rs`, `src/browser/mod.rs`, `src/config.rs`, `src/server/mod.rs`, `web/*`)
- **Fix for "Bridge unavailable / CDP closed" on Google Account Switch:**
  - Added `CdpClient::is_closed()` (`AtomicBool`) and `BrowserManager::reattach_cdp_if_needed_inner` / `force_reattach_cdp_inner` / `follow_auth_tab_if_opened_inner`.
  - When Chrome stays running while a tab closes, swaps targets, or opens a new `accounts.google.com` tab during account switching, the harness reattaches to the active page target on `debug_port` instead of locking into a `Bridge unavailable` error, and treats transient mid-navigation context errors as `Starting`.
- **Isolated Google Account Profiles:**
  - Added `--account <name>` CLI flag, `HarnessConfig::profile_dir_for_account` (`default` stays at `profiles/<browser_key>`; named accounts live under `profiles/accounts/<slug>/<browser_key>`), and `<data_dir>/active_account.txt` persistence.
  - Added `GET /api/browser/accounts` and `POST /api/browser/accounts/switch`, plus an in-UI **Google Account Profile** switcher in Settings (`#workspace-dialog`), a **Switch Account** button in `#browser-alert-banner`, and account indicator on the topbar browser pill.

### Repo Hygiene & Build Swap Script
- Added `.gitattributes` (consistent LF for source/JS/docs, CRLF for `.ps1`/`.bat`/`.cmd`, binary rules for images/icons).
- Added [`scripts/switch-build.ps1`](scripts/switch-build.ps1) to build `target/release/gemini-harness.exe`, stop old PIDs, copy to `%LOCALAPPDATA%\gemini-harness\bin\gemini-harness.exe`, and relaunch `--app`.

---

## 2. Switching to the New Build

Use the new helper script (do not run from a locked release binary directly):

```powershell
.\scripts\switch-build.ps1
```

Your persistent data under `%LOCALAPPDATA%\gemini-harness\` (`gemini_harness.sqlite3`, `profiles/`, `workspaces/`, `active_account.txt`) is preserved across rebuilds.

---

## 3. Reinforced 6-Build Roadmap (`docs/v0.3-plan.md`)

1. **Build 0 (`v0.2.1` — Completed):** Step 0 fast upload + auto-deleting temp `.md` transport, strict dispatch verification, CDP auto-reattach + multi-account switcher, `.gitattributes`, `scripts/switch-build.ps1`.
2. **Build 1 (`v0.2.2` — Next):** Runtime bugfixes (session-scoped queue in `loop_runner.rs`, parallel batch error-breaker & cancel check, `Escape` in `#prompt-input`, `stagedUploads` restore); tool engine hardening (`spawn_blocking`, partial timeout output, bounded chunk reads, `WalkBuilder::filter_entry`, line-length cap + slice summaries in `read_file`, BOM + line-range hints in `edit_file`); safety hardening (`is_sensitive_workspace_file` on read/attach/send, fail closed, shell-wrapper unwrapping); new tools (`multi_edit_file`, `file_outline`, `git_status`, `git_diff`, `run_verify`).
3. **Build 2 (`v0.2.3`):** Native SVG/PNG/ICO app icon + `build.rs` `winresource` + `/favicon.ico`, `web/icons.js`, dark toasts + `<dialog>` replacing `alert()`/`confirm()`, vertical tool rail, syntax highlighter, `Ctrl+K` palette.
4. **Build 3 (`v0.2.4`):** `@file` autocomplete, `library.json` workspace picker, `auto_attach.rs` with SHA-256 dedup, `[TURN_ID=...]` correlation, SQLite WAL + FTS5 search, WS sequence-number gap replay, `/handoff` & export.
5. **Build 4 (`v0.2.5`):** `Discord-Antigravity-MCP` zero-bot-rewrite compatibility (`src/integrations/discord_bridge.rs`: Connect-RPC, 60s `/api/v1/ls-heartbeat`, `long-work-ping`, `[Discord Session Context]` task claim/complete, port `3141` collision guard).
6. **Build 5 (`v0.3.0`):** Firefox WebDriver BiDi engine (`BrowserBackend` trait + `firefox_bidi.rs`) with dedicated low-RAM profile and persistent `"Gemini Harness"` container tab.

---

## 4. Cleanup Summary & Delete-Request

- **Deleted (safe temp files):** None — no temporary scratch files or stale secondary worktrees existed.
- **Delete-Request (Needs Your Approval):**
  - **`%USERPROFILE%\Downloads\gem_harness-main`** *(contains only `.keep`, 61 bytes, modified 2026-12-13 01:06)*
    - **What it is**: Empty placeholder folder in `Downloads` outside the unified `Downloads\Antigravity\ai\gemini-harness` library.
    - **Why it looks obsolete**: The active git repository and full codebase now live under `Downloads\Antigravity\ai\gemini-harness`.
    - **Why I didn't delete it (risk)**: It is an external workspace directory outside the repo, and deleting it without confirmation could disrupt an open editor/IDE window attached to that path.
