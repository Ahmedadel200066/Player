//! Draw the window without a window, and write it as a picture.
//!
//! `cargo run --example preview --manifest-path crates/player-ui/Cargo.toml`
//! writes /downloads/ui-dark.png, /downloads/ui-light.png and an empty-state
//! picture. This is how the look is checked before anything is built or shipped.

use std::collections::HashMap;

use egui::{ColorImage, Context, Rect, TextureId};
use player_ui::theme::Mode;
use player_ui::view::{draw, Actions, Tab, ViewState};

fn main() {
    let width = 1280u32;
    let height = 800u32;

    for (mode, name, playing) in [
        (Mode::Dark, "ui-dark.png", true),
        (Mode::Light, "ui-light.png", true),
        (Mode::Dark, "ui-dark-empty.png", false),
    ] {
        let mut state = ViewState {
            mode,
            title: if playing {
                "Interstellar.2014.1080p.mkv".to_owned()
            } else {
                "Nothing open".to_owned()
            },
            subtitle: if playing {
                "1920x1080 · 23.976 fps · 5.1".to_owned()
            } else {
                "Open a file to start".to_owned()
            },
            position: if playing { 1342.0 } else { 0.0 },
            duration: if playing { 10140.0 } else { 0.0 },
            paused: !playing,
            has_picture: playing,
            playlist: vec![
                "Interstellar.2014.1080p.mkv".to_owned(),
                "Dune.Part.Two.2024.mkv".to_owned(),
                "الرسالة - 1976.mkv".to_owned(),
            ],
            subtitle_path: if playing {
                "Interstellar.ar.srt".to_owned()
            } else {
                String::new()
            },
            status: if playing {
                "Ready".to_owned()
            } else {
                "Drop a file here, or type a path and press Open".to_owned()
            },
            tab: Tab::Subtitles,
            ..ViewState::default()
        };

        let mut image = render(&mut state, width, height);
        if playing {
            // The preview has no decoder, so a stand-in frame goes into the
            // stage rectangle the view paints (16 px in, below the 56 px header,
            // left of the 312 px panel, above the 88 px control bar).
            paint_stage(&mut image, 16, 56, width - 312 - 24, height - 56 - 88);
        }
        image.save(format!("/downloads/{name}")).expect("write");
        println!("wrote /downloads/{name} ({width}x{height})");
    }
}

/// Put the stand-in frame inside the stage area of the picture.
/// A line of Egyptian Arabic, two clauses long, so the still shows what the
/// caption layer really does: shaped, right to left, wrapped, in a box.
const DEMO_CAPTION: &str = "الوقت هو اللي بيحكم كل حاجة، ومش بنقدر نرجّع اللي راح.";

fn paint_stage(canvas: &mut image::RgbaImage, x: u32, y: u32, width: u32, height: u32) {
    let demo = demo_picture();
    let [dw, dh] = demo.resolution();
    let scale = (width as f32 / dw as f32).min(height as f32 / dh as f32);
    let draw_width = (dw as f32 * scale) as u32;
    let draw_height = (dh as f32 * scale) as u32;
    let left = x + (width - draw_width) / 2;
    let top = y + (height - draw_height) / 2;
    for row in 0..draw_height {
        for column in 0..draw_width {
            let source_x = (column as f32 / scale) as usize;
            let source_y = (row as f32 / scale) as usize;
            let pixel = demo.pixels()[source_y.min(dh - 1) * dw + source_x.min(dw - 1)];
            canvas.put_pixel(
                left + column,
                top + row,
                image::Rgba([pixel.r(), pixel.g(), pixel.b(), 255]),
            );
        }
    }

    // The real caption layer, over the stand-in frame.
    let mut captions = player_overlay::CaptionLayer::default();
    if let Some(overlay) = captions.render(DEMO_CAPTION, draw_width, draw_height) {
        let bitmap = &overlay.bitmap;
        for row in 0..bitmap.height {
            for column in 0..bitmap.width {
                let at = ((row * bitmap.width + column) * 4) as usize;
                let source = &bitmap.rgba[at..at + 4];
                let alpha = f32::from(source[3]) / 255.0;
                if alpha <= 0.002 {
                    continue;
                }
                let px = left as i64 + i64::from(overlay.x) + i64::from(column);
                let py = top as i64 + i64::from(overlay.y) + i64::from(row);
                if px < 0 || py < 0 || px >= canvas.width() as i64 || py >= canvas.height() as i64 {
                    continue;
                }
                let dst = canvas.get_pixel_mut(px as u32, py as u32);
                for channel in 0..3 {
                    dst[channel] = (f32::from(source[channel]) * alpha
                        + f32::from(dst[channel]) * (1.0 - alpha))
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// A stand-in film frame: a horizon, a sun, and grain, so the still reads as a
/// player with something in it.
fn demo_picture() -> ColorImage {
    let (width, height) = (960usize, 540usize);
    let mut pixels = vec![egui::Color32::BLACK; width * height];
    for y in 0..height {
        for x in 0..width {
            let fx = x as f32 / width as f32;
            let fy = y as f32 / height as f32;
            let sky = fy < 0.62;
            let (r, g, b) = if sky {
                let t = fy / 0.62;
                (
                    (18.0 + 120.0 * t * t) as u8,
                    (26.0 + 96.0 * t * t) as u8,
                    (58.0 + 70.0 * t) as u8,
                )
            } else {
                let t = (fy - 0.62) / 0.38;
                (
                    (34.0 - 24.0 * t) as u8,
                    (26.0 - 18.0 * t) as u8,
                    (30.0 - 20.0 * t) as u8,
                )
            };
            let sun = {
                let dx = fx - 0.68;
                let dy = fy - 0.52;
                let distance = (dx * dx + dy * dy).sqrt();
                (1.0 - (distance / 0.10).min(1.0)).max(0.0)
            };
            let grain = ((x * 7 + y * 13) % 11) as f32 / 11.0 * 4.0;
            pixels[y * width + x] = egui::Color32::from_rgb(
                (r as f32 + sun * 190.0 + grain).min(255.0) as u8,
                (g as f32 + sun * 150.0 + grain).min(255.0) as u8,
                (b as f32 + sun * 90.0 + grain).min(255.0) as u8,
            );
        }
    }
    ColorImage::new([width, height], pixels)
}

fn render(state: &mut ViewState, width: u32, height: u32) -> image::RgbaImage {
    let ctx = Context::default();
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
    let mut actions = Actions::default();

    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ui| {
            draw(ui, state, &mut actions);
        },
    );

    let primitives = ctx.tessellate(output.shapes.clone(), output.pixels_per_point);

    let mut textures: HashMap<TextureId, ColorImage> = HashMap::new();
    for (id, deltas) in &output.textures_delta.set {
        for delta in deltas {
            let egui::ImageData::Color(image) = &delta.image;
            let [w, h] = image.resolution();
            let target = textures
                .entry(*id)
                .or_insert_with(|| ColorImage::filled([w, h], egui::Color32::TRANSPARENT));
            if target.resolution() != [w, h] {
                *target = ColorImage::filled([w, h], egui::Color32::TRANSPARENT);
            }
            let [ox, oy] = delta.pos.unwrap_or([0, 0]);
            for y in 0..h {
                for x in 0..w {
                    target[(ox + x, oy + y)] = image.pixels()[y * w + x];
                }
            }
        }
    }
    output.textures_delta.clear();

    let mut canvas = image::RgbaImage::new(width, height);
    for clipped in &primitives {
        let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
            continue;
        };
        let Some(texture) = textures.get(&mesh.texture_id) else {
            continue;
        };
        let [tw, th] = texture.resolution();
        let clip = clipped.clip_rect;

        for triangle in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [
                &mesh.vertices[triangle[0] as usize],
                &mesh.vertices[triangle[1] as usize],
                &mesh.vertices[triangle[2] as usize],
            ];
            let area = edge(a.pos, b.pos, c.pos);
            if area.abs() < f32::EPSILON {
                continue;
            }
            let min_x = a.pos.x.min(b.pos.x).min(c.pos.x).max(clip.min.x).floor() as i64;
            let max_x = a.pos.x.max(b.pos.x).max(c.pos.x).min(clip.max.x).ceil() as i64;
            let min_y = a.pos.y.min(b.pos.y).min(c.pos.y).max(clip.min.y).floor() as i64;
            let max_y = a.pos.y.max(b.pos.y).max(c.pos.y).min(clip.max.y).ceil() as i64;

            for y in min_y.max(0)..max_y.min(canvas.height() as i64) {
                for x in min_x.max(0)..max_x.min(canvas.width() as i64) {
                    let p = egui::Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = edge(b.pos, c.pos, p) / area;
                    let w1 = edge(c.pos, a.pos, p) / area;
                    let w2 = edge(a.pos, b.pos, p) / area;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let u = w0 * a.uv.x + w1 * b.uv.x + w2 * c.uv.x;
                    let v = w0 * a.uv.y + w1 * b.uv.y + w2 * c.uv.y;
                    let tx = ((u * tw as f32) as isize).clamp(0, tw as isize - 1) as usize;
                    let ty = ((v * th as f32) as isize).clamp(0, th as isize - 1) as usize;
                    let texel = texture.pixels()[ty * tw + tx];

                    let colour = mix(
                        mix(a.color, b.color, w1 / (w0 + w1).max(f32::EPSILON)),
                        c.color,
                        w2,
                    );
                    let alpha = f32::from(texel.a()) / 255.0 * (f32::from(colour.a()) / 255.0);
                    if alpha <= 0.002 {
                        continue;
                    }
                    let dst = canvas.get_pixel_mut(x as u32, y as u32);
                    let blend = |src: u8, dst: u8| {
                        (f32::from(src) * f32::from(texel.a()) / 255.0 * alpha
                            + f32::from(dst) * (1.0 - alpha)) as u8
                    };
                    *dst = image::Rgba([
                        blend(colour.r(), dst[0]),
                        blend(colour.g(), dst[1]),
                        blend(colour.b(), dst[2]),
                        255,
                    ]);
                }
            }
        }
    }
    canvas
}

fn edge(a: egui::Pos2, b: egui::Pos2, c: egui::Pos2) -> f32 {
    (c.x - a.x) * (b.y - a.y) - (c.y - a.y) * (b.x - a.x)
}

fn mix(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t) as u8;
    egui::Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}
