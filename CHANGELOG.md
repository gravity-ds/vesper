# Changelog

All notable changes to Vesper are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

_Nothing yet._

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

## [Unreleased]: https://github.com/gravity-ds/vesper/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/gravity-ds/vesper/releases/tag/v0.1.0
