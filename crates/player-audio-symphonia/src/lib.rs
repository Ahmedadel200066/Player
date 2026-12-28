//! Pure-Rust audio decoding, built on Symphonia.
//!
//! No C library and no build script: this is the audio path that can be built
//! and tested anywhere, including on Android, while the video path waits for
//! the FFmpeg libraries.
//!
//! It opens a file, picks its first audio track, and hands out interleaved
//! `f32` blocks through [`player_media::AudioSource`]. Damaged packets are
//! skipped instead of failing the whole file, because a single bad packet in a
//! download should not end playback.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use player_media::{AudioEngine, AudioInfo, AudioSource, MediaError, PcmChunk};
use symphonia::core::audio::{AudioBuffer, AudioBufferRef, Signal};
use symphonia::core::codecs::{CodecType, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// The Symphonia engine.
#[derive(Debug, Default, Clone, Copy)]
pub struct SymphoniaEngine;

impl AudioEngine for SymphoniaEngine {
    fn name(&self) -> &'static str {
        "symphonia"
    }

    fn open(&self, source: &str) -> Result<Box<dyn AudioSource>, MediaError> {
        Ok(Box::new(SymphoniaSource::open(source)?))
    }
}

/// One open audio file.
pub struct SymphoniaSource {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    info: AudioInfo,
}

impl SymphoniaSource {
    /// Open `source` and select its first audio track.
    pub fn open(source: &str) -> Result<Self, MediaError> {
        let path = Path::new(source);
        let file = File::open(path)
            .map_err(|error| MediaError::Unreadable(format!("cannot open {source}: {error}")))?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
            hint.with_extension(extension);
        }

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|error| MediaError::Unreadable(format!("{source}: {error}")))?;

        let format = probed.format;

        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.sample_rate.is_some())
            .ok_or_else(|| MediaError::Unsupported(format!("{source} has no audio track")))?;

        let track_id = track.id;
        let sample_rate = track.codec_params.sample_rate.unwrap_or(0);
        let channels = track
            .codec_params
            .channels
            .map(|channels| channels.count())
            .unwrap_or(0) as u16;
        let codec = codec_name(track.codec_params.codec).map(str::to_owned);

        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|error| MediaError::Unsupported(format!("{source}: {error}")))?;

        Ok(Self {
            format,
            decoder,
            track_id,
            info: AudioInfo {
                sample_rate,
                channels,
                codec: codec.unwrap_or_else(|| extension_label(path)),
            },
        })
    }
}

impl AudioSource for SymphoniaSource {
    fn info(&self) -> &AudioInfo {
        &self.info
    }

    fn next_chunk(&mut self) -> Result<Option<PcmChunk>, MediaError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(SymphoniaError::IoError(error))
                    if error.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None)
                }
                Err(SymphoniaError::ResetRequired) => return Ok(None),
                Err(error) => {
                    return Err(MediaError::Unreadable(format!(
                        "cannot read the next audio packet: {error}"
                    )))
                }
            };

            if packet.track_id() != self.track_id {
                continue;
            }

            match self.decoder.decode(&packet) {
                Ok(buffer) => return Ok(Some(to_chunk(&buffer))),
                // A damaged packet is skipped: one bad frame must not end playback.
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(SymphoniaError::IoError(error))
                    if error.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None)
                }
                Err(error) => {
                    return Err(MediaError::Unreadable(format!(
                        "cannot decode audio: {error}"
                    )))
                }
            }
        }
    }

    fn seek(&mut self, position: Duration) -> Result<(), MediaError> {
        self.format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::new(position.as_secs(), f64::from(position.subsec_nanos()) / 1e9),
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|error| MediaError::Unreadable(format!("cannot seek: {error}")))?;
        self.decoder.reset();
        Ok(())
    }
}

fn to_chunk(buffer: &AudioBufferRef<'_>) -> PcmChunk {
    let spec = *buffer.spec();
    let mut converted = AudioBuffer::<f32>::new(buffer.capacity() as u64, spec);
    buffer.convert(&mut converted);

    let channels = converted.spec().channels.count();
    let frames = converted.frames();
    let mut samples = Vec::with_capacity(frames * channels);
    for frame in 0..frames {
        for channel in 0..channels {
            samples.push(converted.chan(channel)[frame]);
        }
    }

    PcmChunk {
        samples,
        sample_rate: converted.spec().rate,
        channels: channels as u16,
    }
}

/// Human-readable name for the codecs Symphonia reports, so the UI can say
/// "aac" instead of a numeric code.
fn codec_name(codec: CodecType) -> Option<&'static str> {
    use symphonia::core::codecs::{
        CODEC_TYPE_AAC, CODEC_TYPE_ALAC, CODEC_TYPE_DCA, CODEC_TYPE_EAC3, CODEC_TYPE_FLAC,
        CODEC_TYPE_MP1, CODEC_TYPE_MP2, CODEC_TYPE_MP3, CODEC_TYPE_OPUS, CODEC_TYPE_SPEEX,
        CODEC_TYPE_VORBIS, CODEC_TYPE_WAVPACK, CODEC_TYPE_WMA,
    };

    let name = match codec {
        CODEC_TYPE_AAC => "aac",
        CODEC_TYPE_ALAC => "alac",
        CODEC_TYPE_DCA => "dts",
        CODEC_TYPE_EAC3 => "eac3",
        CODEC_TYPE_FLAC => "flac",
        CODEC_TYPE_MP1 => "mp1",
        CODEC_TYPE_MP2 => "mp2",
        CODEC_TYPE_MP3 => "mp3",
        CODEC_TYPE_OPUS => "opus",
        CODEC_TYPE_SPEEX => "speex",
        CODEC_TYPE_VORBIS => "vorbis",
        CODEC_TYPE_WAVPACK => "wavpack",
        CODEC_TYPE_WMA => "wma",
        other if is_pcm(other) => "pcm",
        _ => return None,
    };
    Some(name)
}

fn is_pcm(codec: CodecType) -> bool {
    use symphonia::core::codecs::{
        CODEC_TYPE_PCM_F32LE, CODEC_TYPE_PCM_F64LE, CODEC_TYPE_PCM_S16BE, CODEC_TYPE_PCM_S16LE,
        CODEC_TYPE_PCM_S24BE, CODEC_TYPE_PCM_S24LE, CODEC_TYPE_PCM_S32BE, CODEC_TYPE_PCM_S32LE,
        CODEC_TYPE_PCM_S8, CODEC_TYPE_PCM_U8,
    };

    matches!(
        codec,
        CODEC_TYPE_PCM_F32LE
            | CODEC_TYPE_PCM_F64LE
            | CODEC_TYPE_PCM_S16BE
            | CODEC_TYPE_PCM_S16LE
            | CODEC_TYPE_PCM_S24BE
            | CODEC_TYPE_PCM_S24LE
            | CODEC_TYPE_PCM_S32BE
            | CODEC_TYPE_PCM_S32LE
            | CODEC_TYPE_PCM_S8
            | CODEC_TYPE_PCM_U8
    )
}

fn extension_label(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_else(|| "unknown".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_file_that_is_not_audio_fails_with_a_reason() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        match SymphoniaEngine.open(path) {
            Ok(_) => panic!("Cargo.toml must not open as audio"),
            Err(error) => assert!(!error.to_string().is_empty()),
        }
    }
}
