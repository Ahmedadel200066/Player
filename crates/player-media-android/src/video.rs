//! Picture, through MediaCodec.
//!
//! The decoder does the heavy work on hardware; this module feeds it packets,
//! reads its output format (which carries the stride, the slice height and the
//! colour arrangement, none of which are the picture size), converts each frame
//! to RGBA, and keeps the timeline in step with the packets it has fed.

use std::time::Duration;

use player_media::{MediaError, VideoEngine, VideoFrame, VideoInfo, VideoSession};

use crate::codec::{Codec, Output};
use crate::color::{self, Layout};
use crate::extractor::{cstr, Extractor};
use crate::ffi;

/// The Android video backend.
#[derive(Debug, Default, Clone, Copy)]
pub struct AndroidVideoEngine;

impl VideoEngine for AndroidVideoEngine {
    fn name(&self) -> &'static str {
        "mediacodec"
    }

    fn open(&self, source: &str, position: Duration) -> Result<Box<dyn VideoSession>, MediaError> {
        Ok(Box::new(AndroidVideoSession::open(source, position)?))
    }
}

/// One file being decoded.
pub struct AndroidVideoSession {
    extractor: Extractor,
    codec: Codec,
    info: VideoInfo,
    width: usize,
    height: usize,
    stride: usize,
    slice_height: usize,
    layout: Option<Layout>,
    index: u64,
    position_us: i64,
    ended: bool,
    fed_end: bool,
}

impl AndroidVideoSession {
    pub fn open(source: &str, position: Duration) -> Result<Self, MediaError> {
        let mut extractor = Extractor::open(source)?;
        let track = extractor.find_track("video/").ok_or_else(|| {
            MediaError::Unsupported("this file has no video track".to_owned())
        })?;
        extractor.select(track)?;

        let format = &extractor.tracks()[track];
        let mime = format.mime.clone();
        let width = format.width as usize;
        let height = format.height as usize;
        if width == 0 || height == 0 {
            return Err(MediaError::Unsupported(
                "the video track does not say how big the picture is".to_owned(),
            ));
        }
        let info = VideoInfo {
            width: width as u32,
            height: height as u32,
            fps: format.frame_rate,
            codec: short_codec(&mime),
        };
        let raw_format = format.raw;

        let mut codec = Codec::open(&mime, raw_format)?;
        let position_us = position.as_micros() as i64;
        if position_us > 0 {
            extractor.seek(position_us)?;
            codec.flush()?;
        }

        Ok(Self {
            extractor,
            codec,
            info,
            width,
            height,
            stride: width,
            slice_height: height,
            layout: None,
            index: 0,
            position_us,
            ended: false,
            fed_end: false,
        })
    }

    /// Read the decoder's output format: the real stride, slice height and
    /// colour arrangement of the frames it is about to hand out.
    fn read_output_format(&mut self) {
        let Some(format) = self.codec.output_format() else {
            return;
        };
        unsafe {
            let mut value = 0i32;
            if ffi::AMediaFormat_getInt32(format, cstr("stride").as_ptr(), &mut value) && value > 0 {
                self.stride = value as usize;
            }
            let mut slice = 0i32;
            if ffi::AMediaFormat_getInt32(format, cstr("slice-height").as_ptr(), &mut slice)
                && slice > 0
            {
                self.slice_height = slice as usize;
            }
            let mut color = 0i32;
            if ffi::AMediaFormat_getInt32(format, cstr("color-format").as_ptr(), &mut color) {
                self.layout = color::layout_of(color);
            }
            let mut width = 0i32;
            if ffi::AMediaFormat_getInt32(format, cstr("width").as_ptr(), &mut width) && width > 0 {
                self.width = width as usize;
            }
            let mut height = 0i32;
            if ffi::AMediaFormat_getInt32(format, cstr("height").as_ptr(), &mut height) && height > 0
            {
                self.height = height as usize;
            }
            ffi::AMediaFormat_delete(format);
        }
        // A decoder that never announces its arrangement is treated as NV12,
        // which is what every phone seen so far produces.
        if self.layout.is_none() {
            self.layout = Some(Layout::SemiPlanar);
        }
    }

    /// Give the decoder one more packet, or tell it the stream ended.
    fn feed(&mut self) -> Result<(), MediaError> {
        if self.fed_end {
            return Ok(());
        }
        match self.extractor.next_sample()? {
            Some(sample) => {
                self.codec
                    .queue(&sample.data, sample.time_us, sample.flags)?;
            }
            None => {
                self.codec.end_of_stream();
                self.fed_end = true;
            }
        }
        Ok(())
    }
}

impl VideoSession for AndroidVideoSession {
    fn info(&self) -> &VideoInfo {
        &self.info
    }

    fn next_frame(&mut self) -> Result<Option<VideoFrame>, MediaError> {
        if self.ended {
            return Ok(None);
        }
        // Frames are converted into this buffer; it is handed over with the
        // frame, so the next call starts with a fresh one.
        let mut rgba = Vec::new();

        for _ in 0..2_000 {
            match self.codec.dequeue()? {
                Output::FormatChanged => {
                    self.read_output_format();
                }
                Output::Idle => {
                    self.feed()?;
                }
                Output::End => {
                    self.ended = true;
                    return Ok(None);
                }
                Output::Buffer {
                    index,
                    data,
                    time_us,
                    flags,
                } => {
                    let end_of_stream = flags & ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM != 0;
                    let config = flags & ffi::AMEDIACODEC_BUFFER_FLAG_CODEC_CONFIG != 0;
                    // Everything read from `self` here is a plain copy, so the
                    // decoder's buffer stays borrowed only while it is read.
                    let layout = self.layout;
                    let (width, height, stride, slice_height) =
                        (self.width, self.height, self.stride, self.slice_height);
                    let mut converted = false;
                    if !config && !end_of_stream {
                        if let Some(layout) = layout {
                            color::to_rgba(
                                layout,
                                data,
                                width,
                                height,
                                stride,
                                slice_height,
                                &mut rgba,
                            );
                            converted = true;
                        }
                    }
                    self.codec.release(index);
                    if end_of_stream {
                        self.ended = true;
                        return Ok(None);
                    }
                    if !converted && !config && !end_of_stream {
                        // The first frame arrives before the decoder has said
                        // how its pictures are arranged: ask, and take the next.
                        self.read_output_format();
                        continue;
                    }
                    if config || rgba.is_empty() {
                        continue;
                    }
                    let frame = VideoFrame {
                        width: self.width as u32,
                        height: self.height as u32,
                        index: self.index,
                        pts: Duration::from_micros(time_us.max(0) as u64),
                        rgba,
                    };
                    self.index += 1;
                    self.position_us = time_us;
                    return Ok(Some(frame));
                }
            }
        }

        Err(MediaError::Unreadable(
            "the decoder produced nothing for a long stretch of packets".to_owned(),
        ))
    }

    fn seek(&mut self, position: Duration) -> Result<(), MediaError> {
        let position_us = position.as_micros() as i64;
        self.extractor.seek(position_us)?;
        self.codec.flush()?;
        self.position_us = position_us;
        self.ended = false;
        self.fed_end = false;
        Ok(())
    }

    fn position(&self) -> Duration {
        Duration::from_micros(self.position_us.max(0) as u64)
    }
}

/// "video/avc" is H.264 to the people watching it.
pub(crate) fn short_codec(mime: &str) -> String {
    match mime {
        "video/avc" => "H.264".to_owned(),
        "video/hevc" => "H.265".to_owned(),
        "video/x-vnd.on2.vp8" => "VP8".to_owned(),
        "video/x-vnd.on2.vp9" => "VP9".to_owned(),
        "video/av01" => "AV1".to_owned(),
        "video/mp4v-es" => "MPEG-4".to_owned(),
        "audio/mp4a-latm" => "AAC".to_owned(),
        "audio/opus" => "Opus".to_owned(),
        "audio/vorbis" => "Vorbis".to_owned(),
        "audio/flac" => "FLAC".to_owned(),
        "audio/mpeg" => "MP3".to_owned(),
        other => other.to_owned(),
    }
}
