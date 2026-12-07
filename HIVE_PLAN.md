# Hive: plan

Hive is a fork of the open-source Warp terminal (github.com/warpdotdev/warp, commit 46ce2b2).
It keeps Warp's terminal (blocks, editor, completions, panes, themes), removes all of Warp's
own AI, cloud and account features, and adds **Orchestrator mode**, where several CLI agents
(Claude Code, Codex, Gemini CLI, ...) work together in one window.

## The goal

Hive is a **fast, open-source terminal for developers**. Terminals tend to get slower as
companies bolt on accounts, cloud sync, upsells and their own AI agents. Hive goes the
other way: keep what developers use every day (blocks, editor, completions, panes, tabs,
code review, CLI agents like Claude Code and Codex), cut everything else, and keep the
app light. Every change is judged by "does a developer need this, and does it keep Hive fast?"

## Ground rules

- **License:** the fork stays **AGPL-3.0** (the `warpui` / `warpui_core` crates stay MIT).
  Hive's source must stay public, and every change keeps its license header.
- **Trademark:** no "Warp" name, logo or icons in the shipped app. Code-level names
  (`warp_core`, `warpui`) can stay as they are until a later rename.
- **No calls home:** a Hive build never contacts `*.warp.dev` (no login, no telemetry,
  no autoupdate, no cloud objects, no session sharing).

## What was measured (2026-12-07)

| Area | Size |
| --- | --- |
| Whole app crate (`app/src`) | ~1.25M lines of Rust |
| `app/src/ai` (Warp agents) | ~389k lines |
| Files outside `ai/` that use AI code | 868 |
| Files that use the server / auth code | 492 |
| Files that check an agent feature flag | 141 |

Most of Warp's AI is behind **runtime feature flags** (`crates/warp_features`) plus a
`default` feature list in `app/Cargo.toml`. That gives a safe order: turn it off first,
then delete it.

## Phases

### Phase 0: Build as is
- [x] `cargo build -p warp --bin hive --features gui` succeeds on macOS (needs `brew install protobuf pkgconf` and `xcodebuild -downloadComponent MetalToolchain`).
- [x] The app opens without crashing (2026-12-07).

### Phase 1: Rebrand to Hive
- [x] New `hive` binary (`app/src/bin/hive.rs`) with its own `AppId` (`dev.hive.Hive`),
      log file, plist name and bundle id.
- [ ] Replace the app icon, window title, About screen and menu names.
- [ ] README and HIVE_PLAN.md explain that this is a fork, with credit to Warp.

### Phase 2: Turn off Warp AI and cloud (nothing deleted yet)
- [ ] The `hive` binary uses a `ChannelConfig` with no server, no telemetry, no crash
      reporting, no autoupdate and no Oz.
- [x] Remove the AI and cloud entries from the `default` features in `app/Cargo.toml`
      (`agent_mode`, `ai_rules`, `mcp_server`, `cloud_environments`, `usage_based_pricing`,
      `shared_with_me`, `agent_shared_sessions`, ... the full list is in that file).
- [ ] Force the matching runtime `FeatureFlag`s off at startup.
- [ ] Hide the AI entry points that are not flag-gated: the agent input mode, AI context
      menu items, sign-in and onboarding, Warp Drive, billing and the referral screens.
- [ ] Check with a network monitor that a fresh launch makes no requests to `warp.dev`.

### Phase 3: Delete the code (in small steps, each one compiling)
Done so far:
- [x] Crash reporting and Sentry: `app/src/crash_reporting`, the `crash_reporting`, `cocoa_sentry`,
      `heap_usage_tracking` and `log_expensive_frames_in_sentry` features, and the sentry crates.
- [x] Network guard: `crates/hive_net` refuses HTTP, WebSocket and asset requests to Warp hosts.
- [x] App menus: the AI and Drive menus, New Agent Tab, Refer a Friend, Changelog, Warp Drive,
      block permalinks and shared blocks.
- [x] Hive's data no longer lives in Warp's macOS App Group container.
- [x] Sign-in screen removed from startup: every window opens straight into the terminal.
- [x] No accounts: the user is the local OS user (name from the account's full name, a random
      id stored locally); log out, sign up, reauth banner and the Account page are gone, and
      Settings is trimmed to Profile, Appearance, Features, Keyboard shortcuts, Editor and code
      review, CLI agents, Warpify and About.
- [x] Auto-updater (`app/src/autoupdate`, 3.7k lines): update checks, banners, "update ready"
      pill, install/check-for-update actions and shortcuts, relaunch model; the changelog
      no longer fetches from Warp (the changelog code itself goes with the AI code).
- [x] Visible text: window title, app menu, About page, Quit/Hide and ~900 UI sentences say Hive.
- [x] Hive logo (`app/assets/bundled/svg/hive-logo*.svg`) and app icon.

Order, from fewest links to most:
1. `billing`, `pricing`, `reward_view`, `referral_theme_status`, `voice`, `changelog`
2. `drive`, `cloud_object` and the `cloud_object_*` crates, `notebooks` sync
3. `auth`, `server`, `firebase`, `graphql`, `warp_server_*` crates
4. `ai_assistant`, then `app/src/ai` and the `ai`, `ai_types`, `computer_use*`,
   `warp_multi_agent_client` and `natural_language_detection` crates
5. The leftover dead feature flags in `warp_features`

After each step: `cargo check`, `cargo test -p warp`, open the app and run a shell.

### Phase 4: Orchestrator mode
A new crate, `crates/hive_orchestrator`, plus a UI built on Warp's panes.

- **Agents:** any CLI agent, set up in `~/.hive/agents.toml`
  (name, command, args, role). Each agent runs in its own terminal pane, so you can
  watch it and type to it.
- **Roles:** `lead` (splits the task and hands out the parts), `worker` (does a part),
  `reviewer` (checks a worker's result before it counts as done).
- **Task board:** a side panel listing tasks with their owner, state
  (todo / running / review / done / failed) and the diff for each one.
- **Hand-off:** results move between agents as files in `.hive/runs/<run-id>/`
  (task.md, result.md, review.md), so every agent and the user can read them.
- **Isolation:** each worker gets its own git worktree, so agents don't overwrite
  each other's work. The lead merges approved work.
- **Controls:** start a run from the command palette ("Hive: Orchestrate..."), pause or
  stop any agent, and approve or reject a review by hand.
- **No Hive servers:** everything runs on the user's machine with the agents' own logins.

### Phase 4b: Session sharing over Tailscale (decided 2026-12-07)
Warp's sharing goes through Warp's closed server (`sessions.app.warp.dev`). Hive has no domain
and no company server, so sharing runs peer to peer over the users' own Tailscale network,
which works across different Wi-Fi networks and regions.

- **Reuse:** Warp's open sharing client (`app/src/terminal/shared_session`, ~26.7k lines) and the
  AGPL `session-sharing-protocol` crate (message types only).
- **Build:** `crates/hive_share_server`, a small relay embedded in the sharer's Hive that speaks
  the same protocol and routes messages between the sharer and viewers.
- **Security:**
  - listen only on the Tailscale interface (`100.64.0.0/10` / `fd7a:115c:a1e0::/48`) or
    localhost, never on `0.0.0.0` (traffic is WireGuard-encrypted by Tailscale);
  - every share link carries a random one-time token that dies when sharing stops;
  - the sharer approves each viewer, and viewers are read-only until given control.
- **Link format:** `hive://share/<tailscale-ip>:<port>/<session-id>?t=<token>`.
- **No Tailscale:** the Share button explains how to install Tailscale instead of falling back
  to an open local-network port.

### Phase 5: Speed
- [ ] Measure before and after each deletion: cold start time, idle memory, idle CPU,
      binary size (debug build on 2026-12-07: 835 MB binary).
- [ ] Remove background timers and pollers left over from cloud features.
- [ ] Release build profile tuned for size and speed (LTO, strip).

### Phase 6: More features (to decide later)
Ideas: saved team presets (for example one Sonnet worker plus an Opus reviewer), how much
each agent's run cost, run history and replay, and a keyboard-first agent switcher.
