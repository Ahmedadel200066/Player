//! Draw the three Arabic cases to a PNG, with no window and no GPU.
//!
//! `cargo run -p player-text --example render` writes `/tmp/player-text.png`
//! (or the path in `PLAYER_TEXT_OUT`). It is the quickest way to look at the
//! text layer after a change.

use player_text::{opaque, TextEngine, TextStyle};

const MIXED: &str = "السعر 1250 جنيه و 30% خصم — total 1250 EGP";
const PARAGRAPH: &str = "هذا باراجراف طويل مكتوب بالعربي فيه أرقام زي 1250 و 30% وكلمات إنجليزية مثل total price \
                         عشان نشوف السطر بيتلف إزاي، والكلام بيرجع لأول السطر ولا بيكمل في نفس الاتجاه.";
const TYPED: &str = "مرحبا بالعالم 42 hello";

fn main() {
    let mut engine = TextEngine::new();
    let width = 760u32;
    let height = 460u32;
    let background = [16u8, 18, 24];
    let mut canvas = image::RgbaImage::from_pixel(
        width,
        height,
        image::Rgba([background[0], background[1], background[2], 255]),
    );

    let mut y = 16u32;

    // A line of Arabic with numbers and Latin inside it.
    let line = engine.render(MIXED, TextStyle::new(22.0), 720.0, opaque([255, 255, 255]));
    blit(&mut canvas, &line, 16, y);
    y += 44;

    // A paragraph wrapped in 320 pixels.
    let paragraph = engine.render(
        PARAGRAPH,
        TextStyle::new(18.0),
        320.0,
        opaque([255, 255, 255]),
    );
    blit(&mut canvas, &paragraph, 16, y);
    y += paragraph.height + 24;

    // A typed line with its caret at the end.
    let typed = engine.render(TYPED, TextStyle::new(22.0), 420.0, opaque([255, 255, 255]));
    blit(&mut canvas, &typed, 16, y);
    if let Some((caret_x, _)) = engine.caret(TYPED, TextStyle::new(22.0), 420.0, TYPED.len()) {
        let x = 16 + caret_x.round() as u32;
        for row in y..(y + typed.height).min(height) {
            let pixel = canvas.get_pixel_mut(x, row);
            *pixel = image::Rgba([120, 190, 255, 255]);
        }
    }

    let path =
        std::env::var("PLAYER_TEXT_OUT").unwrap_or_else(|_| "/tmp/player-text.png".to_owned());
    canvas.save(&path).expect("write the picture");
    println!("wrote {path} ({width}x{height})");
}

fn blit(canvas: &mut image::RgbaImage, bitmap: &player_text::TextBitmap, x: u32, y: u32) {
    for row in 0..bitmap.height {
        for column in 0..bitmap.width {
            let source = ((row * bitmap.width + column) * 4) as usize;
            let alpha = bitmap.rgba[source + 3];
            if alpha == 0 {
                continue;
            }
            let (cx, cy) = (x + column, y + row);
            if cx >= canvas.width() || cy >= canvas.height() {
                continue;
            }
            let a = f32::from(alpha) / 255.0;
            let pixel = canvas.get_pixel_mut(cx, cy);
            for channel in 0..3 {
                pixel[channel] = (f32::from(bitmap.rgba[source + channel]) * a
                    + f32::from(pixel[channel]) * (1.0 - a)) as u8;
            }
        }
    }
}
