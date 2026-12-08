# Security report — dynamic-island — 2026-12-08

Scope: desktop app in Rust (eframe/egui), no server, no database, no login, no payments. Only the checklist points that
fit a local app were reviewed: secrets, local files, process/URL execution, external inputs, TLS, CI/release supply
chain and dependencies.

## Resumen
Críticos: 0 · Altos: 0 · Medios: 2 · Bajos: 4 · Arreglados: 3 · Pendientes: 3

## Hallazgos
| # | Severidad | Área | Hallazgo | Ubicación | Estado | Arreglo / acción |
|---|-----------|------|----------|-----------|--------|------------------|
| 1 | Medio | Ejecución de procesos | On Windows `Command::new("gh")` searches the folder of the app's own exe before `PATH` (Rust std docs). If the binary runs from `Downloads`, a `gh.exe` dropped there (e.g. by an automatic browser download) ran as the user every time the island started, including at login. | `src/github.rs` (`gh_token`) | Arreglado | `find_in` resolves `gh` only from absolute `PATH` entries and launches it by its absolute path. Test `finds_gh_only_in_absolute_path_entries`. |
| 2 | Medio | Archivos locales | On Linux/macOS the data dir was created with the default umask (`0755`/`0644`): `events.jsonl` (project names and snippets of agent replies) and `claude-limits.json` were readable by other local users. | `src/config.rs`, `src/notify.rs`, `src/ai.rs`, `src/system.rs` | Arreglado | `config::create_private_dir` creates it and sets `0700`; every write goes through it. Test `private_dir_is_user_only`. |
| 3 | Bajo | Supply chain | Release binaries had no checksums: no way to check a download. | `.github/workflows/release.yml` | Arreglado | Each asset is uploaded with its `.sha256`. Applies from the next tag. |
| 4 | Bajo | Supply chain | Binaries are unsigned (no Authenticode / Apple notarization): SmartScreen and Gatekeeper warn, and a tampered binary can't be told apart by signature. | Release | Pendiente | Needs a code signing certificate and an Apple Developer ID; the user's decision (cost). |
| 5 | Bajo | Secretos | `github_token` in `config.toml` is stored in plain text (user-created file, OS config dir). | `src/config.rs`, `config.example.toml` | Pendiente (aceptado) | Prefer `gh auth token` (already the fallback) or `GITHUB_TOKEN`; if the file is used, restrict it (`chmod 600` on Unix). Fine-grained token with only `notifications` / `read:user`. |
| 6 | Bajo | Privacidad | On Linux the clipboard monitor can't see the password managers' "concealed" hint (arboard doesn't expose it), so copied passwords can show up in the history (memory only, never on disk). | `src/clipboard.rs` | Pendiente (limitación) | Already documented. Hide the Clipboard tab on Linux if this matters: it stops polling. |
| 7 | Info | Dependencias | OSV (467 crates in `Cargo.lock`): no known vulnerabilities. Only "unmaintained" notices: `chrono` (RUSTSEC-2026-0543), `zvariant`, `zvariant_derive`, `zbus_names` (RUSTSEC-2026-0370/0371/0372, pulled in by the Linux D-Bus stack). | `Cargo.lock` | Vigilar | No patched version; review when updating by hand. |

## Acciones para el usuario
- No keys to rotate: the history scan found no secrets (only the placeholder `ghp_...` in `config.example.toml`).
- Decide whether to pay for binary signing (#4).
- If you use `github_token` in `config.toml`, use a token with minimal scopes and restrict the file's permissions (#5).
- The `0700` fix (#2) only reaches users once a new version is released.

## Verificación
- Git history: `git log -p --all` searched for token patterns (GitHub, Anthropic, OpenAI, AWS, private keys) and
  `.env*` / `config.toml` / `*.pem` / `*.key` files ever committed: nothing found. `.gitignore` covers `.env*`, `.claude`, `.venv`, `/target`.
- TLS: `ureq` 3.6.0 with native TLS and the platform verifier; `RedirectAuthHeaders::Never` by default, so the token is
  not resent on redirects. Fixed host (`https://api.github.com`), 10 s timeout.
- Process execution: `gh auth token` (fixed arguments, no shell, absolute path from `PATH` since #1), `osascript` with constant scripts (the track name is
  only read, never interpolated). Rust doesn't search the working directory, but it does search the exe's own folder (see #1).
- URLs opened: only the constants `SITE` and `REPO` in `src/credit.rs`; nothing opens URLs coming from the API or the logs.
- Untrusted input (hook stdin/arguments, Claude/Codex JSONL logs, GitHub responses, the Spotify window title):
  parsed with `serde_json`, truncated (`short`) and rendered as plain text in egui (no HTML/JS). Hooks always exit 0.
- CI/release: actions pinned to SHA, `contents: read` in CI and `contents: write` only in release, no `pull_request_target`, the
  release doesn't use a cache (avoids cache poisoning), matrix values are static.
- `cargo clippy --all-targets -D warnings` and `cargo test` (51 tests) green on Windows; the `0700` assertion only runs on
  Unix (CI on Ubuntu/macOS).
- Not tested: the `.sha256` upload (needs a new tag).

## N/A
- Auth, sessions, cookies, CSRF, OTP, password recovery, bots (2.7–2.14): no accounts or login.
- Roles, IDOR, RLS, mass assignment, API responses (15–19): no server or multi-user API.
- Prices, payment webhooks, race conditions on coupons/balance (20–22): no payments.
- Database (23–25): no DB; local files only, with no SQL.
- XSS, uploads/webshells (27–28): egui renders plain text; there are no uploads.
- AI/chatbots (29): the app only reads local agent logs, it doesn't call any LLM.
- HTTPS, headers, CORS, API rate limiting (30–33): it doesn't serve HTTP.
- Unused packages (35): every dependency in `Cargo.toml` is referenced in `src/`, except `objc2-foundation`, which only enables the `NSArray`/`NSString` types that `NSPasteboard::types()` needs on macOS.
- Backups, centralized logs, alerts (36–40): no server-side data; local state is disposable.
