//! A caption over a picture, drawn to a PNG.
//!
//! `cargo run -p player-overlay --example caption` writes
//! `/downloads/caption-layer.png`: two 1280x720 frames, one with an Arabic cue
//! and one with an English one, plus the cost of drawing them.

use std::time::{Duration, Instant};

use player_captions::{Cue, CueTrack};
use player_overlay::{CaptionLayer, CaptionStyle};

const ARABIC: &str = "هذا سطر ترجمة طويل شوية عشان نشوف إزاي بيتلف وأقصى عدد أسطر في الكابشن";
const ENGLISH: &str =
    "This subtitle is long enough to wrap, which is how a caption of two lines looks";

fn main() {
    let width = 1280u32;
    let height = 720u32;
    let started = Instant::now();
    let mut layer = CaptionLayer::new(CaptionStyle::default());
    println!(
        "cost: building the text engine (fonts) {:.0} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );

    // Two frames, one under the other.
    let mut sheet = image::RgbaImage::new(width, height * 2);

    let track = CueTrack::new(vec![
        Cue {
            index: 1,
            start: Duration::from_secs(1),
            end: Duration::from_secs(4),
            text: ARABIC.to_owned(),
        },
        Cue {
            index: 2,
            start: Duration::from_secs(4),
            end: Duration::from_secs(7),
            text: ENGLISH.to_owned(),
        },
    ]);

    // First frame: the Arabic cue.
    let started = Instant::now();
    let arabic = layer
        .at(&track, Duration::from_secs(2), width, height)
        .expect("an Arabic caption");
    let first_cost = started.elapsed();

    let started = Instant::now();
    let again = layer
        .at(&track, Duration::from_secs(3), width, height)
        .expect("the same caption again");
    let cached_cost = started.elapsed();
    assert_eq!(arabic, again);

    paint_frame(&mut sheet, 0, width, height);
    composite(&mut sheet, &arabic, 0);

    // Second frame: the English cue.
    let english = layer
        .at(&track, Duration::from_secs(5), width, height)
        .expect("an English caption");
    paint_frame(&mut sheet, height, width, height);
    composite(&mut sheet, &english, height);

    sheet
        .save("/downloads/caption-layer.png")
        .expect("write the picture");

    println!(
        "wrote /downloads/caption-layer.png ({}x{})",
        width,
        height * 2
    );
    println!(
        "arabic cue: {}x{} box at ({}, {}), {} line(s), direction {}",
        arabic.bitmap.width,
        arabic.bitmap.height,
        arabic.x,
        arabic.y,
        arabic.lines,
        if arabic.bitmap.right_to_left {
            "rtl"
        } else {
            "ltr"
        }
    );
    println!(
        "english cue: {}x{} box at ({}, {}), {} line(s)",
        english.bitmap.width, english.bitmap.height, english.x, english.y, english.lines
    );
    println!(
        "cost: first draw {:.2} ms, same cue again {:.2} ms",
        first_cost.as_secs_f64() * 1000.0,
        cached_cost.as_secs_f64() * 1000.0
    );

    // What a subtitle file costs over a film: one draw per new line.
    let started = Instant::now();
    let rounds = 200;
    for index in 0..rounds {
        let text = format!("{ARABIC} {index}");
        let _ = layer.render(&text, width, height);
    }
    let each = started.elapsed().as_secs_f64() * 1000.0 / f64::from(rounds);
    println!("cost: {each:.2} ms per new caption line ({rounds} lines)");

    // Where the time goes on one line: layout, drawing, trimming.
    let style = player_text::TextStyle::centered(layer.style().font_size(height));
    let mut engine = player_text::TextEngine::new();
    let text_width = layer.style().text_width(width);
    let started = Instant::now();
    for _ in 0..50 {
        let _ = engine.layout(ARABIC, style, text_width);
    }
    println!(
        "cost: layout only {:.2} ms",
        started.elapsed().as_secs_f64() * 1000.0 / 50.0
    );
    let started = Instant::now();
    for _ in 0..50 {
        let _ = engine.render(ARABIC, style, text_width, player_text::WHITE);
    }
    println!(
        "cost: layout + draw {:.2} ms",
        started.elapsed().as_secs_f64() * 1000.0 / 50.0
    );
}

/// A stand-in for a film frame: a gradient with a bright band, so the caption
/// box has something hard to sit on.
fn paint_frame(sheet: &mut image::RgbaImage, top: u32, width: u32, height: u32) {
    for y in 0..height {
        for x in 0..width {
            let across = x as f32 / width as f32;
            let down = y as f32 / height as f32;
            let bright = (1.0 - (down - 0.55).abs() * 3.0).max(0.0);
            let r = (40.0 + 180.0 * bright * across) as u8;
            let g = (50.0 + 150.0 * bright * (1.0 - across * 0.5)) as u8;
            let b = (70.0 + 90.0 * (1.0 - down)) as u8;
            sheet.put_pixel(x, top + y, image::Rgba([r, g, b, 255]));
        }
    }
}

/// Put the caption bitmap on the frame, premultiplied as it comes.
fn composite(sheet: &mut image::RgbaImage, overlay: &player_overlay::Overlay, top: u32) {
    for row in 0..overlay.bitmap.height {
        for column in 0..overlay.bitmap.width {
            let x = overlay.x + column as i32;
            let y = overlay.y + row as i32 + top as i32;
            if x < 0 || y < 0 || x >= sheet.width() as i32 || y >= sheet.height() as i32 {
                continue;
            }
            let index = ((row * overlay.bitmap.width + column) * 4) as usize;
            let alpha = f32::from(overlay.bitmap.rgba[index + 3]) / 255.0;
            let pixel = sheet.get_pixel_mut(x as u32, y as u32);
            for channel in 0..3 {
                let value = f32::from(overlay.bitmap.rgba[index + channel])
                    + f32::from(pixel[channel]) * (1.0 - alpha);
                pixel[channel] = value.min(255.0) as u8;
            }
        }
    }
}
