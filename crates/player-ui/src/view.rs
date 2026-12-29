//! What the window shows.
//!
//! The layout is drawn with a palette and no widgets of its own, so the same
//! function draws the real window and the preview pictures used to look at it.
//! Everything here is presentation: the player itself is [`player_core`].

use egui::{Align2, Color32, FontId, Rect, Response, RichText, Sense, Stroke, Ui, Vec2};

use crate::theme::{Mode, Palette};

/// Everything the window needs to draw itself.
pub struct ViewState {
    pub mode: Mode,
    pub title: String,
    pub subtitle: String,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f32,
    pub speed: f32,
    pub tab: Tab,
    pub status: String,
    pub has_picture: bool,
    /// The decoded frame, uploaded by whoever owns the window.
    pub stage: Option<egui::TextureHandle>,
    pub path: String,
    pub subtitle_path: String,
    pub playlist: Vec<String>,
    pub selected: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Subtitles,
    Playlist,
    Settings,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            mode: Mode::Dark,
            title: "Nothing open".to_owned(),
            subtitle: "Open a file to start".to_owned(),
            position: 0.0,
            duration: 0.0,
            paused: true,
            volume: 0.8,
            speed: 1.0,
            tab: Tab::Subtitles,
            status: "Drop a file here, or type a path and press Open".to_owned(),
            has_picture: false,
            stage: None,
            path: String::new(),
            subtitle_path: String::new(),
            playlist: Vec::new(),
            selected: 0,
        }
    }
}

/// What the user asked for while the window was being drawn.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Actions {
    pub open: bool,
    pub toggle_play: bool,
    pub restart: bool,
    pub seek: Option<f64>,
    pub volume: Option<f32>,
    pub toggle_theme: bool,
    pub tab: Option<Tab>,
    pub load_subtitles: bool,
    pub pick_file: Option<usize>,
}

const HEADER: f32 = 56.0;
const CONTROLS: f32 = 88.0;
const SIDEBAR: f32 = 312.0;

/// Draw the whole window into `ui` and report what was clicked.
/// Where the picture sits, in window coordinates.
///
/// The caller needs this to put a caption over the picture: the caption is laid
/// out in picture pixels and scaled into whatever rectangle the picture got.
pub fn stage_rect(ui: &Ui) -> Rect {
    let body = Rect::from_min_max(
        egui::pos2(ui.max_rect().min.x, ui.max_rect().min.y + HEADER),
        egui::pos2(ui.max_rect().max.x, ui.max_rect().max.y - CONTROLS),
    );
    Rect::from_min_max(
        body.min + Vec2::new(16.0, 0.0),
        egui::pos2(body.max.x - SIDEBAR - 8.0, body.max.y),
    )
}

pub fn draw(ui: &mut Ui, state: &mut ViewState, actions: &mut Actions) {
    let palette = Palette::of(state.mode);
    ui.painter().rect_filled(ui.max_rect(), 0.0, palette.canvas);

    header(ui, state, actions, &palette);

    let body = Rect::from_min_max(
        egui::pos2(ui.max_rect().min.x, ui.max_rect().min.y + HEADER),
        egui::pos2(ui.max_rect().max.x, ui.max_rect().max.y - CONTROLS),
    );
    let stage = stage_rect(ui);
    let sidebar = Rect::from_min_max(
        egui::pos2(body.max.x - SIDEBAR, body.min.y),
        egui::pos2(body.max.x - 16.0, body.max.y),
    );

    stage_view(ui, state, &palette, stage);
    side_panel(ui, state, actions, &palette, sidebar);
    controls(ui, state, actions, &palette);
}

fn header(ui: &mut Ui, state: &mut ViewState, actions: &mut Actions, palette: &Palette) {
    let rect = Rect::from_min_size(ui.max_rect().min, Vec2::new(ui.max_rect().width(), HEADER));
    ui.painter().rect_filled(rect, 0.0, palette.surface);
    ui.painter().hline(
        rect.x_range(),
        rect.max.y - 0.5,
        Stroke::new(1.0, palette.line),
    );

    // The mark: a rounded square with the accent, and the letter inside.
    let mark = Rect::from_center_size(
        egui::pos2(rect.min.x + 34.0, rect.center().y),
        Vec2::splat(30.0),
    );
    ui.painter()
        .rect_filled(mark, palette.round(9), palette.accent);
    ui.painter().text(
        mark.center(),
        Align2::CENTER_CENTER,
        "P",
        FontId::proportional(18.0),
        palette.on_accent(),
    );

    ui.painter().text(
        egui::pos2(mark.max.x + 12.0, rect.center().y - 9.0),
        Align2::LEFT_CENTER,
        "Player",
        FontId::proportional(17.0),
        palette.text_strong,
    );
    ui.painter().text(
        egui::pos2(mark.max.x + 12.0, rect.center().y + 10.0),
        Align2::LEFT_CENTER,
        &state.title,
        FontId::proportional(12.0),
        palette.text_muted,
    );

    // Right side: the path field, Open, and the theme switch.
    let mut x = rect.max.x - 16.0;
    let theme_label = if state.mode == Mode::Dark {
        "Light"
    } else {
        "Dark"
    };
    let theme_rect =
        Rect::from_center_size(egui::pos2(x - 34.0, rect.center().y), Vec2::new(68.0, 30.0));
    if pill(ui, theme_rect, theme_label, palette, false) {
        actions.toggle_theme = true;
        state.mode = match state.mode {
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::Dark,
        };
    }
    x -= 68.0 + 10.0;

    let open_rect =
        Rect::from_center_size(egui::pos2(x - 40.0, rect.center().y), Vec2::new(80.0, 30.0));
    if pill(ui, open_rect, "Open", palette, true) {
        actions.open = true;
    }
    x -= 80.0 + 12.0;

    let field = Rect::from_min_max(
        egui::pos2(
            (mark.max.x + 220.0).max(rect.min.x + 300.0),
            rect.center().y - 15.0,
        ),
        egui::pos2(x, rect.center().y + 15.0),
    );
    let path = edit_field(ui, field, &mut state.path, "Path to a video file", palette);
    if path.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
        actions.open = true;
    }
}

/// A text field drawn to match the window: the box is painted here, the
/// editing is egui's own, so typing, selection and paste all work.
fn edit_field(
    ui: &mut Ui,
    rect: Rect,
    text: &mut String,
    hint: &str,
    palette: &Palette,
) -> Response {
    ui.painter().rect(
        rect,
        palette.round(8),
        palette.raised,
        palette.hairline(),
        palette.inside(),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(11.0, 5.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let response = child.add(
        egui::TextEdit::singleline(text)
            .frame(egui::Frame::NONE)
            .desired_width(rect.width() - 22.0)
            .font(FontId::proportional(12.5))
            .text_color(palette.text),
    );
    // The placeholder is painted here rather than handed to egui, which would
    // draw it in its own grey and not in this theme's.
    if text.is_empty() {
        ui.painter().text(
            egui::pos2(rect.min.x + 11.0, rect.center().y),
            Align2::LEFT_CENTER,
            hint,
            FontId::proportional(12.5),
            palette.text_muted,
        );
    }
    response
}

fn stage_view(ui: &mut Ui, state: &ViewState, palette: &Palette, rect: Rect) {
    ui.painter()
        .rect_filled(rect, palette.round(12), palette.stage);
    ui.painter().rect_stroke(
        rect,
        palette.round(12),
        Stroke::new(1.0, palette.line),
        palette.inside(),
    );

    if let Some(texture) = &state.stage {
        let size = texture.resolution_vec2();
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        let target = Rect::from_center_size(rect.center(), size * scale);
        ui.painter().image(
            texture.id(),
            target,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        // The picture is a rectangle and the stage is rounded, so the corners
        // are cut back to the stage's radius. Each corner circle covers exactly
        // what the rounded rect leaves out, and it is painted in the page
        // colour, so nothing outside the stage changes.
        let radius = palette.round(12);
        let radius = radius.nw as f32;
        for corner in [
            rect.left_top(),
            rect.right_top(),
            rect.left_bottom(),
            rect.right_bottom(),
        ] {
            ui.painter().circle_filled(corner, radius, palette.canvas);
        }
        // Put the hairline back on top of the mask.
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, palette.line),
            palette.inside(),
        );
    } else if !state.has_picture {
        // Lift the empty stage off the window background so it reads as a surface.
        let lift = mix(
            palette.stage,
            palette.line,
            if state.mode == Mode::Dark { 0.35 } else { 0.5 },
        );
        ui.painter()
            .rect_filled(rect.shrink(1.0), palette.round(11), lift);
        let centre = rect.center();
        // A quiet placeholder: a frame outline and a play mark.
        let frame = Rect::from_center_size(centre - Vec2::new(0.0, 10.0), Vec2::new(76.0, 54.0));
        ui.painter().rect_stroke(
            frame,
            palette.round(8),
            Stroke::new(1.5, palette.line),
            palette.inside(),
        );
        play_mark(
            ui,
            frame.center(),
            16.0,
            if state.mode == Mode::Dark {
                palette.text_muted
            } else {
                Color32::from_rgb(120, 134, 156)
            },
        );
        ui.painter().text(
            centre + Vec2::new(0.0, 46.0),
            Align2::CENTER_CENTER,
            &state.subtitle,
            FontId::proportional(13.0),
            palette.text_muted,
        );
        ui.painter().text(
            centre + Vec2::new(0.0, 66.0),
            Align2::CENTER_CENTER,
            "or drag a video here",
            FontId::proportional(11.5),
            mix(palette.text_muted, palette.stage, 0.35),
        );
    }
}

fn side_panel(
    ui: &mut Ui,
    state: &mut ViewState,
    actions: &mut Actions,
    palette: &Palette,
    rect: Rect,
) {
    ui.painter()
        .rect_filled(rect, palette.round(12), palette.surface);
    ui.painter().rect_stroke(
        rect,
        palette.round(12),
        Stroke::new(1.0, palette.line),
        palette.inside(),
    );

    // Tabs.
    let tabs = [
        (Tab::Subtitles, "Subtitles"),
        (Tab::Playlist, "Playlist"),
        (Tab::Settings, "Settings"),
    ];
    let tab_height = 44.0;
    let width = rect.width() / tabs.len() as f32;
    for (index, (tab, label)) in tabs.iter().enumerate() {
        let tab_rect = Rect::from_min_size(
            egui::pos2(rect.min.x + index as f32 * width, rect.min.y),
            Vec2::new(width, tab_height),
        );
        let selected = state.tab == *tab;
        if selected {
            ui.painter().rect_filled(
                tab_rect.shrink2(Vec2::new(6.0, 8.0)),
                palette.round(8),
                palette.raised,
            );
        }
        ui.painter().text(
            tab_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(12.5),
            if selected {
                palette.text_strong
            } else {
                palette.text_muted
            },
        );
        if ui
            .interact(tab_rect, ui.scope_id().with(("tab", index)), Sense::click())
            .clicked()
        {
            state.tab = *tab;
            actions.tab = Some(*tab);
        }
    }

    let inner = Rect::from_min_max(
        egui::pos2(rect.min.x + 16.0, rect.min.y + tab_height + 8.0),
        egui::pos2(rect.max.x - 16.0, rect.max.y - 16.0),
    );

    match state.tab {
        Tab::Subtitles => {
            ui.painter().text(
                inner.min,
                Align2::LEFT_TOP,
                "Subtitle file",
                FontId::proportional(12.5),
                palette.text,
            );
            let field = Rect::from_min_size(
                inner.min + Vec2::new(0.0, 22.0),
                Vec2::new(inner.width(), 30.0),
            );
            edit_field(ui, field, &mut state.subtitle_path, "file.srt", palette);
            let button = Rect::from_min_size(
                inner.min + Vec2::new(0.0, 62.0),
                Vec2::new(inner.width(), 32.0),
            );
            if pill(ui, button, "Load subtitles", palette, false) {
                actions.load_subtitles = true;
            }
            ui.painter().text(
                inner.min + Vec2::new(0.0, 110.0),
                Align2::LEFT_TOP,
                "Arabic: shaped, right to left, two lines.",
                FontId::proportional(11.5),
                palette.text_muted,
            );
        }
        Tab::Playlist => {
            if state.playlist.is_empty() {
                ui.painter().text(
                    inner.min,
                    Align2::LEFT_TOP,
                    "Nothing in the list yet.",
                    FontId::proportional(12.0),
                    palette.text_muted,
                );
            }
            for (index, name) in state.playlist.iter().enumerate() {
                let row = Rect::from_min_size(
                    inner.min + Vec2::new(0.0, index as f32 * 34.0),
                    Vec2::new(inner.width(), 30.0),
                );
                if index == state.selected {
                    ui.painter()
                        .rect_filled(row, palette.round(8), palette.accent_soft);
                }
                ui.painter().text(
                    egui::pos2(row.min.x + 10.0, row.center().y),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(12.0),
                    if index == state.selected {
                        palette.text_strong
                    } else {
                        palette.text
                    },
                );
                if ui
                    .interact(row, ui.scope_id().with(("row", index)), Sense::click())
                    .clicked()
                {
                    state.selected = index;
                    actions.pick_file = Some(index);
                }
            }
        }
        Tab::Settings => {
            ui.painter().text(
                inner.min,
                Align2::LEFT_TOP,
                "Speed",
                FontId::proportional(12.5),
                palette.text,
            );
            let speeds = [0.5f32, 1.0, 1.25, 1.5, 2.0];
            let mut x = inner.min.x;
            for speed in speeds {
                let chip =
                    Rect::from_min_size(egui::pos2(x, inner.min.y + 22.0), Vec2::new(46.0, 28.0));
                let selected = (state.speed - speed).abs() < 0.01;
                if pill(ui, chip, &format!("{speed}x"), palette, selected) {
                    state.speed = speed;
                }
                x += 50.0;
            }
            ui.painter().text(
                inner.min + Vec2::new(0.0, 74.0),
                Align2::LEFT_TOP,
                "Theme",
                FontId::proportional(12.5),
                palette.text,
            );
            ui.painter().text(
                inner.min + Vec2::new(0.0, 96.0),
                Align2::LEFT_TOP,
                if state.mode == Mode::Dark {
                    "Dark navy. Switch in the top bar."
                } else {
                    "Light paper. Switch in the top bar."
                },
                FontId::proportional(11.5),
                palette.text_muted,
            );
        }
    }
}

fn controls(ui: &mut Ui, state: &mut ViewState, actions: &mut Actions, palette: &Palette) {
    let full = ui.max_rect();
    let rect = Rect::from_min_max(egui::pos2(full.min.x, full.max.y - CONTROLS), full.max);
    ui.painter().rect_filled(rect, 0.0, palette.surface);
    ui.painter().hline(
        rect.x_range(),
        rect.min.y + 0.5,
        Stroke::new(1.0, palette.line),
    );

    // The play button: the one solid accent in the window.
    let play = Rect::from_center_size(
        egui::pos2(rect.min.x + 52.0, rect.center().y),
        Vec2::splat(46.0),
    );
    let response = ui.interact(play, ui.scope_id().with("play"), Sense::click());
    let fill = if response.hovered() {
        lighten(palette.accent)
    } else {
        palette.accent
    };
    ui.painter().circle_filled(play.center(), 23.0, fill);
    if state.paused {
        play_mark(ui, play.center(), 9.0, palette.on_accent());
    } else {
        pause_mark(ui, play.center(), 9.0, palette.on_accent());
    }
    if response.clicked() {
        actions.toggle_play = true;
        state.paused = !state.paused;
    }

    // Restart.
    let restart = Rect::from_center_size(
        egui::pos2(play.max.x + 30.0, rect.center().y),
        Vec2::splat(32.0),
    );
    if icon_button(ui, restart, palette) {
        actions.restart = true;
    }
    restart_mark(ui, restart.center(), 7.0, palette.text);

    // The seek bar.
    let bar_left = restart.max.x + 26.0;
    let bar_right = rect.max.x - 372.0;
    let bar = Rect::from_min_max(
        egui::pos2(bar_left, rect.center().y - 3.0),
        egui::pos2(bar_right.max(bar_left + 120.0), rect.center().y + 3.0),
    );
    let played = if state.duration > 0.0 {
        (state.position / state.duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    ui.painter().rect_filled(bar, 3.0, palette.raised);
    let filled = Rect::from_min_max(
        bar.min,
        egui::pos2(bar.min.x + bar.width() * played, bar.max.y),
    );
    ui.painter().rect_filled(filled, 3.0, palette.accent);
    let knob_x = bar.min.x + bar.width() * played;
    ui.painter()
        .circle_filled(egui::pos2(knob_x, bar.center().y), 6.0, palette.accent);
    ui.painter()
        .circle_filled(egui::pos2(knob_x, bar.center().y), 2.5, palette.surface);

    let seek = ui.interact(
        bar.expand2(Vec2::new(0.0, 12.0)),
        ui.scope_id().with("seek"),
        Sense::click_and_drag(),
    );
    if let Some(pointer) = seek.interact_pointer_pos() {
        if seek.dragged() || seek.clicked() {
            let ratio = ((pointer.x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
            let target = f64::from(ratio) * state.duration;
            state.position = target;
            actions.seek = Some(target);
        }
    }

    // Time, right of the bar.
    let time = format!(
        "{} / {}",
        clock(state.position),
        if state.duration > 0.0 {
            clock(state.duration)
        } else {
            "--:--".to_owned()
        }
    );
    ui.painter().text(
        egui::pos2(bar.max.x + 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        time,
        FontId::proportional(12.5),
        palette.text_muted,
    );

    // Volume, then speed.
    let volume_rect = Rect::from_center_size(
        egui::pos2(rect.max.x - 193.0, rect.center().y),
        Vec2::new(86.0, 18.0),
    );
    volume_mark(
        ui,
        egui::pos2(volume_rect.min.x - 24.0, rect.center().y),
        palette.text_muted,
    );
    let track = Rect::from_min_max(
        egui::pos2(volume_rect.min.x, rect.center().y - 2.5),
        egui::pos2(volume_rect.max.x, rect.center().y + 2.5),
    );
    ui.painter().rect_filled(track, 2.5, palette.raised);
    ui.painter().rect_filled(
        Rect::from_min_max(
            track.min,
            egui::pos2(track.min.x + track.width() * state.volume, track.max.y),
        ),
        2.5,
        palette.text,
    );
    let volume = ui.interact(
        track.expand2(Vec2::new(0.0, 10.0)),
        ui.scope_id().with("volume"),
        Sense::click_and_drag(),
    );
    if let Some(pointer) = volume.interact_pointer_pos() {
        if volume.dragged() || volume.clicked() {
            let ratio = ((pointer.x - track.min.x) / track.width()).clamp(0.0, 1.0);
            state.volume = ratio;
            actions.volume = Some(ratio);
        }
    }

    let speed = Rect::from_center_size(
        egui::pos2(rect.max.x - 104.0, rect.center().y),
        Vec2::new(52.0, 28.0),
    );
    if pill(ui, speed, &format!("{}x", state.speed), palette, false) {
        state.tab = Tab::Settings;
        actions.tab = Some(Tab::Settings);
    }

    let full_button = Rect::from_center_size(
        egui::pos2(rect.max.x - 48.0, rect.center().y),
        Vec2::splat(32.0),
    );
    if icon_button(ui, full_button, palette) {
        // The window itself is not ours to resize yet; the button is here so the
        // bar is complete, and it says so in the status line.
        state.status = "Fullscreen is not wired yet in this build".to_owned();
    }
    fullscreen_mark(ui, full_button.center(), palette.text);

    // Status line, small, under the bar's left edge.
    ui.painter().text(
        egui::pos2(rect.min.x + 100.0, rect.max.y - 11.0),
        Align2::LEFT_BOTTOM,
        &state.status,
        FontId::proportional(11.0),
        palette.text_muted,
    );
}

/// Blend two colours: `t` = 0 gives `a`, `t` = 1 gives `b`.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

/// A pill-shaped button. Returns true when clicked.
fn pill(ui: &mut Ui, rect: Rect, label: &str, palette: &Palette, filled: bool) -> bool {
    let id = ui
        .scope_id()
        .with(("pill", label, rect.min.x as i32, rect.min.y as i32));
    let response = ui.interact(rect, id, Sense::click());
    let hovered = response.hovered();
    let (fill, text) = if filled {
        (
            if hovered {
                lighten(palette.accent)
            } else {
                palette.accent
            },
            palette.on_accent(),
        )
    } else if hovered {
        (palette.raised, palette.text_strong)
    } else {
        (palette.raised, palette.text)
    };
    ui.painter().rect_filled(rect, palette.round(8), fill);
    if !filled {
        ui.painter()
            .rect_stroke(rect, palette.round(8), palette.hairline(), palette.inside());
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        text,
    );
    response.clicked()
}

fn icon_button(ui: &mut Ui, rect: Rect, palette: &Palette) -> bool {
    let id = ui
        .scope_id()
        .with(("icon", rect.min.x as i32, rect.min.y as i32));
    let response = ui.interact(rect, id, Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, palette.round(8), palette.raised);
    }
    response.clicked()
}

fn play_mark(ui: &Ui, centre: egui::Pos2, size: f32, colour: Color32) {
    let points = vec![
        egui::pos2(centre.x - size * 0.5, centre.y - size),
        egui::pos2(centre.x + size, centre.y),
        egui::pos2(centre.x - size * 0.5, centre.y + size),
    ];
    ui.painter()
        .add(egui::Shape::convex_polygon(points, colour, Stroke::NONE));
}

fn pause_mark(ui: &Ui, centre: egui::Pos2, size: f32, colour: Color32) {
    for offset in [-size * 0.45, size * 0.45] {
        let bar = Rect::from_center_size(
            egui::pos2(centre.x + offset, centre.y),
            Vec2::new(size * 0.55, size * 1.9),
        );
        ui.painter().rect_filled(bar, 1.5, colour);
    }
}

fn restart_mark(ui: &Ui, centre: egui::Pos2, size: f32, colour: Color32) {
    let points = vec![
        egui::pos2(centre.x + size * 0.6, centre.y - size),
        egui::pos2(centre.x - size * 0.8, centre.y),
        egui::pos2(centre.x + size * 0.6, centre.y + size),
    ];
    ui.painter()
        .add(egui::Shape::convex_polygon(points, colour, Stroke::NONE));
    let bar = Rect::from_center_size(
        egui::pos2(centre.x - size * 0.9, centre.y),
        Vec2::new(size * 0.28, size * 2.0),
    );
    ui.painter().rect_filled(bar, 1.0, colour);
}

fn volume_mark(ui: &Ui, centre: egui::Pos2, colour: Color32) {
    let speaker = vec![
        egui::pos2(centre.x - 7.0, centre.y - 4.0),
        egui::pos2(centre.x - 3.0, centre.y - 4.0),
        egui::pos2(centre.x + 2.0, centre.y - 8.0),
        egui::pos2(centre.x + 2.0, centre.y + 8.0),
        egui::pos2(centre.x - 3.0, centre.y + 4.0),
        egui::pos2(centre.x - 7.0, centre.y + 4.0),
    ];
    ui.painter()
        .add(egui::Shape::convex_polygon(speaker, colour, Stroke::NONE));
    for (index, radius) in [5.0f32, 9.0].iter().enumerate() {
        ui.painter().circle_stroke(
            egui::pos2(centre.x + 3.0, centre.y),
            *radius,
            Stroke::new(1.2, if index == 0 { colour } else { colour }),
        );
    }
}

fn fullscreen_mark(ui: &Ui, centre: egui::Pos2, colour: Color32) {
    let size = 6.0;
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let corner = egui::pos2(centre.x + dx * 7.0, centre.y + dy * 7.0);
        let horizontal = egui::pos2(corner.x - dx * size, corner.y);
        let vertical = egui::pos2(corner.x, corner.y - dy * size);
        ui.painter()
            .line_segment([corner, horizontal], Stroke::new(1.4, colour));
        ui.painter()
            .line_segment([corner, vertical], Stroke::new(1.4, colour));
    }
}

fn lighten(colour: Color32) -> Color32 {
    Color32::from_rgb(
        colour.r().saturating_add(24),
        colour.g().saturating_add(24),
        colour.b().saturating_add(24),
    )
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// A label in the app's own type, for callers that want one.
pub fn label(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text.into()).size(size)
}

/// A response for a painted area, so a caller can react to it.
pub fn clicked(ui: &mut Ui, rect: Rect, id: egui::Id) -> Response {
    ui.interact(rect, id, Sense::click())
}
