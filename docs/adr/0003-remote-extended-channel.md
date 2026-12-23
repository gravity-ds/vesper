# ADR 0003 — Remote control: standard + extended channel

## Status
Accepted (2026-12-16)

## Context
Jellyfin's standard session API covers discovery and basic playback commands
(play, pause, seek, stop, next/previous). A full remote needs more: volume/mute,
audio/subtitle track selection, fullscreen, UI navigation, and reliable delivery
between Vesper clients.

## Decision
- **Discovery and presence** use Jellyfin (`/Sessions`) and are filtered to Vesper clients.
- **Standard commands** use the Jellyfin playstate/playing endpoints so other
  Jellyfin clients remain controllable where supported.
- **Extended commands** go over the **Vesper Relay**, a small self-hosted WebSocket
  server (`vesper-relay`, built on axum) with rooms keyed by `{serverId}:{userId}`.
  Clients authenticate the room ticket with their Jellyfin access token (the relay
  verifies `/Users/Me` against the Jellyfin server, cached briefly).
- Message protocol lives in `vesper-remote` and is shared by relay, client and tests:
  hello/presence, command envelope with `id`, `from`, `to`, `command`, `ack`/`error`,
  state snapshots (now playing, volume, fullscreen, tracks).
- If no relay URL is configured, extended commands are unavailable and the UI says so;
  standard Jellyfin remote control keeps working.

## Consequences
- No vendor lock-in: anyone can self-host the relay; it stores no state beyond rooms.
- The relay never proxies media and never stores Jellyfin passwords.


## Update 2026-12-17 — Jellyfin-native remote first
The extended remote no longer requires the relay. Jellyfin already exposes:
- Playstate (`POST /Sessions/{id}/Playing/{command}`): Pause, Unpause, PlayPause, Stop, Seek
  (`seekPositionTicks`), NextTrack, PreviousTrack, Rewind, FastForward — delivered to the target
  client as a WebSocket `Playstate` message.
- GeneralCommand (`POST /Sessions/{id}/Command`, with Arguments): SetVolume (`Volume`),
  VolumeUp/Down, Mute/Unmute/ToggleMute, SetAudioStreamIndex / SetSubtitleStreamIndex (`Index`),
  ToggleFullscreen, SetRepeatMode (`RepeatMode`), SetShuffleQueue, DisplayMessage — delivered as
  a WebSocket `GeneralCommand` message.
- Play (`POST /Sessions/{id}/Playing?playCommand=PlayNow|PlayNext|PlayLast&itemIds=...`) —
  delivered as a WebSocket `Play` message.
- Session state: `GET /Sessions` returns `NowPlayingItem` and `PlayState` (position, paused,
  volume, muted, audio/subtitle stream index, repeat mode), refreshed from the client's
  `PlaybackProgress` reports; clients also call `POST /Sessions/Capabilities/Full` to advertise
  remote-control support.

Vesper now handles these incoming messages (`src-tauri/src/jellyfin_remote.rs`), sends
GeneralCommands with arguments, reports progress on state changes and every 3s, advertises
capabilities, and maps mpv audio/subtitle ids to Jellyfin stream indexes. `RemoteView` uses the
Jellyfin sessions directly. The relay stays optional only for things outside the Jellyfin API
(playback rate, absolute fullscreen state, custom low-latency telemetry/acks).
