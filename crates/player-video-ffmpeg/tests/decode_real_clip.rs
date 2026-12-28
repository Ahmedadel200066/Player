//! Decoding against a small real clip committed next to the test.
//! Skipped when ffmpeg is not installed on the machine.

use std::time::Duration;

use player_media::MediaError;
use player_video_ffmpeg::{FfmpegVideoEngine, VideoEngine};

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn decodes_frames_with_the_real_ffmpeg() {
    let Some(engine) = FfmpegVideoEngine::discover() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let mut session = engine
        .open(&fixture("clip.mp4"), Duration::ZERO)
        .expect("open the clip");
    assert_eq!(session.info().width, 320);
    assert_eq!(session.info().height, 240);

    let first = session.next_frame().expect("first frame").expect("a frame");
    assert_eq!(first.width, 320);
    assert_eq!(first.height, 240);
    assert_eq!(first.rgba.len(), 320 * 240 * 4);
    assert_eq!(first.index, 0);
    assert_eq!(first.pts, Duration::ZERO);

    let second = session
        .next_frame()
        .expect("second frame")
        .expect("a frame");
    assert_ne!(second.rgba, first.rgba, "consecutive frames must differ");
    assert!(second.pts > first.pts);
}

#[test]
fn decoding_stops_at_the_end_of_the_clip() {
    let Some(engine) = FfmpegVideoEngine::discover() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let mut session = engine
        .open(&fixture("clip.mp4"), Duration::ZERO)
        .expect("open the clip");

    let mut frames = 0;
    while session.next_frame().expect("decode").is_some() {
        frames += 1;
        assert!(frames < 1_000, "the clip is one second long");
    }
    // 1 second at 10 fps, allowing for container rounding.
    assert!((9..=11).contains(&frames), "decoded {frames} frames");
}

#[test]
fn seeking_restarts_at_the_new_position() {
    let Some(engine) = FfmpegVideoEngine::discover() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let mut session = engine
        .open(&fixture("clip.mp4"), Duration::ZERO)
        .expect("open the clip");
    let _ = session.next_frame().expect("a frame");

    session.seek(Duration::from_millis(500)).expect("seek");
    let frame = session.next_frame().expect("decode").expect("a frame");
    assert_eq!(frame.index, 0, "seeking restarts the frame counter");
    assert!(frame.pts >= Duration::from_millis(500));
}

#[test]
fn frames_are_decoded_at_the_capped_width() {
    let Some(engine) = FfmpegVideoEngine::discover() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    // The clip is 320x240; ask for at most 160 pixels wide.
    let engine = engine.with_max_width(160);
    let mut session = engine
        .open(&fixture("clip.mp4"), Duration::ZERO)
        .expect("open the clip");

    assert_eq!(session.info().width, 160);
    assert_eq!(session.info().height, 120);

    let frame = session.next_frame().expect("decode").expect("a frame");
    assert_eq!(frame.width, 160);
    assert_eq!(frame.height, 120);
    assert_eq!(frame.rgba.len(), 160 * 120 * 4);
}

#[test]
fn a_file_without_video_is_refused() {
    let Some(engine) = FfmpegVideoEngine::discover() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let audio_only = format!(
        "{}/../player-ffmpeg/tests/fixtures/tone.wav",
        env!("CARGO_MANIFEST_DIR")
    );
    match engine.open(&audio_only, Duration::ZERO) {
        Err(MediaError::Unsupported(_)) => {}
        Err(other) => panic!("expected Unsupported, got {other}"),
        Ok(_) => panic!("a wav file must not open as a video"),
    }
}
