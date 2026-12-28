use std::fmt;

use serde::{Deserialize, Serialize};

/// What happens when the last item in the list finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    /// Stop at the end of the list.
    #[default]
    Off,
    /// Start again from the first item.
    All,
    /// Play the same item again.
    One,
}

/// One file in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistItem {
    pub source: String,
    /// What the interface shows for this item; falls back to the file name.
    pub title: Option<String>,
}

impl PlaylistItem {
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            title: None,
        }
    }

    /// The label to show: the explicit title, or the file name.
    pub fn label(&self) -> &str {
        if let Some(title) = self.title.as_deref() {
            if !title.trim().is_empty() {
                return title;
            }
        }
        file_name(&self.source)
    }
}

fn file_name(source: &str) -> &str {
    source
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(source)
}

/// The queue of files to play.
///
/// Kept in the core, not the interface, so Windows and Android share the same
/// rules about what "next" means and what happens at the end of the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    items: Vec<PlaylistItem>,
    current: Option<usize>,
    repeat: RepeatMode,
}

impl Playlist {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a list and select the first item.
    pub fn from_sources<I, S>(sources: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut playlist = Self::new();
        for source in sources {
            playlist.push(source);
        }
        playlist.current = if playlist.items.is_empty() {
            None
        } else {
            Some(0)
        };
        playlist
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[PlaylistItem] {
        &self.items
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub fn current(&self) -> Option<&PlaylistItem> {
        self.current.and_then(|index| self.items.get(index))
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    /// Add a file to the end of the list. The first file added becomes current.
    pub fn push(&mut self, source: impl Into<String>) {
        self.items.push(PlaylistItem::new(source));
        if self.current.is_none() {
            self.current = Some(0);
        }
    }

    /// Select an item. Out-of-range indexes are refused rather than clamped,
    /// so a caller cannot silently play the wrong file.
    pub fn set_current(&mut self, index: usize) -> Result<(), PlaylistError> {
        if index >= self.items.len() {
            return Err(PlaylistError::OutOfRange {
                index,
                len: self.items.len(),
            });
        }
        self.current = Some(index);
        Ok(())
    }

    /// Move to the next item, honouring the repeat mode.
    ///
    /// Named `advance` rather than `next` so it is never mistaken for
    /// `Iterator::next`, which would suggest it yields items without moving.
    pub fn advance(&mut self) -> Option<&PlaylistItem> {
        let index = self.current?;
        match self.repeat {
            RepeatMode::One => self.current = Some(index),
            RepeatMode::All => {
                if self.items.is_empty() {
                    return None;
                }
                self.current = Some((index + 1) % self.items.len());
            }
            RepeatMode::Off => {
                if index + 1 >= self.items.len() {
                    return None;
                }
                self.current = Some(index + 1);
            }
        }
        self.current()
    }

    /// Move to the previous item. The first item has no previous one unless the
    /// list repeats.
    pub fn back(&mut self) -> Option<&PlaylistItem> {
        let index = self.current?;
        match self.repeat {
            RepeatMode::One => self.current = Some(index),
            RepeatMode::All if !self.items.is_empty() => {
                self.current = Some(if index == 0 {
                    self.items.len() - 1
                } else {
                    index - 1
                });
            }
            _ => {
                if index == 0 {
                    return None;
                }
                self.current = Some(index - 1);
            }
        }
        self.current()
    }

    /// Remove an item, keeping the selection sensible.
    pub fn remove(&mut self, index: usize) -> Result<PlaylistItem, PlaylistError> {
        if index >= self.items.len() {
            return Err(PlaylistError::OutOfRange {
                index,
                len: self.items.len(),
            });
        }
        let removed = self.items.remove(index);
        self.current = match self.current {
            None => None,
            Some(_) if self.items.is_empty() => None,
            Some(current) if current > index => Some(current - 1),
            Some(current) if current == index => Some(current.min(self.items.len() - 1)),
            Some(current) => Some(current),
        };
        Ok(removed)
    }

    /// Empty the list.
    pub fn clear(&mut self) {
        self.items.clear();
        self.current = None;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistError {
    OutOfRange { index: usize, len: usize },
}

impl fmt::Display for PlaylistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange { index, len } => {
                write!(f, "item {index} is out of range for a list of {len}")
            }
        }
    }
}

impl std::error::Error for PlaylistError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> Playlist {
        Playlist::from_sources(["a.mkv", "b.mkv", "c.mkv"])
    }

    #[test]
    fn the_first_file_added_becomes_current() {
        let playlist = list();
        assert_eq!(playlist.len(), 3);
        assert_eq!(
            playlist.current().map(|item| item.source.as_str()),
            Some("a.mkv")
        );
    }

    #[test]
    fn next_stops_at_the_end_when_the_list_does_not_repeat() {
        let mut playlist = list();
        assert_eq!(
            playlist.advance().map(|item| item.source.as_str()),
            Some("b.mkv")
        );
        assert_eq!(
            playlist.advance().map(|item| item.source.as_str()),
            Some("c.mkv")
        );
        assert!(playlist.advance().is_none());
        assert_eq!(playlist.current_index(), Some(2));
    }

    #[test]
    fn repeat_all_wraps_and_repeat_one_stays() {
        let mut playlist = list();
        playlist.set_repeat(RepeatMode::All);
        playlist.set_current(2).expect("select last");
        assert_eq!(
            playlist.advance().map(|item| item.source.as_str()),
            Some("a.mkv")
        );

        playlist.set_repeat(RepeatMode::One);
        assert_eq!(
            playlist.advance().map(|item| item.source.as_str()),
            Some("a.mkv")
        );
    }

    #[test]
    fn previous_wraps_only_when_repeating() {
        let mut playlist = list();
        assert!(playlist.back().is_none());

        playlist.set_repeat(RepeatMode::All);
        assert_eq!(
            playlist.back().map(|item| item.source.as_str()),
            Some("c.mkv")
        );
    }

    #[test]
    fn removing_the_current_item_selects_the_next_one() {
        let mut playlist = list();
        playlist.set_current(1).expect("select");
        let removed = playlist.remove(1).expect("remove");
        assert_eq!(removed.source, "b.mkv");
        assert_eq!(
            playlist.current().map(|item| item.source.as_str()),
            Some("c.mkv")
        );

        playlist.remove(1).expect("remove last");
        assert_eq!(
            playlist.current().map(|item| item.source.as_str()),
            Some("a.mkv")
        );
    }

    #[test]
    fn removing_before_the_current_item_keeps_the_same_file_selected() {
        let mut playlist = list();
        playlist.set_current(2).expect("select");
        playlist.remove(0).expect("remove");
        assert_eq!(
            playlist.current().map(|item| item.source.as_str()),
            Some("c.mkv")
        );
    }

    #[test]
    fn an_out_of_range_selection_is_refused() {
        let mut playlist = list();
        assert!(playlist.set_current(5).is_err());
        assert_eq!(playlist.current_index(), Some(0));
        assert!(playlist.remove(5).is_err());
    }

    #[test]
    fn an_empty_list_has_nothing_selected() {
        let mut playlist = Playlist::new();
        assert!(playlist.is_empty());
        assert!(playlist.current().is_none());
        assert!(playlist.advance().is_none());
        playlist.push("only.mkv");
        assert_eq!(
            playlist.current().map(|item| item.source.as_str()),
            Some("only.mkv")
        );
        playlist.clear();
        assert!(playlist.current().is_none());
    }

    #[test]
    fn the_label_falls_back_to_the_file_name() {
        let mut item = PlaylistItem::new("/media/films/Dune.mkv");
        assert_eq!(item.label(), "Dune.mkv");
        item.title = Some("Dune (2021)".to_owned());
        assert_eq!(item.label(), "Dune (2021)");
    }

    #[test]
    fn the_list_survives_a_round_trip_through_json() {
        let mut playlist = list();
        playlist.set_repeat(RepeatMode::All);
        playlist.set_current(1).expect("select");

        let text = serde_json::to_string(&playlist).expect("serialise");
        let restored: Playlist = serde_json::from_str(&text).expect("parse");
        assert_eq!(restored, playlist);
    }
}
