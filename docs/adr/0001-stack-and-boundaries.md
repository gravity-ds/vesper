# ADR 0001 — Stack and Rust/Vue boundary

## Status
Accepted (2026-12-16)

## Context
Blink (the previous client) grew as a fork with three styling systems, many stores and
SyncPlay logic spread across UI code. We start fresh with a clear boundary.

## Decision
- **Tauri 2** stable shell for macOS, Windows and Android.
- **Rust workspace** owns all domain logic and is the single source of truth:
  Jellyfin API + WebSocket, library/search, cache, playback orchestration,
  SyncPlay, remote control, qBittorrent, settings, secrets.
- **Vue 3 + TypeScript + Pinia + Vue Router + Vite** renders state and owns only
  transient view state (dialogs, hover, route). No business rules in stores.
- **SCSS with CSS custom properties only** — no MUI/emotion/utility-CSS mix.
- Rust exposes coarse-grained commands and typed events/snapshots. Frontend never
  talks to Jellyfin or qBittorrent directly and never receives tokens.
- Android minimum: **API 28 (Android 9)** — includes Android TV 9+.

## Consequences
- Rust must be testable without UI: workspace crates with unit tests and mock servers.
- IPC surface is small and typed; the UI is a projection of Rust snapshots.
