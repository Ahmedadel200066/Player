//! The desktop entry point.
//!
//! All the window itself lives in the library, so the same code can be loaded
//! on Android as a shared library, which is how Android starts an app.

#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    player_ui::app::desktop()
}
