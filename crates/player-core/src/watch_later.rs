use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// A position closer to the start than this is not worth remembering.
pub const MIN_REMEMBERED_POSITION: Duration = Duration::from_secs(5);
/// A position this close to the end counts as "finished", so it is forgotten
/// instead of resumed next time.
pub const FINISHED_MARGIN: Duration = Duration::from_secs(30);
/// How many files are kept before the oldest entries are dropped.
pub const MAX_ENTRIES: usize = 200;

/// Where the user stopped in one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchEntry {
    pub position_seconds: f64,
    pub duration_seconds: Option<f64>,
    /// Unix time of the last update, so the oldest entries can be dropped.
    pub updated_at_unix: u64,
}

/// Resume positions, keyed by the file path the user opened.
///
/// This is the "continue where I left off" behaviour every player needs, and
/// the reason `mpv` users end up installing scripts. It lives in the core so
/// the desktop and Android shells share one rule set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WatchLater {
    #[serde(default)]
    entries: BTreeMap<String, WatchEntry>,
}

impl WatchLater {
    /// Read the store, or an empty one when the file is missing or unreadable.
    /// A damaged store must never stop playback.
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) if !text.trim().is_empty() => serde_json::from_str(&text).unwrap_or_default(),
            _ => Self::default(),
        }
    }

    /// Write the store, creating its folder when needed.
    pub fn save(&self, path: &Path) -> Result<(), WatchLaterError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Where to resume `source`, if it was left mid-way.
    pub fn position(&self, source: &str) -> Option<Duration> {
        self.entries
            .get(source)
            .map(|entry| Duration::from_secs_f64(entry.position_seconds.max(0.0)))
    }

    /// Record where the user is in `source`.
    ///
    /// Two positions are deliberately not stored: anything in the first few
    /// seconds (nothing has been watched yet) and anything inside the last
    /// [`FINISHED_MARGIN`] (the film is over). Both would otherwise make the
    /// player resume at a place the user does not want.
    pub fn remember(
        &mut self,
        source: &str,
        position: Duration,
        duration: Option<Duration>,
        now_unix: u64,
    ) {
        if position < MIN_REMEMBERED_POSITION {
            return;
        }
        if let Some(duration) = duration {
            if duration > FINISHED_MARGIN && position + FINISHED_MARGIN >= duration {
                self.entries.remove(source);
                return;
            }
        }

        self.entries.insert(
            source.to_owned(),
            WatchEntry {
                position_seconds: position.as_secs_f64(),
                duration_seconds: duration.map(|value| value.as_secs_f64()),
                updated_at_unix: now_unix,
            },
        );
        self.prune(MAX_ENTRIES);
    }

    /// Forget one file, for example when it has been watched to the end.
    pub fn forget(&mut self, source: &str) {
        self.entries.remove(source);
    }

    /// Keep only the `keep` most recently updated entries.
    pub fn prune(&mut self, keep: usize) {
        if self.entries.len() <= keep {
            return;
        }
        let mut by_age: Vec<(String, u64)> = self
            .entries
            .iter()
            .map(|(source, entry)| (source.clone(), entry.updated_at_unix))
            .collect();
        by_age.sort_by_key(|(_, updated)| std::cmp::Reverse(*updated));

        let keep: std::collections::BTreeSet<String> = by_age
            .into_iter()
            .take(keep)
            .map(|(source, _)| source)
            .collect();
        self.entries.retain(|source, _| keep.contains(source));
    }

    /// Sources in most-recently-watched order, for a "continue watching" list.
    pub fn recent(&self, limit: usize) -> Vec<(String, Duration)> {
        let mut all: Vec<(&String, &WatchEntry)> = self.entries.iter().collect();
        all.sort_by_key(|(_, entry)| std::cmp::Reverse(entry.updated_at_unix));
        all.into_iter()
            .take(limit)
            .map(|(source, entry)| {
                (
                    source.clone(),
                    Duration::from_secs_f64(entry.position_seconds.max(0.0)),
                )
            })
            .collect()
    }
}

#[derive(Debug)]
pub enum WatchLaterError {
    Io(io::Error),
    Parse(serde_json::Error),
}

impl fmt::Display for WatchLaterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot read or write watch positions: {error}"),
            Self::Parse(error) => write!(f, "cannot parse watch positions: {error}"),
        }
    }
}

impl std::error::Error for WatchLaterError {}

impl From<io::Error> for WatchLaterError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for WatchLaterError {
    fn from(error: serde_json::Error) -> Self {
        Self::Parse(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("player-watch-{}-{name}.json", std::process::id()));
        path
    }

    #[test]
    fn a_position_in_the_middle_is_remembered_and_resumed() {
        let mut store = WatchLater::default();
        store.remember(
            "film.mkv",
            Duration::from_secs(600),
            Some(Duration::from_secs(5400)),
            1_000,
        );

        assert_eq!(store.position("film.mkv"), Some(Duration::from_secs(600)));
        assert_eq!(store.position("other.mkv"), None);
    }

    #[test]
    fn the_first_seconds_are_not_worth_remembering() {
        let mut store = WatchLater::default();
        store.remember(
            "film.mkv",
            Duration::from_secs(2),
            Some(Duration::from_secs(5400)),
            1_000,
        );
        assert!(store.is_empty());
    }

    #[test]
    fn reaching_the_end_forgets_the_entry() {
        let mut store = WatchLater::default();
        store.remember(
            "film.mkv",
            Duration::from_secs(600),
            Some(Duration::from_secs(5400)),
            1_000,
        );
        assert_eq!(store.len(), 1);

        store.remember(
            "film.mkv",
            Duration::from_secs(5390),
            Some(Duration::from_secs(5400)),
            2_000,
        );
        assert!(
            store.is_empty(),
            "a finished file must not resume near its end"
        );
    }

    #[test]
    fn the_store_survives_a_save_and_load() {
        let path = temp_path("roundtrip");
        let mut store = WatchLater::default();
        store.remember(
            "a.mkv",
            Duration::from_secs(300),
            Some(Duration::from_secs(3000)),
            10,
        );
        store.save(&path).expect("save");

        let loaded = WatchLater::load(&path);
        assert_eq!(loaded.position("a.mkv"), Some(Duration::from_secs(300)));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_damaged_store_falls_back_to_empty_instead_of_failing() {
        let path = temp_path("damaged");
        fs::write(&path, "{not json").expect("write");
        assert!(WatchLater::load(&path).is_empty());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn pruning_keeps_the_newest_entries() {
        let mut store = WatchLater::default();
        for (index, name) in ["a", "b", "c", "d"].iter().enumerate() {
            store.remember(
                name,
                Duration::from_secs(100 + index as u64),
                Some(Duration::from_secs(3_000)),
                index as u64,
            );
        }
        store.prune(2);
        assert_eq!(store.len(), 2);
        assert_eq!(store.position("a"), None);
        assert_eq!(store.position("b"), None);
        assert!(store.position("c").is_some());
        assert!(store.position("d").is_some());
    }

    #[test]
    fn recent_lists_the_last_watched_first() {
        let mut store = WatchLater::default();
        store.remember(
            "old",
            Duration::from_secs(100),
            Some(Duration::from_secs(3_000)),
            1,
        );
        store.remember(
            "new",
            Duration::from_secs(200),
            Some(Duration::from_secs(3_000)),
            2,
        );

        let recent = store.recent(2);
        assert_eq!(recent[0].0, "new");
        assert_eq!(recent[1].0, "old");
    }
}
