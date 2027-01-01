//! What is inside a file, asked of the system extractor.

use std::time::Duration;

use player_media::{AudioInfo, Backend, MediaError, MediaInfo, VideoInfo};

use crate::extractor::Extractor;
use crate::video::short_codec;

/// The Android backend as the rest of the app sees it.
#[derive(Debug, Default, Clone, Copy)]
pub struct AndroidBackend;

impl Backend for AndroidBackend {
    fn name(&self) -> &'static str {
        "mediacodec"
    }

    fn probe(&self, source: &str) -> Result<MediaInfo, MediaError> {
        let extractor = Extractor::open(source)?;
        let tracks = extractor.tracks();
        if tracks.is_empty() {
            return Err(MediaError::Unreadable(
                "this file has no tracks the phone can read".to_owned(),
            ));
        }

        let video = tracks
            .iter()
            .find(|track| track.mime.starts_with("video/"))
            .map(|track| VideoInfo {
                width: track.width,
                height: track.height,
                fps: track.frame_rate,
                codec: short_codec(&track.mime),
            });

        let audio = tracks
            .iter()
            .find(|track| track.mime.starts_with("audio/"))
            .map(|track| AudioInfo {
                sample_rate: track.sample_rate.max(44_100),
                channels: track.channels.max(1),
                codec: short_codec(&track.mime),
            });

        let duration = tracks
            .iter()
            .map(|track| track.duration_us)
            .max()
            .filter(|micros| *micros > 0)
            .map(|micros| Duration::from_micros(micros as u64));

        Ok(MediaInfo {
            duration,
            video,
            audio,
            subtitles: Vec::new(),
        })
    }
}
