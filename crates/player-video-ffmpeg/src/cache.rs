//! Disk cache for timeline thumbnails.
//!
//! Generating previews costs 1-2% of the film's runtime, so it happens once and
//! is kept. The cache is keyed by the file's path, size and modification time:
//! a file that changed gets fresh previews, and an old entry is never shown for
//! a different cut.
//!
//! Layout inside the cache directory:
//! ```text
//! <key>.json          manifest: interval, size, timestamps, file stamp
//! <key>-0000.png      one PNG per thumbnail
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use player_media::MediaError;
use serde::{Deserialize, Serialize};

use crate::thumbs::{encode_png, Thumbnail, ThumbnailRequest};

/// What a cached set of previews describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub source: String,
    pub interval_ms: u64,
    pub width: u32,
    pub height: u32,
    pub pts_ms: Vec<u64>,
    /// Size of the media file when the previews were made.
    pub file_bytes: u64,
    /// Modification time of the media file, in seconds since the epoch.
    pub modified_unix: u64,
}

/// A folder of thumbnail sets.
#[derive(Debug, Clone)]
pub struct ThumbnailCache {
    dir: PathBuf,
}

impl ThumbnailCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where this source's manifest lives.
    pub fn manifest_path(&self, source: &str) -> PathBuf {
        self.dir.join(format!("{}.json", key_for(source)))
    }

    /// Whether the cache holds a set for this source made from the file as it
    /// is now.
    pub fn is_fresh(&self, source: &str) -> bool {
        let Some(manifest) = self.manifest(source) else {
            return false;
        };
        match stamp(source) {
            Some((bytes, modified)) => {
                manifest.file_bytes == bytes && manifest.modified_unix == modified
            }
            None => false,
        }
    }

    /// Write a set of thumbnails and its manifest.
    pub fn store(
        &self,
        source: &str,
        request: &ThumbnailRequest,
        thumbnails: &[Thumbnail],
    ) -> Result<usize, MediaError> {
        if thumbnails.is_empty() {
            return Ok(0);
        }
        fs::create_dir_all(&self.dir).map_err(|error| {
            MediaError::Unreadable(format!("cannot create the thumbnail cache: {error}"))
        })?;

        let key = key_for(source);
        let (file_bytes, modified_unix) = stamp(source).unwrap_or((0, 0));
        let mut written = 0usize;

        for (index, thumbnail) in thumbnails.iter().enumerate() {
            let png = encode_png(thumbnail)?;
            let path = self.dir.join(format!("{key}-{index:04}.png"));
            fs::write(&path, &png).map_err(|error| {
                MediaError::Unreadable(format!("cannot write a thumbnail: {error}"))
            })?;
            written += png.len();
        }

        let manifest = Manifest {
            source: source.to_owned(),
            interval_ms: request.interval.as_millis() as u64,
            width: thumbnails[0].width,
            height: thumbnails[0].height,
            pts_ms: thumbnails
                .iter()
                .map(|thumbnail| thumbnail.pts.as_millis() as u64)
                .collect(),
            file_bytes,
            modified_unix,
        };
        let text = serde_json::to_string_pretty(&manifest).map_err(|error| {
            MediaError::Unreadable(format!("cannot write the manifest: {error}"))
        })?;
        fs::write(self.manifest_path(source), text).map_err(|error| {
            MediaError::Unreadable(format!("cannot write the manifest: {error}"))
        })?;

        Ok(written)
    }

    /// Read a cached set back, or `None` when it is missing or damaged.
    ///
    /// A damaged cache is a cache miss, never an error: the player can always
    /// regenerate the previews.
    pub fn load(&self, source: &str) -> Option<Vec<Thumbnail>> {
        let manifest = self.manifest(source)?;
        let key = key_for(source);
        let mut thumbnails = Vec::with_capacity(manifest.pts_ms.len());

        for (index, pts) in manifest.pts_ms.iter().enumerate() {
            let path = self.dir.join(format!("{key}-{index:04}.png"));
            let bytes = fs::read(path).ok()?;
            let image =
                image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
            let rgba = image.to_rgba8();
            let (width, height) = rgba.dimensions();
            thumbnails.push(Thumbnail {
                pts: Duration::from_millis(*pts),
                width,
                height,
                rgba: rgba.into_raw(),
            });
        }

        Some(thumbnails)
    }

    /// Delete one source's cached set.
    pub fn clear(&self, source: &str) -> Result<(), MediaError> {
        let key = key_for(source);
        let _ = fs::remove_file(self.manifest_path(source));
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&format!("{key}-")) && name.ends_with(".png") {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }

    /// How much disk the cache is using.
    pub fn total_bytes(&self) -> u64 {
        self.sets().iter().map(|set| set.bytes).sum()
    }

    /// Delete the oldest sets until the cache fits in `budget` bytes.
    ///
    /// A cache with no limit grows until the disk is full, and a folder the user
    /// cannot find is the wrong place to put that. This is called after storing
    /// a new set, so the cache stays inside its budget without the player ever
    /// having to think about it during playback.
    pub fn prune(&self, budget: u64) -> Result<u64, MediaError> {
        let mut sets = self.sets();
        let mut total: u64 = sets.iter().map(|set| set.bytes).sum();
        if total <= budget {
            return Ok(0);
        }

        // Oldest first: the film watched longest ago is the one whose previews
        // are least likely to be wanted next.
        sets.sort_by(|a, b| a.oldest.cmp(&b.oldest).then_with(|| a.key.cmp(&b.key)));

        let mut freed = 0u64;
        for set in sets {
            if total <= budget {
                break;
            }
            for path in self.files_of(&set.key) {
                let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                if fs::remove_file(&path).is_ok() {
                    freed += size;
                }
            }
            total = total.saturating_sub(set.bytes);
        }
        Ok(freed)
    }

    fn manifest(&self, source: &str) -> Option<Manifest> {
        let text = fs::read_to_string(self.manifest_path(source)).ok()?;
        serde_json::from_str(&text).ok()
    }
}

/// One cached set: a manifest plus the images it names.
#[derive(Debug, Clone)]
struct CacheSet {
    key: String,
    bytes: u64,
    oldest: SystemTime,
}

impl ThumbnailCache {
    /// The sets on disk, with their size and the time the oldest file in each
    /// was written.
    fn sets(&self) -> Vec<CacheSet> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut sets: std::collections::BTreeMap<String, CacheSet> =
            std::collections::BTreeMap::new();

        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(key) = key_of_file(&name) else {
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let set = sets.entry(key.clone()).or_insert(CacheSet {
                key,
                bytes: 0,
                oldest: modified,
            });
            set.bytes += metadata.len();
            if modified < set.oldest {
                set.oldest = modified;
            }
        }

        sets.into_values().collect()
    }

    /// Every file that belongs to one set.
    fn files_of(&self, key: &str) -> Vec<PathBuf> {
        let mut files = vec![self.dir.join(format!("{key}.json"))];
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return files;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if key_of_file(&name).as_deref() == Some(key) && name.ends_with(".png") {
                files.push(entry.path());
            }
        }
        files
    }
}

/// The set a cache file belongs to: `<key>.json` or `<key>-0000.png`.
fn key_of_file(name: &str) -> Option<String> {
    if let Some(key) = name.strip_suffix(".json") {
        return Some(key.to_owned());
    }
    let stem = name.strip_suffix(".png")?;
    let (key, _) = stem.rsplit_once('-')?;
    Some(key.to_owned())
}

/// A stable key for a source path: FNV-1a, so no extra dependency is needed.
fn key_for(source: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in source.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn stamp(source: &str) -> Option<(u64, u64)> {
    let metadata = fs::metadata(source).ok()?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    Some((metadata.len(), modified))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("player-thumbs-{}-{name}", std::process::id()));
        path
    }

    fn thumbnail(pts_ms: u64, shade: u8) -> Thumbnail {
        Thumbnail {
            pts: Duration::from_millis(pts_ms),
            width: 2,
            height: 2,
            rgba: [shade, shade, shade, 255].repeat(4),
        }
    }

    #[test]
    fn a_stored_set_comes_back_the_same() {
        let dir = temp_dir("roundtrip");
        let _ = fs::remove_dir_all(&dir);
        let cache = ThumbnailCache::new(&dir);

        // Use this crate's own manifest file as the "media file" to stamp.
        let media = dir.join("media.bin");
        fs::create_dir_all(&dir).expect("dir");
        fs::write(&media, b"pretend video").expect("write");
        let source = media.to_string_lossy().to_string();

        let request = ThumbnailRequest {
            interval: Duration::from_millis(500),
            width: 2,
            limit: 3,
        };
        let stored = vec![thumbnail(0, 10), thumbnail(500, 20), thumbnail(1_000, 30)];
        let bytes = cache.store(&source, &request, &stored).expect("store");
        assert!(bytes > 0);

        let loaded = cache.load(&source).expect("load");
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[1].pts, Duration::from_millis(500));
        assert_eq!(loaded[2].rgba, stored[2].rgba);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_changed_file_makes_the_cache_stale() {
        let dir = temp_dir("stale");
        let _ = fs::remove_dir_all(&dir);
        let cache = ThumbnailCache::new(&dir);

        let media = dir.join("media.bin");
        fs::create_dir_all(&dir).expect("dir");
        fs::write(&media, b"pretend video").expect("write");
        let source = media.to_string_lossy().to_string();

        let request = ThumbnailRequest::default();
        cache
            .store(&source, &request, &[thumbnail(0, 5)])
            .expect("store");
        assert!(cache.is_fresh(&source));

        fs::write(&media, b"a longer pretend video").expect("rewrite");
        assert!(
            !cache.is_fresh(&source),
            "a different file must not reuse previews"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_removes_the_set() {
        let dir = temp_dir("clear");
        let _ = fs::remove_dir_all(&dir);
        let cache = ThumbnailCache::new(&dir);

        let media = dir.join("media.bin");
        fs::create_dir_all(&dir).expect("dir");
        fs::write(&media, b"pretend video").expect("write");
        let source = media.to_string_lossy().to_string();

        cache
            .store(&source, &ThumbnailRequest::default(), &[thumbnail(0, 7)])
            .expect("store");
        assert!(cache.load(&source).is_some());

        cache.clear(&source).expect("clear");
        assert!(cache.load(&source).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pruning_deletes_the_oldest_sets_until_the_budget_fits() {
        let dir = temp_dir("prune");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let cache = ThumbnailCache::new(&dir);

        let old_media = dir.join("old.bin");
        let new_media = dir.join("new.bin");
        fs::write(&old_media, b"old").expect("write");
        let old = old_media.to_string_lossy().to_string();
        cache
            .store(&old, &ThumbnailRequest::default(), &[thumbnail(0, 1)])
            .expect("store the old set");

        // Make the second set clearly newer than the first.
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&new_media, b"new").expect("write");
        let new = new_media.to_string_lossy().to_string();
        cache
            .store(&new, &ThumbnailRequest::default(), &[thumbnail(0, 2)])
            .expect("store the new set");

        let total = cache.total_bytes();
        assert!(total > 0);

        // Budget just enough for one set: the older one goes.
        let freed = cache.prune(total / 2).expect("prune");
        assert!(freed > 0, "pruning must report what it freed");
        assert!(cache.load(&old).is_none(), "the old set was pruned");
        assert!(cache.load(&new).is_some(), "the new set stayed");
        assert!(cache.total_bytes() <= total / 2);
    }

    #[test]
    fn pruning_under_budget_touches_nothing() {
        let dir = temp_dir("prune-roomy");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let cache = ThumbnailCache::new(&dir);

        let media = dir.join("media.bin");
        fs::write(&media, b"pretend video").expect("write");
        let source = media.to_string_lossy().to_string();
        cache
            .store(&source, &ThumbnailRequest::default(), &[thumbnail(0, 3)])
            .expect("store");

        let before = cache.total_bytes();
        let freed = cache.prune(before + 1024).expect("prune");
        assert_eq!(freed, 0);
        assert_eq!(cache.total_bytes(), before);
        assert!(cache.load(&source).is_some());
    }

    #[test]
    fn a_cache_file_name_maps_back_to_its_set() {
        assert_eq!(key_of_file("abc.json").as_deref(), Some("abc"));
        assert_eq!(key_of_file("abc-0007.png").as_deref(), Some("abc"));
        assert_eq!(key_of_file("notes.txt"), None);
    }

    #[test]
    fn a_missing_cache_is_a_miss_not_an_error() {
        let cache = ThumbnailCache::new(temp_dir("missing"));
        assert!(cache.load("/nowhere/film.mkv").is_none());
        assert!(!cache.is_fresh("/nowhere/film.mkv"));
    }
}
