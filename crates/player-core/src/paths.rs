use std::path::PathBuf;

/// Where the app keeps its files on this machine.
///
/// Settings and the thumbnail cache go in different folders on purpose: a cache
/// may be deleted at any time without losing a preference, and backup tools
/// should not have to copy a folder of previews.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub config: PathBuf,
    pub cache: PathBuf,
}

/// The three families of layout this app supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    /// The platform this build runs on.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// The folders for `app` on the machine this is running on.
pub fn for_app(app: &str) -> Paths {
    from_env(app, Platform::current(), |key| std::env::var(key).ok())
}

/// The folders for `app`, with the environment passed in so the rules can be
/// tested for every platform on one machine.
pub fn from_env(app: &str, platform: Platform, env: impl Fn(&str) -> Option<String>) -> Paths {
    let home = env("HOME").or_else(|| env("USERPROFILE"));

    let join = |base: PathBuf, leaf: &str| base.join(leaf);

    match platform {
        Platform::Windows => {
            let roaming = env("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| fallback(home.as_deref()));
            let local = env("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| roaming.clone());
            Paths {
                config: join(roaming, app),
                cache: join(local, app),
            }
        }
        Platform::MacOs => {
            let home = home.map(PathBuf::from).unwrap_or_else(|| fallback(None));
            Paths {
                config: home.join("Library").join("Application Support").join(app),
                cache: home.join("Library").join("Caches").join(app),
            }
        }
        Platform::Linux => {
            let home = home.map(PathBuf::from).unwrap_or_else(|| fallback(None));
            let config_base = env("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".config"));
            let cache_base = env("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".cache"));
            Paths {
                config: join(config_base, app),
                cache: join(cache_base, app),
            }
        }
    }
}

fn fallback(home: Option<&str>) -> PathBuf {
    home.map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Paths {
    /// Where the settings file lives.
    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    /// Where the resume positions live.
    pub fn watch_later_file(&self) -> PathBuf {
        self.config.join("watch-later.json")
    }

    /// Where timeline thumbnails are cached.
    pub fn thumbnail_dir(&self) -> PathBuf {
        self.cache.join("thumbnails")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn windows_uses_roaming_for_config_and_local_for_cache() {
        let paths = from_env(
            "player",
            Platform::Windows,
            env_of(&[
                ("APPDATA", "C:\\Users\\me\\AppData\\Roaming"),
                ("LOCALAPPDATA", "C:\\Users\\me\\AppData\\Local"),
            ]),
        );
        // Built on whichever machine runs the test, so compare the pieces
        // rather than the separators.
        let config = paths.config.to_string_lossy().replace('\\', "/");
        let cache = paths.cache.to_string_lossy().replace('\\', "/");
        assert!(config.ends_with("Roaming/player"), "{config}");
        assert!(cache.ends_with("Local/player"), "{cache}");
    }

    #[test]
    fn linux_follows_the_xdg_variables() {
        let paths = from_env(
            "player",
            Platform::Linux,
            env_of(&[
                ("XDG_CONFIG_HOME", "/home/me/.config-custom"),
                ("XDG_CACHE_HOME", "/home/me/.cache-custom"),
            ]),
        );
        assert_eq!(
            paths.config,
            PathBuf::from("/home/me/.config-custom/player")
        );
        assert_eq!(paths.cache, PathBuf::from("/home/me/.cache-custom/player"));
    }

    #[test]
    fn linux_falls_back_to_the_home_defaults() {
        let paths = from_env("player", Platform::Linux, env_of(&[("HOME", "/home/me")]));
        assert_eq!(paths.config, PathBuf::from("/home/me/.config/player"));
        assert_eq!(paths.cache, PathBuf::from("/home/me/.cache/player"));
    }

    #[test]
    fn macos_uses_the_library_folders() {
        let paths = from_env("player", Platform::MacOs, env_of(&[("HOME", "/Users/me")]));
        assert_eq!(
            paths.config,
            PathBuf::from("/Users/me/Library/Application Support/player")
        );
        assert_eq!(
            paths.cache,
            PathBuf::from("/Users/me/Library/Caches/player")
        );
    }

    #[test]
    fn the_file_names_are_what_the_rest_of_the_app_expects() {
        let paths = for_app("player");
        assert!(paths.settings_file().ends_with("settings.json"));
        assert!(paths.watch_later_file().ends_with("watch-later.json"));
        assert!(paths.thumbnail_dir().ends_with("thumbnails"));
    }

    #[test]
    fn a_machine_with_no_environment_still_gets_a_folder() {
        let paths = from_env("player", Platform::Linux, |_| None);
        assert!(paths.config.ends_with("player"));
        assert!(paths.cache.ends_with("player"));
    }
}
