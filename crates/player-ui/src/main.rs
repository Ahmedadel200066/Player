//! The window.
//!
//! The look is [`player_ui::view`]; this file is the part that owns a file: it
//! opens it, decodes the picture, plays the sound, keeps the clock, and turns
//! what the view asks for into engine calls. Nothing here decides what the
//! window looks like, and nothing in the view knows how a frame is decoded.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use player_audio_symphonia::SymphoniaEngine;
use player_captions::{parse_srt, CueTrack};
use player_core::{paths, Settings, Theme};
use player_ffmpeg::FfprobeBackend;
use player_media::{AudioEngine, AudioOutput, MediaError, NullOutput, OutputFormat, VideoSession};
use player_overlay::CaptionLayer;
use player_playback::{AudioPath, SyncPlayer, Tick};
use player_ui::theme::Mode;
use player_ui::view::{self, draw, Actions, ViewState};
use player_video_ffmpeg::{FfmpegVideoEngine, VideoEngine};

/// Android has no `main`: the system calls this instead, and hands over the
/// activity the window lives in.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    let options = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Player",
        options,
        Box::new(|_| Ok(Box::new(App::new()))),
    );
}

/// Android never calls this: the system calls `android_main` instead. The
/// binary target still needs a `main` to exist.
#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([880.0, 560.0])
            .with_title("Player"),
        ..Default::default()
    };
    eframe::run_native("Player", options, Box::new(|_cc| Ok(Box::new(App::new()))))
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
    path: PathBuf,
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
    view: ViewState,
    session: Option<Session>,
    picture: Option<Picture>,
    texture: Option<egui::TextureHandle>,
    caption_texture: Option<egui::TextureHandle>,
    caption_key: Option<(usize, usize, usize)>,
    seek_to: Option<f64>,
    engine_missing: bool,
    /// Where the settings file lives, so a theme choice outlives the window.
    settings_file: Option<PathBuf>,
}

impl App {
    fn new() -> Self {
        let settings_file = paths::for_app("player").settings_file();
        let settings = Settings::load(&settings_file).unwrap_or_default();
        let mode = match settings.theme {
            Theme::Light => Mode::Light,
            Theme::Dark => Mode::Dark,
            Theme::System => Mode::Dark,
        };

        let mut view = ViewState {
            mode,
            ..ViewState::default()
        };
        view.status = if !cfg!(target_os = "android") && FfmpegVideoEngine::discover().is_none() {
            "ffmpeg was not found next to the program".to_owned()
        } else {
            "Drop a file here, or type a path and press Open".to_owned()
        };

        Self {
            settings,
            view,
            session: None,
            picture: None,
            texture: None,
            caption_texture: None,
            caption_key: None,
            seek_to: None,
            engine_missing: !cfg!(target_os = "android") && FfmpegVideoEngine::discover().is_none(),
            settings_file: Some(settings_file),
        }
    }

    fn open(&mut self) {
        let path = self.view.path.trim().to_owned();
        if path.is_empty() {
            self.view.status = "Type the path to a file first.".to_owned();
            return;
        }
        match self.start(Path::new(&path), Duration::ZERO) {
            Ok(()) => {
                self.view.position = 0.0;
                self.view.paused = false;
                self.seek_to = None;
            }
            Err(error) => self.view.status = error,
        }
    }

    /// Open `path` at `from`, which is also how a seek is done.
    fn start(&mut self, path: &Path, from: Duration) -> Result<(), String> {
        let shown = path.display().to_string();
        if !path.exists() {
            return Err(format!("No such file: {shown}"));
        }
        let info = probe_media(&shown)?;
        let video = open_video(&shown, from)?;

        let mut note = String::new();
        let audio = match &info.audio {
            Some(audio_info) => match open_audio(&shown, audio_info) {
                Ok(path) => Some(path),
                Err(error) => {
                    note = error;
                    None
                }
            },
            None => {
                note = "this file has no sound track".to_owned();
                None
            }
        };

        let subtitle = if self.view.subtitle_path.trim().is_empty() {
            CueTrack::default()
        } else {
            let text = std::fs::read_to_string(self.view.subtitle_path.trim())
                .map_err(|error| format!("cannot read the subtitles: {error}"))?;
            parse_srt(&text).map_err(|error| format!("subtitles: {error}"))?
        };

        if let Some(duration) = info.duration {
            self.view.duration = duration.as_secs_f64();
        }
        if !note.is_empty() {
            self.view.status = note;
        } else {
            self.view.status = "Ready".to_owned();
        }

        let mut sync = SyncPlayer::new(video, audio);
        sync.set_volume(self.view.volume);
        self.session = Some(Session {
            sync,
            subtitle,
            captions: CaptionLayer::default(),
            started: Instant::now() - from,
            finished: false,
            path: path.to_path_buf(),
        });
        self.picture = None;
        self.texture = None;
        self.caption_key = None;
        self.view.position = from.as_secs_f64();
        self.view.has_picture = false;
        self.view.title = file_name(path);
        self.view.subtitle = info_line(&info);
        self.view.path = shown;
        self.fill_playlist(path);
        Ok(())
    }

    /// The other videos in the same folder, so the playlist is the folder.
    fn fill_playlist(&mut self, path: &Path) {
        let mut names = Vec::new();
        let mut selected = 0;
        if let Some(folder) = path.parent() {
            if let Ok(entries) = std::fs::read_dir(folder) {
                let mut found: Vec<PathBuf> = entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.path())
                    .filter(|candidate| is_video(candidate))
                    .collect();
                found.sort();
                for (index, candidate) in found.iter().enumerate() {
                    if candidate == path {
                        selected = index;
                    }
                    names.push(file_name(candidate));
                }
            }
        }
        if names.is_empty() {
            names.push(file_name(path));
        }
        self.view.playlist = names;
        self.view.selected = selected;
    }

    /// One step of the engine, taken before the app is touched.
    fn step(&mut self) -> Step {
        let Some(session) = self.session.as_mut() else {
            return Step::Wait(Duration::from_millis(50));
        };
        if session.finished || self.view.paused {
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
                    self.view.position = position;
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
                    self.view.status = "End of file.".to_owned();
                    ctx.request_repaint();
                    return;
                }
                Step::Failed(message) => {
                    if let Some(session) = self.session.as_mut() {
                        session.finished = true;
                    }
                    self.view.status = format!("stopped: {message}");
                    return;
                }
            }
        }
    }

    fn apply_seek(&mut self) {
        let Some(target) = self.seek_to.take() else {
            return;
        };
        let Some(path) = self.session.as_ref().map(|session| session.path.clone()) else {
            return;
        };
        let was_paused = self.view.paused;
        match self.start(&path, Duration::from_secs_f64(target)) {
            Ok(()) => {
                self.view.paused = was_paused;
                if was_paused {
                    if let Some(session) = self.session.as_mut() {
                        let _ = session.sync.pause();
                    }
                }
                self.view.status = format!("{}", clock(target));
            }
            Err(error) => self.view.status = error,
        }
    }

    /// Turn what the view asked for into engine calls.
    fn handle(&mut self, actions: Actions, ctx: &egui::Context) {
        if actions.toggle_theme {
            self.settings.theme = match self.view.mode {
                Mode::Dark => Theme::Dark,
                Mode::Light => Theme::Light,
            };
            if let Some(file) = &self.settings_file {
                let _ = self.settings.save(file);
            }
        }
        if actions.open {
            self.open();
        }
        if actions.toggle_play {
            let paused = self.view.paused;
            if let Some(session) = self.session.as_mut() {
                if paused {
                    session.started =
                        Instant::now() - Duration::from_secs_f64(self.view.position.max(0.0));
                    let _ = session.sync.pause();
                } else {
                    let _ = session.sync.resume();
                }
            }
        }
        if actions.restart {
            self.seek_to = Some(0.0);
        }
        if let Some(target) = actions.seek {
            self.seek_to = Some(target);
        }
        if let Some(level) = actions.volume {
            if let Some(session) = self.session.as_mut() {
                session.sync.set_volume(level);
            }
        }
        if actions.load_subtitles {
            self.load_subtitles();
        }
        if let Some(index) = actions.pick_file {
            if let Some(name) = self.view.playlist.get(index) {
                if let Some(session) = self.session.as_ref() {
                    if let Some(folder) = session.path.parent() {
                        let target = folder.join(name);
                        let from_zero = Duration::ZERO;
                        if let Err(error) = self.start(&target, from_zero) {
                            self.view.status = error;
                        }
                    }
                }
            }
        }
        // The speed chips have nowhere to go yet: the engine plays at 1x.
        if (self.view.speed - 1.0).abs() > 0.01 {
            self.view.speed = 1.0;
            self.view.status = "Speed control is not wired to the engine yet.".to_owned();
        }
        let _ = ctx;
    }

    fn load_subtitles(&mut self) {
        let path = self.view.subtitle_path.trim().to_owned();
        if path.is_empty() {
            self.view.status = "Type the path to a subtitle file first.".to_owned();
            return;
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                self.view.status = format!("cannot read {path}: {error}");
                return;
            }
        };
        match parse_srt(&text) {
            Ok(track) => {
                if let Some(session) = self.session.as_mut() {
                    session.subtitle = track;
                }
                self.caption_key = None;
                self.view.status = format!("subtitles: {path}");
            }
            Err(error) => self.view.status = format!("{path}: {error}"),
        }
    }

    /// The decoded frame, as a texture the view can put on the stage.
    fn upload_picture(&mut self, ctx: &egui::Context) {
        let Some(picture) = &self.picture else {
            return;
        };
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [picture.width as usize, picture.height as usize],
            &picture.rgba,
        );
        match &mut self.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.texture = Some(ctx.load_texture("frame", image, egui::TextureOptions::LINEAR));
            }
        }
    }

    /// Put the current subtitle on the picture.
    ///
    /// The caption is laid out in picture pixels by `player-overlay`, then
    /// scaled into the rectangle the picture actually got on screen.
    fn paint_caption(&mut self, ui: &egui::Ui, stage: egui::Rect) {
        let Some(picture) = &self.picture else {
            return;
        };
        let picture_size = egui::vec2(picture.width as f32, picture.height as f32);
        let scale = (stage.width() / picture_size.x).min(stage.height() / picture_size.y);
        let target = egui::Rect::from_center_size(stage.center(), picture_size * scale);

        let position = self.view.position;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.subtitle.is_empty() {
            return;
        }
        let width = picture.width.max(2);
        let height = picture.height.max(2);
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
                [
                    overlay.bitmap.width as usize,
                    overlay.bitmap.height as usize,
                ],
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

        let drawn = egui::vec2(
            overlay.bitmap.width as f32 * scale,
            overlay.bitmap.height as f32 * scale,
        );
        let min = egui::pos2(
            target.min.x + overlay.x as f32 * scale,
            target.min.y + overlay.y as f32 * scale,
        );
        if let Some(texture) = &self.caption_texture {
            ui.painter().image(
                texture.id(),
                egui::Rect::from_min_size(min, drawn),
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.set_visuals(match self.view.mode {
            Mode::Light => egui::Visuals::light(),
            Mode::Dark => egui::Visuals::dark(),
        });

        self.advance(&ctx);
        self.apply_seek();

        // A file dragged onto the window opens.
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .next()
        });
        if let Some(path) = dropped {
            self.view.path = path.display().to_string();
            self.open();
        }

        self.upload_picture(&ctx);
        self.view.has_picture = self.picture.is_some();
        self.view.stage = self.texture.clone();
        if self.engine_missing && self.session.is_none() {
            self.view.status = "ffmpeg was not found next to the program".to_owned();
        }

        let mut actions = Actions::default();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                draw(ui, &mut self.view, &mut actions);
                let stage = view::stage_rect(ui);
                self.paint_caption(ui, stage);
            });

        self.handle(actions, &ctx);
    }
}

/// Read what is inside a file.
#[cfg(not(target_os = "android"))]
fn probe_media(source: &str) -> Result<player_media::MediaInfo, String> {
    let probe = FfprobeBackend::discover().ok_or_else(|| {
        "ffprobe was not found. Put ffprobe.exe next to this program.".to_owned()
    })?;
    probe.probe(source).map_err(|error| error.to_string())
}

/// On Android the system's own extractor reads the container: no ffprobe, and
/// no binary to ship beside the app.
#[cfg(target_os = "android")]
fn probe_media(source: &str) -> Result<player_media::MediaInfo, String> {
    use player_media::Backend;
    player_media_android::AndroidBackend
        .probe(source)
        .map_err(|error| error.to_string())
}

/// Open the picture.
#[cfg(not(target_os = "android"))]
fn open_video(source: &str, from: Duration) -> Result<Box<dyn VideoSession>, String> {
    let engine = FfmpegVideoEngine::discover()
        .ok_or_else(|| "ffmpeg was not found. Put ffmpeg.exe next to this program.".to_owned())?;
    engine.open(source, from).map_err(|error| error.to_string())
}

/// On Android MediaCodec decodes, in hardware, and the frames come back as
/// bytes for the interface to draw.
#[cfg(target_os = "android")]
fn open_video(source: &str, from: Duration) -> Result<Box<dyn VideoSession>, String> {
    player_media_android::AndroidVideoEngine
        .open(source, from)
        .map_err(|error| error.to_string())
}

/// Open the sound, and the device it goes to.
#[cfg(not(target_os = "android"))]
fn open_audio(source: &str, info: &player_media::AudioInfo) -> Result<AudioPath, String> {
    let format = OutputFormat {
        sample_rate: info.sample_rate.max(1),
        channels: info.channels.max(1),
    };
    let output = open_output(format).map_err(|error| format!("no sound device: {error}"))?;
    let source = SymphoniaEngine
        .open(source)
        .map_err(|error| format!("picture without sound: {error}"))?;
    Ok(AudioPath { source, output })
}

/// On Android the sound is decoded by MediaCodec and played by AAudio.
#[cfg(target_os = "android")]
fn open_audio(source: &str, info: &player_media::AudioInfo) -> Result<AudioPath, String> {
    let format = OutputFormat {
        sample_rate: info.sample_rate.max(1),
        channels: info.channels.max(1),
    };
    let output = AudioOutput::open(&player_media_android::AaudioOutput, format)
        .map_err(|error| format!("no sound device: {error}"))?;
    let source = player_media_android::AndroidAudioEngine
        .open(source)
        .map_err(|error| format!("picture without sound: {error}"))?;
    Ok(AudioPath { source, output })
}

/// The sound device on the desktop: the real one on Windows, a stand-in
/// elsewhere.
#[cfg(not(target_os = "android"))]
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

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn is_video(path: &Path) -> bool {
    matches!(
        path.extension()
            .map(|extension| extension.to_string_lossy().to_lowercase())
            .as_deref(),
        Some("mkv" | "mp4" | "mov" | "avi" | "webm" | "m4v" | "ts" | "m2ts")
    )
}

/// The line under the file name: what the file is.
fn info_line(info: &player_media::MediaInfo) -> String {
    let mut parts = Vec::new();
    if let Some(video) = &info.video {
        parts.push(format!("{}x{}", video.width, video.height));
        if video.fps > 0.0 {
            parts.push(format!("{:.3} fps", video.fps));
        }
        parts.push(video.codec.clone());
    }
    if let Some(audio) = &info.audio {
        parts.push(format!("{} ch · {} Hz", audio.channels, audio.sample_rate));
    }
    if parts.is_empty() {
        "unknown".to_owned()
    } else {
        parts.join(" · ")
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
