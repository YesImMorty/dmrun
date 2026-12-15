use super::*;

fn cue(file: &str, channel: i32) -> SoundCue {
    SoundCue {
        file: Some(file.into()),
        channel,
        volume: 60.0,
        ..Default::default()
    }
}

#[test]
fn failed_fetch_skips_queued_duplicates_without_poisoning_the_session() {
    let mut host = AudioHost::with_disk_cache_dir(None, 0);
    let mixer = AudioMixerConfig::default();
    let first = cue("first.wav", 7);
    host.handle_cue(&first, &mixer);
    host.pending_cues.insert(
        "first.wav".into(),
        vec![PendingSoundCue {
            chan_id: 7,
            seq: host.channel_seq[&7],
            cue: first.clone(),
            bus: AudioBus::Sfx,
            dsp_control: host.channels[&7].dsp_control.clone(),
        }],
    );
    for _ in 0..64 {
        host.handle_cue(
            &SoundCue {
                wait: true,
                ..first.clone()
            },
            &mixer,
        );
    }
    host.handle_cue(
        &SoundCue {
            wait: true,
            ..cue("next.wav", 7)
        },
        &mixer,
    );
    host.fetch_tx
        .send(FetchedSound {
            key: "first.wav".into(),
            payload: Err("offline".into()),
        })
        .unwrap();
    host.poll_playback(&mixer);
    assert_eq!(host.channels[&7].file, "next.wav");
    assert_eq!(host.queued_wait_count(7), 0);
    assert!(host.fetch_backoff("first.wav"));
    host.failed_files.insert("first.wav".into(), Instant::now());
    assert!(!host.fetch_backoff("first.wav"));
    host.handle_cue(&first, &mixer);
    assert_eq!(host.channels[&7].file, "first.wav");
    let previous = host.fetch_tx.clone();
    host.detach();
    assert!(
        previous
            .send(FetchedSound {
                key: "first.wav".into(),
                payload: Err("late".into())
            })
            .is_err()
    );
    host.poll_playback(&mixer);
    assert!(host.failed_files.is_empty());
    assert!(host.channels.is_empty());
}

#[cfg(feature = "audio")]
#[test]
fn seek_is_delivered_by_callback_even_when_sink_cannot_acknowledge() {
    let mut host = AudioHost::with_disk_cache_dir(None, 0);
    let mixer = AudioMixerConfig::default();
    host.handle_cue(&cue("loop.wav", 9), &mixer);
    // No callback consumes this queue. A synchronous sink seek would block.
    let (sink, _queue) = rodio::Sink::new_idle();
    sink.append(rodio::buffer::SamplesBuffer::new(
        1,
        8000,
        vec![0.0f32; 8000],
    ));
    host.sinks.insert(9, sink);
    let control = host.channels[&9].dsp_control.clone();
    let pcm = PcmClipSource::new(Arc::new(DecodedPcmClip {
        samples: Arc::from(vec![0.0; 8000]),
        channels: 1,
        sample_rate: 8000,
        duration_secs: 1.0,
    }));
    let mut stream = SpatialRodioSource::with_control(pcm, control);
    for offset in [0.2, 0.75] {
        host.handle_cue(
            &SoundCue {
                channel: 9,
                offset,
                status: SOUND_UPDATE,
                ..Default::default()
            },
            &mixer,
        );
    }
    assert_eq!(stream.inner.cursor, 0);
    assert!(stream.next().is_some());
    assert_eq!(stream.inner.cursor, 6001);
    let _ = stream.next();
    let _ = stream.next();
    assert_eq!(stream.inner.cursor, 6002);
}

#[cfg(feature = "audio")]
#[test]
#[ignore = "requires a disposable audio device, e.g. ALSA pcm.!default { type null }"]
fn stalled_output_reopens_once_and_restores_only_live_channels() {
    let mut host = AudioHost::with_disk_cache_dir(None, 0);
    assert!(host.output.ready(), "configure a null output device");
    let mut mixer = AudioMixerConfig::default();
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    host.handle_cue(&cue("old.wav", 5), &mixer);
    let (stalled, _unconsumed) = rodio::Sink::new_idle();
    host.sinks.insert(5, stalled);
    host.poll_output(&mixer, at(1));
    assert!(host.output.ready());
    host.poll_output(&mixer, start + Duration::from_millis(1300));
    assert!(!host.output.ready());
    assert!(host.sinks.is_empty());
    let entry = CachedSoundEntry::Pcm(Arc::new(DecodedPcmClip {
        samples: Arc::from(vec![0.0; 8000]),
        channels: 1,
        sample_rate: 8000,
        duration_secs: 1.,
    }));
    host.insert_cache_entry("live.wav".into(), entry);
    let live = SoundCue {
        repeat: 1,
        status: SOUND_MUTE | SOUND_PAUSED,
        offset: 0.35,
        ..cue("live.wav", 5)
    };
    host.handle_cue(&live, &mixer);
    host.handle_cue(
        &SoundCue {
            wait: true,
            ..cue("after.wav", 5)
        },
        &mixer,
    );
    host.handle_cue(&cue("live.wav", 6), &mixer);
    host.handle_cue(
        &SoundCue {
            channel: 8,
            ..live.clone()
        },
        &mixer,
    );
    host.handle_cue(
        &SoundCue {
            channel: 8,
            ..Default::default()
        },
        &mixer,
    );
    let seq = host.channel_seq[&5];
    mixer.muted = true;
    for _ in 0..20 {
        host.poll_output(&mixer, at(8));
    }
    assert!(!host.output.ready());
    mixer.muted = false;
    for _ in 0..500 {
        host.poll_output(&mixer, at(9));
        if host.output.ready() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(host.output.ready());
    assert_ne!(host.channel_seq[&5], seq);
    assert_eq!(host.channels.len(), 1);
    assert_eq!(host.channels[&5].file, "live.wav");
    assert_eq!(host.queued_wait_count(5), 1);
    assert_eq!(host.sinks.len(), 1);
    assert_eq!(host.sinks[&5].volume(), 0.0);
    assert!(host.sinks[&5].is_paused());
    assert!((host.channels[&5].position_secs - 0.35).abs() < 0.01);
    let restored_seq = host.channel_seq[&5];
    host.poll_output(&mixer, at(10));
    assert_eq!(host.channel_seq[&5], restored_seq);
    host.handle_cue(
        &SoundCue {
            status: SOUND_UPDATE,
            ..live
        },
        &mixer,
    );
    assert!(!host.sinks[&5].is_paused());
    assert!(host.sinks[&5].volume() > 0.0);
    host.detach();
    assert!(host.sinks.is_empty());
}
