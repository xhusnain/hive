# Hive multi-agent orchestrator: research (2026-12-07)

## 1. Existing tools

| Tool | Open source / stars | Platforms | Isolation | How it shows agents | Review |
|---|---|---|---|---|---|
| Orca | MIT / 162k | Mac, Win, Linux, mobile | Worktree, VM | Coordinator agent, "needs you" list | PR |
| herdr | Apache / 54.6k | Unix | none | Daemon owns terminals; working / blocked / idle | none |
| cmux | GPL / 29.1k | macOS only | none | Blue ring on pane, lit tab, sidebar with branch, PR, ports, last notification; jump to unread | none |
| Vibe Kanban (sunsetting) | Apache / 28.9k | Web | Worktree | Kanban board | Inline diff comments, PR |
| Paradev (was Superset) | MIT / 17.2k | Mac, Linux | Worktree | Status list, iOS live activity | Changes pane, PR, checks |
| Claude Squad | AGPL / 8.9k | Unix (tmux) | Worktree | TUI list | Diff tab, push |
| Hive's original base terminal | AGPL / 66k | Mac, Win, Linux | manual | Tab icons, notification mailbox | Review comments |
| Agent Deck | MIT / 1.4k | Unix, WSL | Worktree, Docker | working / waiting / idle, cost dashboard | basic |
| Conductor | closed | macOS (Apple Silicon) | Worktree, cloud VM | Workspace list | Diff, checks, PR, merge |
| Claude Code desktop | closed | Mac, Win, Linux beta | Worktree (opt-in) | Session sidebar, notify on finish | Diff, PR, CI auto-fix |
| Zed | GPL / 96.5k | Mac, Win, Linux | Worktree | Thread sidebar | git |
| Codex app, Grok Build (was Cursor), GitHub Agent HQ | closed | | Worktree, cloud | Thread/agent lists | PRs |

Shut down or retired: Crystal (→ Nimbalyst), Vibe Kanban (sunsetting 2026-04), Terragon, Jules (2026-12-31), Uzi (inactive).

### What they all share
- One task = one git worktree + branch + terminal, plus setup scripts (.env, install, ports).
- A sidebar with 4–5 states: working, needs input/approval, done, error.
- Attention routing: badge or ring, unread inbox, jump-to-next, desktop notification.
- Status from agent hooks for Claude, Codex and OpenCode; screen scraping or OSC for the rest.
- Review: diff → PR → CI → merge → archive.
- Users bring their own subscription (agents run as terminal programs).

### Gaps nobody solves well
1. Reliable status for every agent (screen scraping is flaky: cmux #1027, Claude Squad pane-capture errors).
2. Native, fast, cross-platform: cmux and Conductor are macOS only; Linux is cmux's top request.
3. Notifications say "waiting for input" but not the actual question, and you can't answer from them.
4. Ports, databases and same-file edits collide between agents; no warning.
5. Review is the bottleneck; no merge-order or conflict help.
6. Sessions die with the app unless tmux or a daemon is used.
7. No combined cost / plan-limit view across agents.

## 2. How a terminal learns what an agent is doing

| Agent | Best signal | Inject without touching user config |
|---|---|---|
| Claude Code | Hooks (SessionStart, UserPromptSubmit, PreToolUse, PermissionRequest, PostToolUse, Notification, Stop, StopFailure, SessionEnd...) with tool name, input, last message; statusLine JSON gives cost, context %, model; OSC 7501 status if the terminal answers its probe | `claude --settings <json>` merges hooks additively |
| Codex CLI | Hooks (same names), `notify` on turn complete; app-server JSON-RPC is the richest | `codex --enable hooks -c hooks.X=[...] -c notify=[...]` (bypassing hook trust is risky: opt-in) |
| Gemini CLI | Hooks (BeforeAgent, AfterAgent, BeforeTool, AfterTool, Notification) | `GEMINI_CLI_SYSTEM_SETTINGS_PATH=<file>` |
| Copilot CLI | Hooks (sessionStart, preToolUse, permissionRequest, notification, agentStop...) | hooks files |
| OpenCode | HTTP server with event stream and permission API | `--server` |
| Aider | `--notifications-command` (waiting for input only) | flag |
| Any agent | OSC 9 / 99 / 777 notifications, title, bell, OSC 133 exit; screen patterns ("Do you want to proceed?", "esc to interrupt") | none needed |

ACP (Agent Client Protocol, Zed) gives fully structured sessions (tool calls, plan, permission requests) but replaces the agent's own terminal UI; good as an optional mode later.

Reference implementations: cmux wrappers (`Resources/bin/cmux-claude-wrapper`, `cmux-codex-wrapper`), Agent Deck (`hook_handler.go`, `internal/tmux/detector.go`), Claude Squad (`session/tmux/tmux.go`).

Note: Zed reports that Claude subscriptions only cover Claude Code run as a terminal session, not via the Agent SDK (unverified). Running agents as real terminal programs is the safest choice.

## 3. What Hive already has (from Hive)

- `CLIAgent::detect` (app/src/terminal/cli_agent.rs) recognises ~20 agents by command.
- OSC 777 `hive://cli-agent` JSON events (crates/hive_core/src/cli_agent_protocol.rs) → `CLIAgentSessionsModel` (app/src/terminal/cli_agent_sessions/mod.rs) with status InProgress / Success / Failed / Blocked{Permission, Question, NeedsInput} / Cancelled, tool name and prompt.
- OSC 9 fallback treated as Stop (Codex).
- Vertical tabs already draw agent icon + status (`ui_components/agent_icon.rs`, `vertical_tabs.rs`), unread dot, desktop notifications on Blocked / done, in-app notification mailbox (`AgentNotificationsModel`).
- Pane spawning: `PaneGroup::add_terminal_pane`, `execute_command_or_set_pending`, `Workspace::add_tab_with_pane_layout`; worktree tab configs and new-worktree modal; git and diff helpers.
- Gaps: the hook plugins live in Hive's GitHub repos (claude-code-warp, codex-hive); `codex_plugin` / `codex_notifications` flags are off; Hive's Agent Management panel is cloud-only; several kept types live under `app/src/ai`.
