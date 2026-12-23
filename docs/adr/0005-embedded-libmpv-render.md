# ADR 0005 — Embedded libmpv render API with HTML/CSS overlay

## Status
Accepted (2026-12-17)

## Context
The external `mpv` process plays every format instantly (Direct Play, hardware decoding,
libass/libplacebo), but video opens a separate window, so the HTML/CSS player UI cannot live on
top of the picture inside the Vesper window. An HTML5 `<video>` overlay is not acceptable: MKV,
HEVC, DTS/TrueHD, ASS/PGS would require server transcoding and stall on seek.

## Decision
- **Desktop video/audio on macOS uses libmpv loaded dynamically at runtime**
  (`libloading` → `vesper-playback::libmpv`) into the Vesper process. No link-time dependency,
  no external player process, no extra window; the copy we ship lives in
  `src-tauri/resources/mpv/lib/libmpv.2.dylib` (bundled by `scripts/bundle-mpv.mjs`).
- **`LibMpvEngine`** implements the existing `PlayerEngine` trait through the libmpv client API
  (`mpv_set_option_string`, `mpv_command`, `mpv_observe_property`, `mpv_wait_event`). Options
  match the tuned external engine: `vo=libmpv`, `hwdec=auto-safe`, `cache=yes`, 30 s cache and
  read-ahead, 384 MiB demuxer buffer, `network-timeout=30`.
- **Rendering:** the mpv core is created together with a `mpv_render_context`
  (`MPV_RENDER_API_TYPE_OPENGL`, advanced control) bound to a `CAOpenGLLayer`-backed `NSView`
  placed in the window's content view **below** the `WKWebView`. Audio is played by mpv
  headless; audio-only items never show video.
- **Overlay UI:** the `WKWebView` background is made transparent (`drawsBackground = false`,
  clear under-page background). In cinema mode the app shell is hidden, `html/body` become
  transparent, and `VideoPlayerOverlay.vue` (Teleported to `<body>`) draws HTML/CSS controls
  over the native video layer: progress/seek, play/pause, prev/next/stop, volume, speed,
  queue, fullscreen (native window fullscreen), auto-hiding chrome and keyboard shortcuts.
  When the overlay is closed the app shell is opaque again and video continues in the mini
  player bar; clicking the now-playing block (or the expand button) reopens the overlay.
- **Platform scope:** macOS is implemented with the render API + `CAOpenGLLayer`; Windows is
  implemented with the same `LibMpvEngine` and bundled `libmpv`, embedding mpv's own child video
  window into the transparent Tauri window via `wid` (`vo=gpu-next`, zero-copy `d3d11va`) under the
  transparent WebView2 HTML/CSS overlay. Linux keeps the external mpv process engine for now.
- **Fallback:** if the native video layer cannot attach or libmpv is missing, `PlayerService`
  falls back to the external mpv process engine.

## Consequences
- One window, native playback performance (same mpv core/codecs/hwdec), and full HTML/CSS
  control over the player UI.
- The render loop couples to Core Animation/OpenGL on macOS (deprecated but supported API);
  `CAOpenGLLayer` requests redraws from mpv's update callback on the main queue.
- Bundled resources grow by ~67 MB (mpv binary, libmpv and shared dylibs); generated files are
  git-ignored and built by `pnpm prepare:mpv` (`beforeBuildCommand` runs it).
