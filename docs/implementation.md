# gemini-harness v0.2 Architecture & Implementation Plan

## Goals
1. **Bottom-Bar Model & Reasoning Switcher:** Replace the bottom composer headless/visible toggle with active Model & Reasoning Effort controls (keeping Show/Hide Browser in the top bar, sidebar, and settings).
2. **Quota Tracker:** Track per-model 3h/24h rolling requests, session user vs. tool-loop turns, estimated tokens, and DOM rate-limit cooldown countdowns.
3. **Workspace Organization & Self-Repo Protection:** Never default to editing `gemini-harness` itself when launched from the repo directory; persist a workspace registry, provide a scratch sandbox fallback, and guard self-repo mutations behind Danger Guard unless explicitly unlocked (`--allow-self-edit`).
4. **Global Antigravity `AGENTS.md` Integration:** Discover and merge `~/.antigravity/AGENTS.md`, `~/.antigravity/rules/*.md`, `~/.gemini/GEMINI.md`, `%LOCALAPPDATA%/gemini-harness/AGENTS.md`, and workspace `AGENTS.md` / `.antigravity/rules/*.md` with a live UI editor.
5. **Better Chat Integration & Startup Instructions:** Dual-channel thought + answer DOM extraction (keeping decoy tool blocks inside `<model-thoughts>` quarantined), live collapsible reasoning & tool dropdowns, markdown tables, slash commands, and structured Turn-1 bootstrap context (workspace tree, git status, reasoning directive, and merged `AGENTS.md`).
6. **Headless Send Reliability:** Post-send verification in `bridge.js` + `BrowserManager::send_message` with Enter-key fallback so headless messages never silently fail to dispatch.

## Module Layout
- `src/workspace.rs` — Self-repo fingerprinting, scratch workspace fallback, git branch/dirty summary, `.gitignore`-aware workspace tree.
- `src/instructions.rs` — Global + workspace `AGENTS.md` / modular rules loader, YAML frontmatter support, deduplication, and direct file writer.
- `src/quota.rs` — Model tier normalization, plan presets (`free`, `ai_pro`, `ai_ultra`, `custom`), token estimation, and rate-limit cooldown parser.
- `src/browser/selectors.rs` + `selectors.json` — Hot-patchable selectors for composer, thoughts, model picker, reasoning controls, and rate-limit banners.
- `src/browser/bridge.js` + `src/browser/mod.rs` — CDP automation for thoughts streaming, model switching, and verified message dispatch.
- `src/protocol/prompt.rs` — Structured Turn-1 bootstrap prompt builder.
- `src/store/db.rs` — SQLite schema v2 (`workspaces`, `quota_events`, `model_cooldowns`, message `thoughts`, session `model_name` & `reasoning_level`).
- `src/server/mod.rs` + `web/` — Localhost-secured REST/WS endpoints and upgraded Antigravity Web UI.