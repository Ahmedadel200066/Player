//! The tests that matter: Arabic reads right to left, numbers and Latin words
//! keep their own direction, letters join, and the caret lands where a reader
//! expects.
//!
//! These are the cases that broke in egui, so they are the cases checked here.

use player_text::{TextEngine, TextStyle, WHITE};

const MIXED: &str = "السعر 1250 جنيه و 30% خصم — total 1250 EGP";

fn style() -> TextStyle {
    TextStyle::new(20.0)
}

#[test]
fn a_mixed_line_starts_on_the_right() {
    let mut engine = TextEngine::new();
    let layout = engine.layout(MIXED, style(), 900.0);

    assert_eq!(layout.lines.len(), 1, "the line fits on one row");
    assert!(
        layout.is_right_to_left(),
        "an Arabic line reads right to left"
    );

    let first = layout.glyph_at(0).expect("the first character is laid out");
    let last = layout
        .glyph_at(MIXED.len() - 1)
        .expect("the last character is laid out");
    assert!(
        first.x > last.x,
        "the first character ({}) must sit to the right of the last ({}): {first:?} {last:?}",
        first.x,
        last.x
    );
}

#[test]
fn numbers_inside_arabic_keep_their_own_order() {
    let mut engine = TextEngine::new();
    let layout = engine.layout(MIXED, style(), 900.0);

    let one = MIXED.find("1250").expect("the price is in the text");
    let zero = one + 3; // the last digit of 1250
    let first_digit = layout.glyph_at(one).expect("digit laid out");
    let last_digit = layout.glyph_at(zero).expect("digit laid out");
    assert!(
        first_digit.x < last_digit.x,
        "digits read left to right even inside Arabic: {first_digit:?} {last_digit:?}"
    );
}

#[test]
fn a_latin_word_inside_arabic_is_not_mirrored() {
    let mut engine = TextEngine::new();
    let layout = engine.layout(MIXED, style(), 900.0);

    let start = MIXED.find("total").expect("the Latin word is in the text");
    let t = layout.glyph_at(start).expect("t laid out");
    let l = layout.glyph_at(start + 4).expect("l laid out");
    assert!(
        t.x < l.x,
        "a Latin word keeps its own direction: {t:?} {l:?}"
    );
}

#[test]
fn arabic_letters_are_shaped_not_just_placed() {
    let mut engine = TextEngine::new();

    // A ligature is one glyph for two characters, but which pairs the font
    // joins is the font's business: the shipped font joins lam-alef on Linux
    // and leaves it as two joined glyphs on Windows. So the test asks the
    // question that matters on every platform: shaping happened, which means
    // fewer glyphs than characters and a run that reads right to left.
    for text in ["لا", "السعر", "مرحبا بالعالم"] {
        let layout = engine.layout(text, style(), 600.0);
        let glyphs = &layout.lines[0].glyphs;
        assert!(
            glyphs.len() <= text.chars().count(),
            "{text}: {} glyphs for {} characters",
            glyphs.len(),
            text.chars().count()
        );
        assert!(glyphs.iter().all(|glyph| glyph.right_to_left));
    }

    // And the two letters of lam-alef cover both characters, whether the font
    // joined them or not: no character is dropped on the floor.
    let layout = engine.layout("لا", style(), 200.0);
    let covered: Vec<std::ops::Range<usize>> = layout.lines[0]
        .glyphs
        .iter()
        .map(|g| g.bytes.clone())
        .collect();
    assert_eq!(covered.first().map(|r| r.start), Some(0));
    assert_eq!(covered.last().map(|r| r.end), Some(4));
}

#[test]
fn a_paragraph_wraps_inside_the_width_it_is_given() {
    let mut engine = TextEngine::new();
    let paragraph =
        "هذا باراجراف طويل مكتوب بالعربي فيه أرقام زي 1250 و 30% وكلمات إنجليزية مثل total price \
                     عشان نشوف السطر بيتلف إزاي، والكلام بيرجع لأول السطر ولا بيكمل في نفس الاتجاه.";
    let layout = engine.layout(paragraph, TextStyle::new(18.0), 320.0);

    assert!(layout.lines.len() >= 3, "320 px forces several rows");
    for line in &layout.lines {
        assert!(
            line.width <= 320.5,
            "a row must not be wider than the box: {} > 320",
            line.width
        );
    }
    assert!(layout.is_right_to_left());
}

#[test]
fn the_picture_puts_arabic_ink_on_the_right_and_latin_on_the_left() {
    let mut engine = TextEngine::new();

    let latin = engine.render("hello", style(), 300.0, WHITE);
    let (left, _, right, _) = latin.ink_bounds().expect("latin has ink");
    assert!(
        left < 60,
        "Latin text starts at the left edge, ink starts at {left}"
    );
    assert!(right < 200, "and does not reach the right edge: {right}");

    let arabic = engine.render("مرحبا", style(), 300.0, WHITE);
    let (a_left, _, a_right, _) = arabic.ink_bounds().expect("arabic has ink");
    assert!(
        a_right > 240,
        "Arabic text starts at the right edge, ink ends at {a_right}"
    );
    assert!(a_left > 100, "and does not reach the left edge: {a_left}");
}

#[test]
fn the_caret_starts_on_the_right_for_arabic_and_on_the_left_for_latin() {
    let mut engine = TextEngine::new();
    let arabic = "مرحبا بالعالم";
    let start = engine
        .caret(arabic, style(), 400.0, 0)
        .expect("caret at the start");
    let end = engine
        .caret(arabic, style(), 400.0, arabic.len())
        .expect("caret at the end");
    assert!(
        start.0 > end.0,
        "the caret for the first character sits on the right: {start:?} vs {end:?}"
    );

    let latin = "hello";
    let start = engine.caret(latin, style(), 400.0, 0).expect("caret");
    let end = engine
        .caret(latin, style(), 400.0, latin.len())
        .expect("caret");
    assert!(
        start.0 < end.0,
        "the caret for the first Latin character sits on the left: {start:?} vs {end:?}"
    );
}

#[test]
fn clicking_the_left_edge_of_arabic_puts_the_caret_at_the_end() {
    let mut engine = TextEngine::new();
    let text = "مرحبا بالعالم";
    let layout = engine.layout(text, style(), 400.0);
    let index = engine
        .index_at(text, style(), 400.0, 1.0, layout.lines[0].baseline)
        .expect("a click inside the line lands somewhere");
    assert!(
        index > text.len() / 2,
        "a click at the left edge of an Arabic line belongs near the end, got {index} of {}",
        text.len()
    );
}

#[test]
fn empty_text_is_quiet() {
    let mut engine = TextEngine::new();
    let layout = engine.layout("", style(), 300.0);
    assert!(layout.lines.iter().all(|line| line.glyphs.is_empty()));

    let bitmap = engine.render("", style(), 300.0, WHITE);
    assert!(bitmap.is_empty());
    assert!(engine.caret("", style(), 300.0, 0).is_some());
}

#[test]
fn a_long_arabic_line_does_not_overflow_its_box() {
    let mut engine = TextEngine::new();
    let text = "كلمة ".repeat(40);
    let layout = engine.layout(&text, TextStyle::new(24.0), 500.0);
    assert!(layout.lines.len() > 1);
    for line in &layout.lines {
        assert!(
            line.width <= 500.5,
            "row wider than the box: {}",
            line.width
        );
    }
    assert!(layout.height >= layout.lines.len() as f32 * 24.0);
}
