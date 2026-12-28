//! Text layout the player can trust with Arabic.
//!
//! egui's own text engine cannot lay out Arabic: it has no shaping, no bidi, and
//! its default fonts carry no Arabic glyphs, so a mixed line comes out mirrored
//! and boxed (measured, see `docs/ARCHITECTURE.md`). This crate is the layer
//! that does it properly:
//!
//! - shaping and bidi by `cosmic-text` (HarfBuzz-style shaping, unicode-bidi),
//! - two fonts shipped inside the app, so the same text is laid out on Windows,
//!   Android and in the tests,
//! - a CPU rasteriser, so a caption line becomes a bitmap that any front end can
//!   upload as a texture without owning a text engine.
//!
//! It knows nothing about windows, players or captions: give it a string and a
//! width, and it answers where every glyph goes.

use std::ops::Range;

use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache};

/// The Arabic font, shipped with the app.
pub const ARABIC_FONT: &[u8] = include_bytes!("../assets/NotoSansArabic-Regular.ttf");
/// The Latin font, shipped with the app so the picture does not depend on what
/// the machine happens to have installed.
pub const LATIN_FONT: &[u8] = include_bytes!("../assets/NotoSans-Regular.ttf");
/// The family the shipped Latin font registers itself under.
pub const FAMILY: &str = "Noto Sans";

/// Size and line height for one block of text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line_height: f32,
}

impl TextStyle {
    /// A style with a comfortable line height for the size.
    pub fn new(size: f32) -> Self {
        let size = size.max(1.0);
        Self {
            size,
            line_height: (size * 1.35).round(),
        }
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        Self::new(18.0)
    }
}

/// One glyph, where it is drawn and which bytes of the source it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedGlyph {
    /// The bytes of the source text this glyph covers. A ligature covers more
    /// than one character, which is how you can tell shaping happened.
    pub bytes: Range<usize>,
    pub x: f32,
    pub width: f32,
    pub right_to_left: bool,
}

/// One laid-out line.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The bytes of the source this line covers, in logical order.
    pub bytes: Range<usize>,
    /// Distance from the top of the block to this line's baseline.
    pub baseline: f32,
    pub height: f32,
    /// How wide the line actually is.
    pub width: f32,
    /// Whether the paragraph this line belongs to reads right to left.
    pub right_to_left: bool,
    pub glyphs: Vec<PlacedGlyph>,
}

/// A block of text, laid out.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub lines: Vec<Line>,
    pub width: f32,
    pub height: f32,
}

impl Layout {
    /// Whether the first line reads right to left, which is what a front end
    /// needs to align it.
    pub fn is_right_to_left(&self) -> bool {
        self.lines
            .first()
            .map(|line| line.right_to_left)
            .unwrap_or(false)
    }

    /// The glyph that covers `byte`, if any.
    pub fn glyph_at(&self, byte: usize) -> Option<&PlacedGlyph> {
        self.lines
            .iter()
            .flat_map(|line| line.glyphs.iter())
            .find(|glyph| glyph.bytes.contains(&byte))
    }
}

/// A block of text drawn into pixels: RGBA, straight alpha, transparent where
/// there is no ink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub right_to_left: bool,
}

impl TextBitmap {
    /// The box that actually has ink in it, as `(left, top, right, bottom)`.
    ///
    /// Used by the tests, and useful when a front end wants to trim a texture.
    pub fn ink_bounds(&self) -> Option<(u32, u32, u32, u32)> {
        let mut bounds: Option<(u32, u32, u32, u32)> = None;
        for y in 0..self.height {
            for x in 0..self.width {
                let alpha = self.rgba[((y * self.width + x) * 4 + 3) as usize];
                if alpha == 0 {
                    continue;
                }
                bounds = Some(match bounds {
                    None => (x, y, x, y),
                    Some((left, top, right, bottom)) => {
                        (left.min(x), top.min(y), right.max(x), bottom.max(y))
                    }
                });
            }
        }
        bounds
    }

    pub fn is_empty(&self) -> bool {
        self.rgba.chunks_exact(4).all(|pixel| pixel[3] == 0)
    }
}

/// The text layer: one font system, one rasteriser, reused between calls.
pub struct TextEngine {
    font_system: FontSystem,
    swash: SwashCache,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    /// An engine with the shipped fonts loaded on top of the system's.
    pub fn new() -> Self {
        let mut font_system = FontSystem::new();
        font_system.db_mut().load_font_data(LATIN_FONT.to_vec());
        font_system.db_mut().load_font_data(ARABIC_FONT.to_vec());
        Self {
            font_system,
            swash: SwashCache::new(),
        }
    }

    /// Lay `text` out inside `max_width` pixels.
    pub fn layout(&mut self, text: &str, style: TextStyle, max_width: f32) -> Layout {
        let mut buffer = self.buffer(text, style, max_width);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut lines = Vec::new();
        let mut width: f32 = 0.0;
        let mut height: f32 = 0.0;
        for run in buffer.layout_runs() {
            let glyphs: Vec<PlacedGlyph> = run
                .glyphs
                .iter()
                .map(|glyph| PlacedGlyph {
                    bytes: glyph.start..glyph.end,
                    x: glyph.x,
                    width: glyph.w,
                    right_to_left: run.rtl,
                })
                .collect();
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
            let start = glyphs.first().map(|glyph| glyph.bytes.start).unwrap_or(0);
            let end = glyphs.last().map(|glyph| glyph.bytes.end).unwrap_or(start);
            lines.push(Line {
                bytes: start..end,
                baseline: run.line_y,
                height: run.line_height,
                width: run.line_w,
                right_to_left: run.rtl,
                glyphs,
            });
        }

        // Glyph ranges are the surest signal of where a line starts and ends,
        // but they can stop short of the text's end; stretch the first and last
        // line to the edges of the source so a caller can slice it back out.
        if let Some(first) = lines.first_mut() {
            first.bytes.start = 0;
        }
        let count = lines.len();
        for index in 0..count {
            let next_start = lines.get(index + 1).map(|line| line.bytes.start);
            if let Some(next_start) = next_start {
                if lines[index].bytes.end < next_start {
                    lines[index].bytes.end = next_start;
                }
            } else {
                lines[index].bytes.end = text.len();
            }
        }

        Layout {
            lines,
            width,
            height,
        }
    }

    /// Draw `text` into a bitmap of exactly `max_width` by the height it needs.
    pub fn render(
        &mut self,
        text: &str,
        style: TextStyle,
        max_width: f32,
        color: [u8; 4],
    ) -> TextBitmap {
        let width = max_width.max(1.0);
        let mut buffer = self.buffer(text, style, width);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut height: f32 = style.line_height.max(1.0);
        for run in buffer.layout_runs() {
            height = height.max(run.line_top + run.line_height);
        }

        let bitmap_width = width.ceil() as u32;
        let bitmap_height = height.ceil() as u32;
        let mut rgba = vec![0u8; (bitmap_width as usize) * (bitmap_height as usize) * 4];
        let mut right_to_left = false;

        for run in buffer.layout_runs() {
            right_to_left = run.rtl;
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((0.0, run.line_y), 1.0);
                let Some(image) = self
                    .swash
                    .get_image(&mut self.font_system, physical.cache_key)
                else {
                    continue;
                };
                if image.placement.width == 0 || image.placement.height == 0 {
                    continue;
                }
                let x0 = physical.x + image.placement.left;
                let y0 = physical.y - image.placement.top;
                for (row, line) in image
                    .data
                    .chunks(image.placement.width as usize)
                    .enumerate()
                {
                    for (column, coverage) in line.iter().enumerate() {
                        let alpha = f32::from(*coverage) / 255.0 * (f32::from(color[3]) / 255.0);
                        if alpha <= 0.002 {
                            continue;
                        }
                        let x = x0 + column as i32;
                        let y = y0 + row as i32;
                        if x < 0 || y < 0 || x >= bitmap_width as i32 || y >= bitmap_height as i32 {
                            continue;
                        }
                        let index = ((y as u32 * bitmap_width + x as u32) * 4) as usize;
                        for channel in 0..3 {
                            let under = f32::from(rgba[index + channel]);
                            let over = f32::from(color[channel]) * alpha;
                            rgba[index + channel] = (over + under * (1.0 - alpha)) as u8;
                        }
                        let under_alpha = f32::from(rgba[index + 3]) / 255.0;
                        rgba[index + 3] = ((alpha + under_alpha * (1.0 - alpha)) * 255.0) as u8;
                    }
                }
            }
        }

        TextBitmap {
            width: bitmap_width,
            height: bitmap_height,
            rgba,
            right_to_left,
        }
    }

    /// Where the caret sits for `byte`, as `(x, y)` from the top left.
    ///
    /// The answer comes from the laid-out glyphs rather than from the text
    /// engine's own cursor: a right-to-left line puts the caret for the first
    /// character on the right, and that is the whole point of this crate.
    pub fn caret(
        &mut self,
        text: &str,
        style: TextStyle,
        max_width: f32,
        byte: usize,
    ) -> Option<(f32, f32)> {
        let layout = self.layout(text, style, max_width);
        let line = layout.lines.first()?;
        let byte = byte.min(text.len());
        let Some(last) = line.glyphs.last() else {
            // Nothing typed yet: the caret waits at the start of the line.
            return Some((0.0, line.baseline));
        };

        for glyph in &line.glyphs {
            if byte <= glyph.bytes.start {
                let x = if line.right_to_left {
                    glyph.x + glyph.width
                } else {
                    glyph.x
                };
                return Some((x, line.baseline));
            }
        }

        // Past the last glyph: the caret sits after it, which is the left side
        // of a right-to-left line.
        let x = if line.right_to_left {
            last.x
        } else {
            last.x + last.width
        };
        Some((x, line.baseline))
    }

    /// Which byte a click at `(x, y)` falls in front of.
    pub fn index_at(
        &mut self,
        text: &str,
        style: TextStyle,
        max_width: f32,
        x: f32,
        y: f32,
    ) -> Option<usize> {
        let layout = self.layout(text, style, max_width);
        let line = layout.lines.first()?;
        if y < 0.0 || y > layout.height.max(line.height) {
            return None;
        }

        for glyph in &line.glyphs {
            if x >= glyph.x && x <= glyph.x + glyph.width {
                let middle = glyph.x + glyph.width / 2.0;
                let before = if line.right_to_left {
                    x > middle
                } else {
                    x < middle
                };
                return Some(if before {
                    glyph.bytes.start
                } else {
                    glyph.bytes.end
                });
            }
        }

        // Outside every glyph: before the line or after it.
        let before_line = if line.right_to_left {
            x > line.width
        } else {
            x <= 0.0
        };
        Some(if before_line { 0 } else { text.len() })
    }

    fn buffer(&mut self, text: &str, style: TextStyle, max_width: f32) -> Buffer {
        let mut buffer = Buffer::new(
            &mut self.font_system,
            Metrics::new(style.size.max(1.0), style.line_height.max(1.0)),
        );
        buffer.set_size(Some(max_width.max(1.0)), None);
        buffer.set_text(
            text,
            &Attrs::new().family(Family::Name(FAMILY)),
            Shaping::Advanced,
            None,
        );
        buffer
    }
}

/// The colour a caption is drawn in by default: white, fully opaque.
pub const WHITE: [u8; 4] = [255, 255, 255, 255];

/// A colour for `TextEngine::render` from an RGB triple.
pub fn opaque(rgb: [u8; 3]) -> [u8; 4] {
    [rgb[0], rgb[1], rgb[2], 255]
}

/// Kept so the crate can be used without naming `cosmic_text`'s colour type.
pub fn color_of(rgba: [u8; 4]) -> Color {
    Color::rgba(rgba[0], rgba[1], rgba[2], rgba[3])
}
