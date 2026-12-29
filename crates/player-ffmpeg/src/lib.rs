//! The FFmpeg backend.
//!
//! Reading a container is done through `ffprobe`, the inspection tool that
//! ships with FFmpeg. That keeps the first real backend free of C build
//! dependencies (no FFmpeg headers, no linker flags) while still reporting the
//! truth about a file: duration, codecs, resolution, frame rate, audio layout
//! and subtitle tracks.
//!
//! Decoding itself will call the FFmpeg libraries directly; this crate is where
//! that work lands. The [`player_media::Backend`] trait stays the only thing the
//! rest of the app sees.

use std::process::Command;
use std::time::Duration;

use player_media::{AudioInfo, Backend, MediaError, MediaInfo, SubtitleTrackInfo, VideoInfo};
use serde_json::Value;

/// Name of the ffprobe executable looked up on `PATH`.
pub const DEFAULT_FFPROBE: &str = "ffprobe";

/// Environment variable that overrides the ffprobe path.
pub const FFPROBE_ENV: &str = "PLAYER_FFPROBE";

/// Reads containers by running `ffprobe`.
#[derive(Debug, Clone)]
pub struct FfprobeBackend {
    binary: String,
}

impl FfprobeBackend {
    /// A backend that runs the given executable.
    pub fn new(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    /// A backend for the ffprobe on `PATH`, or the one named by
    /// [`FFPROBE_ENV`]. `None` when neither answers.
    pub fn discover() -> Option<Self> {
        let binary = std::env::var(FFPROBE_ENV)
            .ok()
            .or_else(|| Self::beside_the_program("ffprobe.exe"))
            .or_else(|| Self::beside_the_program("ffprobe"))
            .unwrap_or_else(|| DEFAULT_FFPROBE.to_owned());
        let backend = Self::new(binary);
        if backend.is_available() {
            Some(backend)
        } else {
            None
        }
    }

    /// A tool shipped next to the program, if it is there.
    fn beside_the_program(name: &str) -> Option<String> {
        let program = std::env::current_exe().ok()?;
        let folder = program.parent()?;
        let candidate = folder.join(name);
        if candidate.is_file() {
            Some(candidate.to_string_lossy().to_string())
        } else {
            None
        }
    }

    /// Whether the executable runs and answers `-version`.
    pub fn is_available(&self) -> bool {
        Command::new(&self.binary)
            .arg("-version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    /// The executable this backend runs.
    pub fn binary(&self) -> &str {
        &self.binary
    }
}

impl Backend for FfprobeBackend {
    fn name(&self) -> &'static str {
        "ffprobe"
    }

    fn probe(&self, source: &str) -> Result<MediaInfo, MediaError> {
        let output = Command::new(&self.binary)
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
                source,
            ])
            .output()
            .map_err(|error| {
                MediaError::Unreadable(format!("cannot run {}: {error}", self.binary))
            })?;

        if !output.status.success() {
            let mut message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if message.is_empty() {
                message = format!("{} exited with {}", self.binary, output.status);
            }
            return Err(MediaError::Unreadable(message));
        }

        parse_ffprobe_json(&String::from_utf8_lossy(&output.stdout))
    }
}

/// Turn the JSON that `ffprobe -show_format -show_streams` prints into
/// [`MediaInfo`].
///
/// Split out from the process call so it can be tested against captured output
/// without FFmpeg installed.
pub fn parse_ffprobe_json(json: &str) -> Result<MediaInfo, MediaError> {
    let value: Value = serde_json::from_str(json)
        .map_err(|error| MediaError::Unreadable(format!("cannot parse ffprobe output: {error}")))?;

    let streams = value
        .get("streams")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();

    let mut video = None;
    let mut audio = None;
    let mut subtitles = Vec::new();

    for stream in streams {
        match stream.get("codec_type").and_then(Value::as_str) {
            Some("video") => {
                // Cover art inside an audio file is reported as a video stream;
                // it is a picture, not a video track.
                if is_attached_picture(stream) || video.is_some() {
                    continue;
                }
                video = Some(VideoInfo {
                    width: unsigned(stream, "width") as u32,
                    height: unsigned(stream, "height") as u32,
                    fps: frame_rate(stream),
                    codec: text(stream, "codec_name"),
                });
            }
            Some("audio") => {
                if audio.is_none() {
                    audio = Some(AudioInfo {
                        sample_rate: unsigned(stream, "sample_rate") as u32,
                        channels: unsigned(stream, "channels") as u16,
                        codec: text(stream, "codec_name"),
                    });
                }
            }
            Some("subtitle") => subtitles.push(SubtitleTrackInfo {
                language: tag(stream, "language"),
                title: tag(stream, "title"),
            }),
            _ => {}
        }
    }

    if video.is_none() && audio.is_none() && subtitles.is_empty() {
        return Err(MediaError::Unsupported(
            "the file has no audio, video or subtitle streams".to_owned(),
        ));
    }

    Ok(MediaInfo {
        duration: duration_of(&value),
        video,
        audio,
        subtitles,
    })
}

fn duration_of(value: &Value) -> Option<Duration> {
    let seconds = value
        .get("format")
        .and_then(|format| format.get("duration"))
        .and_then(Value::as_str)
        .and_then(|text| text.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)?;
    Some(Duration::from_secs_f64(seconds))
}

fn is_attached_picture(stream: &Value) -> bool {
    stream
        .get("disposition")
        .and_then(|disposition| disposition.get("attached_pic"))
        .and_then(Value::as_i64)
        .unwrap_or(0)
        == 1
}

fn text(stream: &Value, key: &str) -> String {
    stream
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn tag(stream: &Value, key: &str) -> Option<String> {
    stream
        .get("tags")
        .and_then(|tags| tags.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn unsigned(stream: &Value, key: &str) -> u64 {
    match stream.get(key) {
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0),
        Some(Value::Number(number)) => number.as_u64().unwrap_or(0),
        _ => 0,
    }
}

fn frame_rate(stream: &Value) -> f32 {
    for key in ["avg_frame_rate", "r_frame_rate"] {
        if let Some(rate) = stream
            .get(key)
            .and_then(Value::as_str)
            .and_then(parse_fraction)
        {
            if rate > 0.0 {
                return rate as f32;
            }
        }
    }
    0.0
}

fn parse_fraction(text: &str) -> Option<f64> {
    let (numerator, denominator) = text.split_once('/')?;
    let numerator: f64 = numerator.trim().parse().ok()?;
    let denominator: f64 = denominator.trim().parse().ok()?;
    if denominator == 0.0 || !numerator.is_finite() {
        return None;
    }
    Some(numerator / denominator)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVIE: &str = r#"{
        "streams": [
            {"codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 1080,
             "avg_frame_rate": "24000/1001", "r_frame_rate": "24000/1001",
             "disposition": {"attached_pic": 0}},
            {"codec_type": "audio", "codec_name": "aac", "sample_rate": "48000", "channels": 2,
             "disposition": {"attached_pic": 0}},
            {"codec_type": "subtitle", "codec_name": "subrip",
             "tags": {"language": "ara", "title": "Arabic"}, "disposition": {"attached_pic": 0}},
            {"codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle",
             "tags": {"language": "eng"}, "disposition": {"attached_pic": 0}}
        ],
        "format": {"duration": "5423.512000"}
    }"#;

    #[test]
    fn a_movie_reports_its_tracks() {
        let info = parse_ffprobe_json(MOVIE).expect("parse");
        assert_eq!(info.duration, Some(Duration::from_secs_f64(5423.512)));

        let video = info.video.expect("video");
        assert_eq!((video.width, video.height), (1920, 1080));
        assert!((video.fps - 23.976).abs() < 0.01, "fps was {}", video.fps);
        assert_eq!(video.codec, "hevc");

        let audio = info.audio.expect("audio");
        assert_eq!(audio.sample_rate, 48_000);
        assert_eq!(audio.channels, 2);
        assert_eq!(audio.codec, "aac");

        assert_eq!(info.subtitles.len(), 2);
        assert_eq!(info.subtitles[0].language.as_deref(), Some("ara"));
        assert_eq!(info.subtitles[0].title.as_deref(), Some("Arabic"));
        assert_eq!(info.subtitles[1].title, None);
    }

    #[test]
    fn cover_art_is_not_a_video_track() {
        let json = r#"{
            "streams": [
                {"codec_type": "audio", "codec_name": "mp3", "sample_rate": "44100", "channels": 2},
                {"codec_type": "video", "codec_name": "mjpeg", "width": 600, "height": 600,
                 "avg_frame_rate": "0/0", "disposition": {"attached_pic": 1}}
            ],
            "format": {"duration": "215.0"}
        }"#;
        let info = parse_ffprobe_json(json).expect("parse");
        assert!(info.video.is_none());
        assert_eq!(info.audio.expect("audio").sample_rate, 44_100);
    }

    #[test]
    fn a_file_with_no_playable_streams_is_unsupported() {
        assert!(matches!(
            parse_ffprobe_json(r#"{"streams": [], "format": {}}"#),
            Err(MediaError::Unsupported(_))
        ));
    }

    #[test]
    fn broken_output_is_reported_not_guessed() {
        assert!(matches!(
            parse_ffprobe_json("not json at all"),
            Err(MediaError::Unreadable(_))
        ));
    }

    #[test]
    fn a_missing_duration_leaves_the_field_empty() {
        let json = r#"{"streams": [{"codec_type": "audio", "codec_name": "flac",
                        "sample_rate": "96000", "channels": 6}], "format": {}}"#;
        let info = parse_ffprobe_json(json).expect("parse");
        assert_eq!(info.duration, None);
    }
}
