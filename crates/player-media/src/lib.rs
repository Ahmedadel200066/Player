//! The media seam.
//!
//! A backend (FFmpeg on Windows, MediaCodec on Android) implements [`Backend`];
//! the rest of the app only ever sees [`MediaInfo`]. Keeping this trait small
//! is deliberate: every method added here is a method every platform has to
//! implement, so decoding details stay behind it.

use std::fmt;
use std::time::Duration;

/// Video track description.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub codec: String,
}

/// Audio track description.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub codec: String,
}

/// One subtitle track found inside the container or next to it.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleTrackInfo {
    pub language: Option<String>,
    pub title: Option<String>,
}

/// What the player knows about a source before playing it.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    pub duration: Option<Duration>,
    pub video: Option<VideoInfo>,
    pub audio: Option<AudioInfo>,
    pub subtitles: Vec<SubtitleTrackInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaError {
    Unsupported(String),
    Unreadable(String),
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(source) => write!(f, "unsupported media: {source}"),
            Self::Unreadable(source) => write!(f, "cannot read media: {source}"),
        }
    }
}

impl std::error::Error for MediaError {}

/// What every platform backend has to provide.
pub trait Backend: Send + Sync {
    /// Short name of the backend, for logs and the about screen.
    fn name(&self) -> &'static str;
    /// Read the container and report what is inside it.
    fn probe(&self, source: &str) -> Result<MediaInfo, MediaError>;
}

/// Container and codec extensions the player claims to open.
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "avi", "mov", "m4v", "ts", "mpg", "mpeg", "flv", "wmv", "mp3", "flac",
    "wav", "ogg", "opus", "m4a", "aac", "srt", "ass", "vtt",
];

/// The lowercase extension of `source`, when it has one.
pub fn extension_of(source: &str) -> Option<String> {
    let name = source.rsplit(['/', '\\']).next().unwrap_or(source);
    let (stem, extension) = name.rsplit_once('.')?;
    if stem.is_empty() || extension.is_empty() {
        return None;
    }
    Some(extension.to_ascii_lowercase())
}

/// Whether the player claims to open this source.
pub fn is_supported(source: &str) -> bool {
    extension_of(source)
        .map(|extension| SUPPORTED_EXTENSIONS.contains(&extension.as_str()))
        .unwrap_or(false)
}

/// One block of decoded audio, interleaved as `f32` in the range -1.0 to 1.0.
#[derive(Debug, Clone, PartialEq)]
pub struct PcmChunk {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl PcmChunk {
    /// Number of frames (samples per channel) in this block.
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / usize::from(self.channels)
        }
    }

    /// How much playback time this block covers.
    pub fn duration(&self) -> Duration {
        if self.sample_rate == 0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(self.frames() as f64 / f64::from(self.sample_rate))
        }
    }
}

/// An open audio stream. Chunks arrive in order and `None` marks the end.
pub trait AudioSource {
    /// Rate, channels and codec of the open stream.
    fn info(&self) -> &AudioInfo;
    /// The next block of audio, or `None` at the end of the stream.
    fn next_chunk(&mut self) -> Result<Option<PcmChunk>, MediaError>;
    /// Move the stream to `position`.
    fn seek(&mut self, position: Duration) -> Result<(), MediaError>;
}

/// Opens audio streams for one format family or platform.
pub trait AudioEngine {
    /// Short name, for logs and the about screen.
    fn name(&self) -> &'static str;
    /// Open `source` for decoding.
    fn open(&self, source: &str) -> Result<Box<dyn AudioSource>, MediaError>;
}

/// Placeholder backend used until the platform decoders are wired in.
///
/// It reports a synthetic track layout for a supported extension and refuses
/// everything else. That is enough to exercise the state machine, the caption
/// pipeline and the front ends on any machine, and it is replaced per platform
/// without touching the callers.
#[derive(Debug, Default)]
pub struct StubBackend;

impl Backend for StubBackend {
    fn name(&self) -> &'static str {
        "stub"
    }

    fn probe(&self, source: &str) -> Result<MediaInfo, MediaError> {
        if !is_supported(source) {
            return Err(MediaError::Unsupported(source.to_owned()));
        }
        Ok(MediaInfo {
            duration: Some(Duration::from_secs(0)),
            video: Some(VideoInfo {
                width: 1920,
                height: 1080,
                fps: 60.0,
                codec: "h264".to_owned(),
            }),
            audio: Some(AudioInfo {
                sample_rate: 48_000,
                channels: 2,
                codec: "aac".to_owned(),
            }),
            subtitles: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_read_from_paths_and_urls() {
        assert_eq!(extension_of("C:\\media\\Film.MKV").as_deref(), Some("mkv"));
        assert_eq!(extension_of("/home/me/film.mp4").as_deref(), Some("mp4"));
        assert_eq!(extension_of("film"), None);
        assert_eq!(extension_of("film."), None);
        assert_eq!(extension_of(".hidden"), None);
    }

    #[test]
    fn supported_extensions_cover_the_common_containers() {
        for name in [
            "a.mkv", "a.mp4", "a.webm", "a.avi", "a.flac", "a.mp3", "a.ass",
        ] {
            assert!(is_supported(name), "{name} should be supported");
        }
        assert!(!is_supported("notes.txt"));
        assert!(!is_supported("no-extension"));
    }

    #[test]
    fn pcm_chunks_report_their_frames_and_duration() {
        let chunk = PcmChunk {
            samples: vec![0.0; 960],
            sample_rate: 48_000,
            channels: 2,
        };
        assert_eq!(chunk.frames(), 480);
        assert!((chunk.duration().as_secs_f64() - 0.01).abs() < 1e-9);

        let empty = PcmChunk {
            samples: Vec::new(),
            sample_rate: 0,
            channels: 0,
        };
        assert_eq!(empty.frames(), 0);
        assert_eq!(empty.duration(), Duration::ZERO);
    }

    #[test]
    fn the_stub_backend_describes_a_supported_file_and_refuses_the_rest() {
        let backend = StubBackend;
        assert_eq!(backend.name(), "stub");

        let info = backend.probe("film.mkv").expect("probe");
        assert_eq!(info.video.as_ref().map(|video| video.height), Some(1080));
        assert_eq!(info.audio.as_ref().map(|audio| audio.channels), Some(2));
        assert_eq!(info.duration, Some(Duration::from_secs(0)));

        assert_eq!(
            backend.probe("notes.txt"),
            Err(MediaError::Unsupported("notes.txt".to_owned()))
        );
    }
}
