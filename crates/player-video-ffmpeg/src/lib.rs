//! Video decoding by driving the `ffmpeg` binary.
//!
//! The player ships FFmpeg as a binary next to the app, which is what makes
//! "plays everything" possible without a C build step: ffmpeg decodes any
//! container and codec it was built with, and hands us raw RGBA frames on
//! stdout. No headers, no linker flags, and the same code on Windows and
//! Android.
//!
//! The trade-off is documented honestly: frames arrive in order with a computed
//! timestamp, and a seek restarts the decoder at the requested position. That is
//! enough for smooth playback and for thumbnails; hardware-accelerated decoding
//! through the FFmpeg libraries is a later optimisation, behind the same
//! [`VideoEngine`] trait.

pub mod cache;
pub mod thumbs;

pub use cache::{Manifest, ThumbnailCache};
pub use thumbs::{encode_png, generate as generate_thumbnails, Thumbnail, ThumbnailRequest};

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use player_ffmpeg::FfprobeBackend;
use player_media::{Backend, MediaError, VideoInfo};

/// Environment variable that overrides the ffmpeg path.
pub const FFMPEG_ENV: &str = "PLAYER_FFMPEG";

/// Default executable name.
pub const DEFAULT_FFMPEG: &str = "ffmpeg";

/// One decoded frame, as RGBA8 pixels in row-major order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    /// Frame number since the session started or the last seek.
    pub index: u64,
    /// Where this frame sits on the timeline.
    pub pts: Duration,
    pub rgba: Vec<u8>,
}

/// What every video backend has to provide.
pub trait VideoEngine {
    /// Short name, for logs and the about screen.
    fn name(&self) -> &'static str;
    /// Open `source` at `position`.
    fn open(&self, source: &str, position: Duration) -> Result<Box<dyn VideoSession>, MediaError>;
}

/// One open video stream.
pub trait VideoSession {
    fn info(&self) -> &VideoInfo;
    /// The next frame, or `None` at the end of the stream.
    fn next_frame(&mut self) -> Result<Option<VideoFrame>, MediaError>;
    /// Restart decoding at `position`.
    fn seek(&mut self, position: Duration) -> Result<(), MediaError>;
    /// Where the next frame will be.
    fn position(&self) -> Duration;
}

/// Decodes through the `ffmpeg` binary.
#[derive(Debug, Clone)]
pub struct FfmpegVideoEngine {
    binary: String,
    /// Widest frame handed to the UI, to bound memory on 4K files.
    max_width: u32,
}

impl Default for FfmpegVideoEngine {
    fn default() -> Self {
        Self::new(DEFAULT_FFMPEG)
    }
}

impl FfmpegVideoEngine {
    pub fn new(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
            max_width: 1920,
        }
    }

    /// Limit the width of decoded frames (default 1920).
    pub fn with_max_width(mut self, max_width: u32) -> Self {
        self.max_width = max_width.max(16);
        self
    }

    /// The engine for the ffmpeg on `PATH` or at [`FFMPEG_ENV`], if it runs.
    pub fn discover() -> Option<Self> {
        let binary = std::env::var(FFMPEG_ENV).unwrap_or_else(|_| DEFAULT_FFMPEG.to_owned());
        let engine = Self::new(binary);
        if engine.is_available() {
            Some(engine)
        } else {
            None
        }
    }

    /// Whether the binary answers `-version`.
    pub fn is_available(&self) -> bool {
        Command::new(&self.binary)
            .arg("-version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    pub fn binary(&self) -> &str {
        &self.binary
    }

    /// The size frames are decoded at: never wider than `max_width`, always
    /// even (raw video needs whole chroma blocks), aspect ratio kept.
    fn frame_size(&self, width: u32, height: u32) -> (u32, u32) {
        let width = width.max(2);
        let height = height.max(2);
        if width <= self.max_width {
            return (width & !1, height & !1);
        }
        let target_width = self.max_width & !1;
        let scaled_height =
            (f64::from(height) * f64::from(target_width) / f64::from(width)).round();
        (target_width, ((scaled_height as u32).max(2)) & !1)
    }
}

impl VideoEngine for FfmpegVideoEngine {
    fn name(&self) -> &'static str {
        "ffmpeg"
    }

    fn open(&self, source: &str, position: Duration) -> Result<Box<dyn VideoSession>, MediaError> {
        let probe = FfprobeBackend::discover().unwrap_or_else(|| FfprobeBackend::new("ffprobe"));
        let info = probe
            .probe(source)?
            .video
            .ok_or_else(|| MediaError::Unsupported(format!("{source} has no video track")))?;

        // Decode straight to the size the interface will show. The reported
        // size must be the decoded size, not the file's, or the reader would
        // ask for the wrong number of bytes per frame.
        let (width, height) = self.frame_size(info.width, info.height);
        let mut info = info;
        info.width = width;
        info.height = height;

        let mut session = FfmpegVideoSession {
            binary: self.binary.clone(),
            source: source.to_owned(),
            filter: format!("scale={width}:{height}"),
            child: None,
            info,
            index: 0,
            position: Duration::ZERO,
        };
        session.seek(position)?;
        Ok(Box::new(session))
    }
}

/// A running ffmpeg process feeding raw frames.
pub struct FfmpegVideoSession {
    binary: String,
    source: String,
    filter: String,
    child: Option<Child>,
    info: VideoInfo,
    index: u64,
    position: Duration,
}

impl FfmpegVideoSession {
    fn spawn(&mut self, position: Duration) -> Result<(), MediaError> {
        self.stop();

        let mut command = Command::new(&self.binary);
        command
            .args(["-v", "error", "-nostdin"])
            .arg("-ss")
            .arg(format!("{:.3}", position.as_secs_f64()))
            .arg("-i")
            .arg(&self.source)
            .args(["-an", "-sn", "-dn", "-vf"])
            .arg(&self.filter)
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());

        let child = command.spawn().map_err(|error| {
            MediaError::Unreadable(format!("cannot run {}: {error}", self.binary))
        })?;

        self.child = Some(child);
        self.index = 0;
        self.position = position;
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn frame_bytes(&self) -> usize {
        (self.info.width as usize) * (self.info.height as usize) * 4
    }

    fn frame_duration(&self) -> Duration {
        if self.info.fps > 0.0 {
            Duration::from_secs_f64(1.0 / f64::from(self.info.fps))
        } else {
            Duration::from_millis(40)
        }
    }
}

impl VideoSession for FfmpegVideoSession {
    fn info(&self) -> &VideoInfo {
        &self.info
    }

    fn next_frame(&mut self) -> Result<Option<VideoFrame>, MediaError> {
        let expected = self.frame_bytes();
        let Some(child) = self.child.as_mut() else {
            return Ok(None);
        };
        let Some(stdout) = child.stdout.as_mut() else {
            return Ok(None);
        };

        let mut rgba = vec![0u8; expected];
        match stdout.read_exact(&mut rgba) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                self.stop();
                return Ok(None);
            }
            Err(error) => {
                return Err(MediaError::Unreadable(format!(
                    "cannot read a video frame: {error}"
                )))
            }
        }

        let frame = VideoFrame {
            width: self.info.width,
            height: self.info.height,
            index: self.index,
            pts: self.position + self.frame_duration() * self.index as u32,
            rgba,
        };
        self.index += 1;
        Ok(Some(frame))
    }

    fn seek(&mut self, position: Duration) -> Result<(), MediaError> {
        self.spawn(position)
    }

    fn position(&self) -> Duration {
        self.position + self.frame_duration() * self.index as u32
    }
}

impl Drop for FfmpegVideoSession {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Whether `path` looks like a file ffmpeg can open, by extension.
pub fn looks_like_video(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .map(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "mp4" | "mkv" | "webm" | "avi" | "mov" | "m4v" | "ts" | "mpg" | "mpeg" | "flv"
            )
        })
        .unwrap_or(false)
}
