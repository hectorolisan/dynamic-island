# Dynamic Island

Lightweight dynamic island for the desktop (Windows, macOS and Linux): clock, pomodoro, now playing, AI usage, agent and GitHub notifications, clipboard history and system stats in a small always-on-top pill.

- **Rust** — single native binary, starts with the system
- **egui / eframe** — immediate-mode UI rendered with OpenGL (`glow`), repaints only when needed
- **Geist** — Geist, Geist Mono and Geist Pixel fonts embedded in the binary
- **sysinfo + starship-battery** — CPU, memory, GPU and battery
- **arboard** — clipboard text and images
- **windows / mpris** — now playing via GSMTC (Windows) and MPRIS (Linux); Spotify and Music via AppleScript on macOS
- **serde_json** — reads Claude Code and Codex session logs
- **Clippy + rustfmt** — linting and formatting
- **cargo test** — unit tests of the logic

![cover](./public/cover.webp)

## Project Structure

```
dynamic-island/
├── assets/fonts/        # Geist fonts (OFL)
├── src/
│   ├── main.rs          # window options and entry point
│   ├── app.rs           # pill/expanded layout and tabs
│   ├── clock.rs         # clock, Spanish date and pomodoro
│   ├── ai.rs            # Claude Code / Codex token usage and limits from local logs
│   ├── media/           # now playing: windows.rs (GSMTC), linux.rs (MPRIS), macos.rs (AppleScript)
│   ├── clipboard.rs     # clipboard history and filters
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

> On Linux install `libxkbcommon-dev libwayland-dev libgl1-mesa-dev libdbus-1-dev libgtk-3-dev libxdo-dev` first. On Windows the MSVC Build Tools are required.

---

Developed by Héctor Olivares Sánchez.

Inspired by [qnot.ch](https://qnot.ch/) and [Venu](https://venu.nakulsrivastava.com/).
