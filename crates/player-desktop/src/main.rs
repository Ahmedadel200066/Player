//! The desktop entry point.
//!
//! The window itself lives in `player-ui`, which is also built as a shared
//! library for Android. A package cannot hold both a binary and a shared
//! library and still be packaged by cargo-apk, so the desktop binary is its own
//! small package.

fn main() -> eframe::Result<()> {
    player_ui::app::desktop()
}
