//! rust-g 6.2.0 sound length compatibility, in deciseconds.
//! Adapted from rust-g's sound_len.rs; see vendor/RUST-G-LICENSE.

use std::{collections::HashMap, fs::File, time::Duration};
use symphonia::{
    core::{
        codecs::DecoderOptions,
        formats::FormatOptions,
        io::MediaSourceStream,
        meta::MetadataOptions,
        probe::{Hint, ProbeResult},
    },
    default::{get_codecs, get_probe},
};

fn length(path: &str) -> Result<String, String> {
    let source = File::open(path).map_err(|e| format!("Couldn't open file, {e}"))?;
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("ogg");
    hint.with_extension("mp3");
    let options = FormatOptions { enable_gapless: true, ..Default::default() };
    let probed = get_probe().format(&hint, stream, &options, &MetadataOptions::default())
        .map_err(|e| format!("Probe error: {e}"))?;
    let duration = simple_length(&probed).or_else(|_| decoded_length(probed))?;
    Ok(format!("{:.3}", duration as f32))
}

fn simple_length(probed: &ProbeResult) -> Result<f64, String> {
    let track = probed.format.default_track().ok_or("Could not get default track")?;
    let time_base = track.codec_params.time_base.ok_or("Codec does not provide a time base.")?;
    let frames = track.codec_params.n_frames.ok_or("Codec does not provide frame count")?;
    let time = time_base.calc_time(frames);
    Ok((Duration::from_secs(time.seconds) + Duration::from_secs_f64(time.frac)).as_secs_f64() * 10.0)
}

fn decoded_length(probed: ProbeResult) -> Result<f64, String> {
    let mut format = probed.format;
    let track = format.default_track().ok_or("Could not get default track")?;
    let frames = track.codec_params.n_frames.unwrap_or(0) as f64;
    let mut decoder = get_codecs().make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Decoder creation error: {e}"))?;
    let packet = format.next_packet().map_err(|e| format!("Next_packet error: {e}"))?;
    let decoded = decoder.decode(&packet).map_err(|e| format!("Decode error: {e}"))?;
    Ok(frames / decoded.spec().rate as f64 * 10.0)
}

pub fn sound_len(path: &str) -> String {
    length(path).unwrap_or_else(|e| format!("SoundLen error: {e}"))
}

pub fn sound_len_list(input: &str) -> String {
    let paths: Vec<&str> = match serde_json::from_str(input) {
        Ok(paths) => paths,
        Err(_) => return "Fatal error: Bad json".into(),
    };
    let mut successes = HashMap::new();
    let mut errors = HashMap::new();
    for path in paths {
        match length(path) {
            Ok(duration) => { successes.insert(path, duration); }
            Err(error) => { errors.insert(path, format!("SoundLen error: {error}")); }
        }
    }
    serde_json::json!({ "successes": successes, "errors": errors }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_results_and_failure_paths_match_rust_g() {
        assert_eq!(sound_len_list("[1]"), "Fatal error: Bad json");
        assert_eq!(sound_len_list("bad"), "Fatal error: Bad json");
        let result: serde_json::Value = serde_json::from_str(&sound_len_list("[\"no-such-sound.ogg\"]")).unwrap();
        assert_eq!(result["successes"], serde_json::json!({}));
        assert_eq!(result["errors"]["no-such-sound.ogg"], sound_len("no-such-sound.ogg"));
        assert!(result["errors"]["no-such-sound.ogg"].as_str().unwrap().starts_with("SoundLen error: Couldn't open file, "));
    }

    #[test]
    fn reads_pcm_wave_duration() {
        let path = std::env::temp_dir().join(format!("dmrun-sound-test-{}.wav", std::process::id()));
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + 8000).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.resize(wav.len() + 8000, 128);
        std::fs::write(&path, wav).unwrap();
        let path = path.to_str().unwrap();
        assert_eq!(sound_len(path), "10.000");
        let input = serde_json::to_string(&[path, path]).unwrap();
        let result: serde_json::Value = serde_json::from_str(&sound_len_list(&input)).unwrap();
        assert_eq!(result["successes"][path], "10.000");
        assert_eq!(result["errors"], serde_json::json!({}));
        std::fs::remove_file(path).unwrap();
    }
}
