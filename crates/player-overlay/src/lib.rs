//! The caption layer: what a subtitle looks like on the picture.
//!
//! A caption is not just a string. It has to be laid out in the width it gets,
//! kept to two lines, cleaned of the tags subtitle files carry, put in a box so
//! it stays readable over a bright scene, and placed inside the safe area at the
//! bottom of the screen. This crate does that and hands back a bitmap plus where
//! it goes.
//!
//! The layout itself is [`player_text`], which is what makes Arabic work: the
//! line reads right to left, digits and Latin words inside it keep their own
//! direction, and the text is shaped rather than placed letter by letter.

use player_captions::CueTrack;
use player_text::{TextBitmap, TextEngine, TextStyle};

use std::time::Duration;

/// How a caption looks, as fractions of the picture so it scales with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaptionStyle {
    /// Text height as a fraction of the picture height.
    pub size_ratio: f32,
    /// Most lines on screen at once.
    pub max_lines: usize,
    /// Width the text may use, as a fraction of the picture width.
    pub width_ratio: f32,
    /// Space between the text and the bottom edge, as a fraction of the height.
    pub bottom_ratio: f32,
    /// Space around the text inside its box, in pixels.
    pub padding: u32,
    pub text: [u8; 4],
    pub background: [u8; 4],
}

impl Default for CaptionStyle {
    fn default() -> Self {
        Self {
            size_ratio: 0.052,
            max_lines: 2,
            width_ratio: 0.86,
            bottom_ratio: 0.07,
            padding: 10,
            text: [255, 255, 255, 255],
            // Dark enough to read over a bright scene, light enough to see the
            // picture behind it.
            background: [0, 0, 0, 185],
        }
    }
}

impl CaptionStyle {
    /// The font size for a picture of this height, kept inside a sane range.
    pub fn font_size(&self, height: u32) -> f32 {
        (height as f32 * self.size_ratio).clamp(14.0, 64.0)
    }

    /// The width the text may use.
    pub fn text_width(&self, width: u32) -> f32 {
        (width as f32 * self.width_ratio).max(80.0)
    }
}

/// A caption drawn and ready to be put on the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlay {
    pub bitmap: TextBitmap,
    /// Where the bitmap's top left corner goes, in picture pixels.
    pub x: i32,
    pub y: i32,
    pub lines: usize,
}

impl Overlay {
    /// Where the bitmap sits on a picture of this size.
    pub fn rect(&self, width: u32, height: u32) -> (i32, i32, i32, i32) {
        let _ = (width, height);
        (
            self.x,
            self.y,
            self.x + self.bitmap.width as i32,
            self.y + self.bitmap.height as i32,
        )
    }
}

/// The caption layer: one text engine, a style, and a small cache.
pub struct CaptionLayer {
    engine: TextEngine,
    style: CaptionStyle,
    cache: Vec<Cached>,
}

struct Cached {
    text: String,
    width: u32,
    height: u32,
    overlay: Overlay,
}

/// How many laid-out captions to keep: a subtitle file repeats itself rarely,
/// but a paused frame asks for the same line every frame.
const CACHE_LIMIT: usize = 32;

impl Default for CaptionLayer {
    fn default() -> Self {
        Self::new(CaptionStyle::default())
    }
}

impl CaptionLayer {
    pub fn new(style: CaptionStyle) -> Self {
        Self {
            engine: TextEngine::new(),
            style,
            cache: Vec::new(),
        }
    }

    pub fn style(&self) -> &CaptionStyle {
        &self.style
    }

    pub fn set_style(&mut self, style: CaptionStyle) {
        self.style = style;
        self.cache.clear();
    }

    /// The caption on screen at `position`, if the track has one.
    pub fn at(
        &mut self,
        track: &CueTrack,
        position: Duration,
        width: u32,
        height: u32,
    ) -> Option<Overlay> {
        let cue = track.active_at(position)?;
        self.render(&cue.text, width, height)
    }

    /// Draw one caption line, or `None` when there is nothing to show.
    pub fn render(&mut self, text: &str, width: u32, height: u32) -> Option<Overlay> {
        let cleaned = clean(text);
        if cleaned.is_empty() {
            return None;
        }

        if let Some(cached) = self
            .cache
            .iter()
            .find(|entry| entry.text == cleaned && entry.width == width && entry.height == height)
        {
            return Some(cached.overlay.clone());
        }

        let style = self.style;
        let font_size = style.font_size(height);
        let text_width = style.text_width(width);
        let text_style = TextStyle::centered(font_size);

        // Draw first and look at how many lines came out. Only a cue that is
        // too long pays for a second pass, which is rare.
        let mut drawn = self
            .engine
            .render(&cleaned, text_style, text_width, style.text);
        if drawn.is_empty() {
            return None;
        }

        let mut lines = drawn.lines;
        if lines > style.max_lines {
            // Too long for the box: keep the last lines, which is what a viewer
            // expects to read while the speaker is still talking.
            let layout = self.engine.layout(&cleaned, text_style, text_width);
            let keep_from = layout.lines.len().saturating_sub(style.max_lines);
            let start = layout.lines[keep_from].bytes.start;
            let shown = cleaned[start..].to_owned();
            drawn = self
                .engine
                .render(&shown, text_style, text_width, style.text);
            if drawn.is_empty() {
                return None;
            }
            lines = style.max_lines;
        }

        let boxed = drawn.cropped(style.padding, style.background);
        let x = ((width as f32 - boxed.width as f32) / 2.0).round().max(0.0) as i32;
        let margin = (height as f32 * style.bottom_ratio).round();
        let y = (height as f32 - margin - boxed.height as f32)
            .round()
            .max(0.0) as i32;

        let overlay = Overlay {
            bitmap: boxed,
            x,
            y,
            lines,
        };

        if self.cache.len() >= CACHE_LIMIT {
            self.cache.remove(0);
        }
        self.cache.push(Cached {
            text: cleaned,
            width,
            height,
            overlay: overlay.clone(),
        });

        Some(overlay)
    }
}

/// Strip what subtitle files carry and a viewer should never see: style tags,
/// override blocks, and the line breaks written as `\N`.
///
/// A `<` with no closing `>` on its line is kept as text: it is more likely a
/// comparison than a broken tag, and losing it would change the subtitle.
pub fn clean(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;

    while index < chars.len() {
        match chars[index] {
            '<' | '{' => {
                let close = if chars[index] == '<' { '>' } else { '}' };
                let mut end = index + 1;
                while end < chars.len() && chars[end] != close && chars[end] != '\n' {
                    end += 1;
                }
                if end < chars.len() && chars[end] == close {
                    index = end + 1;
                } else {
                    out.push(chars[index]);
                    index += 1;
                }
            }
            '\\' if matches!(chars.get(index + 1), Some('N') | Some('n')) => {
                out.push('\n');
                index += 2;
            }
            '\r' => index += 1,
            other => {
                out.push(other);
                index += 1;
            }
        }
    }

    // Collapse runs of spaces and trim each line.
    out.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_captions::{Cue, CueTrack};

    const ARABIC: &str = "هذا سطر ترجمة طويل شوية عشان نشوف إزاي بيتلف وأقصى عدد أسطر";

    fn layer() -> CaptionLayer {
        CaptionLayer::default()
    }

    #[test]
    fn an_empty_cue_draws_nothing() {
        let mut layer = layer();
        assert!(layer.render("", 1280, 720).is_none());
        assert!(layer.render("   ", 1280, 720).is_none());
        assert!(layer.render("<i></i>", 1280, 720).is_none());
    }

    #[test]
    fn tags_and_line_breaks_are_cleaned() {
        assert_eq!(clean("<i>مرحبا</i>"), "مرحبا");
        assert_eq!(clean("{\\an8}سطر أول\\Nسطر تاني"), "سطر أول\nسطر تاني");
        assert_eq!(clean("  lots   of   space  "), "lots of space");
        assert_eq!(clean("a < b"), "a < b", "a bare angle bracket is text");
        assert_eq!(clean("<font color=\"red\">مرحبا</font>"), "مرحبا");
    }

    #[test]
    fn a_caption_is_a_box_around_the_words_not_the_whole_width() {
        let mut layer = layer();
        let overlay = layer.render("مرحبا", 1280, 720).expect("a caption");
        assert!(
            overlay.bitmap.width < 300,
            "the box hugs the words: {} px",
            overlay.bitmap.width
        );
        assert!(overlay.bitmap.height < 80);
        // The box is centred and sits near the bottom.
        let centre = overlay.x as f32 + overlay.bitmap.width as f32 / 2.0;
        assert!((centre - 640.0).abs() <= 1.0, "centred, got {centre}");
        assert!(overlay.y > 560, "near the bottom, got {}", overlay.y);
        assert!(overlay.y + overlay.bitmap.height as i32 <= 720);
    }

    #[test]
    fn a_long_cue_keeps_two_lines() {
        let mut layer = layer();
        let long = format!("{ARABIC} {ARABIC}");
        let overlay = layer.render(&long, 1280, 720).expect("a caption");
        assert_eq!(overlay.lines, 2, "at most two lines on screen");
        let font = layer.style().font_size(720);
        let two_lines = (font * 1.35 * 2.0 + layer.style().padding as f32 * 2.0) as u32;
        assert!(
            overlay.bitmap.height <= two_lines + 4,
            "the box is about two lines tall: {} vs {two_lines}",
            overlay.bitmap.height
        );
    }

    #[test]
    fn arabic_stays_right_to_left_inside_the_box() {
        let mut layer = layer();
        let overlay = layer.render("مرحبا بالعالم", 1280, 720).expect("a caption");
        assert!(overlay.bitmap.right_to_left);
    }

    #[test]
    fn the_background_is_behind_the_text() {
        let mut layer = layer();
        let overlay = layer.render("مرحبا", 1280, 720).expect("a caption");
        // The corner is padding, so it is background and nothing else.
        let corner = &overlay.bitmap.rgba[0..4];
        assert!(corner[3] > 150, "the box is visible: {corner:?}");
        assert!(corner[0] < 40 && corner[1] < 40 && corner[2] < 40);
        // Somewhere in the middle there is white text.
        let has_white = overlay
            .bitmap
            .rgba
            .chunks_exact(4)
            .any(|pixel| pixel[0] > 200 && pixel[1] > 200 && pixel[2] > 200);
        assert!(has_white, "the text is drawn on top of the box");
    }

    #[test]
    fn a_bigger_picture_gets_bigger_text() {
        let mut layer = layer();
        let small = layer.render("مرحبا", 640, 360).expect("a caption");
        let large = layer.render("مرحبا", 1920, 1080).expect("a caption");
        assert!(
            large.bitmap.height > small.bitmap.height,
            "{} vs {}",
            large.bitmap.height,
            small.bitmap.height
        );
    }

    #[test]
    fn the_same_line_twice_comes_from_the_cache() {
        let mut layer = layer();
        let first = layer.render("مرحبا", 1280, 720).expect("a caption");
        let second = layer.render("مرحبا", 1280, 720).expect("a caption");
        assert_eq!(first, second);
        assert_eq!(layer.cache.len(), 1, "the second call reused the first");
    }

    #[test]
    fn the_track_decides_whether_a_caption_is_on_screen() {
        let mut layer = layer();
        let track = CueTrack::new(vec![Cue {
            index: 1,
            start: Duration::from_secs(2),
            end: Duration::from_secs(4),
            text: "مرحبا بالعالم".to_owned(),
        }]);

        assert!(layer
            .at(&track, Duration::from_secs(1), 1280, 720)
            .is_none());
        assert!(layer
            .at(&track, Duration::from_secs(3), 1280, 720)
            .is_some());
        assert!(layer
            .at(&track, Duration::from_secs(5), 1280, 720)
            .is_none());
    }

    #[test]
    fn the_box_never_leaves_the_picture() {
        let mut layer = layer();
        let overlay = layer
            .render(&ARABIC.repeat(3), 640, 360)
            .expect("a caption");
        let (left, top, right, bottom) = overlay.rect(640, 360);
        assert!(left >= 0 && top >= 0, "inside the top left corner");
        assert!(right <= 640, "not past the right edge: {right}");
        assert!(bottom <= 360, "not past the bottom edge: {bottom}");
    }
}
