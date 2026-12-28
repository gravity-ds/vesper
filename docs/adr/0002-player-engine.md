# ADR 0002 — Playback engines

## Status
Accepted (2026-12-16); partially superseded by [ADR 0005](0005-embedded-libmpv-render.md) for
macOS video/audio playback (in-process libmpv); the external mpv process remains the fallback.

## Context
WebView HTML5 media cannot reliably direct-play MKV, HEVC, DTS/TrueHD or PGS/ASS subtitles.
A "full" client needs native decoding. Music needs gapless/crossfade/ReplayGain/EQ and
OS media controls. Android additionally needs a foreground service and MediaSession.

## Decision
- **Rust orchestrates playback**: queue, stream URL selection, position reporting,
  SyncPlay timeline, buffer/prefetch, now-playing state. UI only renders state.
- **Desktop video/audio**: `mpv` as a child process controlled over JSON IPC
  (`--input-ipc-server`), spawned and managed by `vesper-playback`. mpv is an
  optional runtime dependency discovered on PATH (and common install locations).
  Players are pluggable behind the `PlayerEngine` trait.
- **Desktop:** mpv handles both video and audio by default.
- **Android (later stage):** Media3/ExoPlayer + MediaSession + foreground service
  through a thin Kotlin plugin; Rust remains the source of truth for queue/sync.
- **Buffering/caching:** disk LRU cache keyed by server/user/item/tag for images and
  metadata; stream read-ahead and next-track prefetch are owned by the playback crate.

## Consequences
- We bundle/detect mpv rather than linking libmpv, keeping GPL boundaries simple.
- The app still runs without mpv (UI works, playback reports a clear error).
