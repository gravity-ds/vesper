//! Audio leveling (night mode) filter chains for mpv's FFmpeg bridge.
//!
//! The desktop engines do not carry their own DSP: mpv exposes libavfilter
//! through `af=lavfi=[...]`, and both the bundled libmpv (Windows/macOS) and
//! the external Linux mpv ship these filters.
//!
//! * `dynaudnorm` is an automatic RMS leveler with Gaussian smoothing; its
//!   frame length, smoothing window, target RMS, gate threshold and soft
//!   compression are chosen for film dialogue (quiet speech lifted, loud
//!   action pulled down without fast pumping). Max gain caps noise rise in
//!   quiet scenes.
//! * `alimiter` is a lookahead peak limiter that catches residual transients
//!   and leaves headroom for the stereo downmix / system mixer.
//!
//! Keep the graphs in sync with the Android Media3 processor profiles
//! (`AudioLeveling.kt`): comfort is slower/gentler, night is faster/tighter.

use crate::engine::AudioLevelingMode;

/// Comfort: gentle leveling, 3 dB soft compression, 300 ms RMS frames.
pub const COMFORT_AF: &str = "lavfi=[dynaudnorm=f=300:g=21:p=0.9:m=2.5:r=0.075:t=0.002:s=3:o=0.5,alimiter=limit=0.8:attack=5:release=100:level=false:latency=true]";

/// Night: faster, tighter leveling, 4 dB soft compression, lower limiter ceiling.
pub const NIGHT_AF: &str = "lavfi=[dynaudnorm=f=200:g=15:p=0.85:m=4:r=0.085:t=0.002:s=4:o=0.5,alimiter=limit=0.63:attack=5:release=100:level=false:latency=true]";

/// Returns the mpv `af` property value for the requested mode, or `None`
/// when no processing is needed (off, or audio-only playback such as music).
pub fn mpv_filter(mode: AudioLevelingMode, audio_only: bool) -> Option<&'static str> {
    if audio_only {
        return None;
    }
    match mode {
        AudioLevelingMode::Off => None,
        AudioLevelingMode::Comfort => Some(COMFORT_AF),
        AudioLevelingMode::Night => Some(NIGHT_AF),
    }
}

/// Property name mpv uses to normalize gain when 5.1/7.1 is downmixed to
/// stereo. We enable it only while leveling is active so regular playback
/// stays untouched.
pub const NORMALIZE_DOWNMIX_PROPERTY: &str = "audio-normalize-downmix";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_and_audio_only_are_unfiltered() {
        assert_eq!(mpv_filter(AudioLevelingMode::Off, false), None);
        assert_eq!(mpv_filter(AudioLevelingMode::Comfort, true), None);
        assert_eq!(mpv_filter(AudioLevelingMode::Night, true), None);
    }

    #[test]
    fn wire_values_match_android() {
        assert_eq!(AudioLevelingMode::Off.as_str(), "off");
        assert_eq!(AudioLevelingMode::Comfort.as_str(), "comfort");
        assert_eq!(AudioLevelingMode::Night.as_str(), "night");
        assert_eq!(
            serde_json::to_string(&AudioLevelingMode::Night).unwrap(),
            "\"night\""
        );
        assert_eq!(
            serde_json::from_str::<AudioLevelingMode>("\"comfort\"").unwrap(),
            AudioLevelingMode::Comfort
        );
    }

    #[test]
    fn graphs_are_single_lavfi_bridges_with_limiter() {
        for mode in [AudioLevelingMode::Comfort, AudioLevelingMode::Night] {
            let graph = mpv_filter(mode, false).unwrap();
            assert!(graph.starts_with("lavfi=["));
            assert!(graph.ends_with(']'));
            assert!(graph.contains("dynaudnorm="));
            assert!(graph.contains("alimiter="));
            assert_eq!(graph.matches("[").count(), 1);
            assert!(!graph.contains('\n'));
        }
    }
}
