//! A plain window, so the engine can be tested by hand.
//!
//! This is deliberately unstyled: stock egui widgets, two themes, nothing
//! designed. It exists because the engine works and someone has to be able to
//! press play before the real interface is drawn. When the design arrives, this
//! file is replaced.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui;
use player_audio_symphonia::SymphoniaEngine;
use player_captions::{parse_srt, CueTrack};
use player_core::{Settings, Theme};
use player_ffmpeg::FfprobeBackend;
use player_media::{AudioEngine, AudioOutput, Backend, MediaError, NullOutput, OutputFormat};
use player_overlay::CaptionLayer;
use player_playback::{AudioPath, SyncPlayer, Tick};
use player_video_ffmpeg::{FfmpegVideoEngine, VideoEngine};

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([640.0, 420.0])
            .with_title("Player (test build)"),
        ..Default::default()
    };
    eframe::run_native(
        "Player (test build)",
        options,
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}

/// One decoded picture, ready to be uploaded as a texture.
struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// An open file: the decoder, the sound and the clock that ties them.
struct Session {
    sync: SyncPlayer,
    subtitle: CueTrack,
    captions: CaptionLayer,
    started: Instant,
    finished: bool,
}

/// What one step of the engine produced, worked out before touching the app.
enum Step {
    Frame(Picture, f64),
    Wait(Duration),
    Done,
    Failed(String),
}

struct App {
    settings: Settings,
    session: Option<Session>,
    picture: Option<Picture>,
    texture: Option<egui::TextureHandle>,
    caption_texture: Option<egui::TextureHandle>,
    caption_key: Option<(usize, usize, usize)>,
    path: String,
    subtitle_path: String,
    status: String,
    position: f64,
    duration: f64,
    paused: bool,
    seek_to: Option<f64>,
    engine_missing: bool,
}

impl Default for App {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            session: None,
            picture: None,
            texture: None,
            caption_texture: None,
            caption_key: None,
            path: String::new(),
            subtitle_path: String::new(),
            status: "Choose a file and press Open. This is a temporary test window.".to_owned(),
            position: 0.0,
            duration: 0.0,
            paused: false,
            seek_to: None,
            engine_missing: FfmpegVideoEngine::discover().is_none(),
        }
    }
}

impl App {
    fn open(&mut self) {
        let path = self.path.trim().to_owned();
        if path.is_empty() {
            self.status = "Type the path to a file first.".to_owned();
            return;
        }
        match self.start(&path, Duration::ZERO) {
            Ok(()) => {
                self.status = format!("Playing {path}");
                self.position = 0.0;
                self.paused = false;
                self.seek_to = None;
            }
            Err(error) => self.status = error,
        }
    }

    /// Open `path` at `from`, which is also how a seek is done.
    fn start(&mut self, path: &str, from: Duration) -> Result<(), String> {
        if !Path::new(path).exists() {
            return Err(format!("No such file: {path}"));
        }
        let engine = FfmpegVideoEngine::discover()
            .ok_or_else(|| "ffmpeg was not found. Put ffmpeg.exe next to this program.".to_owned())?;
        let probe = FfprobeBackend::discover().ok_or_else(|| {
            "ffprobe was not found. Put ffprobe.exe next to this program.".to_owned()
        })?;
        let info = probe.probe(path).map_err(|error| error.to_string())?;

        let video = engine
            .open(path, from)
            .map_err(|error| error.to_string())?;

        let mut note = String::new();
        let audio = match &info.audio {
            Some(audio_info) => {
                let format = OutputFormat {
                    sample_rate: audio_info.sample_rate.max(1),
                    channels: audio_info.channels.max(1),
                };
                match open_output(format) {
                    Ok(output) => match SymphoniaEngine.open(path) {
                        Ok(source) => Some(AudioPath { source, output }),
                        Err(error) => {
                            note = format!("picture without sound: {error}");
                            None
                        }
                    },
                    Err(error) => {
                        note = format!("no sound device: {error}");
                        None
                    }
                }
            }
            None => {
                note = "this file has no sound track".to_owned();
                None
            }
        };

        let subtitle = if self.subtitle_path.trim().is_empty() {
            CueTrack::default()
        } else {
            let text = std::fs::read_to_string(self.subtitle_path.trim())
                .map_err(|error| format!("cannot read the subtitles: {error}"))?;
            parse_srt(&text).map_err(|error| format!("subtitles: {error}"))?
        };

        if let Some(duration) = info.duration {
            self.duration = duration.as_secs_f64();
        }
        if !note.is_empty() {
            self.status = note;
        }

        self.session = Some(Session {
            sync: SyncPlayer::new(video, audio),
            subtitle,
            captions: CaptionLayer::default(),
            started: Instant::now() - from,
            finished: false,
        });
        self.picture = None;
        self.caption_key = None;
        self.position = from.as_secs_f64();
        Ok(())
    }

    /// One step of the engine, taken before the app is touched.
    fn step(&mut self) -> Step {
        let Some(session) = self.session.as_mut() else {
            return Step::Wait(Duration::from_millis(50));
        };
        if session.finished || self.paused {
            return Step::Wait(Duration::from_millis(50));
        }
        match session.sync.tick(session.started.elapsed()) {
            Ok(Tick::Frame(frame)) => Step::Frame(
                Picture {
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba,
                },
                frame.pts.as_secs_f64(),
            ),
            Ok(Tick::Wait(delay)) => Step::Wait(delay.max(Duration::from_millis(1))),
            Ok(Tick::Done) => Step::Done,
            Err(error) => Step::Failed(error.to_string()),
        }
    }

    fn advance(&mut self, ctx: &egui::Context) {
        let budget = Instant::now() + Duration::from_millis(6);
        loop {
            match self.step() {
                Step::Frame(picture, position) => {
                    self.position = position;
                    self.picture = Some(picture);
                    if Instant::now() >= budget {
                        ctx.request_repaint();
                        return;
                    }
                }
                Step::Wait(delay) => {
                    ctx.request_repaint_after(delay.min(Duration::from_millis(20)));
                    return;
                }
                Step::Done => {
                    if let Some(session) = self.session.as_mut() {
                        session.finished = true;
                    }
                    self.status = "End of file.".to_owned();
                    ctx.request_repaint();
                    return;
                }
                Step::Failed(message) => {
                    if let Some(session) = self.session.as_mut() {
                        session.finished = true;
                    }
                    self.status = format!("stopped: {message}");
                    return;
                }
            }
        }
    }

    fn apply_seek(&mut self) {
        let Some(target) = self.seek_to.take() else {
            return;
        };
        let path = self.path.trim().to_owned();
        let was_paused = self.paused;
        match self.start(&path, Duration::from_secs_f64(target)) {
            Ok(()) => {
                self.paused = was_paused;
                self.status = format!("seeked to {}", clock(target));
            }
            Err(error) => self.status = error,
        }
    }

    fn video_area(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        let (rect, _) = ui.allocate_exact_size(available, egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);

        let Some(picture) = &self.picture else {
            let message = if self.engine_missing {
                "ffmpeg was not found next to the program"
            } else {
                "no picture yet"
            };
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(16.0),
                ui.visuals().weak_text_color(),
            );
            return;
        };

        let image = egui::ColorImage::from_rgba_unmultiplied(
            [picture.width as usize, picture.height as usize],
            &picture.rgba,
        );
        match &mut self.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.texture = Some(ui.ctx().load_texture(
                    "frame",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }

        let size = egui::vec2(picture.width as f32, picture.height as f32);
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        let target = egui::Rect::from_center_size(rect.center(), size * scale);
        if let Some(texture) = &self.texture {
            ui.painter().image(
                texture.id(),
                target,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        self.draw_caption(ui, target);
    }

    /// Put the current subtitle on the picture.
    fn draw_caption(&mut self, ui: &mut egui::Ui, video: egui::Rect) {
        let position = self.position;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.subtitle.is_empty() {
            return;
        }
        let width = video.width().round().max(2.0) as u32;
        let height = video.height().round().max(2.0) as u32;
        let overlay = session.captions.at(
            &session.subtitle,
            Duration::from_secs_f64(position),
            width,
            height,
        );
        let Some(overlay) = overlay else {
            self.caption_key = None;
            return;
        };

        let key = (
            overlay.bitmap.width as usize,
            overlay.bitmap.height as usize,
            overlay.x as usize * 7919 + overlay.y as usize,
        );
        if self.caption_key != Some(key) {
            let image = egui::ColorImage::from_rgba_premultiplied(
                [overlay.bitmap.width as usize, overlay.bitmap.height as usize],
                &overlay.bitmap.rgba,
            );
            match &mut self.caption_texture {
                Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                None => {
                    self.caption_texture = Some(ui.ctx().load_texture(
                        "caption",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
            self.caption_key = Some(key);
        }

        let scale = video.width() / width as f32;
        let size = egui::vec2(
            overlay.bitmap.width as f32 * scale,
            overlay.bitmap.height as f32 * scale,
        );
        let min = egui::pos2(
            video.min.x + overlay.x as f32 * scale,
            video.min.y + overlay.y as f32 * scale,
        );
        if let Some(texture) = &self.caption_texture {
            ui.painter().image(
                texture.id(),
                egui::Rect::from_min_size(min, size),
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Open").clicked() {
                self.open();
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.path)
                    .hint_text("path to a video file")
                    .desired_width(340.0),
            );

            if ui.button(if self.paused { "Play" } else { "Pause" }).clicked() {
                self.paused = !self.paused;
                if !self.paused {
                    if let Some(session) = self.session.as_mut() {
                        session.started =
                            Instant::now() - Duration::from_secs_f64(self.position.max(0.0));
                    }
                }
            }
            if ui.button("Restart").clicked() {
                self.seek_to = Some(0.0);
            }

            let mut dark = matches!(self.settings.theme, Theme::Dark);
            if ui.checkbox(&mut dark, "dark mode").changed() {
                self.settings.theme = if dark { Theme::Dark } else { Theme::Light };
            }
        });

        ui.horizontal(|ui| {
            let mut position = self.position;
            let duration = self.duration.max(0.01);
            if ui
                .add(egui::Slider::new(&mut position, 0.0..=duration).show_value(false))
                .changed()
            {
                self.seek_to = Some(position);
            }
            ui.label(format!(
                "{} / {}",
                clock(self.position),
                clock(self.duration)
            ));

            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.subtitle_path)
                    .hint_text("subtitles .srt (optional)")
                    .desired_width(240.0),
            );
            if ui.button("Load subtitles").clicked() {
                self.load_subtitles();
            }
        });
    }

    fn load_subtitles(&mut self) {
        let path = self.subtitle_path.trim().to_owned();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                self.status = format!("cannot read {path}: {error}");
                return;
            }
        };
        match parse_srt(&text) {
            Ok(track) => {
                if let Some(session) = self.session.as_mut() {
                    session.subtitle = track;
                }
                self.caption_key = None;
                self.status = format!("subtitles: {path}");
            }
            Err(error) => self.status = format!("{path}: {error}"),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.set_visuals(match self.settings.theme {
            Theme::Light => egui::Visuals::light(),
            _ => egui::Visuals::dark(),
        });

        self.advance(&ctx);
        self.apply_seek();

        egui::Panel::top("controls").show(ui, |ui| {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("TEST BUILD: plain temporary window, not the final design")
                    .strong(),
            );
            self.controls(ui);
            ui.add_space(4.0);
        });

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(self.status.clone());
            });
        });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                self.video_area(ui);
            });
    }
}

/// The sound device: the real one on Windows, a stand-in elsewhere.
fn open_output(format: OutputFormat) -> Result<Box<dyn player_media::OutputStream>, MediaError> {
    #[cfg(windows)]
    {
        AudioOutput::open(&player_audio_cpal::CpalOutput, format)
    }
    #[cfg(not(windows))]
    {
        AudioOutput::open(&NullOutput, format)
    }
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!(
        "{}:{:02}:{:02}",
        total / 3600,
        (total % 3600) / 60,
        total % 60
    )
}
