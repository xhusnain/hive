<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="app/assets/bundled/svg/hive-logo-with-light-title.svg">
    <img width="360" alt="Hive: fast open-source terminal for developers" src="app/assets/bundled/svg/hive-logo-with-dark-title.svg">
  </picture>
</p>

<h1 align="center">Hive: a fast, open-source terminal for developers</h1>

<p align="center">
  A free, Rust-based terminal emulator for <b>macOS and Linux</b>.<br>
  No accounts, no built-in AI agents, no tracking: just the tools developers need.
</p>

<p align="center">
  <a href="LICENSE-AGPL"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
  <a href="https://github.com/xhusnain/hive/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/xhusnain/hive?style=social"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#features">Features</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="#faq">FAQ</a>
</p>

## Install

Open a terminal on macOS or Linux and run:

```bash
curl -fsSL https://raw.githubusercontent.com/xhusnain/hive/main/install.sh | bash
```

It builds Hive from the latest source on your computer and installs it:

- **macOS:** Hive goes in **Applications**. You need [Xcode](https://apps.apple.com/app/xcode/id497799835) (Hive's graphics use Apple's Metal tools) and [Homebrew](https://brew.sh).
- **Linux:** Hive goes in your applications menu and the `hive` command in `~/.local/bin`. On Debian and Ubuntu the script installs the build packages it needs (it asks for your password); on other distros it lists them for you to install.

Rust is installed for you if you don't have it. The first build takes a while (often 20 to 60 minutes); later ones reuse the build and are much faster.

**To update**, open Settings > Updates to see what changed and click **Update now**, or run the same command again. **To uninstall**, delete `/Applications/Hive.app` on macOS, or on Linux `~/.local/share/hive`, `~/.local/bin/hive` and `~/.local/share/applications/dev.hive.Hive.desktop`.

## Why Hive?

Most terminals get heavier with every release: sign-in walls, cloud sync, built-in AI you didn't ask for, telemetry. Hive goes the other way. It has no accounts, no built-in agents, no cloud features and no crash reporting: just a quick native terminal tuned for day-to-day development.

## Features

- **Fast, GPU-rendered terminal** written in Rust (Metal on macOS).
- **No sign-in, no account.** Hive opens straight to your shell and uses your computer's user name.
- **No tracking.** No telemetry and no crash reporting. The only network call Hive makes on its own is a daily check of this GitHub repo for new changes, which you can turn off in Settings > Updates.
- **Vertical tabs** with search, plus split panes, tab colours and pinned tabs.
- **Blocks:** every command and its output grouped together, easy to copy and search.
- **Modern input editor** with completions for hundreds of CLI tools.
- **Built-in code editor and diff review** for quick edits without leaving the terminal.
- **Bring your own AI agents:** run Claude Code, Codex, Gemini CLI or any CLI agent in panes, side by side.
- **Live agent status:** Hive shows what each agent is doing (working, waiting for your permission, asking a question, done) and the tool it is running. Claude Code, Codex, Copilot CLI and OpenCode need nothing installed; Gemini CLI needs one click on Install; Aider reports when it is waiting for you.
- **Multi-agent orchestrator:** an Agents panel, a task launcher with a git worktree per agent, review and merge, agents that keep running after Hive quits, and session sharing over Tailscale. Everything is set up in Settings > Agents.
- **Agent teams:** a lead splits your task, workers each do one part in their own worktree, a reviewer checks every part, and the approved parts are merged on one team branch for you to review. See [Agent teams](#agent-teams).
- **Agent switcher:** press ⌘⌥A (Ctrl+Alt+A), type part of a name or task, press Enter.
- **Updates you can see:** Settings > Updates lists the new changes on GitHub and rebuilds Hive in a tab when you click Update now.
- **macOS and Linux.**

## Agent teams

Press ⌘⌥K (Ctrl+Alt+K on Linux), or click the people icon in the Agents panel, then:

1. Type the task and pick the repository and the branch to start from.
2. Pick a team preset, or choose the lead, how many workers of each agent, and a reviewer.
3. Click **Start team**.

What happens next:

- The **lead** reads the repo in its own worktree and writes a plan with up to one part per worker.
- Each **worker** does one part on its own branch and worktree, commits, and writes a short summary.
- The **reviewer** checks each part and approves it or asks for changes. Changes go back to the worker, up to the team's review rounds.
- Hive merges the approved parts on the team branch `hive/<run>/team`. If two parts conflict, the lead resolves it.
- When the run is done, open **Review and merge** to merge the team branch into your branch or open a pull request. Your own checkout is never touched before that.

The **task board** at the top of the Agents panel shows every part with its owner, state, diff size and token use. From there you can jump to any agent, pause or stop the run, approve a part or ask for changes yourself, retry a failed part, open a part's diff, read the run's log, run a past task again, and clean up worktrees.

Agents hand work to each other through files you can read: `.hive/plan.json` in the team worktree, and `.hive/task.md`, `result.md`, `review.md` and `feedback.md` in each worker's worktree. Hive keeps each run's record and old reviews in `.hive/runs/<run>/` in your repo and adds `.hive/` to `.git/info/exclude`, so none of it is committed.

### Your own agents and teams

Click **Edit teams** on the task board, or **Edit agents.toml** in Settings > Agents, to open `~/.hive/agents.toml`:

```toml
[[agent]]
id = "aider"
name = "Aider"
command = "aider"
args = ["--yes-always"]
prompt_flag = "--message"     # put the prompt after this flag (leave out to pass it last)
roles = ["worker"]            # lead, worker, reviewer; leave out for any

[[team]]
name = "Fast pair"
lead = "claude"
workers = ["codex", "codex"]
reviewer = "claude"
review_rounds = 3
```

Claude Code (`claude`), Codex (`codex`) and Gemini CLI (`gemini`) are built in; an `[[agent]]` with the same id replaces one. You can also save the team you picked in the launcher with **Save team**. Custom agents show up in the side-by-side launcher and in `hive agents start` too.

## Build from source

```bash
# macOS
brew install protobuf pkgconf
xcodebuild -downloadComponent MetalToolchain

cargo build -p hive --bin hive --features gui
./target/debug/hive
```

On Linux, run `./script/linux/install_build_deps` first. `install.sh` makes the optimized build and installs it.

## FAQ

**Is Hive free?**
Yes. Hive is free and open source under the AGPL-3.0 license.

**Does Hive need an account or internet connection?**
No. There is no sign-in, and Hive doesn't contact any servers of its own.

**Can I use AI coding agents in Hive?**
Yes, your own. Run Claude Code, OpenAI Codex, Gemini CLI or any other CLI agent in a tab or pane. Hive doesn't bundle or resell any AI service.

**How do I run several agents on one task without their dev servers clashing?**
Start a New agent task (⌘⌥N) with "Give each agent its own worktree" on. Each agent gets its own git worktree and branch, a copy of your `.env` files, and its own block of 10 free ports: `PORT` and `HIVE_PORT_BASE` hold the first one and `HIVE_PORT_RANGE` the range (4100–4109, 4110–4119, ...). `HIVE_AGENT`, `HIVE_BRANCH` and `HIVE_WORKTREE` tell your scripts which agent they run for, for example to pick a separate database name.

**Do my agents stop when I quit or update Hive?**
No. Agents started from the task launcher (⌘⌥N) or `hive agents start` run in a small background process, so quitting or updating Hive leaves them working, and their tabs come back when Hive opens again. Closing an agent's tab still stops that agent, like closing any terminal.

**Can a teammate watch my agent work?**
Yes, over [Tailscale](https://tailscale.com), with no cloud service in between (macOS and Linux). In a Hive terminal, run `hive share` to share your running agent session, or `hive share --shell` to start a new shell and share that. Hive prints a line like `hive join 100.101.102.103:51234/4f3a…`; a teammate on your tailnet runs it in any terminal to watch live. They can only watch unless you share with `--write`. Sharing stops when you press Ctrl+C (or exit the shared shell); they leave with Ctrl+]. Tailscale encrypts the connection and only lets in devices on your tailnet; the random token in the line keeps out everyone else on it.

**Can I start and control agents from a script?**
Yes, with the `hive agents` command. Turn it on once in Settings > Scripting, then from any Hive terminal (or anywhere, after running "Install the hive command globally" from the command palette on macOS):

```sh
hive agents list                                   # id, agent, status, project
hive agents start "fix the flaky login test" --claude 2 --codex 1
hive agents send 42 "yes, go ahead"                # type a reply and press Enter
hive agents list --output-format json              # for scripts
```

`start` uses the current folder as the repository (or `--repo PATH`) and gives each agent its own worktree; add `--no-worktrees` to run them in the repository itself. Status is one of `working`, `needs_input`, `asking`, `done`, `ready`, `failed` or `cancelled`. Only your own user account can reach this: requests go through a local socket that checks who is asking.

**Which platforms are supported?**
macOS (Apple Silicon and Intel) and Linux, through the install command above.

## Licensing

Hive's code is open source:

- The UI framework (the `hiveui_core` and `hiveui` crates) is under the [MIT license](LICENSE-MIT).
- The rest of the code is under the [AGPL v3](LICENSE-AGPL).
- Copyright notices are in [LICENSE-AGPL](LICENSE-AGPL) and [LICENSE-MIT](LICENSE-MIT).
- Hive bundles an MIT-licensed OpenCode status plugin (in `resources/agent-hooks/opencode`) to show OpenCode's status.

## Open Source Dependencies

Hive is built on these open-source projects, among others:

- [Tokio](https://github.com/tokio-rs/tokio)
- [NuShell](https://github.com/nushell/nushell)
- [Fig Completion Specs](https://github.com/withfig/autocomplete)
- [Alacritty](https://github.com/alacritty/alacritty)
- [Hyper HTTP library](https://github.com/hyperium/hyper)
- [FontKit](https://github.com/servo/font-kit)
- [Core-foundation](https://github.com/servo/core-foundation-rs)
- [Smol](https://github.com/smol-rs/smol)
