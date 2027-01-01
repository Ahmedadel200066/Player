//! The Android backend: MediaCodec decodes, AAudio plays.
//!
//! Android already has a decoder for every format a phone plays, in hardware,
//! and a sound API built for phones. Using them keeps the app small and keeps
//! the battery honest; the alternative, carrying a decoder of our own, would add
//! tens of megabytes to every install.
//!
//! What this crate does not do: read `content://` URIs. A caller with a file
//! descriptor can use [`extractor::Extractor`] directly; the path-based API is
//! what the desktop code already speaks.

pub mod audio;
pub mod codec;
pub mod color;
pub mod extractor;
pub mod ffi;
pub mod probe;
pub mod video;

pub use audio::{AaudioOutput, AndroidAudioEngine};
pub use probe::AndroidBackend;
pub use video::AndroidVideoEngine;
