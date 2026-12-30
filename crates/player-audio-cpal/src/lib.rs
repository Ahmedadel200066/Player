//! Real audio output through cpal: speakers and headphones on Windows,
//! macOS, Linux and Android.
//!
//! The crate is deliberately outside the main workspace: building it needs the
//! platform's audio development files (ALSA headers on Linux, nothing extra on
//! Windows), which not every build machine has. The continuous integration job
//! for this crate installs them and builds it, and the rest of the project
//! keeps building everywhere.
//!
//! Design: the decoded audio goes into a bounded queue that the device's
//! callback drains. `play` blocks when the queue is full instead of growing
//! without limit, so a decoder that runs ahead cannot eat the machine's memory;
//! `position` reports what the device actually played, which is what the player
//! should show, not what was decoded.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SampleRate, StreamConfig};
use player_media::{AudioOutput, MediaError, OutputFormat, OutputStream, PcmChunk};

/// How much audio may wait in the queue before `play` starts blocking.
const QUEUE_SECONDS: f64 = 0.5;

/// Plays audio through the default output device.
#[derive(Debug, Default, Clone, Copy)]
pub struct CpalOutput;

impl AudioOutput for CpalOutput {
    fn name(&self) -> &'static str {
        "cpal"
    }

    fn open(&self, format: OutputFormat) -> Result<Box<dyn OutputStream>, MediaError> {
        if format.sample_rate == 0 || format.channels == 0 {
            return Err(MediaError::Unreadable(
                "the output format has no channels or sample rate".to_owned(),
            ));
        }
        Ok(Box::new(CpalStream::open(format)?))
    }
}

#[derive(Debug)]
struct Shared {
    queue: VecDeque<f32>,
    volume: f32,
    played_frames: u64,
    sample_rate: u32,
    channels: u16,
    paused: bool,
    error: Option<String>,
}

impl Shared {
    fn queued_seconds(&self) -> f64 {
        if self.channels == 0 || self.sample_rate == 0 {
            0.0
        } else {
            self.queue.len() as f64 / f64::from(self.channels) / f64::from(self.sample_rate)
        }
    }
}

/// One open device stream.
///
/// The cpal stream is held rather than used: dropping it is what stops the
/// device, so it lives exactly as long as this struct does.
pub struct CpalStream {
    stream: cpal::Stream,
    shared: Arc<Mutex<Shared>>,
}

impl Drop for CpalStream {
    fn drop(&mut self) {
        // Stop the device now instead of waiting for the callback to notice
        // that nothing is feeding it.
        let _ = self.stream.pause();
    }
}

impl CpalStream {
    fn open(format: OutputFormat) -> Result<Self, MediaError> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or_else(|| {
            MediaError::Unreadable("this machine has no audio output device".to_owned())
        })?;

        let supported = device.default_output_config().map_err(|error| {
            MediaError::Unreadable(format!("cannot query the output device: {error}"))
        })?;

        let config = StreamConfig {
            channels: format.channels,
            sample_rate: SampleRate(format.sample_rate),
            buffer_size: cpal::BufferSize::Default,
        };

        let shared = Arc::new(Mutex::new(Shared {
            queue: VecDeque::with_capacity(
                (f64::from(format.sample_rate) * f64::from(format.channels) * QUEUE_SECONDS)
                    as usize,
            ),
            volume: 1.0,
            played_frames: 0,
            sample_rate: format.sample_rate,
            channels: format.channels,
            paused: false,
            error: None,
        }));

        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, shared.clone())?,
            SampleFormat::I16 => build::<i16>(&device, &config, shared.clone())?,
            SampleFormat::U16 => build::<u16>(&device, &config, shared.clone())?,
            other => {
                return Err(MediaError::Unreadable(format!(
                    "this device wants {other:?} samples, which is not supported yet"
                )))
            }
        };

        stream
            .play()
            .map_err(|error| MediaError::Unreadable(format!("cannot start playback: {error}")))?;

        Ok(Self { stream, shared })
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    shared: Arc<Mutex<Shared>>,
) -> Result<cpal::Stream, MediaError>
where
    T: Sample + FromSample<f32> + cpal::SizedSample + Send + 'static,
{
    let error_shared = shared.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _info: &cpal::OutputCallbackInfo| {
                let Ok(mut state) = shared.lock() else {
                    return;
                };
                let volume = state.volume;
                let channels = usize::from(state.channels.max(1));
                for frame in data.chunks_mut(channels) {
                    if state.paused {
                        for sample in frame.iter_mut() {
                            *sample = T::from_sample(0.0);
                        }
                        continue;
                    }
                    for sample in frame.iter_mut() {
                        match state.queue.pop_front() {
                            Some(value) => *sample = T::from_sample(value * volume),
                            None => *sample = T::from_sample(0.0),
                        }
                    }
                    state.played_frames += 1;
                }
            },
            move |error| {
                if let Ok(mut state) = error_shared.lock() {
                    state.error = Some(error.to_string());
                }
            },
            None,
        )
        .map_err(|error| MediaError::Unreadable(format!("cannot open the output stream: {error}")))
}

impl OutputStream for CpalStream {
    fn name(&self) -> &'static str {
        "cpal"
    }

    fn play(&mut self, chunk: &PcmChunk) -> Result<(), MediaError> {
        if chunk.channels == 0 {
            return Err(MediaError::Unreadable(
                "the chunk has no channels".to_owned(),
            ));
        }

        // Bounded queue: wait for the device to catch up instead of growing.
        loop {
            let queued = {
                let state = self.shared.lock().map_err(|_| {
                    MediaError::Unreadable("the audio state is poisoned".to_owned())
                })?;
                if let Some(error) = &state.error {
                    return Err(MediaError::Unreadable(format!(
                        "the audio device failed: {error}"
                    )));
                }
                state.queued_seconds()
            };
            if queued < QUEUE_SECONDS {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        let mut state = self
            .shared
            .lock()
            .map_err(|_| MediaError::Unreadable("the audio state is poisoned".to_owned()))?;
        state.queue.extend(chunk.samples.iter().copied());
        Ok(())
    }

    fn pause(&mut self) -> Result<(), MediaError> {
        let mut state = self
            .shared
            .lock()
            .map_err(|_| MediaError::Unreadable("the audio state is poisoned".to_owned()))?;
        state.paused = true;
        Ok(())
    }

    fn resume(&mut self) -> Result<(), MediaError> {
        let mut state = self
            .shared
            .lock()
            .map_err(|_| MediaError::Unreadable("the audio state is poisoned".to_owned()))?;
        state.paused = false;
        Ok(())
    }

    fn set_volume(&mut self, level: f32) {
        if let Ok(mut state) = self.shared.lock() {
            state.volume = level.clamp(0.0, 1.0);
        }
    }

    fn position(&self) -> Duration {
        let Ok(state) = self.shared.lock() else {
            return Duration::ZERO;
        };
        if state.sample_rate == 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(state.played_frames as f64 / f64::from(state.sample_rate))
    }

    fn queued(&self) -> Duration {
        let Ok(state) = self.shared.lock() else {
            return Duration::ZERO;
        };
        Duration::from_secs_f64(state.queued_seconds())
    }
}
