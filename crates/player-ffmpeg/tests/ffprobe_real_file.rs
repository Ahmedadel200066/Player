//! End-to-end check against a real media file, using the ffprobe that is
//! installed on the machine. Skipped when ffprobe is not available, so the
//! suite still passes on a machine without FFmpeg.

use player_ffmpeg::FfprobeBackend;
use player_media::Backend;

#[test]
fn probes_the_bundled_tone_with_the_real_ffprobe() {
    let Some(backend) = FfprobeBackend::discover() else {
        eprintln!("skipping: ffprobe is not installed on this machine");
        return;
    };

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tone.wav");
    let info = backend.probe(path).expect("probe the bundled tone");

    let audio = info.audio.expect("the tone has an audio track");
    assert_eq!(audio.sample_rate, 8_000);
    assert_eq!(audio.channels, 1);
    assert!(info.video.is_none(), "a wav file has no video");
    let duration = info.duration.expect("the tone has a duration");
    assert!(
        (duration.as_secs_f64() - 0.2).abs() < 0.05,
        "duration was {duration:?}"
    );
}

#[test]
fn a_missing_file_is_an_error_with_a_reason() {
    let Some(backend) = FfprobeBackend::discover() else {
        eprintln!("skipping: ffprobe is not installed on this machine");
        return;
    };

    let error = backend
        .probe("this-file-does-not-exist.mkv")
        .expect_err("probing a missing file must fail");
    assert!(!error.to_string().is_empty());
}
