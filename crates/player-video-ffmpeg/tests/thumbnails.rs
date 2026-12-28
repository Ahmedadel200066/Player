//! Timeline thumbnails against the real clip. Skipped without ffmpeg.

use std::time::Duration;

use player_ffmpeg::FfprobeBackend;
use player_media::Backend;
use player_video_ffmpeg::thumbs::{encode_png, generate, ThumbnailRequest};

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn video_of(source: &str) -> player_media::VideoInfo {
    FfprobeBackend::discover()
        .expect("ffprobe")
        .probe(source)
        .expect("probe")
        .video
        .expect("a video track")
}

#[test]
fn sampling_a_one_second_clip_gives_four_previews() {
    let Some(binary) = which_ffmpeg() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let source = fixture("clip.mp4");
    let video = video_of(&source);
    let request = ThumbnailRequest {
        interval: Duration::from_millis(250),
        width: 160,
        limit: 8,
    };

    let thumbnails = generate(&binary, &source, &video, &request).expect("thumbnails");
    assert_eq!(thumbnails.len(), 4, "1s sampled every 250ms");

    for (index, thumbnail) in thumbnails.iter().enumerate() {
        assert_eq!(thumbnail.width, 160);
        assert_eq!(thumbnail.height, 120);
        assert_eq!(thumbnail.rgba.len(), 160 * 120 * 4);
        assert_eq!(thumbnail.pts, Duration::from_millis(250) * index as u32);
    }

    // Frames are different moments, so their pixels must differ.
    assert_ne!(thumbnails[0].rgba, thumbnails[3].rgba);
}

#[test]
fn a_thumbnail_encodes_as_a_png() {
    let Some(binary) = which_ffmpeg() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let source = fixture("clip.mp4");
    let video = video_of(&source);
    let request = ThumbnailRequest {
        interval: Duration::from_millis(500),
        width: 96,
        limit: 2,
    };

    let thumbnails = generate(&binary, &source, &video, &request).expect("thumbnails");
    let png = encode_png(&thumbnails[0]).expect("encode");
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']), "not a PNG");
    assert!(png.len() > 100, "the PNG is suspiciously small");
}

#[test]
fn asking_for_no_thumbnails_returns_nothing() {
    let Some(binary) = which_ffmpeg() else {
        eprintln!("skipping: ffmpeg is not installed on this machine");
        return;
    };

    let source = fixture("clip.mp4");
    let video = video_of(&source);
    let request = ThumbnailRequest {
        limit: 0,
        ..ThumbnailRequest::default()
    };
    assert!(generate(&binary, &source, &video, &request)
        .expect("thumbnails")
        .is_empty());
}

fn which_ffmpeg() -> Option<String> {
    player_video_ffmpeg::FfmpegVideoEngine::discover().map(|engine| engine.binary().to_owned())
}
