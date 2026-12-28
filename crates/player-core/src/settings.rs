use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Version of the settings file. Bumped when a change needs a migration, so
/// a user's settings survive updates instead of being reset.
pub const SETTINGS_VERSION: u32 = 1;

/// Everything the app remembers between runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub theme: Theme,
    pub playback: PlaybackSettings,
    pub subtitles: SubtitleSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: Theme::System,
            playback: PlaybackSettings::default(),
            subtitles: SubtitleSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackSettings {
    pub volume: f32,
    pub remember_position: bool,
    pub hardware_decoding: bool,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            remember_position: true,
            hardware_decoding: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleSettings {
    pub enabled: bool,
    pub font_size: f32,
    pub text_color: String,
    pub background_opacity: f32,
    /// Language code live captions get translated into, when translation is on.
    pub live_translation_target: Option<String>,
}

impl Default for SubtitleSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            font_size: 28.0,
            text_color: "#FFFFFFFF".to_owned(),
            background_opacity: 0.6,
            live_translation_target: None,
        }
    }
}

#[derive(Debug)]
pub enum SettingsError {
    Io(io::Error),
    Parse(serde_json::Error),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot read or write settings: {error}"),
            Self::Parse(error) => write!(f, "cannot parse settings: {error}"),
        }
    }
}

impl std::error::Error for SettingsError {}

impl From<io::Error> for SettingsError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for SettingsError {
    fn from(error: serde_json::Error) -> Self {
        Self::Parse(error)
    }
}

impl Settings {
    /// Read settings from `path`. A file that is missing, empty or from an
    /// older version is not an error: it falls back to the defaults.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path)?;
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let mut settings: Self = serde_json::from_str(&text)?;
        if settings.version > SETTINGS_VERSION {
            settings.version = SETTINGS_VERSION;
        }
        Ok(settings)
    }

    /// Write settings to `path`, creating the folder when it does not exist.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "player-settings-{}-{name}.json",
            std::process::id()
        ));
        path
    }

    #[test]
    fn defaults_are_the_documented_ones() {
        let settings = Settings::default();
        assert_eq!(settings.version, SETTINGS_VERSION);
        assert_eq!(settings.theme, Theme::System);
        assert_eq!(settings.playback.volume, 1.0);
        assert!(settings.playback.hardware_decoding);
        assert!(settings.subtitles.enabled);
        assert_eq!(settings.subtitles.live_translation_target, None);
    }

    #[test]
    fn a_missing_file_falls_back_to_defaults() {
        let path = temp_path("missing");
        let _ = fs::remove_file(&path);
        assert_eq!(Settings::load(&path).expect("load"), Settings::default());
    }

    #[test]
    fn settings_survive_a_save_and_load() {
        let path = temp_path("roundtrip");
        let settings = Settings {
            theme: Theme::Dark,
            playback: PlaybackSettings {
                volume: 0.35,
                ..PlaybackSettings::default()
            },
            subtitles: SubtitleSettings {
                live_translation_target: Some("ar".to_owned()),
                ..SubtitleSettings::default()
            },
            ..Settings::default()
        };

        settings.save(&path).expect("save");
        let loaded = Settings::load(&path).expect("load");
        assert_eq!(loaded, settings);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_keep_their_default() {
        let parsed: Settings =
            serde_json::from_str(r#"{"theme":"light","future_option":true}"#).expect("parse");
        assert_eq!(parsed.theme, Theme::Light);
        assert_eq!(parsed.version, SETTINGS_VERSION);
        assert_eq!(parsed.playback, PlaybackSettings::default());
    }

    #[test]
    fn a_newer_file_version_is_brought_back_to_this_one() {
        let path = temp_path("newer");
        fs::write(&path, r#"{"version": 99, "theme": "dark"}"#).expect("write");
        let loaded = Settings::load(&path).expect("load");
        assert_eq!(loaded.version, SETTINGS_VERSION);
        assert_eq!(loaded.theme, Theme::Dark);
        let _ = fs::remove_file(&path);
    }
}
