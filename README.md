# Dynamic Island

Lightweight dynamic island for the desktop (Windows, macOS and Linux): clock, pomodoro, now playing, AI usage, agent and GitHub notifications, clipboard history and system stats in a small always-on-top pill.

- **Rust** — single native binary, starts with the system
- **egui / eframe** — immediate-mode UI rendered with OpenGL (`glow`), repaints only when needed
- **Geist** — Geist, Geist Mono and Geist Pixel fonts embedded in the binary
- **sysinfo + starship-battery** — CPU, memory, GPU and battery
- **arboard** — clipboard text and images
- **sys-locale** — Spanish or English UI from the OS language (override in settings)
- **global-hotkey** — Ctrl+Alt+Space pin, Ctrl+Alt+V clipboard, Ctrl+Alt+P pomodoro
- **windows / mpris** — now playing via GSMTC (Windows) and MPRIS (Linux); Spotify and Music via AppleScript on macOS
- **serde_json** — reads Claude Code and Codex session logs
- **ureq** — GitHub API over the OS TLS stack
- **tray-icon + auto-launch** — tray menu (KSNI on Linux, no GTK) and start with the system
- **Clippy + rustfmt** — linting and formatting
- **cargo test** — unit tests of the logic

![cover](./public/cover.webp)

## Install

Download the binary for your OS from [Releases](https://github.com/hectorolisan/dynamic-island/releases) (built for
each `v*` tag by `.github/workflows/release.yml`), or build it with `cargo install --path . --locked`. The first run
registers it to start with the system. Each binary ships with a `.sha256` file to check the download.

## Agent notifications

The island shows when Claude Code or Codex finishes or waits for you. Add the hooks by hand (**Clear** in the alerts
list empties it):

- **Claude Code** (`~/.claude/settings.json`): a `command` hook on `Stop` and `Notification` running
  `"<path>/dynamic-island" hook claude`.
- **Claude usage limits**: shown automatically when the AI tab opens if you have signed in to the Claude Code CLI
  once (`claude`, then `/login`). The island reads `~/.claude/.credentials.json`, refreshes the token like Claude Code
  does and calls the same (undocumented) endpoint as `/usage`. On macOS the login lives in the Keychain, so use a
  `statusLine` command running `"<path>/dynamic-island" hook statusline` instead (Pro/Max/Team); the island stores
  the limits and prints a short `model · 5h · 7d` line back.
- **Codex** (`~/.codex/config.toml`): `notify = ["<path>/dynamic-island", "hook", "codex"]`.
- **Anything else** (scripts, CI, other agents):
  `dynamic-island hook notify --title "Build" --body "Finished in 2m" --kind done` (`done`, `waiting` or `info`).

## GitHub

Notifications and the contribution heatmap use, in order: `github_token` in `config.toml`, the `GITHUB_TOKEN`
environment variable or the GitHub CLI (`gh auth token`). `config.toml` lives in the OS config dir
(`%APPDATA%\hectorolisan\dynamic-island\config`, `~/Library/Application Support/dev.hectorolisan.dynamic-island`,
`~/.config/dynamic-island`); see `config.example.toml`.

## Project Structure

```
dynamic-island/
├── assets/fonts/        # Geist fonts (OFL)
├── src/
│   ├── main.rs          # window options and entry point
│   ├── app.rs           # pill/expanded layout and tabs
│   ├── clock.rs         # clock, localized date and pomodoro
│   ├── notify.rs        # agent hook events, GitHub notifications, `hook` subcommand
│   ├── hotkeys.rs       # global shortcuts
│   ├── github.rs        # GitHub REST/GraphQL client (notifications, contributions)
│   ├── system.rs        # tray icon and start with the system
│   ├── config.rs        # config.toml and data dir
│   ├── ai.rs            # Claude Code / Codex token usage and limits from local logs
│   ├── media/           # now playing: windows.rs (GSMTC), linux.rs (MPRIS), macos.rs (AppleScript)
│   ├── clipboard.rs     # clipboard history, filters, password-manager skip
│   ├── stats.rs         # CPU, memory, GPU, battery
│   ├── poll.rs          # background sampler threads
│   ├── theme.rs         # design tokens, fonts, light/dark
│   └── credit.rs        # footer credit
├── .github/workflows/   # CI: fmt, clippy, test on 3 OSes
└── Cargo.toml
```

## Available Scripts

| Command | Action |
| --- | --- |
| `cargo run` | Run the app in debug mode |
| `cargo build --release` | Build the optimized binary to `target/release/` |
| `cargo fmt` | Format the code |
| `cargo clippy --all-targets -- -D warnings` | Lint |
| `cargo test` | Run unit tests |

> On Linux install `libxkbcommon-dev libwayland-dev libgl1-mesa-dev libdbus-1-dev libssl-dev` first. On Windows the MSVC Build Tools are required.

---

Developed by Héctor Olivares Sánchez.

Inspired by [qnot.ch](https://qnot.ch/) and [Venu](https://venu.nakulsrivastava.com/).
