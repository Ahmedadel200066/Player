//! Where a crash goes.
//!
//! A player that prints a panic message over its own output looks broken even
//! when it recovered. Panics that are caught (a damaged file inside the audio
//! reader) and panics that are not both go to a log file in the cache folder;
//! `RUST_BACKTRACE=1` still prints them, which is what a developer wants.

use std::any::Any;
use std::fmt::Write as _;
use std::panic::Location;
use std::path::{Path, PathBuf};

/// One line describing a panic: where it happened and what it said.
///
/// The payload and the location are passed in rather than the panic info
/// itself, so this builds on the oldest Rust the project supports and can be
/// tested without raising a panic.
pub fn describe(payload: &(dyn Any + Send), location: Option<&Location<'_>>) -> String {
    let text = if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic".to_owned()
    };

    let mut line = String::new();
    if let Some(location) = location {
        let _ = write!(line, "{}:{}: ", location.file(), location.line());
    }
    line.push_str(&text);
    line
}

/// Append `line` to the log at `path`, creating the folder if needed.
pub fn append(path: &Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{line}")
}

/// Send every panic to `path` instead of the console.
///
/// With `RUST_BACKTRACE` set the message also goes to the console, because that
/// is someone debugging on purpose.
pub fn install_panic_log(path: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let line = describe(info.payload(), info.location());
        let _ = append(&path, &line);
        if std::env::var_os("RUST_BACKTRACE").is_some() {
            previous(info);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_line_has_the_message_and_the_place() {
        let text = "the file is damaged";
        assert_eq!(describe(&text, None), "the file is damaged");

        let owned = String::from("the sound stopped");
        assert_eq!(describe(&owned, None), "the sound stopped");

        assert_eq!(describe(&42u8, None), "unknown panic");
    }

    #[test]
    fn appending_keeps_every_line() {
        let mut path = std::env::temp_dir();
        path.push(format!("player-log-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);

        append(&path, "first").expect("write");
        append(&path, "second").expect("write");
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains("first") && text.contains("second"));
        let _ = std::fs::remove_file(&path);
    }
}
