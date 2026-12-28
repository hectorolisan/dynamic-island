# AGENTS.md

This file provides guidance to coding agents when working with code in this repository.

## Project

**Dynamic Island** is a lightweight desktop "dynamic island" for Windows, macOS and Linux, written in Rust with
`eframe`/`egui` 0.38 (`glow` backend, default features off to stay small). A borderless, transparent, always-on-top
pill sits at the top center of the screen and expands on hover into tabs: clock + pomodoro, weather, now playing, AI usage,
notifications, clipboard and system stats. Visible text is in Spanish (default) or English; code, docs and commits in English. MIT license.

## Commands

- `cargo run` — run in debug (`ISLAND_TAB=<Tab::key>` opens it pinned on that tab, `ISLAND_DATA=<dir>` keeps its data apart from the installed app's)
- `cargo build --release` — optimized binary (`opt-level = "s"`, LTO, stripped, `panic = "abort"`)
- `cargo fmt --check` / `cargo fmt` — formatting (`rustfmt.toml`)
- `cargo clippy --all-targets -- -D warnings` — lint
- `cargo test` — unit tests (logic only, no UI tests)

On Windows build from PowerShell: Git Bash's `/usr/bin/link` shadows MSVC `link.exe`.

CI: `.github/workflows/ci.yml` runs fmt, clippy and tests on Ubuntu, Windows and macOS on push to `main` and PRs.
`.github/workflows/release.yml` creates a GitHub release for each `v*` tag and uploads the three release binaries
with their `.sha256` (`gh release`, no third-party actions). The data dir is created `0700` on Unix (`config::create_private_dir`).
Actions are pinned to commit SHAs with a version comment. No Dependabot: dependencies are updated by hand.

## Architecture

- `src/main.rs` builds the viewport (no decorations, transparent, always on top, no taskbar entry) and runs
  `app::IslandApp`.
- `src/app.rs` owns the UI state (`expanded`, `settings`, `tab`). `hover` expands while the pointer is over the
  window and collapses `CLOSE_DELAY` after it leaves. The gear (painted, no font has the glyph) opens the settings view:
  autostart, accent color, theme (`theme::preference`), position (`place`: left/center/right, `State::lowered` below the browser tabs), language, visible tabs
  (`State::hidden` by `Tab::key`, the clock always stays; a hidden clipboard stops polling) and the credit (only
  shown there, pinned to the bottom). All of it lives in `config::State`, kept in `IslandApp::state`. The collapsed pill (150×32) shows
  one centered label: the agent toast if any, else `Clock::compact` (time + pomodoro as a single `LayoutJob`). One pushes the other out over `SWAP` (`swap_offsets`, `State::toast`: from below, from the side or none). `place_window` resizes the viewport and recenters it at the top
  of the monitor whenever the size, position or monitor size (rotation, resolution) changes (`place`), and `expanded_on` shrinks the
  open island on narrow screens. Expanding/collapsing animates over `ANIMATION` (`animate_bool_with_time_and_easing`, cubic out): the window
  size follows `size_at(t)` and the old content fades out in the first half while the new one fades in. `clear_color` is transparent; the pill is an `egui::Frame`.
- `src/theme.rs` holds the design tokens (`DARK`/`LIGHT` palettes, same values as hectorolisan's web projects), embeds
  the Geist fonts (`pixel()` family for clock digits) and sets per-theme styles; `ThemePreference::System` follows the
  OS light/dark mode. Always read colors from `theme::palette(ctx.theme())`, never hardcode them. `brand` comes from the accent
  (`ACCENTS`, same 17 colors + default as clock-pwa-web), persisted in `<data_dir>/state.toml` (`config::State`). `apply_style` rebuilds the per-theme style (selection,
  hover strokes) after an accent change; active tabs and primary buttons use `brand`.
- `src/widgets.rs`: shared painted widgets matching the trailer look (`card`, `meter`, `chip`, `badge`, `ring`,
  `gradient_square`). `hand_cursor` puts the hand over whatever only senses clicks. Tabs use a sliding filled highlight and panes fade in on switch (`TAB_ANIMATION`).
- `src/i18n.rs`: `t(es, en)` picks the string for the current language (global atomic). `State::lang` (`es`, `en` or
  empty for the OS locale via `sys-locale`; Spanish for `es-*`, English otherwise) is applied in `main`, so hook events
  are stored in the chosen language too. Every visible string goes through `t`.
- `src/clock.rs`: local time/date (`chrono`, Spanish names or chrono's English format) and `Pomodoro` (25/5/15, long break every 4 rounds).
  Time-dependent logic takes `Instant` arguments so tests need no sleeping. `Clock::update` repaints once a second only while seconds are on screen
  or the pomodoro runs (Windows; elsewhere always).
- `src/poll.rs`: `poll::spawn(ctx, every, active, make)` builds a sampler inside its own thread (OS handles such as GPU or
  battery managers are not `Send`), stores each value in `Shared<T>` and repaints only when it changed. UI reads with `Shared::get`. `Shared::set_active(false)` pauses sampling (the thread parks);
  resuming unparks it for an immediate value. Stats, AI and media only sample while their tab is on screen;
  clipboard and notifications always run.
- `src/stats.rs`: `sysinfo` (no `component`/`user` features) and `starship-battery`, sampled every 2 s: gauges, traffic of the busiest
  network card, disk activity and the top apps (`top_apps` adds up processes by name). Missing data
  shows `N/D`.
- `src/clipboard.rs`: `arboard` polled every 1 s (read only when `revision` changed) into `History` (newest first, deduped by hash, 30 entries).
  `looks_like_code` scores symbols/keywords/indentation to tag `Kind::Code`. Image textures are cached by entry id
  and pruned when entries leave the history. Clicking an entry writes it back with a UI-thread `arboard::Clipboard`.
  Content tagged by password managers is skipped (`ExcludeClipboardContentFromMonitorProcessing` on Windows,
  `org.nspasteboard.ConcealedType` on macOS; Linux can't see the hint through arboard). "Vaciar" clears the history but
  remembers the last hash so the current clipboard is not re-added. Pinned entries (`Entry::pinned`, an atomic the UI flips) go first,
  survive "Vaciar" and the cap, and their texts are kept in `<data_dir>/pins.json`.
- `src/reminders.rs`: `parse` reads what and when from Spanish or English text (pure, takes `now`). Kept in
  `<data_dir>/reminders.json`; `App::logic` turns due ones into alert events (`notify::record`), so they get the pill toast.
- `src/calendar.rs`: the month next to the reminders (`grid`, Monday first); clicking a day types its date in the field.
- `src/notes.rs`: plain text notes in `<data_dir>/notes.json`, saved 1 s after the last key and on exit. `config::load_json` sets a broken
  file aside instead of letting the next save overwrite it.
- `src/convert.rs`: dropped files to another format, next to the original (`reserve` never overwrites). Pictures with the `image`
  crate; sound and video with `ffmpeg` and documents with LibreOffice only when they are installed. Dragging files over the island opens
  the tab (`IslandApp::drops`). winit has no drag and drop on Wayland.
- `src/color.rs`: the color tab. Every row is a `Format` that writes the current color and reads what is typed in it; a pasted color that says its
  format works in any row. HSL, HSV and CMYK keep a decimal and OKLCH two, so they come back as the same color (`reads_back_what_it_writes`).
- `src/picker.rs`: picks from the screen on its own thread while the island is hidden (`Colors::picking`). Windows: a window over all monitors
  with a frozen picture of them, so the click reaches no app; it never activates, so Esc comes as a hotkey. macOS: `choose color` through
  `osascript`. Linux: `hyprpicker` or `xcolor` when installed.
- `src/search.rs`: apps (`platform::apps`: the shell's AppsFolder on Windows, `.app` bundles, `.desktop` files) and files under the user's
  folders (`walk`, by name only, listed again each time the tab opens and kept in memory). `find` ranks them.
- `src/controls.rs`: volume, brightness and radios, read every 2 s while the tab is open and written from one thread (`latest` skips the
  middle of a drag). Windows: Core Audio, `\\.\LCD` (own panel only) and WinRT `Radio`. macOS: volume through `osascript`. Linux: `wpctl`,
  `brightnessctl` and `nmcli` when installed.
- `src/switches.rs` (Windows only): airplane mode (undocumented radio manager COM object), night light (undocumented CloudStore blob in the
  registry; an unknown format is never written over) and the modes of a second screen (`SetDisplayConfig`, hidden with a single one).
- `src/usage.rs` (Windows only): seconds per app and day from `system::front_app` every 5 s, off until turned on (`State::usage`), kept a week
  in `<data_dir>/usage.json`; turning it off deletes it. Window titles are never stored, except the app name at the end for Store apps.
- `src/icons.rs`: line icons as polylines and circles on a 16×16 grid.
- Text fields paste from the OS because of the `clipboard` feature of `eframe`; without it Ctrl+V only knows what was copied in the island.
- Text fields (`widgets::field`): the island never takes focus, so `IslandApp::keyboard` borrows it while a field is focused
  (`system::take_focus`), keeps the island open and gives it back after.
- `src/media/`: `mod.rs` is platform-neutral (`NowPlaying`, `Command`, `app_name`, `parse_tabbed`, UI with hand-painted transport icons); each OS file
  exposes `sampler()` and `send(cmd, np)`. Windows uses GSMTC (`windows` crate, `.join()` blocks), picking a playing session from `GetSessions` (`pick_session`), with a Spotify fallback that reads its window title and sends `WM_APPCOMMAND` (Spotify only joins GSMTC with its media-key overlay on), Linux MPRIS over
  D-Bus, macOS `osascript` against Spotify/Music because MediaRemote is closed to third-party apps since 15.4
  (browser media is not visible there). Commands run on a short-lived thread. `Players` lists every player and
  the one shown (`Chosen`: the user's pick until it goes away); `Timeline` is sampled and the UI fills in between; clicking the bar seeks.
- `src/ai.rs`: scans `~/.claude/projects/**/*.jsonl` (`CLAUDE_CONFIG_DIR`) and `~/.codex/sessions/**/*.jsonl`
  (`CODEX_HOME`) every 30 s, files touched in the last 8 days only, reading only what was added to a file when its mtime changes (`Log`).
  Claude lines repeat per content block: dedupe by `message.id:requestId`. Tokens include cache reads/writes.
  Codex `token_count` events give per-turn tokens and `rate_limits` (5 h / weekly). An agent is "Activo" when a log
  changed in the last 2 min. Claude limits are not in local logs: `src/claude_api.rs` fetches them when the AI tab opens (a poller with a 24 h
  period, woken by `set_active`) from `api.anthropic.com/api/oauth/usage` with the CLI login in `.credentials.json`,
  refreshing at `platform.claude.com/v1/oauth/token` and writing the rotated tokens back. Fallback: `hook statusline` (Claude Code `statusLine` command) writes `rate_limits` to
  `<data_dir>/claude-limits.json`; expired windows are dropped. Agents not installed are hidden.
- `src/sessions.rs`: Claude Code alerts without hooks. Reads `~/.claude/sessions/<pid>.json` every 2 s from the alerts poller: `busy` to `idle` is
  a finished turn, `waiting` needs the user. The file is undocumented (its values are those of `claude agents --json`), so anything unknown is silent.
- `src/notify.rs`: `main` handles `dynamic-island hook codex|notify` before opening any window: it parses the
  Codex `notify` argument or `hook notify --title --body --kind` and appends an `Event` to
  `<data_dir>/events.jsonl` with a single `O_APPEND` write (concurrent hooks never clobber each other); the app
  compacts it to the last 50 on startup. Hooks always exit 0. The UI tails that file, merges GitHub
  notifications, shows an 8 s toast in the pill and requests user attention for new agent events.
- `src/github.rs`: `ureq` with native TLS + platform verifier (no bundled crypto). Token: `config.toml` →
  `GITHUB_TOKEN` → `gh auth token` (spawned with `CREATE_NO_WINDOW` on Windows). Polled every 120 s:
  `/notifications` and the GraphQL contribution calendar.
- `src/update.rs`: asks GitHub every 6 h (no token) for the latest release; a newer one shows a download button in the header that
  opens its page. Nothing is installed.
- `src/weather.rs`: Open-Meteo (no key) in its own tab. No request is made until a city is picked there (`State::place`); then the
  forecast is asked when the tab opens and at most every 30 min.
- `src/config.rs`: `directories::ProjectDirs` (`dev.hectorolisan.dynamic-island`) for `config.toml` and data. On Unix `load` drops group/other access to `config.toml` (it may hold a token).
- `src/system.rs`: `auto-launch` registers the binary at login. `init_autostart` enables it once on the first
  release run (marker file in the data dir, never in debug builds); the "Inicio" checkbox in the expanded header
  toggles it afterwards. Tray (`tray-icon`; on Linux the `ksni` backend, StatusNotifierItem over D-Bus, keeps GTK out) sends `Action`s through a
  channel drained in `App::logic`, which runs even while the window is hidden.
- `system::fullscreen_in_front` (Windows): the foreground window covers our monitor and has no caption. `system::outside` looks once a
  second from its own thread (also at the monitor size and the minute, so the collapsed pill sleeps until one changes) and
  `App::logic` hides the viewport (`covered`, apart from the user's `visible`), unless `State::over_fullscreen` is on. macOS spaces and
  Linux window managers already do this.
- `system::undo_minimize` (Windows, same thread): Windows minimizes the windows of a monitor that goes away (lid closed), so the island is
  restored without taking focus and `place_window` places it on the screen that is left.
- Visible name: `desk-island` (window title, tray, Store, `PRIVACY.md`), because the Store rejected `dynamic-island` (policy 10.1.1.1). The repo, binary,
  package identity, startup task id and data dir keep `dynamic-island`: renaming them would lose data.
- Microsoft Store: `packaging/msix/build.ps1` packs the release `.exe` (identity from Partner Center, version from `Cargo.toml`); the release
  workflow leaves it as the `microsoft-store` artifact, unsigned because the Store signs it. `system::from_store` tells that build apart: startup
  through `StartupTask`, no release check, and no airplane mode or night light (policy 10.2.8, undocumented APIs). Update `PRIVACY.md` when
  the app talks to a new service or stores something new.
- `src/hotkeys.rs`: `global-hotkey` registers Ctrl+Alt+Space (pin expanded until pressed again or hovered),
  Ctrl+Alt+V (clipboard tab) and Ctrl+Alt+P (pomodoro start/pause); events go through a channel drained in
  `App::logic`. No hotkeys on Wayland (X11 only).
- `system::flatten_window` (Windows) subclasses the window to answer `WM_NCCALCSIZE` (winit moves the client area 1px
  down for the undecorated shadow egui-winit requests) and strips the DWM shadow, border and rounded corners that winit forces on
  undecorated windows; macOS uses `with_has_shadow(false)`. `system::no_activate` keeps clicks from stealing focus:
  `WS_EX_NOACTIVATE` on Windows (`keep_no_activate` re-applies it every frame, winit rewrites the extended style), `Accessory` activation policy (no Dock icon) on macOS; the viewport starts with
  `with_active(false)`.
- `src/credit.rs` centers itself using last frame's measured width and draws the Canary flag pixel heart (as a plain mesh: tiny feathered rects fade out), the "Desarrollado por hectorolisan" link and the "Código" button.
- Keep it light: no async runtime, poll data sources from background threads only when needed and call
  `request_repaint_after` instead of continuous repaints.

## Conventions

- Conventional Commits, English, lowercase, no body.
- Features on `feat/<slug>` branches merged through PRs; other commits go straight to `main`.
- Every feature ships with unit tests of its logic.
- Comments in English, only when needed.
