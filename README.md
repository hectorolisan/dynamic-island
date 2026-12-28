# Dynamic Island

Lightweight dynamic island for the desktop (Windows, macOS and Linux): clock, pomodoro, weather, search, quick controls, reminders, notes, now playing, AI usage, agent and GitHub notifications, clipboard history, file converter, color picker and system stats in a small always-on-top pill.

- **Rust** — single native binary, starts with the system
- **egui / eframe** — immediate-mode UI rendered with OpenGL (`glow`), repaints only when needed
- **Geist** — Geist, Geist Mono and Geist Pixel fonts embedded in the binary
- **sysinfo + starship-battery** — CPU, memory, GPU, battery, network, disk and busiest apps
- **arboard** — clipboard text and images
- **sys-locale** — Spanish or English UI from the OS language (override in settings)
- **global-hotkey** — Ctrl+Alt+Space pin, Ctrl+Alt+V clipboard, Ctrl+Alt+P pomodoro
- **windows / mpris** — now playing via GSMTC (Windows) and MPRIS (Linux); Spotify and Music via AppleScript on macOS
- **serde_json** — reads Claude Code and Codex session logs
- **image** — converts pictures; `ffmpeg` and LibreOffice are used when installed
- **ureq** — GitHub API and Open-Meteo over the OS TLS stack
- **tray-icon + auto-launch** — tray menu (KSNI on Linux, no GTK) and start with the system
- **Clippy + rustfmt** — linting and formatting
- **cargo test** — unit tests of the logic

![cover](./public/cover.webp)

## Install

On Windows, get it from the [Microsoft Store](https://apps.microsoft.com/detail/9MT4VP3CZ24R), where it is called **desk-island**:
signed by Microsoft and updated by the Store. That build leaves out airplane mode and night light, which the Store does not allow.

Or download the binary for your OS from [Releases](https://github.com/hectorolisan/dynamic-island/releases) (built for
each `v*` tag by `.github/workflows/release.yml`), or build it with `cargo install --path . --locked`. The first run
registers it to start with the system. Each binary ships with a `.sha256` file to check the download.

## Tabs

Hide the ones you don't use in settings.

| Tab | What it does |
| --- | --- |
| Clock | Time, date and pomodoro |
| Weather | Now and the next days in the city you pick ([Open-Meteo](https://open-meteo.com/)) |
| Search | Opens installed apps and files of your folders by name |
| Controls | Volume, brightness, Wi-Fi, Bluetooth, airplane mode, night light and second screen on Windows; volume on macOS; volume, brightness and Wi-Fi on Linux (`wpctl`, `brightnessctl`, `nmcli`) |
| Calendar | Month view and reminders written as text: "call mum tomorrow 18:00" |
| Notes | Plain text notes, saved as you type |
| Media | Now playing, with a seekable progress bar and a player switch |
| AI | Claude Code and Codex usage and limits |
| Alerts | Agents, reminders and GitHub |
| Clipboard | Searchable history with pinned entries |
| Convert | Drop a file on the island and pick a format; the original is never touched |
| Color | Picks a color from the screen or reads one you type, in Hex, RGB, HSL, HSV, OKLCH and CMYK (Linux needs `hyprpicker` on Wayland or `xcolor` on X11 to pick) |
| System | CPU, memory, GPU, battery, network, disk and busiest apps |
| Usage | Time spent in each app (Windows only, off until you turn it on, never leaves the computer) |

The island hides behind fullscreen apps and shows a button in its header when there is a newer release.

## Agent notifications

The island shows when Claude Code or Codex finishes or waits for you (**Clear** in the alerts list empties it):

- **Claude Code** (CLI and desktop app): nothing to set up and no hooks. The island only reads the status that each
  running session keeps in `~/.claude/sessions`.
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
│   ├── weather.rs       # forecast of the chosen city
│   ├── search.rs        # apps and files by name
│   ├── controls.rs      # volume, brightness, Wi-Fi and Bluetooth
│   ├── reminders.rs     # reminders written as text
│   ├── calendar.rs      # month view
│   ├── notes.rs         # plain text notes
│   ├── color.rs         # color formats and tab
│   ├── convert.rs       # file converter
│   ├── usage.rs         # time spent in each app
│   ├── update.rs        # newer release check
│   ├── sessions.rs      # Claude Code alerts from the status of its sessions
│   ├── notify.rs        # agent events, GitHub notifications, `hook` subcommand
│   ├── hotkeys.rs       # global shortcuts
│   ├── github.rs        # GitHub REST/GraphQL client (notifications, contributions)
│   ├── system.rs        # tray icon and start with the system
│   ├── config.rs        # config.toml and data dir
│   ├── ai.rs            # Claude Code / Codex token usage and limits from local logs
│   ├── media/           # now playing: windows.rs (GSMTC), linux.rs (MPRIS), macos.rs (AppleScript)
│   ├── clipboard.rs     # clipboard history, filters, password-manager skip
│   ├── stats.rs         # CPU, memory, GPU, battery, network, disk, busiest apps
│   ├── poll.rs          # background sampler threads
│   ├── theme.rs         # design tokens, fonts, light/dark
│   └── credit.rs        # footer credit
├── packaging/msix/      # Microsoft Store package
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

[Privacy policy](PRIVACY.md)

---

Developed by Héctor Olivares Sánchez.

Inspired by [qnot.ch](https://qnot.ch/), [Venu](https://venu.nakulsrivastava.com/) and [PixelPerch](https://github.com/Rover1218/PixelPerch).
