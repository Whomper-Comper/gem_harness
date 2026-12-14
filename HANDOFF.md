# `gemini-harness` Session Handoff

**Date:** 2026-12-13  
**Repository:** `https://github.com/Whomper-Comper/gem_harness.git` (`main`)  
**Current Version:** `v0.2` (hardened + workflow speedups)  
**Next Roadmap:** [`docs/v0.3-plan.md`](docs/v0.3-plan.md)

---

## 1. Completed & Verified Changes

All changes passed `node --check web/app.js`, `node --check src/browser/bridge.js`, `cargo fmt --all`, `cargo clippy --all-targets` (0 warnings), and `cargo test --all-targets` (**16/16 passing**: 4 lib tests, 11 unit tests, 1 headless Chrome E2E test).

### Browser & Composer Hardening (`src/browser/bridge.js`, `src/browser/mod.rs`, `selectors.json`)
- **Stuck-Composer Fix:**
  - `clickSend()` in `bridge.js` polls up to `900ms` for an enabled Send button and scrolls it into view before clicking, with an Enter key fallback.
  - `send_prompt` in `src/browser/mod.rs` performs a 3-stage dispatch verification sequence: initial check (`1800ms`) -> re-notify Angular/Quill + retry `clickSend()` (`1500ms`) -> trusted CDP `dispatch_enter()` (`2000ms`).
- **Model Picker & Stop Detection:**
  - `cleanElementLines()` strips `mat-icon`, `svg`, and `aria-hidden` ligature noise from model picker labels.
  - Added `waitForModelOptions(1200)` and `closeModelMenuIfOpen()` for Angular CDK overlays.
  - Tightened `stop_button` selectors and added a `6s` action-bar stability escape hatch in `wait_for_response_full` to prevent 300s hangs when a Stop button lingers.

### Agent Loop, Queueing & Parallel Read-Only Tools (`src/agent/*`, `src/protocol/*`, `src/tools/*`, `src/server/mod.rs`)
- **Message Queueing:**
  - `submit_prompt` enqueues prompts in FIFO order while a run is active instead of returning HTTP 409; queued messages drain automatically after each completed run (halting drain if cancelled via Stop).
  - Added `QueuedMessage`, `AgentStatusSnapshot.queued_messages`, `ServerEvent::QueueUpdated`, and endpoints `GET/DELETE /api/agent/queue` and `DELETE /api/agent/queue/{id}`.
- **Parallel Read-Only Tool Execution:**
  - Pure read-only batches (`read_file`, `list_dir`, `search_files` requiring no approval) run concurrently via `futures_util::future::join_all`; mutating and interactive calls remain sequential.
- **Batch Snapshot Revert:**
  - Added `revert_session_snapshots(store, session_id, limit)` (reverse-chronological unwind) and `POST /api/files/revert-all`.
- **Protocol & Prompt Discipline:**
  - Tail-biased `25% head / 75% tail` tool-output truncation (`src/protocol/prompt.rs`).
  - Added `request_continue` continuation discipline to prompt rules and `AGENTS.md`.

### Web UI (`web/index.html`, `web/app.js`, `web/styles.css`)
- **Message Queue Bar:** Displays queued prompts above the composer with per-item remove (`×`) and `Clear`; Send stays active in dashed queue mode alongside Stop.
- **Screenshot Paste & Image Thumbnails:** Pasting screenshots/images into `#prompt-input` auto-uploads them and renders inline thumbnails in attachment chips and user bubbles.
- **Batch Undo Controls:** `Undo All` in the Files Changed bar and `Undo Last` / `Undo All` in the Changes inspector.
- **Quick Actions & Shortcuts:** Edit-in-composer (`✎`) and Retry (`↻`) on user turns, Retry (`↻`) on assistant turns, and `Escape` to stop an active run when no popover/dialog is open.

---

## 2. Switching to the New Build

Because `web/*` and `src/browser/bridge.js` are embedded directly into `gemini-harness.exe` at compile time (`rust-embed` / `include_str!`), you must stop the old running executable before rebuilding:

```powershell
# 1. Close the running old gemini-harness window / terminal
# 2. Build the new release binary
cargo build --release

# 3. Launch the new build
cargo run --release -- --app
```

Your persistent data under `%LOCALAPPDATA%\gemini-harness\` (`gemini_harness.sqlite3`, `profiles/`, `workspaces/`) is preserved across rebuilds.

---

## 3. Next Session Starting Point (`v0.3` Plan)

Full detailed implementation plan is saved in **[`docs/v0.3-plan.md`](docs/v0.3-plan.md)**. Recommended build order:

1. **Phase 5 — Custom App Icon & Native Branding** (`web/assets/icon.svg`, `assets/app.ico`, `build.rs` `winresource`, `/favicon.ico`, dynamic status favicon).
2. **Phase 6 — Antigravity UI Fidelity & SVG Icon System** (`web/icons.js`, `web/highlight.js`, vertical tool-step rail, live thought timer, non-blocking toasts, smart auto-scroll pill, `Ctrl+K` command palette).
3. **Phase 2 — Automatic File & Screenshot Attachments** (`@file` fuzzy autocomplete + `src/tools/auto_attach.rs` intent resolver + hash deduplication).
4. **Phase 1 & 3 — Speedups, History & Zero-Desync Sync** (parallel read-only waves, read-cache dedup, SQLite WAL + FTS5 search, `[TURN_ID=...]` strict dispatch verification, `gemini_url` thread binding + DOM reconciliation, WS sequence gap replay).
5. **Phase 4 — Firefox WebDriver BiDi Engine** (`BrowserBackend` trait + `src/browser/firefox_bidi.rs` + dedicated `-profile -no-remote` with optimized `user.js` and persistent/ephemeral container tab isolation).
