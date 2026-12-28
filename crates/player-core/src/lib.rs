//! Player core: the part of the app that knows nothing about a window, a
//! codec or an operating system.
//!
//! Everything the user does arrives as a [`Command`] and everything a front
//! end has to show leaves as an [`Event`]. That single seam is what lets the
//! Windows and the Android front ends share one behaviour model instead of
//! drifting apart.

pub mod player;
pub mod settings;
pub mod watch_later;

pub use player::{Command, Event, PlaybackState, Player, PlayerError, MAX_RATE, MIN_RATE};
pub use settings::{PlaybackSettings, Settings, SettingsError, SubtitleSettings, Theme};
pub use watch_later::{WatchEntry, WatchLater, WatchLaterError};
