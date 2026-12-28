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

/// A download cut in half: Symphonia's Matroska reader panics on the header it
/// could not read, so this is the regression test for the guard that turns that
/// panic into an ordinary error.
#[test]
fn a_truncated_matroska_file_is_an_error_not_a_crash() {
    use std::process::Command;

    let Some(ffmpeg) = ffmpeg_path() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let mut path = std::env::temp_dir();
    path.push(format!("player-truncated-{}.mkv", std::process::id()));
    let status = Command::new(&ffmpeg)
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-t",
            "2",
            "-c:a",
            "libopus",
        ])
        .arg(&path)
        .status()
        .expect("run ffmpeg");
    if !status.success() {
        eprintln!("skipping: this ffmpeg cannot write opus");
        return;
    }

    let bytes = std::fs::read(&path).expect("read the generated file");
    let cut = &bytes[..bytes.len() * 55 / 100];
    std::fs::write(&path, cut).expect("write the cut file");
    let source = path.to_string_lossy().to_string();

    // Either the open refuses it or the read does; neither may panic.
    match SymphoniaEngine.open(&source) {
        Ok(mut stream) => {
            let mut blocks = 0;
            loop {
                match stream.next_chunk() {
                    Ok(Some(_)) => {
                        blocks += 1;
                        assert!(blocks < 100_000, "the stream never ended");
                    }
                    Ok(None) => break,
                    Err(error) => {
                        assert!(
                            error.to_string().contains("damaged")
                                || error.to_string().contains("cannot"),
                            "unexpected error: {error}"
                        );
                        break;
                    }
                }
            }
        }
        Err(error) => assert!(
            error.to_string().contains("damaged") || error.to_string().contains("cannot"),
            "unexpected error: {error}"
        ),
    }

    let _ = std::fs::remove_file(&path);
}

/// The ffmpeg on this machine, if there is one.
fn ffmpeg_path() -> Option<String> {
    let candidate = std::env::var("PLAYER_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_owned());
    std::process::Command::new(&candidate)
        .arg("-version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|_| candidate)
}
