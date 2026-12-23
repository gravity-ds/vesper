# ADR 0004 — Android, Android TV and offline constraints

## Status
Accepted (2026-12-16)

## Context
Vesper ships as desktop (macOS/Windows) and Android. Android must support phones,
tablets and **Android TV from Android 9 (API 28)** — a lot of TVs are still on 9.
Android work is scheduled as a separate polish stage; the architecture must not
preclude it.

## Decision
- Minimum Android SDK: **28**. `minSdk = 28` in the generated Android project.
- UI is D-pad operable from day one: visible focus rings everywhere, logical focus
  order, Enter/DPAD_CENTER activation, Back/Escape handling, no hover-only actions.
- Layouts use responsive breakpoints; a 10-foot TV density mode is driven by a
  `tv` flag in the UI (bigger targets, overscan-safe padding, rows instead of grids).
- No desktop-only assumptions in Rust crates: qBittorrent, Jellyfin, cache and
  SyncPlay compile for `aarch64-linux-android`. Desktop-only features are gated in
  the shell (updater, global shortcuts, window state).
- Secrets: `keyring` on desktop; **tauri-plugin-stronghold** (or Android Keystore
  plugin) on Android, to be wired in the Android stage.
- Playback on Android: Media3/ExoPlayer + MediaSession + foreground service.
- Caches live under OS cache dirs with strict size limits; Android may clear them.

## Consequences
- The Vue app must keep focus/keyboard navigation working without a mouse.
- TV launcher/banner assets and leanback manifest entries are added in the Android stage.
