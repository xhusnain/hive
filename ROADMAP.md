# Hive roadmap

What we're building next. Each item links to its GitHub issue: 👍 the ones you want most, and comment with ideas.

**Status:** ✅ shipped · 🔨 in progress · 📋 planned

## Multi-agent orchestrator

Run many CLI coding agents (Claude Code, Codex, Gemini CLI, Copilot CLI, OpenCode, Aider) side by side, see what each one is doing, and step in only when one needs you.

| | Feature | Issue |
|---|---|---|
| ✅ | Live status for Claude Code in every tab: working, needs permission, asking a question, done, and the tool it's running. No plugin needed. *(on main, next release)* | [#1](https://github.com/xhusnain/hive/issues/1) |
| ✅ | Agents panel: every agent, its activity, and the exact question it's waiting on; Cmd/Ctrl-Shift-J jumps to the next agent that needs you *(on main, next release)* | [#2](https://github.com/xhusnain/hive/issues/2) |
| ✅ | Answer agents from the panel: approve or deny a permission prompt, or send a reply, without switching tabs *(on main, next release)* | [#3](https://github.com/xhusnain/hive/issues/3) |
| ✅ | Live status for Codex, Copilot CLI, OpenCode and Aider with nothing to install; Gemini CLI after one click on Install (Hive's extension, silent outside Hive). Aider only reports when it waits for you *(on main, next release)* | [#4](https://github.com/xhusnain/hive/issues/4) |
| ✅ | Task launcher: start several agents on one task, each in its own git worktree (Agents panel → +, or ⌘⌥N). Comparing their results is #6 | [#5](https://github.com/xhusnain/hive/issues/5) |
| ✅ | Review and merge: per-agent change counts and diff, same-file warnings, merge into the base branch or open a pull request, safe cleanup that warns about ignored files like .env (Agents panel → branch icon) *(on main, next release)* | [#6](https://github.com/xhusnain/hive/issues/6) |
| ✅ | Context and plan-limit use per agent in the Agents panel: Claude Code context tokens; Codex context % and 5-hour / weekly limits. Read from the agents' own files, never estimated; other agents and dollar cost when they record it *(on main, next release)* | [#7](https://github.com/xhusnain/hive/issues/7) |
| ✅ | Separate ports and environment per worktree: each launched agent gets 10 free ports (`PORT`, `HIVE_PORT_RANGE`), `HIVE_*` variables, and a copy of `.env` files *(on main, next release)* | [#8](https://github.com/xhusnain/hive/issues/8) |
| ✅ | Agents that keep running after you quit or update Hive, and reattach when it opens (macOS and Linux) *(on main, next release)* | [#9](https://github.com/xhusnain/hive/issues/9) |
| ✅ | `hive agents` command: list agents with their status, start agents on a task, and type replies or keys into them from scripts *(on main, next release)* | [#10](https://github.com/xhusnain/hive/issues/10) |

## Platform

| | Feature | Issue |
|---|---|---|
| ✅ | Downloads for macOS (Apple Silicon and Intel), Windows and Linux (.deb, AppImage) | |
| ✅ | One-line macOS installer that skips the unsigned-app warning | |
| ✅ | In-app notice when a new version is out | |
| ✅ | Vertical tabs by default | |
| 🔨 | Remove Warp's built-in AI code (Hive uses your own CLI agents instead) | [#15](https://github.com/xhusnain/hive/issues/15) |
| 📋 | Signed and notarized macOS builds | [#11](https://github.com/xhusnain/hive/issues/11) |
| 🔧 | Agent status on Windows (Claude Code, Copilot, Gemini in PowerShell; next release) | [#12](https://github.com/xhusnain/hive/issues/12) |
| 📋 | Homebrew cask, RPM and Flatpak packages | [#13](https://github.com/xhusnain/hive/issues/13) |
| 🔧 | Share terminal sessions over Tailscale (`hive share` / `hive join`, macOS and Linux; next release) | [#14](https://github.com/xhusnain/hive/issues/14) |

Have an idea that isn't here? [Open an issue](https://github.com/xhusnain/hive/issues/new).
