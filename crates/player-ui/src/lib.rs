//! The window: a palette, a layout, and the plain facts it draws.

pub mod app;
pub mod theme;
pub mod view;

/// Android's entry point: the system calls this instead of `main`, and hands
/// over the activity the window lives in.
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn android_main(app: winit::platform::android::activity::AndroidApp) {
    crate::app::android(app);
}
