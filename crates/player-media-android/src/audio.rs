//! Sound, through MediaCodec and AAudio.
//!
//! Two halves: [`AndroidAudioSource`] turns the packets of an audio track into
//! blocks of samples, and [`AaudioOutput`] hands those blocks to the phone's
//! own sound stream. Both are push-style, which is what the player above them
//! expects: it asks for the next block, then gives it to the output.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use player_media::{
    AudioEngine, AudioInfo, AudioOutput, AudioSource, MediaError, OutputFormat, OutputStream,
    PcmChunk,
};

use crate::codec::{Codec, Output};
use crate::extractor::{cstr, Extractor};
use crate::ffi;
use crate::video::short_codec;

/// The Android audio backend.
#[derive(Debug, Default, Clone, Copy)]
pub struct AndroidAudioEngine;

impl AudioEngine for AndroidAudioEngine {
    fn name(&self) -> &'static str {
        "mediacodec"
    }

    fn open(&self, source: &str) -> Result<Box<dyn AudioSource>, MediaError> {
        Ok(Box::new(AndroidAudioSource::open(source)?))
    }
}

/// One audio track being decoded.
pub struct AndroidAudioSource {
    extractor: Extractor,
    codec: Codec,
    info: AudioInfo,
    /// Decoder output that has not been handed out yet.
    ready: VecDeque<f32>,
    /// The decoder's samples are floats rather than 16-bit integers.
    float_output: bool,
    ended: bool,
    fed_end: bool,
    position_us: i64,
}

impl AndroidAudioSource {
    pub fn open(source: &str) -> Result<Self, MediaError> {
        let mut extractor = Extractor::open(source)?;
        let track = extractor.find_track("audio/").ok_or_else(|| {
            MediaError::Unsupported("this file has no sound track".to_owned())
        })?;
        extractor.select(track)?;

        let format = &extractor.tracks()[track];
        let mime = format.mime.clone();
        let info = AudioInfo {
            sample_rate: format.sample_rate.max(1),
            channels: format.channels.max(1),
            codec: short_codec(&mime),
        };
        let raw_format = format.raw;
        let codec = Codec::open(&mime, raw_format)?;

        Ok(Self {
            extractor,
            codec,
            info,
            ready: VecDeque::new(),
            float_output: false,
            ended: false,
            fed_end: false,
            position_us: 0,
        })
    }

    fn feed(&mut self) -> Result<(), MediaError> {
        if self.fed_end {
            return Ok(());
        }
        match self.extractor.next_sample()? {
            Some(sample) => self.codec.queue(&sample.data, sample.time_us, sample.flags)?,
            None => {
                self.codec.end_of_stream();
                self.fed_end = true;
            }
        }
        Ok(())
    }

    /// Read the decoder's own format: whether it hands back floats.
    fn read_output_format(&mut self) {
        let Some(format) = self.codec.output_format() else {
            return;
        };
        unsafe {
            let mut encoding = 0i32;
            if ffi::AMediaFormat_getInt32(format, cstr("pcm-encoding").as_ptr(), &mut encoding) {
                // 4 is 32-bit float; 2 is 16-bit integer, which is the default.
                self.float_output = encoding == 4;
            }
            let mut rate = 0i32;
            if ffi::AMediaFormat_getInt32(format, cstr("sample-rate").as_ptr(), &mut rate)
                && rate > 0
            {
                self.info.sample_rate = rate as u32;
            }
            let mut channels = 0i32;
            if ffi::AMediaFormat_getInt32(format, cstr("channel-count").as_ptr(), &mut channels)
                && channels > 0
            {
                self.info.channels = channels as u16;
            }
            ffi::AMediaFormat_delete(format);
        }
    }
}

impl AudioSource for AndroidAudioSource {
    fn info(&self) -> &AudioInfo {
        &self.info
    }

    fn next_chunk(&mut self) -> Result<Option<PcmChunk>, MediaError> {
        if self.ended && self.ready.is_empty() {
            return Ok(None);
        }
        // A block of about 20 ms is small enough to keep the sync loop
        // responsive and large enough not to wake the decoder constantly.
        let target = (self.info.sample_rate as usize / 50) * usize::from(self.info.channels);

        for _ in 0..500 {
            if self.ready.len() >= target || (self.ended && !self.ready.is_empty()) {
                break;
            }
            match self.codec.dequeue()? {
                Output::FormatChanged => self.read_output_format(),
                Output::Idle => {
                    if self.fed_end && self.ended {
                        break;
                    }
                    self.feed()?;
                }
                Output::End => {
                    self.ended = true;
                }
                Output::Buffer {
                    index,
                    data,
                    time_us,
                    flags,
                } => {
                    let end_of_stream = flags & ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM != 0;
                    let config = flags & ffi::AMEDIACODEC_BUFFER_FLAG_CODEC_CONFIG != 0;
                    // The decoder owns this buffer until it is released, so the
                    // samples are copied out first and queued after.
                    let float_output = self.float_output;
                    let mut decoded: Vec<f32> = Vec::new();
                    if !config && !data.is_empty() {
                        if float_output {
                            for chunk in data.chunks_exact(4) {
                                decoded.push(f32::from_le_bytes([
                                    chunk[0], chunk[1], chunk[2], chunk[3],
                                ]));
                            }
                        } else {
                            for chunk in data.chunks_exact(2) {
                                let value = i16::from_le_bytes([chunk[0], chunk[1]]);
                                decoded.push(f32::from(value) / 32_768.0);
                            }
                        }
                    }
                    self.codec.release(index);
                    if !decoded.is_empty() {
                        self.ready.extend(decoded);
                        self.position_us = time_us;
                    }
                    if end_of_stream {
                        self.ended = true;
                    }
                }
            }
        }

        if self.ready.is_empty() {
            return Ok(None);
        }
        let take = self.ready.len().min(target.max(1));
        let samples: Vec<f32> = self.ready.drain(..take).collect();
        Ok(Some(PcmChunk {
            samples,
            sample_rate: self.info.sample_rate,
            channels: self.info.channels,
        }))
    }

    fn seek(&mut self, position: Duration) -> Result<(), MediaError> {
        let position_us = position.as_micros() as i64;
        self.extractor.seek(position_us)?;
        self.codec.flush()?;
        self.ready.clear();
        self.ended = false;
        self.fed_end = false;
        self.position_us = position_us;
        Ok(())
    }
}

/// The phone's speakers, through AAudio.
#[derive(Debug, Default, Clone, Copy)]
pub struct AaudioOutput;

impl AudioOutput for AaudioOutput {
    fn name(&self) -> &'static str {
        "aaudio"
    }

    fn open(&self, format: OutputFormat) -> Result<Box<dyn OutputStream>, MediaError> {
        if format.sample_rate == 0 || format.channels == 0 {
            return Err(MediaError::Unreadable(
                "the output format has no channels or sample rate".to_owned(),
            ));
        }
        Ok(Box::new(AaudioStream::open(format)?))
    }
}

/// One open AAudio stream.
pub struct AaudioStream {
    stream: *mut ffi::AAudioStream,
    shared: Arc<Mutex<StreamState>>,
    sample_rate: u32,
    channels: u16,
}

#[derive(Debug, Default)]
struct StreamState {
    volume: f32,
    paused: bool,
}

// The stream pointer is only touched from the thread that owns this value; the
// shared state is behind a mutex.
unsafe impl Send for AaudioStream {}

impl AaudioStream {
    fn open(format: OutputFormat) -> Result<Self, MediaError> {
        let mut builder: *mut ffi::AAudioStreamBuilder = std::ptr::null_mut();
        let status = unsafe { ffi::AAudio_createStreamBuilder(&mut builder) };
        if status != ffi::AAUDIO_OK || builder.is_null() {
            return Err(MediaError::Unreadable(format!(
                "AAudio would not give a stream builder (status {status})"
            )));
        }

        unsafe {
            ffi::AAudioStreamBuilder_setDirection(builder, ffi::AAUDIO_DIRECTION_OUTPUT);
            ffi::AAudioStreamBuilder_setSampleRate(builder, format.sample_rate as i32);
            ffi::AAudioStreamBuilder_setChannelCount(builder, i32::from(format.channels));
            ffi::AAudioStreamBuilder_setFormat(builder, ffi::AAUDIO_FORMAT_PCM_FLOAT);
            ffi::AAudioStreamBuilder_setPerformanceMode(
                builder,
                ffi::AAUDIO_PERFORMANCE_MODE_LOW_LATENCY,
            );
            // A quarter of a second of buffer: enough that a slow frame does not
            // click, small enough that pausing is felt immediately.
            ffi::AAudioStreamBuilder_setBufferCapacityInFrames(
                builder,
                (format.sample_rate / 4) as i32,
            );
        }

        let mut stream: *mut ffi::AAudioStream = std::ptr::null_mut();
        let status = unsafe { ffi::AAudioStreamBuilder_openStream(builder, &mut stream) };
        unsafe { ffi::AAudioStreamBuilder_delete(builder) };
        if status != ffi::AAUDIO_OK || stream.is_null() {
            return Err(MediaError::Unreadable(format!(
                "the phone would not open a sound stream (status {status})"
            )));
        }

        let status = unsafe { ffi::AAudioStream_requestStart(stream) };
        if status != ffi::AAUDIO_OK {
            unsafe { ffi::AAudioStream_close(stream) };
            return Err(MediaError::Unreadable(format!(
                "the sound stream would not start (status {status})"
            )));
        }

        let sample_rate = unsafe { ffi::AAudioStream_getSampleRate(stream) };
        let channels = unsafe { ffi::AAudioStream_getChannelCount(stream) };

        Ok(Self {
            stream,
            shared: Arc::new(Mutex::new(StreamState {
                volume: 1.0,
                paused: false,
            })),
            sample_rate: sample_rate.max(1) as u32,
            channels: channels.max(1) as u16,
        })
    }
}

impl OutputStream for AaudioStream {
    fn name(&self) -> &'static str {
        "aaudio"
    }

    fn play(&mut self, chunk: &PcmChunk) -> Result<(), MediaError> {
        let channels = usize::from(self.channels).max(1);
        let paused = self
            .shared
            .lock()
            .map(|state| state.paused)
            .unwrap_or(false);
        if paused || chunk.samples.is_empty() {
            return Ok(());
        }

        // AAudio writes whole frames and may take fewer than asked, so keep
        // offering the rest until it is all in.
        let mut written = 0usize;
        let frames = chunk.samples.len() / channels;
        while written < frames {
            let offset = written * channels;
            let remaining = frames - written;
            let status = unsafe {
                ffi::AAudioStream_write(
                    self.stream,
                    chunk.samples[offset..].as_ptr() as *const std::ffi::c_void,
                    remaining as i32,
                    // 100 ms is long enough for the device to drain, short
                    // enough that a stopped device cannot hang the player.
                    100_000_000,
                )
            };
            if status < 0 {
                return Err(MediaError::Unreadable(format!(
                    "the sound stream refused a block (status {status})"
                )));
            }
            if status == 0 {
                return Err(MediaError::Unreadable(
                    "the sound stream took nothing".to_owned(),
                ));
            }
            written += status as usize;
        }
        Ok(())
    }

    fn pause(&mut self) -> Result<(), MediaError> {
        if let Ok(mut state) = self.shared.lock() {
            state.paused = true;
        }
        Ok(())
    }

    fn resume(&mut self) -> Result<(), MediaError> {
        if let Ok(mut state) = self.shared.lock() {
            state.paused = false;
        }
        Ok(())
    }

    fn set_volume(&mut self, level: f32) {
        let level = level.clamp(0.0, 1.0);
        if let Ok(mut state) = self.shared.lock() {
            state.volume = level;
        }
        unsafe { ffi::AAudioStream_setVolume(self.stream, level) };
    }

    fn position(&self) -> Duration {
        let frames = unsafe { ffi::AAudioStream_getFramesWritten(self.stream) };
        if frames <= 0 || self.sample_rate == 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(frames as f64 / f64::from(self.sample_rate))
    }

    fn queued(&self) -> Duration {
        // Writes block until the device has room, so nothing piles up here.
        Duration::ZERO
    }
}

impl Drop for AaudioStream {
    fn drop(&mut self) {
        if self.stream.is_null() {
            return;
        }
        unsafe {
            ffi::AAudioStream_requestStop(self.stream);
            ffi::AAudioStream_close(self.stream);
        }
    }
}
