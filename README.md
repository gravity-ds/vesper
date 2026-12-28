# Vesper

**English** · [Русский](README.ru.md)

[![CI](https://github.com/gravity-ds/vesper/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/gravity-ds/vesper/actions/workflows/ci.yml)
[![License: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-blue.svg)](LICENSE)
[![Tauri 2](https://img.shields.io/badge/Tauri-2.x-24C8DB?logo=tauri&logoColor=white)](https://tauri.app)
[![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue 3](https://img.shields.io/badge/Vue-3-42b883?logo=vuedotjs&logoColor=white)](https://vuejs.org)
[![Platforms](https://img.shields.io/badge/platforms-Windows_%7C_macOS_%7C_Linux_%7C_Android%2010%2B_%7C_Android_TV%209%2B-9cf)](#platforms-and-playback-engines)

**Vesper** is a modern Jellyfin client for **Windows, macOS, Linux, Android 10+ phones/tablets and Android TV 9+**.
A Rust core owns the domain, native players do the decoding, and a Vue 3 shell renders the UI on top.
It is built for fast navigation — from a fingertip on a phone to a D-pad, gamepad or remote on the big screen.

> The application UI is currently in **Russian**; English localization is planned. This repository is documented in English and Russian.

## Screenshots

<p align="center">
  <img src="docs/screenshots/big-picture-home.webp" alt="Vesper Big Picture home: full-bleed hero backdrop, resume button and poster rail" width="100%">
</p>

**Big Picture** (Windows, macOS, Linux and Android TV 9+) — one console shell for a remote, gamepad, keyboard and mouse.

| Catalog carousel | Title page |
| --- | --- |
| ![Big Picture catalog carousel with an expanded poster card](docs/screenshots/big-picture-catalog.webp) | ![Big Picture title page with hero backdrop and episodes](docs/screenshots/big-picture-item.webp) |

![Native video playback with Vesper overlay controls](docs/screenshots/big-picture-video-player.webp)

*Native playback on desktop (libmpv) — the translucent Vesper player sits on top of the video frame with progress, ±10 s, audio and subtitle tracks, scaling, speed, sleep timer and queue.*

**Android 10+ phones and tablets**

<p align="center">
  <img src="docs/screenshots/mobile-home.webp" alt="Vesper mobile home screen" width="270">
  <img src="docs/screenshots/mobile-item.webp" alt="Vesper series page on Android" width="270">
  <img src="docs/screenshots/mobile-audio-player.webp" alt="Vesper full-screen mobile audio player" width="270">
</p>

## Highlights

- **Native playback everywhere.** Bundled **libmpv** on macOS and Windows (hardware decoding, no external player needed), **Media3/ExoPlayer** on Android with a foreground media service and MediaSession, and external `mpv` over JSON IPC as the Linux fallback.
- **Big Picture shell** for desktop and TV: a single 10-foot console interface driven by D-pad, gamepad, keyboard or mouse, with spatial navigation, yellow focus plates, hint bar, **Quick Access**, remote-friendly **on-screen keyboard**, sleep timer and gamepad volume.
- **Gapless-ready music.** On Android the next queue item is resolved in Rust and appended to the native Media3 playlist while the current track plays, so ExoPlayer pre-buffers it and transitions without a reload; background playback continues in a foreground service.
- **Full-screen mobile audio player.** Buffered progress, artwork with ambient blur, transport controls, repeat modes, ±10 s, mute, next-up preview and queue sheet; mini player remains on every page.
- **Fast, focused media library.** Hero home page with a poster dock, catalog carousel and grid layouts, search, series/seasons/episodes, albums/tracks, similar items, favourites, quality badges (4K / Full HD / 720p / SD), timeline markers (intro, outro, recap, preview, commercial) and remembered page state.
- **Beyond basics.** Device hand-off, Jellyfin-native remote control from a phone or browser, SyncPlay groups, **qBittorrent** downloads, **RuTracker.org** search and episode tracking, and a disk LRU cache that serves artwork through a token-free custom protocol.
- **Built to survive real devices.** Android TV 9 (WebView Chromium 66) is supported through a dedicated CSS compatibility pipeline; secrets never reach the WebView; playback and UI are verified on physical Android hardware and Android TV emulators.

## Platforms and playback engines

| Platform | Status | Video / audio engine | Notes |
| --- | --- | --- | --- |
| **Windows 10/11** | Supported | Bundled **libmpv** (`wid` embedding, `gpu-next` / D3D11, zero-copy `d3d11va`) | Transparent WebView2 overlay renders the HTML/CSS player on top of native video |
| **macOS** | Supported | Bundled **libmpv** render API (`CAOpenGLLayer`) | libmpv + dylibs are bundled at build time; no user-installed mpv required |
| **Linux** | Fallback build | External `mpv` process over JSON IPC | System mpv required |
| **Android phones & tablets** | Supported (Android 10+) | **Media3 / ExoPlayer 1.5.1**, MediaSession, foreground playback service | Touch UI, full-screen mobile audio player, background audio, gapless playlist pre-buffering |
| **Android TV 9+** | Supported (Android 9+) | **Media3 / ExoPlayer** + Big Picture shell | Leanback launcher entry, D-pad/remote/gamepad navigation, Chromium 66-compatible CSS |

Android release flavors are split: **Android TV** builds use `minSdk 28` (Android 9+), **mobile** builds use `minSdk 29` (Android 10+); both are universal APKs (`arm64-v8a` + `armeabi-v7a`). Local debug builds default to `minSdk 28` and can be switched with `VESPER_MIN_SDK`. Target/compile SDK is **37**.

## Features

### Playback

- Native video overlay with auto-hiding controls: play/pause, buffered/seekable progress bar with chapter markers, skip intro/outro/recap/preview/commercial, ±10 s and hold-to-seek acceleration on both the seek bar and the video surface.
- Audio and subtitle track selection, playback speed, fill/fit video scaling, fullscreen toggle, sleep timer.
- **Night mode (volume leveling)** for video on desktop and Android: *Comfort* and *Night* presets even out quiet dialogue and loud action/music. Desktop uses mpv/libavfilter `dynaudnorm` + a lookahead limiter; Android runs a custom Media3 `AudioProcessor` (peak compressor → BS.1770 K-weighted leveler → peak limiter) that bypasses bit-exact when off. Toggle it in Settings → Sound or directly from the player control row; music playback is left untouched.
- Queue with repeat modes (off / all / one) and automatic next-episode advance; timeline markers come from Jellyfin media segments and chapters.
- Hand-off: prepare and continue playback on another Vesper client with warm-up progress.
- On Android: Media3 native playlist with next-track pre-buffering for seamless music transitions, tuned load control (25 s minimum / 120 s maximum buffer, 1.5 s / 3 s thresholds) and network wake mode for reliable background streaming.
- In Big Picture, the video player's volume control is a **mute toggle only** (no slider to get stuck on with a D-pad); volume is adjusted with the gamepad shoulders/triggers or `↑`/`↓` on the video surface, with an on-screen volume HUD.

### Big Picture (TV and desktop console mode)

- Focus-driven spatial navigation for D-pad, gamepad, keyboard and mouse; focus memory per page; GPU-friendly transitions; responsive `--bp-zoom` scaling across 960×540 TV canvases and 4K monitors.
- Home: full-bleed hero backdrop and synopsis, play/resume with progress fill, favourite toggle, bottom poster dock with an expanding info panel, automatic hero rotation disabled while the user is browsing with a remote.
- Catalog pages: horizontally paged carousel of large posters with an expanding info panel projected for the final layout (smooth, single-stage centering), or a tight grid view; layout choice is remembered.
- Quick Access (`F1` / Start) with now-playing controls, volume, sleep timer and quick sections; on-screen Russian keyboard with working layout and focus restore.
- Gamepad: A/Enter confirm, B/Back, X favourite, Y queue, Start Quick Access; **LB/RB, LT/RT and extra paddles adjust volume by 5 %** with hold repeat and a volume HUD.
- Feedback: interface sounds and haptics, corner pulses instead of blocking toasts, buffering indicators on controls.

### Mobile and Android TV details

- Touch layout with safe-area handling and gesture-aware bottom bars.
- Full-screen audio player opened by tapping the mini player: artwork, blurred ambient backdrop, buffered + played progress, repeat/prev/play/next/stop, ±10 s, mute, next-up preview and queue.
- Hardware Back / `Escape` closes the player and queue sheet; playback survives in the foreground media service.
- Android TV 9 compatibility: `scripts/legacyCss.ts` generates Chromium 66 fallbacks (`clamp`, `min/max`, `env`, `inset`, `:has/:is/:where`, `:focus-visible`), text inputs are marked `readonly` so the system IME does not steal D-pad focus, and the built-in on-screen keyboard handles input.

### Library, discovery and remote

- Jellyfin login for multiple servers, quick server discovery and switching.
- Home rails (Continue Watching, Next Up, Latest), libraries, search, item pages for movies/series/albums, seasons and episodes, similar titles, favourites and played state.
- Page data cache for instant back-navigation; disk LRU cache for images, metadata and media blobs (artwork served via the `vesperimg://` protocol — the WebView never receives the Jellyfin token).
- Remote control: Jellyfin Sessions API + WebSocket (`Playstate`, `GeneralCommand`, `Play`) and an optional self-hosted `vesper-relay` (axum WebSocket relay) for extended commands such as playback speed and absolute fullscreen state.
- SyncPlay: group management, command timeline (`When + PositionTicks`), drift correction with speed nudges and a 400 ms seek threshold, ping/ready/buffer reporting.
- Downloads via qBittorrent WebUI API v2 (magnet/torrent add, categories, pause/resume, delete) and RuTracker.org search: release-title parsing, quality filtering, one-click `.torrent` to qBittorrent, and episode tracking with background checks and auto-download of new episodes.
- Secrets (Jellyfin tokens, qBittorrent/RuTracker credentials) live in the OS keychain (`keyring`), with a `0600` JSON fallback in debug builds only.

## Architecture

```
┌──────────────────────────── Tauri 2 shell ────────────────────────────┐
│  Vue 3 + TypeScript + Pinia + Vue Router + SCSS (UI only)              │
│        ▲ typed IPC commands / events (src/lib/api.ts)                  │
│  Rust workspace (domain, single source of truth)                       │
│   ├─ vesper-core          errors, device identity, URL normalization   │
│   ├─ vesper-jellyfin      REST + WebSocket client, sessions, SyncPlay  │
│   ├─ vesper-playback      queue, PlayerEngine, libmpv & mpv IPC        │
│   ├─ vesper-syncplay      SyncPlay timeline and drift state machine    │
│   ├─ vesper-remote        extended remote protocol                     │
│   ├─ vesper-relay         axum WebSocket relay for extended remote     │
│   ├─ vesper-cache         disk LRU cache (images, metadata, blobs)     │
│   ├─ vesper-qbittorrent   qBittorrent WebUI API v2 client              │
│   └─ vesper-rutracker     RuTracker models, search parser, tracking    │
└────────────────────────────────────────────────────────────────────────┘
```

The frontend never talks to Jellyfin, qBittorrent or RuTracker directly and has no access to tokens. Rust exposes coarse-grained commands and typed event snapshots; native playback engines are implemented behind the `PlayerEngine` trait (libmpv on desktop, Media3 through a Kotlin plugin on Android).

See [`docs/adr/`](docs/adr) for the architecture decision records.

## Repository layout

```
src/                       Vue 3 + TypeScript + Pinia UI
  components/              PlayerBar, VideoPlayerOverlay, MobileAudioPlayer, CatalogRail,
                           BigPictureHud, QuickAccess, OnScreenKeyboard, QueuePanel, …
  views/                   Home, Library, Item, Search, Remote, Downloads, Trackers, Settings
  stores/                  player, session, ui, remote, syncplay, handoff, sleep timer
  lib/                     api layer, bigpicture focus engine (tvNav.ts), formatting, cache
  styles/                  SCSS tokens; _bigpicture.scss for the console shell
src-tauri/                 Tauri shell: commands, events, player service, Jellyfin remote,
                           handoff, Media3 bridge, RuTracker, custom image protocol
  gen/android/             Tauri Android project (Gradle, Kotlin Media3 plugin, manifest)
  resources/mpv/README.md  how the bundled mpv runtime is laid out (binaries are git-ignored)
crates/                    Rust workspace crates (see Architecture)
scripts/                   bundle-mpv.mjs, legacyCss.ts (Chromium 66 CSS fallbacks)
docs/adr/                  architecture decision records
docs/design/               UI design concept
.github/                   CI and release workflows, issue forms, PR template, Dependabot
```

## Getting started

Prebuilt packages are published on the [Releases](https://github.com/gravity-ds/vesper/releases) page:

| Platform | Asset |
| --- | --- |
| Windows 10/11 x64 | `Vesper-<version>-windows-x64-setup.exe` (NSIS) and `.msi` |
| macOS (Apple Silicon) | `Vesper-<version>-macos-arm64.dmg` |
| macOS (Intel / Rosetta) | `Vesper-<version>-macos-x64.dmg` |
| Linux x64 | `Vesper-<version>-linux-x64.AppImage` and `.deb` |
| Android TV 9+ | `Vesper-<version>-android-tv.apk` — minSdk 28, `arm64-v8a` + `armeabi-v7a` |
| Android 10+ phones/tablets | `Vesper-<version>-android-mobile.apk` — minSdk 29, `arm64-v8a` + `armeabi-v7a` |

Checksums are attached as `SHA256SUMS.txt` to every release. Desktop builds are not code-signed with Apple/Microsoft certificates (on macOS use right-click → Open; on Windows confirm SmartScreen). Releases are produced by [`.github/workflows/release.yml`](.github/workflows/release.yml) when a `v*` tag is pushed.

- **Windows 10/11** — WebView2 Runtime (already present on current Windows builds).
- **macOS** — native builds for Apple Silicon (arm64) and Intel (x86_64); libmpv and its libraries are bundled inside the app.
- **Linux** — WebKitGTK 4.1 and `mpv` runtime libraries (`sudo apt install mpv` or your distribution's package; the AppImage ships the mpv binary); Linux remains a fallback build.
- **Android TV 9+** — install `Vesper-<version>-android-tv.apk`; Leanback launcher entry included.
- **Android 10+** — install `Vesper-<version>-android-mobile.apk` on phones and tablets.

You also need a reachable **Jellyfin** server and an account on it.

## Development

### Prerequisites

- [Rust](https://rustup.rs) (stable, edition 2021)
- [Node.js](https://nodejs.org) 22+ and **pnpm 10**
- [Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) for your OS (WebKitGTK on Linux, Xcode command line tools on macOS, WebView2 on Windows)
- `mpv` available at build time so it can be bundled into the app (macOS Apple Silicon: `brew install mpv`; Intel macOS: prebuilt x86_64 `mpv` + `libmpv` via `VESPER_MPV_PATH` / `VESPER_LIBMPV_PATH`; Linux: your distribution package)

### Setup and common commands

```bash
pnpm install
pnpm prepare:mpv      # bundle mpv / libmpv into src-tauri/resources/mpv (git-ignored)
pnpm tauri dev        # full desktop app in development mode
```

| Command | Purpose |
| --- | --- |
| `pnpm dev` | Vite dev server only (UI work without Tauri APIs) |
| `pnpm tauri dev` | Desktop application in dev mode |
| `pnpm dev:mcp` | Dev app with the MCP automation bridge enabled (see below) |
| `pnpm typecheck` | `vue-tsc --noEmit` |
| `pnpm test` | Vitest unit tests |
| `pnpm build` | Type-check + production frontend build |
| `cargo test --workspace` | Rust workspace tests |
| `cargo clippy --workspace --all-targets` | Rust lints |

### Bundling mpv on Windows

Windows needs both `mpv.exe` and `libmpv-2.dll` from the matching `mpv-dev-x86_64-*.7z` archive. Put them next to each other (or point `VESPER_LIBMPV_PATH` at `libmpv-2.dll`) and run:

```powershell
$env:VESPER_LIBMPV_PATH = "C:\path\to\libmpv-2.dll"
pnpm prepare:mpv --from C:\path\to\mpv.exe
```

### Building for Android

Requirements: Android SDK with platform 37, NDK **29.0.13846066**, JDK 17+ (Android Studio's JBR works), and Rust targets `aarch64-linux-android` + `i686-linux-android` (or `x86_64-linux-android` for emulators). The Tauri Android project lives in `src-tauri/gen/android` (regenerate with `pnpm tauri android init` if it is missing).

```bash
pnpm tauri android dev
pnpm tauri android build --debug --apk --target aarch64 i686 --ci
# → src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk

# Release flavors: default is TV (minSdk 28); mobile release uses minSdk 29.
VESPER_MIN_SDK=29 pnpm tauri android build --apk --target aarch64 armv7 --ci
# → src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk
```

Android release signing reads `src-tauri/gen/android/keystore.properties` (`keyAlias`, `password`, `storeFile`; git-ignored). If the file is absent, release builds stay unsigned. CI writes it from repository secrets `ANDROID_KEY_BASE64`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`, and otherwise falls back to the bundled public CI keystore (`src-tauri/gen/android/vesper-ci.keystore`) so every GitHub release is installable and upgrade-compatible.

### Extended remote relay

```bash
cargo run -p vesper-relay -- --port 8787
```

### Testing with Tauri MCP

The repository ships a dev-only MCP bridge (`tauri-plugin-mcp-bridge`) for UI and IPC automation:

```bash
pnpm dev:mcp   # tauri dev -c src-tauri/tauri.mcp.conf.json -- --features mcp-bridge
```

- The bridge binds to `127.0.0.1` and scans ports starting from **9323** (so it does not collide with other Tauri apps that default to 9223). The chosen port is logged as `WebSocket server listening on: 127.0.0.1:93xx`.
- Connect with the `tauri-mcp` CLI, e.g. `tauri-mcp driver-session start --port 9323`, then `webview-screenshot`, `webview-execute-js`, `ipc-execute-command`.
- It is compiled only with the `mcp-bridge` Cargo feature (plus debug assertions) and is never part of normal or release builds. `tauri.mcp.conf.json` enables it together with the `mcp-bridge-capability` capability.

### Debug secrets

Debug builds store tokens in `<app-data>/secrets.json` (mode `0600`) instead of the OS keychain so rebuilds never block on a keychain prompt; set `VESPER_USE_KEYRING=1` to exercise the keychain in debug builds. Release builds use the OS keychain by default.

## Documentation

- [Architecture decision records](docs/adr)
- [Contributing guide](CONTRIBUTING.md) · [на русском](CONTRIBUTING.ru.md)
- [Security policy](SECURITY.md) · [на русском](SECURITY.ru.md)
- [Code of Conduct](CODE_OF_CONDUCT.md) · [на русском](CODE_OF_CONDUCT.ru.md)
- [Changelog](CHANGELOG.md)
- [UI design concept](docs/design/vesper-concept.html)
- [GitHub publishing checklist (RU)](docs/GITHUB_PUBLISH.md)

## License and disclaimer

Licensed under the **GNU General Public License v3.0 only** (`GPL-3.0-only`). See [LICENSE](LICENSE).

Vesper is an independent project and is not affiliated with, endorsed by, or sponsored by Jellyfin, qBittorrent, RuTracker.org, mpv or any other third-party project mentioned here. All trademarks belong to their respective owners.
