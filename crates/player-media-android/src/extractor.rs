//! The container reader: `AMediaExtractor`.
//!
//! It knows MP4, Matroska, WebM, MPEG-TS and the rest, so the player does not
//! carry a demuxer of its own. All this module does is hold it safely: create,
//! select a track, read packets, seek, and delete on drop.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::path::Path;

use player_media::MediaError;

use crate::ffi;

/// One packet read from the container.
pub struct Sample {
    pub data: Vec<u8>,
    pub time_us: i64,
    pub flags: u32,
}

/// What a track says about itself, read out of its `AMediaFormat`.
pub struct TrackFormat {
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f32,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_us: i64,
    /// Kept so a decoder can be configured from it later.
    pub raw: *mut ffi::AMediaFormat,
}

impl TrackFormat {
    /// Read the fields the player cares about out of a format handle.
    ///
    /// # Safety
    /// `format` must be a live `AMediaFormat` from the extractor.
    unsafe fn read(format: *mut ffi::AMediaFormat) -> TrackFormat {
        let mut mime = String::new();
        let mut out: *const c_char = std::ptr::null();
        if ffi::AMediaFormat_getString(format, cstr("mime").as_ptr(), &mut out) && !out.is_null() {
            mime = CStr::from_ptr(out).to_string_lossy().into_owned();
        }
        let mut width = 0i32;
        let mut height = 0i32;
        let mut frame_rate = 0f32;
        let mut sample_rate = 0i32;
        let mut channels = 0i32;
        let mut duration_us = 0i64;
        ffi::AMediaFormat_getInt32(format, cstr("width").as_ptr(), &mut width);
        ffi::AMediaFormat_getInt32(format, cstr("height").as_ptr(), &mut height);
        ffi::AMediaFormat_getFloat(format, cstr("frame-rate").as_ptr(), &mut frame_rate);
        ffi::AMediaFormat_getInt32(format, cstr("sample-rate").as_ptr(), &mut sample_rate);
        ffi::AMediaFormat_getInt32(format, cstr("channel-count").as_ptr(), &mut channels);
        ffi::AMediaFormat_getInt64(format, cstr("durationUs").as_ptr(), &mut duration_us);

        TrackFormat {
            mime,
            width: width.max(0) as u32,
            height: height.max(0) as u32,
            frame_rate,
            sample_rate: sample_rate.max(0) as u32,
            channels: channels.max(0) as u16,
            duration_us,
            raw: format,
        }
    }
}

/// A container, open for reading.
pub struct Extractor {
    handle: *mut ffi::AMediaExtractor,
    tracks: Vec<TrackFormat>,
    selected: Option<usize>,
}

impl Extractor {
    /// Open a file by path.
    pub fn open(source: &str) -> Result<Self, MediaError> {
        let path = Path::new(source);
        if !path.exists() {
            return Err(MediaError::Unreadable(format!("no such file: {source}")));
        }
        let handle = unsafe { ffi::AMediaExtractor_new() };
        if handle.is_null() {
            return Err(MediaError::Unreadable(
                "the system extractor could not be created".to_owned(),
            ));
        }
        let c_path = CString::new(source).map_err(|_| {
            MediaError::Unreadable("the path has a zero byte in it".to_owned())
        })?;
        let status = unsafe { ffi::AMediaExtractor_setDataSource(handle, c_path.as_ptr()) };
        if status != ffi::AMEDIA_OK {
            unsafe { ffi::AMediaExtractor_delete(handle) };
            return Err(MediaError::Unreadable(format!(
                "the system extractor refused this file (status {status}); \
                 it may be a format this phone cannot read"
            )));
        }

        let count = unsafe { ffi::AMediaExtractor_getTrackCount(handle) };
        let mut tracks = Vec::with_capacity(count);
        for index in 0..count {
            let format = unsafe { ffi::AMediaExtractor_getTrackFormat(handle, index) };
            if format.is_null() {
                continue;
            }
            tracks.push(unsafe { TrackFormat::read(format) });
        }

        Ok(Self {
            handle,
            tracks,
            selected: None,
        })
    }

    pub fn tracks(&self) -> &[TrackFormat] {
        &self.tracks
    }

    /// The first track whose mime starts with `video/`, `audio/`, or `text/`.
    pub fn find_track(&self, kind: &str) -> Option<usize> {
        self.tracks
            .iter()
            .position(|track| track.mime.starts_with(kind))
    }

    pub fn select(&mut self, index: usize) -> Result<(), MediaError> {
        if index >= self.tracks.len() {
            return Err(MediaError::Unreadable(format!(
                "there is no track {index} in this file"
            )));
        }
        let status = unsafe { ffi::AMediaExtractor_selectTrack(self.handle, index) };
        if status != ffi::AMEDIA_OK {
            return Err(MediaError::Unreadable(format!(
                "the system extractor could not select track {index} (status {status})"
            )));
        }
        self.selected = Some(index);
        Ok(())
    }

    /// The next packet, or `None` at the end of the track.
    pub fn next_sample(&mut self) -> Result<Option<Sample>, MediaError> {
        // Packets are usually a few kilobytes; a key frame can be much larger,
        // so start roomy and grow when the extractor says it needed more.
        let mut buffer = vec![0u8; 512 * 1024];
        let mut read = unsafe {
            ffi::AMediaExtractor_readSampleData(self.handle, buffer.as_mut_ptr(), buffer.len())
        };
        if read < 0 {
            return Ok(None);
        }
        if read as usize == buffer.len() {
            buffer.resize(buffer.len() * 4, 0);
            read = unsafe {
                ffi::AMediaExtractor_readSampleData(self.handle, buffer.as_mut_ptr(), buffer.len())
            };
            if read < 0 {
                return Ok(None);
            }
        }
        let time_us = unsafe { ffi::AMediaExtractor_getSampleTime(self.handle) };
        let flags = unsafe { ffi::AMediaExtractor_getSampleFlags(self.handle) };
        let data = buffer[..read as usize].to_vec();
        unsafe { ffi::AMediaExtractor_advance(self.handle) };
        Ok(Some(Sample {
            data,
            time_us,
            flags,
        }))
    }

    /// Move to `position`, landing on the key frame at or before it.
    pub fn seek(&mut self, position_us: i64) -> Result<(), MediaError> {
        let status = unsafe {
            ffi::AMediaExtractor_seekTo(self.handle, position_us, ffi::SEEK_TO_PREVIOUS_SYNC)
        };
        if status != ffi::AMEDIA_OK {
            return Err(MediaError::Unreadable(format!(
                "the system extractor could not seek (status {status})"
            )));
        }
        Ok(())
    }
}

impl Drop for Extractor {
    fn drop(&mut self) {
        for track in &self.tracks {
            if !track.raw.is_null() {
                unsafe { ffi::AMediaFormat_delete(track.raw) };
            }
        }
        if !self.handle.is_null() {
            unsafe { ffi::AMediaExtractor_delete(self.handle) };
        }
    }
}

/// A format name as the C API wants it. The strings are short and static, so a
/// leaked `CString` per call is not worth avoiding with a cache.
pub(crate) fn cstr(name: &str) -> CString {
    CString::new(name).unwrap_or_default()
}

pub(crate) fn _unused(_: c_int) {}
