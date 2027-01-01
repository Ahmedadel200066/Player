//! The decoder: `AMediaCodec`.
//!
//! One codec instance decodes one track. Packets go in from the extractor,
//! frames come out; the caller decides what a frame is (a picture in RGBA, or a
//! block of sound). Buffers belong to the codec, so nothing here copies more
//! than it has to.

use std::ffi::CString;

use player_media::MediaError;

use crate::ffi;

/// What came out of the decoder.
pub enum Output<'a> {
    /// A buffer holding one decoded frame or one block of sound.
    Buffer {
        index: usize,
        data: &'a [u8],
        time_us: i64,
        flags: u32,
    },
    /// The decoder has changed what it produces: read the format again.
    FormatChanged,
    /// Nothing ready yet.
    Idle,
    /// The stream is over.
    End,
}

/// A decoder for one track.
pub struct Codec {
    handle: *mut ffi::AMediaCodec,
    /// Set once the input format has been configured.
    started: bool,
}

impl Codec {
    /// Create a decoder for `mime` and configure it for `format`.
    ///
    /// No surface is given: the picture comes back as bytes, because the
    /// interface draws it itself rather than handing it to a system view.
    pub fn open(mime: &str, format: *mut ffi::AMediaFormat) -> Result<Self, MediaError> {
        let c_mime = CString::new(mime)
            .map_err(|_| MediaError::Unsupported("the codec name has a zero byte".to_owned()))?;
        let handle = unsafe { ffi::AMediaCodec_createDecoderByType(c_mime.as_ptr()) };
        if handle.is_null() {
            return Err(MediaError::Unsupported(format!(
                "this phone has no decoder for {mime}"
            )));
        }

        let status = unsafe {
            ffi::AMediaCodec_configure(handle, format, std::ptr::null_mut(), std::ptr::null_mut(), 0)
        };
        if status != ffi::AMEDIA_OK {
            unsafe { ffi::AMediaCodec_delete(handle) };
            return Err(MediaError::Unsupported(format!(
                "the decoder refused this track (status {status})"
            )));
        }

        let status = unsafe { ffi::AMediaCodec_start(handle) };
        if status != ffi::AMEDIA_OK {
            unsafe { ffi::AMediaCodec_delete(handle) };
            return Err(MediaError::Unreadable(format!(
                "the decoder would not start (status {status})"
            )));
        }

        Ok(Self {
            handle,
            started: true,
        })
    }

    /// Hand one packet to the decoder.
    pub fn queue(&mut self, data: &[u8], time_us: i64, flags: u32) -> Result<(), MediaError> {
        // A decoder may have no room for a moment; waiting is what the platform
        // expects here, and 10 ms is short enough not to be felt.
        for _ in 0..200 {
            let index = unsafe { ffi::AMediaCodec_dequeueInputBuffer(self.handle, 10_000) };
            if index < 0 {
                continue;
            }
            let mut size = 0usize;
            let buffer = unsafe { ffi::AMediaCodec_getInputBuffer(self.handle, index as usize, &mut size) };
            if buffer.is_null() || size == 0 {
                return Err(MediaError::Unreadable(
                    "the decoder gave an empty input buffer".to_owned(),
                ));
            }
            let copy = data.len().min(size);
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), buffer, copy);
                let status = ffi::AMediaCodec_queueInputBuffer(
                    self.handle,
                    index as usize,
                    0,
                    copy,
                    time_us as u64,
                    flags,
                );
                if status != ffi::AMEDIA_OK {
                    return Err(MediaError::Unreadable(format!(
                        "the decoder refused a packet (status {status})"
                    )));
                }
            }
            return Ok(());
        }
        Err(MediaError::Unreadable(
            "the decoder never made room for the next packet".to_owned(),
        ))
    }

    /// Tell the decoder the stream has ended.
    pub fn end_of_stream(&mut self) {
        if let Ok(index) = self.input_index() {
            unsafe {
                ffi::AMediaCodec_queueInputBuffer(
                    self.handle,
                    index,
                    0,
                    0,
                    0,
                    ffi::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM,
                );
            }
        }
    }

    fn input_index(&mut self) -> Result<usize, MediaError> {
        let index = unsafe { ffi::AMediaCodec_dequeueInputBuffer(self.handle, 10_000) };
        if index < 0 {
            Err(MediaError::Unreadable(
                "the decoder has no free input buffer".to_owned(),
            ))
        } else {
            Ok(index as usize)
        }
    }

    /// Take the next thing the decoder has, if anything.
    pub fn dequeue(&mut self) -> Result<Output<'_>, MediaError> {
        let mut info = ffi::AMediaCodecBufferInfo {
            offset: 0,
            size: 0,
            presentationTimeUs: 0,
            flags: 0,
        };
        let index = unsafe { ffi::AMediaCodec_dequeueOutputBuffer(self.handle, &mut info, 10_000) };
        match index {
            ffi::AMEDIACODEC_INFO_TRY_AGAIN_LATER => Ok(Output::Idle),
            ffi::AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED => Ok(Output::FormatChanged),
            ffi::AMEDIACODEC_INFO_OUTPUT_BUFFERS_CHANGED => Ok(Output::Idle),
            index if index >= 0 => {
                let index = index as usize;
                let mut size = 0usize;
                let buffer = unsafe { ffi::AMediaCodec_getOutputBuffer(self.handle, index, &mut size) };
                if buffer.is_null() {
                    unsafe { ffi::AMediaCodec_releaseOutputBuffer(self.handle, index, false) };
                    return Ok(Output::Idle);
                }
                let offset = info.offset.max(0) as usize;
                let length = info.size.max(0) as usize;
                let end = (offset + length).min(size);
                let data = unsafe { std::slice::from_raw_parts(buffer.add(offset), end - offset) };
                let flags = info.flags;
                Ok(Output::Buffer {
                    index,
                    data,
                    time_us: info.presentationTimeUs,
                    flags,
                })
            }
            other => Err(MediaError::Unreadable(format!(
                "the decoder stopped with status {other}"
            ))),
        }
    }

    /// Give a buffer back to the decoder. `render` is always false: nothing is
    /// drawn to a surface, the frame was copied out.
    pub fn release(&mut self, index: usize) {
        unsafe { ffi::AMediaCodec_releaseOutputBuffer(self.handle, index, false) };
    }

    /// The format the decoder is producing now, after a change.
    pub fn output_format(&mut self) -> Option<*mut ffi::AMediaFormat> {
        let format = unsafe { ffi::AMediaCodec_getOutputFormat(self.handle) };
        if format.is_null() {
            None
        } else {
            Some(format)
        }
    }

    /// Throw away what is queued, after a seek.
    pub fn flush(&mut self) -> Result<(), MediaError> {
        let status = unsafe { ffi::AMediaCodec_flush(self.handle) };
        if status != ffi::AMEDIA_OK {
            return Err(MediaError::Unreadable(format!(
                "the decoder could not flush (status {status})"
            )));
        }
        Ok(())
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        if self.handle.is_null() {
            return;
        }
        if self.started {
            unsafe { ffi::AMediaCodec_stop(self.handle) };
        }
        unsafe { ffi::AMediaCodec_delete(self.handle) };
    }
}
