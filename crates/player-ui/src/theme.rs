//! The look of the app: one palette per theme, and nothing else.
//!
//! Dark and light are two designs, not one inverted: the stage stays dark in
//! both because a picture looks wrong on a white sheet, and the light theme is
//! paper rather than grey.

use egui::{Color32, CornerRadius, Stroke, StrokeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

/// Every colour the interface uses.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub mode: Mode,
    /// The page behind everything.
    pub canvas: Color32,
    /// Cards and bars that sit on the page.
    pub surface: Color32,
    /// A surface raised once more: menus, popups, the selected tab.
    pub raised: Color32,
    /// Hairlines between surfaces.
    pub line: Color32,
    /// The blue the app is built around.
    pub accent: Color32,
    /// The accent, quieter, for filled areas behind text.
    pub accent_soft: Color32,
    pub text: Color32,
    pub text_strong: Color32,
    pub text_muted: Color32,
    /// The stage the picture sits on, dark in both themes.
    pub stage: Color32,
    /// Shadow under floating panels.
    pub shadow: Color32,
}

/// The dark theme: deep navy, one blue, warm-neutral text.
pub const DARK: Palette = Palette {
    mode: Mode::Dark,
    canvas: Color32::from_rgb(9, 14, 24),
    surface: Color32::from_rgb(15, 22, 36),
    raised: Color32::from_rgb(22, 32, 50),
    line: Color32::from_rgb(32, 44, 66),
    accent: Color32::from_rgb(47, 125, 246),
    accent_soft: Color32::from_rgb(24, 46, 84),
    text: Color32::from_rgb(214, 225, 241),
    text_strong: Color32::from_rgb(240, 246, 255),
    text_muted: Color32::from_rgb(133, 152, 180),
    stage: Color32::from_rgb(4, 7, 12),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 60),
};

/// The light theme: paper and ink, with the same blue.
pub const LIGHT: Palette = Palette {
    mode: Mode::Light,
    canvas: Color32::from_rgb(244, 247, 252),
    surface: Color32::from_rgb(255, 255, 255),
    raised: Color32::from_rgb(238, 243, 250),
    line: Color32::from_rgb(220, 228, 240),
    accent: Color32::from_rgb(31, 111, 235),
    accent_soft: Color32::from_rgb(226, 238, 255),
    text: Color32::from_rgb(36, 48, 68),
    text_strong: Color32::from_rgb(14, 22, 36),
    text_muted: Color32::from_rgb(104, 120, 144),
    stage: Color32::from_rgb(12, 16, 24),
    shadow: Color32::from_rgba_premultiplied(20, 30, 50, 18),
};

impl Palette {
    pub fn of(mode: Mode) -> Self {
        match mode {
            Mode::Dark => DARK,
            Mode::Light => LIGHT,
        }
    }

    /// Text and icon colour for a filled accent area.
    pub fn on_accent(&self) -> Color32 {
        Color32::WHITE
    }

    /// The hairline stroke.
    pub fn hairline(&self) -> Stroke {
        Stroke::new(1.0, self.line)
    }

    /// Rounded corners at this radius.
    pub fn round(&self, radius: u8) -> CornerRadius {
        CornerRadius::same(radius)
    }

    /// The stroke kind a filled box wants.
    pub fn inside(&self) -> StrokeKind {
        StrokeKind::Inside
    }
}
