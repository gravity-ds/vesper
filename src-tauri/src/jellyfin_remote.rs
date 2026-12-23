//! Jellyfin-native remote control (no Vesper relay required).
//!
//! Another Jellyfin client (Jellyfin Web, Vesper on another device, ...) calls
//! the standard Sessions endpoints:
//!   `POST /Sessions/{id}/Playing/{command}` (PlaystateCommand)
//!   `POST /Sessions/{id}/Command`           (GeneralCommand + Arguments)
//!   `POST /Sessions/{id}/Playing`           (Play / PlayNow / PlayNext / ...)
//! and Jellyfin forwards them to this client as WebSocket messages
//! `Playstate`, `GeneralCommand` and `Play`. This module applies those messages
//! to the local `PlayerService`.

use std::sync::Arc;

use serde_json::Value;
use vesper_jellyfin::SocketMessage;
use vesper_playback::RepeatMode;

use crate::player::PlayerService;

const TICKS_PER_SECOND: i64 = 10_000_000;

fn field<'a>(data: &'a Value, name: &str) -> Option<&'a Value> {
    if let Some(value) = data.get(name) {
        return Some(value);
    }
    data.as_object()?
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

fn value_to_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|v| v as i64)),
        Value::String(text) => {
            let text = text.trim();
            text.parse::<i64>()
                .ok()
                .or_else(|| text.parse::<f64>().ok().map(|v| v as i64))
        }
        _ => None,
    }
}

fn value_to_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn field_str<'a>(data: &'a Value, name: &str) -> Option<&'a str> {
    field(data, name).and_then(Value::as_str)
}

fn field_i64(data: &Value, name: &str) -> Option<i64> {
    field(data, name).and_then(value_to_i64)
}

/// Jellyfin `RepeatMode` enum (`RepeatNone`/`RepeatAll`/`RepeatOne`).
pub fn repeat_mode_from_jellyfin(value: &str) -> Option<RepeatMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "repeatnone" | "none" | "off" => Some(RepeatMode::Off),
        "repeatall" | "all" => Some(RepeatMode::All),
        "repeatone" | "one" => Some(RepeatMode::One),
        _ => None,
    }
}

/// Apply a Jellyfin WebSocket message to the local player. Returns Ok(false)
/// when the message type is not a remote-control message for us.
pub async fn handle_socket_message(
    player: &Arc<PlayerService>,
    message: &SocketMessage,
) -> Result<bool, String> {
    let handled = match message.message_type.as_str() {
        "Playstate" => {
            handle_playstate(player, &message.data).await?;
            true
        }
        "GeneralCommand" => {
            handle_general_command(player, &message.data)?;
            true
        }
        "Play" => {
            handle_play(player, &message.data).await?;
            true
        }
        _ => false,
    };
    if handled {
        tracing::info!("jellyfin remote: applied {}", message.message_type);
    }
    Ok(handled)
}

async fn handle_playstate(player: &Arc<PlayerService>, data: &Value) -> Result<(), String> {
    let command = field_str(data, "Command").unwrap_or_default();
    tracing::debug!("jellyfin remote: Playstate {command}");
    match command {
        "Pause" => {
            player.pause()?;
        }
        "Unpause" => {
            player.play()?;
        }
        "PlayPause" => {
            player.toggle()?;
        }
        "Stop" => {
            player.stop()?;
        }
        "NextTrack" => {
            player.next().await?;
        }
        "PreviousTrack" => {
            player.previous().await?;
        }
        "Seek" => {
            let ticks = field_i64(data, "SeekPositionTicks")
                .ok_or_else(|| "Seek without SeekPositionTicks".to_string())?;
            player.seek(ticks.max(0))?;
        }
        "Rewind" => seek_relative(player, -15 * TICKS_PER_SECOND)?,
        "FastForward" => seek_relative(player, 15 * TICKS_PER_SECOND)?,
        other => tracing::debug!("jellyfin remote: unhandled Playstate {other}"),
    }
    Ok(())
}

fn seek_relative(player: &PlayerService, delta_ticks: i64) -> Result<(), String> {
    let position = player.current_status().position_ticks;
    player.seek((position + delta_ticks).max(0))?;
    Ok(())
}

fn handle_general_command(player: &Arc<PlayerService>, data: &Value) -> Result<(), String> {
    let name = field_str(data, "Name").unwrap_or_default();
    let args = field(data, "Arguments");
    let arg_i64 = |key: &str| args.and_then(|a| field_i64(a, key));
    let arg_f64 = |key: &str| {
        args.and_then(|a| field(a, key))
            .and_then(value_to_f64)
    };
    let arg_str = |key: &str| args.and_then(|a| field_str(a, key));
    tracing::debug!("jellyfin remote: GeneralCommand {name}");
    let status = player.current_status();
    match name {
        "SetVolume" => {
            let volume = arg_f64("Volume")
                .ok_or_else(|| "SetVolume: missing Volume argument".to_string())?;
            player.set_volume(volume)?;
        }
        "VolumeUp" => {
            player.set_volume((status.volume + 5.0).min(100.0))?;
        }
        "VolumeDown" => {
            player.set_volume((status.volume - 5.0).max(0.0))?;
        }
        "Mute" => {
            player.set_muted(true)?;
        }
        "Unmute" => {
            player.set_muted(false)?;
        }
        "ToggleMute" => {
            player.set_muted(!status.muted)?;
        }
        "SetAudioStreamIndex" => {
            let index = arg_i64("Index")
                .ok_or_else(|| "SetAudioStreamIndex: missing Index argument".to_string())?;
            player.set_audio_stream_index(index as i32)?;
        }
        "SetSubtitleStreamIndex" => {
            let index = arg_i64("Index")
                .ok_or_else(|| "SetSubtitleStreamIndex: missing Index argument".to_string())?;
            player.set_subtitle_stream_index(index as i32)?;
        }
        "ToggleFullscreen" => {
            player.set_fullscreen(!status.fullscreen)?;
        }
        "SetRepeatMode" => {
            if let Some(mode) = arg_str("RepeatMode").and_then(repeat_mode_from_jellyfin) {
                player.set_repeat(mode)?;
            }
        }
        "SetShuffleQueue" => {
            // The queue keeps insertion order; shuffle mode is not stored yet.
            tracing::debug!("jellyfin remote: SetShuffleQueue is not supported yet");
        }
        "DisplayMessage" => {
            // Vesper seamless hand-off rides in a free-form argument of the
            // standard DisplayMessage command (custom GeneralCommand names are
            // rejected by Jellyfin). Vesper targets intercept it silently.
            if let Some(payload) = arg_str("VesperHandoff") {
                match serde_json::from_str::<crate::handoff::HandoffMessage>(payload) {
                    Ok(msg) => crate::handoff::handle_message(player, &msg),
                    Err(e) => tracing::warn!("jellyfin remote: invalid VesperHandoff payload: {e}"),
                }
            } else if let Some(text) = arg_str("Text") {
                tracing::info!("jellyfin remote message: {text}");
            }
        }
        other => tracing::debug!("jellyfin remote: unhandled GeneralCommand {other}"),
    }
    Ok(())
}

async fn handle_play(player: &Arc<PlayerService>, data: &Value) -> Result<(), String> {
    let command = field_str(data, "PlayCommand").unwrap_or("PlayNow");
    let item_ids: Vec<String> = field(data, "ItemIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if item_ids.is_empty() {
        return Ok(());
    }
    let start_index = field_i64(data, "StartIndex").unwrap_or(0).max(0) as usize;
    let start_ticks = field_i64(data, "StartPositionTicks").filter(|ticks| *ticks > 0);
    tracing::info!("jellyfin remote: Play {command} ({} items)", item_ids.len());
    match command {
        "PlayNow" => {
            let snapshot = player
                .play_items(item_ids, start_index, false, start_ticks)
                .await?;
            player.announce_remote_play(&snapshot);
        }
        "PlayNext" => {
            player.append_items(item_ids, true).await?;
        }
        "PlayLast" => {
            player.append_items(item_ids, false).await?;
        }
        "PlayInstantMix" | "PlayShuffle" => {
            let snapshot = player.play_items(item_ids, 0, true, start_ticks).await?;
            player.announce_remote_play(&snapshot);
        }
        other => tracing::debug!("jellyfin remote: unhandled Play command {other}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_mode_wire_values() {
        assert_eq!(repeat_mode_from_jellyfin("RepeatNone"), Some(RepeatMode::Off));
        assert_eq!(repeat_mode_from_jellyfin("RepeatAll"), Some(RepeatMode::All));
        assert_eq!(repeat_mode_from_jellyfin("RepeatOne"), Some(RepeatMode::One));
        assert_eq!(repeat_mode_from_jellyfin("all"), Some(RepeatMode::All));
        assert_eq!(repeat_mode_from_jellyfin("bogus"), None);
    }

    #[test]
    fn argument_parsing_accepts_strings_and_numbers() {
        let data = serde_json::json!({
            "Name": "SetVolume",
            "Arguments": { "Volume": "42", "Numeric": 17, "Index": -1, "Float": "12.5" }
        });
        let args = field(&data, "Arguments").unwrap();
        assert_eq!(field_i64(args, "Index"), Some(-1));
        assert_eq!(field_i64(args, "Numeric"), Some(17));
        assert!((field(args, "Volume").and_then(value_to_f64).unwrap() - 42.0).abs() < f64::EPSILON);
        assert!((field(args, "Float").and_then(value_to_f64).unwrap() - 12.5).abs() < f64::EPSILON);
        assert_eq!(field_str(&data, "Name"), Some("SetVolume"));
        assert_eq!(field_str(&data, "name"), Some("SetVolume"));
    }
}
