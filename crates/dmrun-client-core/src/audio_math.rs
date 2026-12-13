//! Canonical BYOND 516 audio status bitflags, pitch/playback rate math, and mixer bus routing.
//!
//! Sharing these constants and formulas in `dmrun-client-core` prevents classic protocol
//! divergences (such as mistaking `SOUND_STREAM = 4` for `SOUND_UPDATE = 16`).

use serde::{Deserialize, Serialize};

/// BYOND `/sound.status` bitflag: mute channel (`1`).
pub const SOUND_MUTE: u32 = 1;
/// BYOND `/sound.status` bitflag: pause channel (`2`).
pub const SOUND_PAUSED: u32 = 2;
/// BYOND `/sound.status` bitflag: stream audio from disk/network (`4`).
pub const SOUND_STREAM: u32 = 4;
/// BYOND `/sound.status` bitflag: update volume/pitch/pan/pause on an existing channel (`16`).
pub const SOUND_UPDATE: u32 = 16;

/// Fallback sample rate (Hz) used when converting absolute BYOND frequencies without decoded metadata.
pub const DEFAULT_SAMPLE_RATE: u32 = 44_100;

/// Mixer sub-bus assigned to a BYOND sound cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioBus {
    Music,
    Sfx,
    Ambience,
}

/// Convert a BYOND `/sound.frequency` value into a playback speed multiplier.
///
/// Exact port of BYOND 516 & `client/src/sound.ts:380-384`:
/// - `0.0` or non-finite -> `1.0` (normal pitch)
/// - `|frequency| <= 100.0` -> direct playback rate multiplier (`|frequency|`)
/// - `|frequency| > 100.0` -> target sample rate divided by buffer `sample_rate`
///   (defaults to `44_100` when `sample_rate == 0`)
/// - Result is clamped to `[0.05, 16.0]`.
pub fn playback_rate_of(frequency: f32, sample_rate: u32) -> f32 {
    if !frequency.is_finite() || frequency == 0.0 {
        return 1.0;
    }
    let sr = if sample_rate > 0 {
        sample_rate as f32
    } else {
        DEFAULT_SAMPLE_RATE as f32
    };
    let rate = if frequency.abs() <= 100.0 {
        frequency.abs()
    } else {
        frequency / sr
    };
    rate.clamp(0.05, 16.0)
}

/// BYOND tracker music extensions (matching `client/src/sound.ts::TRACKER_EXT`).
fn is_tracker_file(file: &str) -> bool {
    let path = file.split(['?', '#']).next().unwrap_or(file);
    let last_sep = path.rfind(['/', '\\']);
    let Some(dot) = path.rfind('.') else {
        return false;
    };
    if last_sep.is_some_and(|sep| dot <= sep) {
        return false;
    }
    matches!(
        path[dot + 1..].to_ascii_lowercase().as_str(),
        "mod" | "xm" | "s3m" | "it" | "oxm"
    )
}

/// Check if a file path belongs to an ambience/ambient folder or convention.
fn is_ambience_path(lower: &str) -> bool {
    let path = lower.split(['?', '#']).next().unwrap_or(lower);
    path.split(['/', '\\'])
        .any(|seg| seg == "ambience" || seg == "ambient")
        || path.contains("ambience")
        || path.contains("ambient")
}

/// Classify a BYOND sound cue into [`AudioBus::Music`], [`AudioBus::Ambience`], or [`AudioBus::Sfx`]
/// matching `client/src/sound.ts::classifySound` 1:1 without misclassifying looping `.ogg` SFX.
pub fn classify_sound_bus_from_meta(
    channel: i32,
    file: Option<&str>,
    _repeat: i32,
    _volume: f32,
) -> AudioBus {
    // Known BYOND/SS13 music channels: lobby, jukebox, and boss music.
    if matches!(channel, 1 | 1024 | 1021 | 1019 | 1006) {
        return AudioBus::Music;
    }
    if let Some(file) = file {
        if is_tracker_file(file) {
            return AudioBus::Music;
        }
        let lower = file.to_ascii_lowercase();
        if lower.contains("music") || lower.contains("lobby") {
            return AudioBus::Music;
        }
        // Known SS13/tg/Nova ambience channels: ambience, area buzz, and weather.
        if matches!(channel, 1018 | 1017 | 1012) || is_ambience_path(&lower) {
            return AudioBus::Ambience;
        }
    } else if matches!(channel, 1018 | 1017 | 1012) {
        return AudioBus::Ambience;
    }
    AudioBus::Sfx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitflags_match_byond_516() {
        assert_eq!(SOUND_MUTE, 1);
        assert_eq!(SOUND_PAUSED, 2);
        assert_eq!(SOUND_STREAM, 4);
        assert_eq!(SOUND_UPDATE, 16);
        assert_ne!(SOUND_STREAM, SOUND_UPDATE);
    }

    #[test]
    fn playback_rate_handles_relative_absolute_and_bounds() {
        assert!((playback_rate_of(0.0, 44_100) - 1.0).abs() < 1e-6);
        assert!((playback_rate_of(f32::NAN, 44_100) - 1.0).abs() < 1e-6);
        assert!((playback_rate_of(1.5, 44_100) - 1.5).abs() < 1e-6);
        assert!((playback_rate_of(-1.25, 44_100) - 1.25).abs() < 1e-6);
        assert!((playback_rate_of(22_050.0, 44_100) - 0.5).abs() < 1e-3);
        assert!((playback_rate_of(44_100.0, 0) - 1.0).abs() < 1e-3);
        assert!((playback_rate_of(0.001, 44_100) - 0.05).abs() < 1e-6);
        assert!((playback_rate_of(99.0, 44_100) - 16.0).abs() < 1e-6);
    }

    #[test]
    fn classifies_music_ambience_and_sfx_buses() {
        // Music channels (lobby, jukebox, boss music)
        for ch in [1, 1024, 1021, 1019, 1006] {
            assert_eq!(
                classify_sound_bus_from_meta(ch, Some("sound/beep.ogg"), 0, 100.0),
                AudioBus::Music,
                "channel {ch} must route to Music"
            );
        }
        // Tracker module extensions (including query/fragment suffixes and uppercase)
        for path in [
            "sound/tracks/theme.mod",
            "sound/tracks/title.XM?v=2",
            "tracks/boss.s3m#1",
            "tracks/space.it",
            "tracks/chiptune.oxm",
        ] {
            assert_eq!(
                classify_sound_bus_from_meta(0, Some(path), 0, 80.0),
                AudioBus::Music,
                "tracker '{path}' must route to Music"
            );
        }
        // Music & lobby paths
        assert_eq!(
            classify_sound_bus_from_meta(0, Some("sound/lobby/title.mp3"), 0, 80.0),
            AudioBus::Music
        );
        assert_eq!(
            classify_sound_bus_from_meta(0, Some("sound/music/endround.ogg"), 0, 80.0),
            AudioBus::Music
        );

        // Ambience channels (tg/Nova ambience, area buzz, weather)
        for ch in [1018, 1017, 1012] {
            assert_eq!(
                classify_sound_bus_from_meta(ch, Some("sound/effects/rain.ogg"), 1, 60.0),
                AudioBus::Ambience,
                "channel {ch} must route to Ambience"
            );
            assert_eq!(
                classify_sound_bus_from_meta(ch, None, 1, 60.0),
                AudioBus::Ambience,
                "channel {ch} with no file must route to Ambience"
            );
        }
        // Ambience / ambient paths (even when looping .ogg!)
        assert_eq!(
            classify_sound_bus_from_meta(0, Some("sound/ambience/space.ogg"), 1, 80.0),
            AudioBus::Ambience
        );
        assert_eq!(
            classify_sound_bus_from_meta(0, Some("sound/ambient/ship_hum.ogg"), 1, 40.0),
            AudioBus::Ambience
        );
        assert_eq!(
            classify_sound_bus_from_meta(0, Some("ambience\\wind.wav"), 0, 70.0),
            AudioBus::Ambience
        );

        // Looping .ogg and quiet looping .wav SFX must NOT be misclassified as Music or Ambience!
        assert_eq!(
            classify_sound_bus_from_meta(0, Some("sound/machines/welder_loop.ogg"), 1, 75.0),
            AudioBus::Sfx
        );
        assert_eq!(
            classify_sound_bus_from_meta(0, Some("sound/machines/hum.wav"), 1, 30.0),
            AudioBus::Sfx
        );
        assert_eq!(
            classify_sound_bus_from_meta(0, Some("sound/weapons/laser.ogg"), 0, 90.0),
            AudioBus::Sfx
        );
    }
}
