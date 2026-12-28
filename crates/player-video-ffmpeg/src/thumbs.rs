//! Timeline thumbnails: the small previews a seek bar shows.
//!
//! One `ffmpeg` run samples the whole file at a fixed interval and writes raw
//! RGBA frames, so a two-hour film costs one process instead of one per
//! thumbnail. The frames are small (160 pixels wide by default) and are meant
//! to be cached as PNG next to the settings, not kept in memory.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;

use player_media::{MediaError, VideoInfo};

/// One preview image taken from the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    /// Where on the timeline this image was taken.
    pub pts: Duration,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// How many thumbnails to take, how far apart, and how big.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailRequest {
    pub interval: Duration,
    pub width: u32,
    pub limit: usize,
}

impl Default for ThumbnailRequest {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(10),
            width: 160,
            limit: 240,
        }
    }
}

impl ThumbnailRequest {
    /// Pick an interval that gives at most `limit` thumbnails for `duration`.
    ///
    /// A fixed interval is wrong for both a 30-second clip and a three-hour
    /// film: the first gets one preview, the second gets a thousand. This
    /// derives the spacing from the length instead.
    pub fn for_duration(duration: Duration, limit: usize) -> Self {
        let limit = limit.max(1);
        let seconds = duration.as_secs_f64();
        let interval = if seconds <= 0.0 {
            Duration::from_secs(10)
        } else {
            Duration::from_secs_f64((seconds / limit as f64).max(1.0))
        };
        Self {
            interval,
            limit,
            ..Self::default()
        }
    }
}

/// Sample the file at the requested interval.
pub fn generate(
    binary: &str,
    source: &str,
    video: &VideoInfo,
    request: &ThumbnailRequest,
) -> Result<Vec<Thumbnail>, MediaError> {
    if request.limit == 0 {
        return Ok(Vec::new());
    }

    let (width, height) = thumbnail_size(video.width, video.height, request.width);
    let fps = 1.0 / request.interval.as_secs_f64().max(0.001);
    let filter = format!("fps={fps:.6},scale={width}:{height}");

    let mut child = Command::new(binary)
        .args(["-v", "error", "-nostdin", "-i", source, "-an", "-sn", "-dn"])
        .args(["-vf", &filter])
        .args(["-frames:v", &request.limit.to_string()])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
        .map_err(|error| MediaError::Unreadable(format!("cannot run {binary}: {error}")))?;

    let frame_bytes = width as usize * height as usize * 4;
    let mut thumbnails = Vec::new();
    let mut index = 0usize;

    if let Some(stdout) = child.stdout.as_mut() {
        loop {
            if index >= request.limit {
                break;
            }
            let mut rgba = vec![0u8; frame_bytes];
            match stdout.read_exact(&mut rgba) {
                Ok(()) => {
                    thumbnails.push(Thumbnail {
                        pts: request.interval * index as u32,
                        width,
                        height,
                        rgba,
                    });
                    index += 1;
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(MediaError::Unreadable(format!(
                        "cannot read a thumbnail: {error}"
                    )));
                }
            }
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    Ok(thumbnails)
}

/// Encode one thumbnail as PNG, ready to be written to the cache.
pub fn encode_png(thumbnail: &Thumbnail) -> Result<Vec<u8>, MediaError> {
    let image =
        image::RgbaImage::from_raw(thumbnail.width, thumbnail.height, thumbnail.rgba.clone())
            .ok_or_else(|| {
                MediaError::Unreadable("the thumbnail's pixel buffer has the wrong size".to_owned())
            })?;

    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|error| MediaError::Unreadable(format!("cannot encode a thumbnail: {error}")))?;
    Ok(bytes.into_inner())
}

/// The size a thumbnail gets, keeping the aspect ratio and even numbers.
fn thumbnail_size(width: u32, height: u32, target_width: u32) -> (u32, u32) {
    let target_width = target_width.max(16) & !1;
    if width == 0 || height == 0 {
        return (target_width, target_width);
    }
    let scale = f64::from(target_width) / f64::from(width);
    let scaled_height = (f64::from(height) * scale).round() as u32;
    (target_width, (scaled_height.max(2)) & !1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interval_is_derived_from_the_length() {
        let short = ThumbnailRequest::for_duration(Duration::from_secs(60), 240);
        assert_eq!(short.interval, Duration::from_secs(1));

        let film = ThumbnailRequest::for_duration(Duration::from_secs(7200), 240);
        assert_eq!(film.interval, Duration::from_secs(30));

        // A zero length must not divide by zero.
        let unknown = ThumbnailRequest::for_duration(Duration::ZERO, 240);
        assert_eq!(unknown.interval, Duration::from_secs(10));
    }

    #[test]
    fn thumbnails_keep_the_aspect_ratio_with_even_numbers() {
        assert_eq!(thumbnail_size(1920, 1080, 160), (160, 90));
        assert_eq!(thumbnail_size(1440, 1080, 160), (160, 120));
        // 4:3 with an odd height lands on an even number.
        assert_eq!(thumbnail_size(720, 486, 160), (160, 108));
        assert_eq!(thumbnail_size(0, 0, 160), (160, 160));
    }
}
