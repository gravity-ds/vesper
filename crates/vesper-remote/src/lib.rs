//! Extended remote control protocol shared by relay, clients and tests.

pub mod client;

pub use client::{connect_relay, RelayHandle, RelaySession};

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

/// Commands sent between Vesper peers over the extended remote channel.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RemoteCommand {
    Play,
    Pause,
    TogglePause,
    Stop,
    Seek {
        position_ticks: i64,
    },
    SeekRelative {
        delta_ticks: i64,
    },
    Next,
    Previous,
    SetVolume {
        volume: u8,
    },
    VolumeUp,
    VolumeDown,
    SetMute {
        muted: bool,
    },
    ToggleMute,
    SetAudioTrack {
        index: Option<i32>,
    },
    SetSubtitleTrack {
        index: Option<i32>,
    },
    SetFullscreen {
        enabled: bool,
    },
    ToggleFullscreen,
    SetPlaybackRate {
        rate: f64,
    },
    SetRepeatMode {
        mode: String,
    },
    /// Load an item on the target and optionally start playing immediately.
    OpenItem {
        item_id: String,
        play: bool,
    },
    RequestState,
}

impl RemoteCommand {
    /// Short human readable label for logs and toasts.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::TogglePause => "Play/Pause",
            Self::Stop => "Stop",
            Self::Seek { .. } => "Seek",
            Self::SeekRelative { .. } => "Seek relative",
            Self::Next => "Next",
            Self::Previous => "Previous",
            Self::SetVolume { .. } => "Set volume",
            Self::VolumeUp => "Volume up",
            Self::VolumeDown => "Volume down",
            Self::SetMute { .. } => "Mute",
            Self::ToggleMute => "Toggle mute",
            Self::SetAudioTrack { .. } => "Audio track",
            Self::SetSubtitleTrack { .. } => "Subtitle track",
            Self::SetFullscreen { .. } => "Fullscreen",
            Self::ToggleFullscreen => "Toggle fullscreen",
            Self::SetPlaybackRate { .. } => "Playback rate",
            Self::SetRepeatMode { .. } => "Repeat mode",
            Self::OpenItem { .. } => "Open item",
            Self::RequestState => "Request state",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PeerSummary {
    pub peer_id: String,
    pub device_name: String,
    pub platform: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct NowPlaying {
    pub item_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub item_type: Option<String>,
    pub position_ticks: i64,
    pub duration_ticks: i64,
    pub paused: bool,
}

/// Live state a peer broadcasts so the remote UI can render a real remote.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PeerState {
    pub peer_id: String,
    pub device_name: String,
    pub platform: String,
    pub now_playing: Option<NowPlaying>,
    pub paused: bool,
    pub position_ticks: i64,
    pub volume: u8,
    pub muted: bool,
    pub fullscreen: bool,
    pub queue_len: usize,
    pub updated_at_ms: i64,
}

/// Jellyfin credentials presented by a client to the relay.
/// The relay uses them only to verify `/Users/Me` and never stores them.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HelloTicket {
    pub server_url: String,
    pub access_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello {
        protocol: u32,
        room: String,
        peer_id: String,
        device_name: String,
        platform: String,
        ticket: HelloTicket,
    },
    Command {
        id: String,
        to: String,
        command: RemoteCommand,
    },
    State {
        state: PeerState,
    },
    Ack {
        id: String,
        ok: bool,
        #[serde(default)]
        error: Option<String>,
    },
    Ping {
        nonce: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Welcome {
        protocol: u32,
        room: String,
        peers: Vec<PeerSummary>,
    },
    PeerJoined {
        peer: PeerSummary,
    },
    PeerLeft {
        peer_id: String,
    },
    State {
        state: PeerState,
    },
    Command {
        id: String,
        from: String,
        command: RemoteCommand,
    },
    Ack {
        id: String,
        to: String,
        ok: bool,
        #[serde(default)]
        error: Option<String>,
    },
    Pong {
        nonce: u64,
    },
    Error {
        message: String,
    },
}

/// Room key used by the relay: `{jellyfin_server_id}:{user_id}`.
pub fn room_key(server_id: &str, user_id: &str) -> String {
    format!("{server_id}:{user_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_roundtrips_as_tagged_json() {
        let cmd = RemoteCommand::SetVolume { volume: 42 };
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(json, r#"{"action":"set_volume","volume":42}"#);
        let back: RemoteCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cmd);

        let open = RemoteCommand::OpenItem {
            item_id: "abc".into(),
            play: true,
        };
        let back: RemoteCommand = serde_json::from_str(&serde_json::to_string(&open).unwrap()).unwrap();
        assert_eq!(back, open);
    }

    #[test]
    fn messages_roundtrip_with_type_tag() {
        let hello = ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            room: room_key("srv", "user"),
            peer_id: "p1".into(),
            device_name: "Vesper · macOS · 1234".into(),
            platform: "macos".into(),
            ticket: HelloTicket {
                server_url: "http://localhost:8096".into(),
                access_token: "tok".into(),
            },
        };
        let text = serde_json::to_string(&hello).unwrap();
        assert!(text.contains(r#""type":"hello""#));
        let back: ClientMessage = serde_json::from_str(&text).unwrap();
        assert_eq!(back, hello);

        let ack: ServerMessage = serde_json::from_str(
            r#"{"type":"ack","id":"c1","to":"p2","ok":true}"#,
        )
        .unwrap();
        assert_eq!(
            ack,
            ServerMessage::Ack {
                id: "c1".into(),
                to: "p2".into(),
                ok: true,
                error: None,
            }
        );
    }

    #[test]
    fn peer_state_defaults_are_serde_friendly() {
        let state = PeerState::default();
        let json = serde_json::to_string(&state).unwrap();
        let back: PeerState = serde_json::from_str(&json).unwrap();
        assert_eq!(back, state);
        let partial: PeerState = serde_json::from_str(r#"{"peerId":"p1","volume":80}"#).unwrap();
        assert_eq!(partial.peer_id, "p1");
        assert_eq!(partial.volume, 80);
    }
}
