# Contributing to Vesper

**English** · [Русский](CONTRIBUTING.ru.md)

Thanks for considering a contribution! Vesper is a Jellyfin client with a Rust core and a Vue 3 Big Picture / mobile UI. This guide explains how to set up the project, what to keep in mind, and how to get changes merged.

By participating you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md). All contributions are licensed under **GPL-3.0-only** — see [LICENSE](LICENSE).

## Before you start

- Search [existing issues](https://github.com/gravity-ds/vesper/issues) to avoid duplicates.
- For a bug, open an issue using the **Bug report** form and include steps to reproduce, platform and logs.
- For a larger feature or refactor, open an issue first so the approach can be discussed before you write code.
- Do **not** paste tokens, passwords, server addresses or personal library details into issues, screenshots or logs.

## Architecture rules

Read [`docs/adr/0001-stack-and-boundaries.md`](docs/adr/0001-stack-and-boundaries.md) first. In short:

- **Rust owns the domain.** Jellyfin API + WebSocket, playback orchestration, cache, SyncPlay, remote control, qBittorrent, RuTracker, settings and secrets live in `src-tauri/` and `crates/`. Business rules do not belong in Pinia stores or components.
- **Vue is the presentation layer.** Components and stores only render Rust snapshots and keep transient view state (focus, dialogs, hover, route). All IPC goes through `src/lib/api.ts`.
- **Never expose secrets to the WebView.** Tokens stay in the Rust process; images are proxied through the custom `vesperimg` protocol.
- **Playback engines implement `PlayerEngine`.** Desktop uses `LibMpvEngine` / `MpvEngine`; Android uses Media3 via `src-tauri/gen/android/.../VesperMediaPlugin.kt` and `src-tauri/src/media3.rs`. Keep desktop and Android behavior in sync where it matters (queue, reports, tracks, seek).
- **Focus and input first.** Every interactive control must be reachable and operable with a D-pad, keyboard and gamepad, not only a mouse. Changes to `src/lib/tvNav.ts` or focus styles affect TV, desktop Big Picture and gamepad users.
- **Android TV 9 (Chromium 66) is a supported target.** Do not rely on modern CSS/JS without a fallback: `scripts/legacyCss.ts` handles CSS functions and selectors, and `legacyCompat.ts` / `bp-compact` covers layout quirks. Test TV changes on an API 28 emulator or state clearly that you could not.
- **UI language is Russian.** Keep user-facing strings in Russian until an i18n layer exists. Code, comments and ADRs are written in English; README/CONTRIBUTING/SECURITY are maintained in English and Russian.
- **Styling** uses SCSS with custom properties from `src/styles/`. Avoid inline styles or one-off color values where an existing token exists.

## Development setup

Prerequisites: Rust stable, Node.js 22+, pnpm 10, Tauri 2 system dependencies and `mpv` on the build machine. See the [README](README.md#development) for platform details.

```bash
pnpm install
pnpm prepare:mpv     # bundle mpv / libmpv (required for desktop dev/build)
pnpm tauri dev       # run the desktop app
```

Other useful commands:

| Command | What it does |
| --- | --- |
| `pnpm dev` | Vite only (fast UI iteration, no Tauri APIs) |
| `pnpm dev:mcp` | Dev app with the Tauri MCP bridge on port 9323+ |
| `pnpm typecheck` | `vue-tsc --noEmit` |
| `pnpm test` | Vitest unit tests |
| `pnpm build` | Type-check + production frontend build |
| `cargo test --workspace` | Rust workspace tests |
| `cargo clippy --workspace --all-targets` | Rust lints |

Android builds need the Android SDK/NDK and Rust Android targets; the exact commands are in the [README](README.md#building-for-android).

## Making changes

1. Fork the repository and create a topic branch from `main` (`feat/…`, `fix/…`, `docs/…`).
2. Keep each pull request focused; avoid mixing unrelated refactors with behavior changes.
3. Follow the existing code style (2 spaces for TS/Vue, 4 for Rust/Kotlin; single quotes in TS; scoped SCSS in components).
4. Add or update tests for logic changes. Frontend tests are colocated as `*.test.ts`; Rust crates use unit/integration tests.
5. When UI behavior changes, describe how you verified it (platform, input device, emulator/physical device). Photos/screenshots must not show private server details.
6. Commit messages follow Conventional Commits with a short scope, e.g.:
   - `feat(bigpicture): …`
   - `fix(android-tv): …`
   - `feat(audio): …`
   - `docs: …`
7. If your change affects user-visible behavior, add a line to [`CHANGELOG.md`](CHANGELOG.md) under `Unreleased`.
8. If you change `README.md`, update `README.ru.md` with the same information (and vice versa). The same applies to `CONTRIBUTING`, `SECURITY` and `CODE_OF_CONDUCT`.

## Pull request checklist

- [ ] `pnpm typecheck`, `pnpm test` and `pnpm build` pass.
- [ ] `cargo test --workspace` (and `cargo clippy --workspace --all-targets` where relevant) passes.
- [ ] New behavior is covered by tests or has clear manual verification notes.
- [ ] Keyboard/gamepad/remote navigation still works for changed screens.
- [ ] No secrets, personal hostnames, tokens or local paths in code, docs, tests or screenshots.
- [ ] Both language versions updated when user-facing docs change.
- [ ] The pull request describes **what** changed and **why**, with linked issues (`Fixes #123`).

## Reporting security issues

Please do not open public issues for vulnerabilities. See [SECURITY.md](SECURITY.md) for the private reporting process.
