//! Damaged files.
//!
//! A download that stopped halfway, a file copied off a failing disk, a stream
//! that died mid-write: all of these reach the player, and none of them may
//! crash it or leave it reading garbage. These tests cut and corrupt the
//! committed clip and check the answer is a clean error or a short stream, never
//! a panic and never a half frame.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use player_media::MediaError;
use player_video_ffmpeg::{FfmpegVideoEngine, VideoEngine};

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn scratch(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("player-damaged-{}-{name}", std::process::id()));
    path
}

/// Read the whole stream, stopping at the end or at the first error.
fn read_all(session: &mut Box<dyn player_media::VideoSession>) -> (usize, Option<MediaError>) {
    let mut frames = 0usize;
    loop {
        match session.next_frame() {
            Ok(Some(frame)) => {
                assert_eq!(
                    frame.rgba.len(),
                    (frame.width as usize) * (frame.height as usize) * 4,
                    "a frame must always arrive whole"
                );
                frames += 1;
                if frames > 100_000 {
                    break;
                }
            }
            Ok(None) => return (frames, None),
            Err(error) => return (frames, Some(error)),
        }
    }
    (frames, None)
}

#[test]
fn a_truncated_file_is_reported_not_panicked_on() {
    let Some(engine) = FfmpegVideoEngine::discover() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let original = fs::read(fixture("clip.mp4")).expect("read the clip");
    let cut = &original[..original.len() * 6 / 10];
    let path = scratch("cut.mp4");
    fs::write(&path, cut).expect("write the cut file");
    let source = path.to_string_lossy().to_string();

    match engine.open(&source, Duration::ZERO) {
        Ok(mut session) => {
            let (frames, error) = read_all(&mut session);
            assert!(
                error.is_none(),
                "a short file ends, it does not fail: {error:?}"
            );
            assert!(frames < 30, "a cut file cannot give the whole clip");
        }
        Err(error) => {
            assert!(
                matches!(
                    error,
                    MediaError::Unreadable(_) | MediaError::Unsupported(_)
                ),
                "an unreadable file gets a media error, got {error:?}"
            );
        }
    }

    let _ = fs::remove_file(&path);
}

#[test]
fn damage_in_the_middle_keeps_what_it_can_and_gives_up_cleanly() {
    let Some(engine) = FfmpegVideoEngine::discover() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let mut bytes = fs::read(fixture("clip.mp4")).expect("read the clip");
    let length = bytes.len();
    for byte in bytes
        .iter_mut()
        .take(length * 55 / 100)
        .skip(length * 45 / 100)
    {
        *byte = 0;
    }
    let path = scratch("middle.mp4");
    fs::write(&path, &bytes).expect("write the damaged file");
    let source = path.to_string_lossy().to_string();

    let mut session = engine
        .open(&source, Duration::ZERO)
        .expect("the header is intact, so it opens");
    let (frames, error) = read_all(&mut session);
    assert!(
        error.is_none(),
        "damage must not surface as an error: {error:?}"
    );
    assert!(frames > 0, "the frames before the damage still arrive");

    let _ = fs::remove_file(&path);
}

#[test]
fn a_file_that_is_not_a_video_at_all_is_refused() {
    let Some(engine) = FfmpegVideoEngine::discover() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let path = scratch("not-a-video.mp4");
    fs::write(&path, b"this is text, not a video").expect("write");
    let source = path.to_string_lossy().to_string();

    let opened = engine.open(&source, Duration::ZERO);
    assert!(
        opened.is_err(),
        "a text file with a video extension must not open"
    );

    let _ = fs::remove_file(&path);
}
