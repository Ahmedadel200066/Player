//! The Android NDK, declared by hand.
//!
//! Three system libraries do the work: `mediandk` (the extractor that reads the
//! container and MediaCodec that decodes), `aaudio` (the speakers) and nothing
//! else. They are part of every Android since 8, so the app carries no decoder
//! of its own and stays small.
//!
//! Declaring them here rather than pulling a bindings crate keeps the build to
//! `cargo build` with no build script, no `bindgen`, and no C toolchain flags to
//! get wrong on a phone.

#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::os::raw::{c_char, c_int, c_void};

pub type media_status_t = c_int;
pub const AMEDIA_OK: media_status_t = 0;

#[repr(C)]
pub struct AMediaExtractor {
    _private: [u8; 0],
}

#[repr(C)]
pub struct AMediaFormat {
    _private: [u8; 0],
}

#[repr(C)]
pub struct AMediaCodec {
    _private: [u8; 0],
}

#[repr(C)]
pub struct ANativeWindow {
    _private: [u8; 0],
}

#[repr(C)]
pub struct AMediaCrypto {
    _private: [u8; 0],
}

#[repr(C)]
pub struct AMediaCodecBufferInfo {
    pub offset: i32,
    pub size: i32,
    pub presentationTimeUs: i64,
    pub flags: u32,
}

// How a seek lands when the exact time is not a key frame.
pub const SEEK_TO_PREVIOUS_SYNC: c_int = 0;
pub const SEEK_TO_NEXT_SYNC: c_int = 1;
pub const SEEK_TO_CLOSEST_SYNC: c_int = 2;

// Answers from `dequeue`: negative means "nothing yet", not an error.
pub const AMEDIACODEC_INFO_TRY_AGAIN_LATER: isize = -1;
pub const AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED: isize = -2;
pub const AMEDIACODEC_INFO_OUTPUT_BUFFERS_CHANGED: isize = -3;

pub const AMEDIACODEC_BUFFER_FLAG_CODEC_CONFIG: u32 = 2;
pub const AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM: u32 = 4;
pub const AMEDIACODEC_CONFIGURE_FLAG_ENCODE: u32 = 1;

#[link(name = "mediandk")]
extern "C" {
    // The extractor: reads the container, hands out one packet at a time.
    pub fn AMediaExtractor_new() -> *mut AMediaExtractor;
    pub fn AMediaExtractor_delete(extractor: *mut AMediaExtractor);
    pub fn AMediaExtractor_setDataSource(
        extractor: *mut AMediaExtractor,
        path: *const c_char,
    ) -> media_status_t;
    pub fn AMediaExtractor_setDataSourceFd(
        extractor: *mut AMediaExtractor,
        fd: c_int,
        offset: i64,
        length: i64,
    ) -> media_status_t;
    pub fn AMediaExtractor_getTrackCount(extractor: *mut AMediaExtractor) -> usize;
    pub fn AMediaExtractor_getTrackFormat(
        extractor: *mut AMediaExtractor,
        track: usize,
    ) -> *mut AMediaFormat;
    pub fn AMediaExtractor_selectTrack(extractor: *mut AMediaExtractor, track: usize)
        -> media_status_t;
    pub fn AMediaExtractor_readSampleData(
        extractor: *mut AMediaExtractor,
        buffer: *mut u8,
        capacity: usize,
    ) -> isize;
    pub fn AMediaExtractor_getSampleTime(extractor: *mut AMediaExtractor) -> i64;
    pub fn AMediaExtractor_getSampleFlags(extractor: *mut AMediaExtractor) -> u32;
    pub fn AMediaExtractor_advance(extractor: *mut AMediaExtractor) -> bool;
    pub fn AMediaExtractor_seekTo(
        extractor: *mut AMediaExtractor,
        time_us: i64,
        mode: c_int,
    ) -> media_status_t;

    // The format: what a track says about itself.
    pub fn AMediaFormat_getInt32(
        format: *mut AMediaFormat,
        name: *const c_char,
        out: *mut i32,
    ) -> bool;
    pub fn AMediaFormat_getInt64(
        format: *mut AMediaFormat,
        name: *const c_char,
        out: *mut i64,
    ) -> bool;
    pub fn AMediaFormat_getFloat(
        format: *mut AMediaFormat,
        name: *const c_char,
        out: *mut f32,
    ) -> bool;
    pub fn AMediaFormat_getString(
        format: *mut AMediaFormat,
        name: *const c_char,
        out: *mut *const c_char,
    ) -> bool;
    pub fn AMediaFormat_delete(format: *mut AMediaFormat);

    // The decoder.
    pub fn AMediaCodec_createDecoderByType(mime: *const c_char) -> *mut AMediaCodec;
    pub fn AMediaCodec_delete(codec: *mut AMediaCodec);
    pub fn AMediaCodec_configure(
        codec: *mut AMediaCodec,
        format: *const AMediaFormat,
        surface: *mut ANativeWindow,
        crypto: *mut AMediaCrypto,
        flags: u32,
    ) -> media_status_t;
    pub fn AMediaCodec_start(codec: *mut AMediaCodec) -> media_status_t;
    pub fn AMediaCodec_stop(codec: *mut AMediaCodec) -> media_status_t;
    pub fn AMediaCodec_flush(codec: *mut AMediaCodec) -> media_status_t;
    pub fn AMediaCodec_dequeueInputBuffer(codec: *mut AMediaCodec, timeout_us: i64) -> isize;
    pub fn AMediaCodec_getInputBuffer(
        codec: *mut AMediaCodec,
        index: usize,
        out_size: *mut usize,
    ) -> *mut u8;
    pub fn AMediaCodec_queueInputBuffer(
        codec: *mut AMediaCodec,
        index: usize,
        offset: usize,
        size: usize,
        time_us: u64,
        flags: u32,
    ) -> media_status_t;
    pub fn AMediaCodec_dequeueOutputBuffer(
        codec: *mut AMediaCodec,
        info: *mut AMediaCodecBufferInfo,
        timeout_us: i64,
    ) -> isize;
    pub fn AMediaCodec_getOutputFormat(codec: *mut AMediaCodec) -> *mut AMediaFormat;
    pub fn AMediaCodec_getOutputBuffer(
        codec: *mut AMediaCodec,
        index: usize,
        out_size: *mut usize,
    ) -> *mut u8;
    pub fn AMediaCodec_releaseOutputBuffer(
        codec: *mut AMediaCodec,
        index: usize,
        render: bool,
    ) -> media_status_t;
}

// AAudio: the speakers. Declared for API 26 and later.
#[repr(C)]
pub struct AAudioStreamBuilder {
    _private: [u8; 0],
}

#[repr(C)]
pub struct AAudioStream {
    _private: [u8; 0],
}

pub type aaudio_result_t = c_int;
pub const AAUDIO_OK: aaudio_result_t = 0;
pub const AAUDIO_DIRECTION_OUTPUT: c_int = 0;
pub const AAUDIO_FORMAT_PCM_FLOAT: c_int = 2;
pub const AAUDIO_PERFORMANCE_MODE_NONE: c_int = 10;
pub const AAUDIO_PERFORMANCE_MODE_LOW_LATENCY: c_int = 12;
pub const AAUDIO_STREAM_STATE_STARTED: c_int = 2;

#[link(name = "aaudio")]
extern "C" {
    pub fn AAudio_createStreamBuilder(builder: *mut *mut AAudioStreamBuilder) -> aaudio_result_t;
    pub fn AAudioStreamBuilder_delete(builder: *mut AAudioStreamBuilder);
    pub fn AAudioStreamBuilder_setDirection(builder: *mut AAudioStreamBuilder, direction: c_int);
    pub fn AAudioStreamBuilder_setSampleRate(builder: *mut AAudioStreamBuilder, rate: i32);
    pub fn AAudioStreamBuilder_setChannelCount(builder: *mut AAudioStreamBuilder, channels: i32);
    pub fn AAudioStreamBuilder_setFormat(builder: *mut AAudioStreamBuilder, format: c_int);
    pub fn AAudioStreamBuilder_setPerformanceMode(
        builder: *mut AAudioStreamBuilder,
        mode: c_int,
    );
    pub fn AAudioStreamBuilder_setBufferCapacityInFrames(
        builder: *mut AAudioStreamBuilder,
        frames: i32,
    );
    pub fn AAudioStreamBuilder_openStream(
        builder: *mut AAudioStreamBuilder,
        stream: *mut *mut AAudioStream,
    ) -> aaudio_result_t;
    pub fn AAudioStream_requestStart(stream: *mut AAudioStream) -> aaudio_result_t;
    pub fn AAudioStream_requestStop(stream: *mut AAudioStream) -> aaudio_result_t;
    pub fn AAudioStream_requestPause(stream: *mut AAudioStream) -> aaudio_result_t;
    pub fn AAudioStream_setVolume(stream: *mut AAudioStream, volume: f32) -> aaudio_result_t;
    pub fn AAudioStream_write(
        stream: *mut AAudioStream,
        buffer: *const c_void,
        frames: i32,
        timeout_nanoseconds: i64,
    ) -> aaudio_result_t;
    pub fn AAudioStream_close(stream: *mut AAudioStream) -> aaudio_result_t;
    pub fn AAudioStream_getSampleRate(stream: *mut AAudioStream) -> i32;
    pub fn AAudioStream_getChannelCount(stream: *mut AAudioStream) -> i32;
    pub fn AAudioStream_getFramesWritten(stream: *mut AAudioStream) -> i64;
    pub fn AAudioStream_getXRunCount(stream: *mut AAudioStream) -> i32;
}
