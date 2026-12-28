//! Decoding checks against small real files committed next to the test.

use std::time::Duration;

use player_audio_symphonia::SymphoniaEngine;
use player_media::{AudioEngine, AudioSource};

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn decode_all(mut source: Box<dyn AudioSource>) -> (usize, Duration) {
    let mut frames = 0usize;
    let mut time = Duration::ZERO;
    while let Some(chunk) = source.next_chunk().expect("decode") {
        frames += chunk.frames();
        time += chunk.duration();
    }
    (frames, time)
}

#[test]
fn decodes_a_wav_file_end_to_end() {
    let source = SymphoniaEngine
        .open(&fixture("tone.wav"))
        .expect("open wav");
    assert_eq!(source.info().sample_rate, 8_000);
    assert_eq!(source.info().channels, 1);

    let (frames, time) = decode_all(source);
    assert_eq!(frames, 1_600, "the fixture is 0.2s at 8 kHz");
    assert!((time.as_secs_f64() - 0.2).abs() < 0.01);
}

#[test]
fn decodes_mp3_and_flac_too() {
    for name in ["tone.mp3", "tone.flac"] {
        let source = SymphoniaEngine
            .open(&fixture(name))
            .unwrap_or_else(|error| {
                panic!("open {name}: {error}");
            });
        assert_eq!(source.info().channels, 1, "{name}");
        let (frames, _) = decode_all(source);
        assert!(frames > 0, "{name} produced no frames");
    }
}

#[test]
fn seeking_moves_the_playhead() {
    let mut source = SymphoniaEngine
        .open(&fixture("tone.wav"))
        .expect("open wav");
    source.seek(Duration::from_millis(150)).expect("seek");

    let (frames, _) = decode_all(source);
    assert!(
        frames < 1_600,
        "seeking near the end must leave fewer frames, got {frames}"
    );
}
