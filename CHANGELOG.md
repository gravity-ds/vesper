# Changelog

All notable changes to Vesper are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

_Nothing yet._

## [0.2.1] - 2026-12-29

### Added

- **Native macOS Apple Silicon (arm64) DMG** alongside the Intel (x86_64) DMG: the release workflow builds both architectures and bundles matching arm64/x86_64 `mpv` + `libmpv` binaries.
- `scripts/bundle-mpv.mjs` now understands the target architecture (`VESPER_TARGET_ARCH` / `--arch`): cross-compiled macOS builds validate Mach-O architectures with `lipo` and skip host-only runtime self-checks instead of failing on an Intel runner.

### Fixed

- macOS release builds no longer depend on the capacity-constrained Apple Silicon runner pool: arm64 is cross-compiled on the Intel macOS runner and produces `Vesper-<version>-macos-arm64.dmg` natively for Apple Silicon.
- Local Apple Silicon builds (`brew install mpv && pnpm prepare:mpv`) use the matching arm64 binaries and pass the architecture checks.

## [0.2.0] - 2026-12-29

### Added

- **Night mode / volume leveling** for video playback:
  - desktop (Windows/macOS bundled libmpv and Linux external mpv): per-preset `lavfi` chain (`dynaudnorm` automatic leveler + `alimiter` lookahead limiter with downmix normalization) applied before `loadfile` and live via the `af` property;
  - Android: pure-Kotlin Media3 `AudioProcessor` (linked peak compressor → BS.1770 K-weighted 400 ms loudness leveler → zero-latency peak limiter), bit-exact bypass when off, dedicated Media3 renderers factory, and no processing for audio-only/music playback;
  - persisted `audioLeveling` setting (`off` / `comfort` / `night`), `player_set_audio_leveling` command, Settings → Sound section, and a player control-row toggle with on-screen hint;
  - Rust unit tests for filter selection and Android JVM unit tests for the DSP and bit-exact bypass.
- **Big Picture UI scale setting**: separate “Масштаб интерфейса” slider in Settings → Interface (30–150%, step 5%) with reset button; defaults to 50% so a 1080p TV renders at half the previous automatic scale; persisted in `localStorage`.
- **Faster cold and warm startup**: background home-data prefetch during Tauri setup, disk-cached home payload and series-quality lookups, lean Jellyfin field sets for home requests (resume 338 → 22 KB, total home payload ~920 → ~235 KB), cached home paint with silent refresh, lazy route/player chunks, adaptive hero artwork size, and deferred non-critical lookups.
- **Dev tooling**: `pnpm tauri dev` / `pnpm dev:mcp` select free Vite and MCP ports automatically, and Vite can run next to another dev server of the same project.

### Changed

- **Big Picture shell**: top navigation is now a compact 42 px bar (was 84 px); removed the bottom keyboard-hint panel and its reserved space; Windows/Linux window controls no longer overlap the avatar; the hero copy block next to the top bar is twice as narrow.
- **Remote and gamepad navigation**: TV-remote key names/keyCodes (`DPAD_*`, `Select`, `GoBack`, keyCode 19–23/4) are normalized; `DPAD_CENTER` activates the focused element explicitly; gamepad polling/repeat is faster; header controls form one focus row; horizontal rails wrap at their edges; X/Y actions pick the visible action button.
- Home and library caching keep quality badges accurate while skipping startup lookup storms; dev builds pick free ports and produce warning-free builds across the workspace.
- Generated Tauri permission schemas include the MCP bridge capability.

### Fixed

- Eliminated all Rust compiler warnings across the workspace (unused `mut`, unused imports, dead fields, unused assignments).
- Resolved lingering dev-process build locks and Vite command-lock collisions so development builds start reliably alongside other projects.

## [0.1.0] - 2026-12-22

Initial public snapshot of Vesper.

### Added

- **Desktop playback** on Windows (embedded libmpv via `wid`, D3D11/gpu-next, transparent WebView2 overlay) and macOS (bundled libmpv render API + `CAOpenGLLayer`), with an external `mpv` fallback on Linux.
- **Android playback** via Media3/ExoPlayer 1.5.1: foreground playback service, MediaSession and notification controls, video surface, audio focus and background playback; built-in on-screen keyboard and `readonly` text fields for TV remotes. Release builds ship as Android TV 9+ (API 28+) and mobile Android 10+ (API 29+) APKs.
- **Gapless-ready music** on Android: Rust resolves the next queue item and appends it to the native Media3 playlist so the next track is pre-buffered and transitions without reloading the stream; tuned `DefaultLoadControl` and network wake mode.
- **Full-screen mobile audio player** with buffered progress, blurred artwork backdrop, repeat modes, seek/skip, mute, next-up preview and queue sheet; mini player on every page.
- **Big Picture shell** for desktop and Android TV: focus-driven spatial navigation (D-pad, gamepad, keyboard, mouse), hero home page with poster dock, catalog carousel and grid, expanding info panels, Quick Access, remote-friendly on-screen keyboard, corner feedback pulses, buffered progress and page caching.
- **Video player overlay**: chapters and marker skipping (intro/outro/recap/preview/commercial), hold-to-seek acceleration on the seek bar and video surface, audio/subtitle track selection, playback speed, video scaling, fullscreen, sleep timer, queue and device hand-off.
- **Gamepad support**: A/B/X/Y, Start, D-pad/stick repeat acceleration, and LB/RB + triggers + extra paddles adjusting volume by 5 % with a volume HUD.
- **Library and discovery**: hero home, libraries, search, movies/series/seasons/episodes, music albums/tracks, similar items, favourites, watched state and quality badges (4K / Full HD / 720p / SD).
- **Remote control**: Jellyfin Sessions API + WebSocket commands and an optional self-hosted `vesper-relay` for extended commands.
- **SyncPlay** groups with a command timeline, drift correction, speed nudges and ready/buffer reporting.
- **Downloads and trackers**: qBittorrent WebUI API v2 integration and RuTracker.org search/release parsing with episode tracking and auto-download of new episodes.
- **Disk LRU cache** with artwork served through the `vesperimg` custom protocol (no token in the WebView) and OS keychain storage for secrets.
- **Android TV 9 compatibility**: legacy CSS pipeline for Chromium 66 (`scripts/legacyCss.ts`), compact TV layouts and focus-safe controls.
- **GitHub release pipeline** (`.github/workflows/release.yml`): a `v*` tag builds Windows NSIS + MSI installers, a macOS x86_64 DMG, Linux AppImage + DEB, and two universal Android APKs — Android TV 9+ (`minSdk 28`) and Android mobile 10+ (`minSdk 29`) — and publishes them in a GitHub Release with `SHA256SUMS.txt`.
- **Android release signing and flavors**: `keystore.properties` support (optional `ANDROID_KEY_*` repository secrets, public CI fallback keystore) and `VESPER_MIN_SDK` for the TV/mobile `minSdk` split.

### Changed

- Big Picture home: focus moves along the poster dock no longer scroll the page itself (scaled backdrop clipped inside the hero background); only the poster rail scrolls.
- Catalog carousel: centering is computed once from the settled (expanded) layout, eliminating the brief backward slide after switching cards.
- Video player in Big Picture: the volume control is a mute/unmute button with no inline slider in spatial navigation; horizontal focus stays within the player's control row.
- README, contribution, security and community documents are available in English and Russian.

### Fixed

- Background playback stability on Android (foreground service, MediaSession, wake mode, no unintended pauses).
- Sleep timer no longer resets on transient idle status; video player pause/resume consistency after sleep timer expiry.
- Native volume/mute state now reported from the Android Media3 plugin instead of being reset to defaults.
- Page layouts no longer jump on Android TV WebView when switching seasons, paging catalogs or resizing.

## [Unreleased]: https://github.com/gravity-ds/vesper/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/gravity-ds/vesper/releases/tag/v0.2.1
[0.2.0]: https://github.com/gravity-ds/vesper/releases/tag/v0.2.0
[0.1.0]: https://github.com/gravity-ds/vesper/releases/tag/v0.1.0
