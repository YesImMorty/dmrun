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

/// Maximum decoded PCM payload size accepted by [`decode_to_pcm_wav`] (64 MiB).
const MAX_DECODED_PCM_BYTES: usize = 64 * 1024 * 1024;

/// Decode any Symphonia-supported audio container (e.g. MP3, OGG, WAV, FLAC) into
/// a standard 16-bit little-endian PCM RIFF/WAVE byte buffer.
pub fn decode_to_pcm_wav(bytes: &[u8], ext_hint: Option<&str>) -> Result<Vec<u8>, String> {
    use std::io::Cursor;
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::CODEC_TYPE_NULL;
    use symphonia::core::errors::Error as SymphoniaError;

    let cursor = Cursor::new(bytes.to_vec());
    let stream = MediaSourceStream::new(Box::new(cursor), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = ext_hint.map(str::trim).filter(|e| !e.is_empty()) {
        hint.with_extension(ext.trim_start_matches('.'));
    }
    let options = FormatOptions { enable_gapless: true, ..Default::default() };
    let probed = get_probe()
        .format(&hint, stream, &options, &MetadataOptions::default())
        .map_err(|e| format!("Probe error: {e}"))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| "No decodable audio track found".to_string())?;
    let track_id = track.id;
    let mut decoder = get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Decoder creation error: {e}"))?;

    let mut sample_rate: Option<u32> = None;
    let mut channels: Option<u16> = None;
    let mut pcm_bytes: Vec<u8> = Vec::new();
    let mut sample_buf: Option<SampleBuffer<i16>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(pkt) => pkt,
            Err(SymphoniaError::IoError(err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(format!("Packet read error: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let ch = u16::try_from(spec.channels.count())
                    .map_err(|_| "Unsupported audio channel count".to_string())?;
                if ch == 0 || spec.rate == 0 {
                    continue;
                }
                if sample_rate.is_none() {
                    sample_rate = Some(spec.rate);
                    channels = Some(ch);
                }
                let buf = match sample_buf.as_mut() {
                    Some(existing) if existing.capacity() >= decoded.capacity() => existing,
                    _ => {
                        sample_buf = Some(SampleBuffer::<i16>::new(decoded.capacity() as u64, spec));
                        sample_buf.as_mut().unwrap()
                    }
                };
                buf.copy_interleaved_ref(decoded);
                let samples = buf.samples();
                let add_bytes = samples.len().saturating_mul(2);
                if pcm_bytes.len().saturating_add(add_bytes) > MAX_DECODED_PCM_BYTES {
                    return Err(format!(
                        "Decoded audio exceeds {} byte safety cap",
                        MAX_DECODED_PCM_BYTES
                    ));
                }
                pcm_bytes.reserve(add_bytes);
                for &s in samples {
                    pcm_bytes.extend_from_slice(&s.to_le_bytes());
                }
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(e) => return Err(format!("Decode error: {e}")),
        }
    }

    let rate = sample_rate.ok_or_else(|| "Audio contained no decoded samples".to_string())?;
    let ch = channels.unwrap_or(1);
    let data_len = u32::try_from(pcm_bytes.len())
        .map_err(|_| "Decoded WAV payload exceeds 4 GiB RIFF limit".to_string())?;
    let block_align = ch.saturating_mul(2);
    let byte_rate = rate.saturating_mul(u32::from(block_align));
    let riff_size = 36u32.saturating_add(data_len);

    let mut wav = Vec::with_capacity(44 + pcm_bytes.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&ch.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm_bytes);
    Ok(wav)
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

    #[test]
    fn decodes_wave_to_16bit_pcm_wav() {
        let mut src = Vec::new();
        src.extend_from_slice(b"RIFF");
        src.extend_from_slice(&(36u32 + 400).to_le_bytes());
        src.extend_from_slice(b"WAVEfmt ");
        src.extend_from_slice(&16u32.to_le_bytes());
        src.extend_from_slice(&1u16.to_le_bytes());
        src.extend_from_slice(&1u16.to_le_bytes());
        src.extend_from_slice(&8000u32.to_le_bytes());
        src.extend_from_slice(&8000u32.to_le_bytes());
        src.extend_from_slice(&1u16.to_le_bytes());
        src.extend_from_slice(&8u16.to_le_bytes());
        src.extend_from_slice(b"data");
        src.extend_from_slice(&400u32.to_le_bytes());
        src.resize(src.len() + 400, 128);

        let wav = decode_to_pcm_wav(&src, Some("wav")).expect("decode wav to 16-bit pcm");
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1);
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1);
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 8000);
        assert_eq!(u16::from_le_bytes([wav[34], wav[35]]), 16);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 800);
        assert_eq!(wav.len(), 44 + 800);
    }
}
