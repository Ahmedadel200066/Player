//! The first front end.
//!
//! It is a command-line shell on purpose: it exercises the core, the media
//! seam and the caption parser without a window, so the project can be built,
//! tested and shipped to a tester before the desktop shell exists. The desktop
//! and Android shells replace it, they do not change what is under it.

use std::env;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use player_audio_symphonia::SymphoniaEngine;
use player_captions::{parse_srt, to_srt};
use player_core::{Command, Player, Problem};
use player_ffmpeg::FfprobeBackend;
use player_media::{
    AudioEngine, AudioOutput, Backend, MediaError, NullOutput, OutputFormat, StubBackend,
};
use player_overlay::CaptionLayer;
use player_playback::{AudioPath, SyncPlayer, Tick};
use player_text::{TextEngine, TextStyle};
use player_video_ffmpeg::cache::ThumbnailCache;
use player_video_ffmpeg::thumbs::{encode_png, generate, ThumbnailRequest};
use player_video_ffmpeg::{FfmpegVideoEngine, VideoEngine};

const USAGE: &str = "\
Player 0.1.0

Usage:
  player probe <file>     read a media file and print what it contains
  player play <file>      run a scripted playback session and print the events
  player subs <file.srt>  parse a subtitle file and print its cues
  player audio <file>     decode the audio track and report what came out
  player playback <file> [seconds]
                          play the file headlessly and report the pipeline's speed
  player thumbs <file> [interval_ms]
                          sample the timeline and report the preview cost
  player bench <file>     measure open, first frame, decode speed and memory
  player sync <file> [seconds]
                          play picture and sound together in real time and
                          report how far they drifted
  player check <file>     decode the whole file and report whether it is damaged
  player text <string>    lay the string out with the player's text layer and
                          report the lines, the direction and the caret
  player caption <file.srt> [seconds] [width] [height]
                          draw the caption on screen at that moment and report
                          the box, the lines and the cost
  player --version
  player --help
";

fn main() -> ExitCode {
    // A damaged file must never print a stack trace over the player's output.
    let paths = player_core::paths::for_app("player");
    player_core::logging::install_panic_log(paths.cache.join("logs").join("player.log"));

    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let command = match args.first() {
        Some(command) => command.as_str(),
        None => return Err(USAGE.to_owned()),
    };

    match command {
        "--version" | "-V" => {
            println!("player {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        "probe" => probe(source_argument(args)?),
        "play" => play(source_argument(args)?),
        "subs" => subs(source_argument(args)?),
        "audio" => audio(source_argument(args)?),
        "bench" => bench(source_argument(args)?),
        "thumbs" => {
            let interval = args
                .get(2)
                .map(|value| value.parse::<u64>())
                .transpose()
                .map_err(|_| "the second argument is an interval in milliseconds".to_owned())?;
            thumbs(source_argument(args)?, interval)
        }
        "sync" => {
            let seconds = args
                .get(2)
                .map(|value| value.parse::<f64>())
                .transpose()
                .map_err(|_| "the second argument is a number of seconds".to_owned())?
                .unwrap_or(3.0);
            sync(source_argument(args)?, seconds)
        }
        "check" => check(source_argument(args)?),
        "text" => text(source_argument(args)?),
        "caption" => {
            let seconds = args
                .get(2)
                .map(|value| value.parse::<f64>())
                .transpose()
                .map_err(|_| "the second argument is a moment in seconds".to_owned())?
                .unwrap_or(0.0);
            let width = args
                .get(3)
                .map(|value| value.parse::<u32>())
                .transpose()
                .map_err(|_| "the third argument is the picture width".to_owned())?
                .unwrap_or(1280);
            let height = args
                .get(4)
                .map(|value| value.parse::<u32>())
                .transpose()
                .map_err(|_| "the fourth argument is the picture height".to_owned())?
                .unwrap_or(720);
            caption(source_argument(args)?, seconds, width, height)
        }
        "playback" => {
            let seconds = args
                .get(2)
                .map(|value| value.parse::<f64>())
                .transpose()
                .map_err(|_| "the second argument is a number of seconds".to_owned())?
                .unwrap_or(3.0);
            playback(source_argument(args)?, seconds)
        }
        other => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    }
}

fn source_argument(args: &[String]) -> Result<&str, String> {
    args.get(1)
        .map(String::as_str)
        .ok_or_else(|| format!("a file path is required\n\n{USAGE}"))
}

/// ffprobe when it is installed, the placeholder backend otherwise, so the
/// command still runs on a machine without FFmpeg.
fn backend() -> Box<dyn Backend> {
    match FfprobeBackend::discover() {
        Some(backend) => Box::new(backend),
        None => Box::new(StubBackend),
    }
}

fn probe(source: &str) -> Result<(), String> {
    let backend = backend();
    let info = backend.probe(source).map_err(|error| error.to_string())?;

    println!("backend:  {}", backend.name());
    println!("source:   {source}");
    if let Some(duration) = info.duration {
        println!("duration: {:.1}s", duration.as_secs_f64());
    }
    if let Some(video) = &info.video {
        println!(
            "video:    {}x{} at {:.2} fps ({})",
            video.width, video.height, video.fps, video.codec
        );
    }
    if let Some(audio) = &info.audio {
        println!(
            "audio:    {} Hz, {} channel(s) ({})",
            audio.sample_rate, audio.channels, audio.codec
        );
    }
    println!("subtitle tracks: {}", info.subtitles.len());
    Ok(())
}

fn play(source: &str) -> Result<(), String> {
    let mut player = Player::new();
    let script = [
        Command::Open {
            source: source.to_owned(),
        },
        Command::Play,
        Command::Seek {
            position: Duration::from_secs(30),
        },
        Command::SetVolume { level: 0.5 },
        Command::SetRate { rate: 1.25 },
        Command::Pause,
        Command::Stop,
    ];

    for command in script {
        println!("> {command:?}");
        player
            .dispatch(command)
            .map_err(|error| error.to_string())?;
        for event in player.drain_events() {
            println!("  {event:?}");
        }
    }
    Ok(())
}

fn subs(path: &str) -> Result<(), String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("cannot read {path}: {error}"))?;
    let track = parse_srt(&text).map_err(|error| error.to_string())?;

    println!("{path}: {} cue(s)", track.len());
    for cue in track.cues() {
        println!(
            "{:>9.3}s  {}",
            cue.start.as_secs_f64(),
            cue.text.replace('\n', " / ")
        );
    }
    println!("rewritten: {} bytes of SRT", to_srt(&track).len());
    Ok(())
}

fn audio(path: &str) -> Result<(), String> {
    let engine = SymphoniaEngine;
    let mut source = engine.open(path).map_err(|error| error.to_string())?;
    let info = source.info().clone();

    println!("backend:  {}", engine.name());
    println!("source:   {path}");
    println!(
        "audio:    {} Hz, {} channel(s) ({})",
        info.sample_rate, info.channels, info.codec
    );

    let mut frames = 0usize;
    let mut chunks = 0usize;
    let mut total = Duration::ZERO;
    while let Some(chunk) = source.next_chunk().map_err(|error| error.to_string())? {
        chunks += 1;
        frames += chunk.frames();
        total += chunk.duration();
    }
    println!(
        "decoded:  {frames} frame(s) in {chunks} chunk(s), {:.2}s of audio",
        total.as_secs_f64()
    );
    Ok(())
}

fn playback(path: &str, seconds: f64) -> Result<(), String> {
    let engine = FfmpegVideoEngine::discover()
        .ok_or_else(|| "ffmpeg was not found; set PLAYER_FFMPEG or install it".to_owned())?;

    if !std::path::Path::new(path).exists() {
        let problem = Problem::FileMissing {
            source: path.to_owned(),
        };
        return Err(format!(
            "[{}] {}",
            problem.code(),
            problem.fallback_message()
        ));
    }

    let mut video = engine
        .open(path, Duration::ZERO)
        .map_err(|error| describe(&error, path))?;

    let mut audio = SymphoniaEngine.open(path).ok();
    let sample_rate = audio
        .as_ref()
        .map(|source| source.info().sample_rate)
        .unwrap_or(0);

    let budget = Duration::from_secs_f64(seconds.max(0.1));
    let started = Instant::now();
    let mut frames = 0u64;
    let mut audio_frames = 0u64;

    println!("playing {path} for up to {:.1}s", budget.as_secs_f64());
    while started.elapsed() < budget {
        match video.next_frame().map_err(|error| describe(&error, path))? {
            Some(frame) => {
                frames += 1;
                let elapsed = started.elapsed();
                if frame.pts > elapsed {
                    std::thread::sleep(frame.pts - elapsed);
                }
            }
            None => break,
        }

        // Keep the audio side level with the video: one video frame covers
        // more time than one audio packet, so pull until audio has caught up.
        if let Some(source) = audio.as_mut() {
            loop {
                let audio_seconds = if sample_rate > 0 {
                    audio_frames as f64 / f64::from(sample_rate)
                } else {
                    f64::MAX
                };
                if audio_seconds >= video.position().as_secs_f64() {
                    break;
                }
                match source
                    .next_chunk()
                    .map_err(|error| describe(&error, path))?
                {
                    Some(chunk) => audio_frames += chunk.frames() as u64,
                    None => break,
                }
            }
        }
    }

    let elapsed = started.elapsed().as_secs_f64().max(1e-6);
    let audio_seconds = if sample_rate > 0 {
        audio_frames as f64 / f64::from(sample_rate)
    } else {
        0.0
    };

    println!("video frames: {frames}");
    println!("measured fps: {:.1}", frames as f64 / elapsed);
    println!("audio decoded: {audio_seconds:.2}s");
    println!(
        "drift: {:+.2}s (video {:.2}s vs audio {:.2}s)",
        audio_seconds - video.position().as_secs_f64(),
        video.position().as_secs_f64(),
        audio_seconds
    );
    Ok(())
}

fn bench(path: &str) -> Result<(), String> {
    let probe = player_ffmpeg::FfprobeBackend::discover()
        .ok_or_else(|| "ffprobe was not found; set PLAYER_FFPROBE or install it".to_owned())?;

    let started = Instant::now();
    let media = probe.probe(path).map_err(|error| describe(&error, path))?;
    let probe_time = started.elapsed();

    let video = media
        .video
        .clone()
        .ok_or_else(|| format!("[no_video_track] {path} has no video track"))?;

    let engine = FfmpegVideoEngine::discover()
        .ok_or_else(|| "ffmpeg was not found; set PLAYER_FFMPEG or install it".to_owned())?;

    let started = Instant::now();
    let mut session = engine
        .open(path, Duration::ZERO)
        .map_err(|error| describe(&error, path))?;
    let open_time = started.elapsed();

    let started = Instant::now();
    let first = session
        .next_frame()
        .map_err(|error| describe(&error, path))?;
    let first_frame_time = started.elapsed();

    let frame_mb = first
        .as_ref()
        .map(|frame| frame.rgba.len() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0);

    let started = Instant::now();
    let mut decoded = first.is_some() as u32;
    while decoded < 60 {
        match session
            .next_frame()
            .map_err(|error| describe(&error, path))?
        {
            Some(_) => decoded += 1,
            None => break,
        }
    }
    let decode_time = started.elapsed();

    println!("source:       {path}");
    println!(
        "video:        {}x{} at {:.2} fps",
        video.width, video.height, video.fps
    );
    println!("probe:        {:.1} ms", probe_time.as_secs_f64() * 1000.0);
    println!("open:         {:.1} ms", open_time.as_secs_f64() * 1000.0);
    println!(
        "first frame:  {:.1} ms",
        first_frame_time.as_secs_f64() * 1000.0
    );
    if decoded > 0 && decode_time.as_secs_f64() > 0.0 {
        println!(
            "decode:       {decoded} frames in {:.2}s ({:.1} fps)",
            decode_time.as_secs_f64(),
            f64::from(decoded) / decode_time.as_secs_f64()
        );
    }
    println!("frame size:   {frame_mb:.1} MiB of RGBA");
    println!("memory:       {}", memory_line());
    Ok(())
}

/// Play picture and sound together, in real time, and report the drift.
fn sync(source: &str, seconds: f64) -> Result<(), String> {
    let engine = FfmpegVideoEngine::discover()
        .ok_or_else(|| "ffmpeg was not found; set PLAYER_FFMPEG or install it".to_owned())?;
    let probe = FfprobeBackend::discover()
        .ok_or_else(|| "ffprobe was not found; set PLAYER_FFPROBE or install it".to_owned())?;
    let media = probe
        .probe(source)
        .map_err(|error| describe(&error, source))?;
    let video = media
        .video
        .clone()
        .ok_or_else(|| format!("[no_video_track] {source} has no video track"))?;

    let session = engine
        .open(source, Duration::ZERO)
        .map_err(|error| describe(&error, source))?;

    let mut audio_note = "none".to_owned();
    let audio = match &media.audio {
        None => None,
        Some(info) => match SymphoniaEngine.open(source) {
            Ok(audio) => {
                let format = OutputFormat {
                    sample_rate: info.sample_rate.max(1),
                    channels: info.channels.max(1),
                };
                match NullOutput.open(format) {
                    Ok(output) => {
                        audio_note = format!("{} Hz, {} ch", format.sample_rate, format.channels);
                        Some(AudioPath {
                            source: audio,
                            output,
                        })
                    }
                    Err(error) => {
                        audio_note = format!("not opened: {error}");
                        None
                    }
                }
            }
            Err(error) => {
                audio_note = format!("not decoded: {error}");
                None
            }
        },
    };

    let limit = Duration::from_secs_f64(seconds.max(0.1));
    let mut player = SyncPlayer::new(session, audio);
    let started = Instant::now();
    let mut shown = 0u64;
    let mut last_pts = Duration::ZERO;

    loop {
        let clock = started.elapsed();
        if clock >= limit {
            break;
        }
        match player
            .tick(clock)
            .map_err(|error| describe(&error, source))?
        {
            Tick::Frame(frame) => {
                shown += 1;
                last_pts = frame.pts;
                if frame.pts >= limit {
                    break;
                }
            }
            Tick::Wait(delay) => {
                let left = limit.saturating_sub(started.elapsed());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(delay.min(left).min(Duration::from_millis(50)));
            }
            Tick::Done => break,
        }
    }

    let wall = started.elapsed();
    let report = player.report();

    println!("source:      {source}");
    println!(
        "video:       {}x{} at {:.2} fps",
        video.width, video.height, video.fps
    );
    println!("audio:       {audio_note}");
    println!("clock:       {:?}", report.clock);
    println!("wall:        {:.2}s", wall.as_secs_f64());
    println!("picture at:  {}", format_seconds(last_pts));
    println!("frames:      {shown} shown, {} dropped", report.dropped);
    if wall.as_secs_f64() > 0.0 {
        println!(
            "rate:        {:.1} frames/s of real time",
            shown as f64 / wall.as_secs_f64()
        );
    }
    println!(
        "audio:       {:.2}s played",
        report.audio_played.as_secs_f64()
    );
    if report.clock == player_playback::ClockSource::Caller && audio_note != "none" {
        println!(
            "note:        no sound device on this run, so `played` is what the output was handed"
        );
    }
    println!(
        "drift:       {:.0} ms behind at worst",
        report.max_drift.as_secs_f64() * 1000.0
    );
    // How long each track is, which is the file's business, not the sync's.
    let length_gap = if report.audio_played > last_pts {
        report.audio_played - last_pts
    } else {
        last_pts - report.audio_played
    };
    println!(
        "lengths:     picture {} / sound {} ({:.0} ms apart)",
        format_seconds(last_pts),
        format_seconds(report.audio_played),
        length_gap.as_secs_f64() * 1000.0
    );
    Ok(())
}

/// Draw the caption that is on screen at a moment, and report what came out.
fn caption(source: &str, seconds: f64, width: u32, height: u32) -> Result<(), String> {
    let text = std::fs::read_to_string(source)
        .map_err(|error| format!("cannot read {source}: {error}"))?;
    let track = parse_srt(&text).map_err(|error| format!("{source}: {error}"))?;
    let position = Duration::from_secs_f64(seconds.max(0.0));

    let started = Instant::now();
    let mut layer = CaptionLayer::default();
    let overlay = layer.at(&track, position, width, height);
    let cost = started.elapsed();

    println!("source:      {source}");
    println!("cues:        {}", track.len());
    println!("at:          {}", format_seconds(position));
    println!("picture:     {width}x{height}");

    let Some(overlay) = overlay else {
        println!("caption:     nothing on screen at this moment");
        return Ok(());
    };

    println!(
        "caption:     {} line(s), direction {}",
        overlay.lines,
        if overlay.bitmap.right_to_left {
            "right to left"
        } else {
            "left to right"
        }
    );
    println!(
        "box:         {}x{} at ({}, {})",
        overlay.bitmap.width, overlay.bitmap.height, overlay.x, overlay.y
    );
    println!("cost:        {:.2} ms", cost.as_secs_f64() * 1000.0);

    // A second ask for the same moment comes from the cache.
    let started = Instant::now();
    let _ = layer.at(&track, position, width, height);
    println!(
        "cost again:  {:.3} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

/// Lay a string out with the player's own text layer.
///
/// This is the check for Arabic: the line must read right to left, the numbers
/// and Latin words inside it must keep their own direction, and the caret for
/// the first character must sit on the right.
fn text(input: &str) -> Result<(), String> {
    let mut engine = TextEngine::new();
    let style = TextStyle::new(20.0);
    let layout = engine.layout(input, style, 720.0);

    println!("input:       {input}");
    println!(
        "direction:   {}",
        if layout.is_right_to_left() {
            "right to left"
        } else {
            "left to right"
        }
    );
    println!("lines:       {}", layout.lines.len());
    println!("size:        {:.0}x{:.0} px", layout.width, layout.height);

    for (index, line) in layout.lines.iter().enumerate() {
        let text = input.get(line.bytes.clone()).unwrap_or("");
        println!(
            "  line {index}: {} glyphs, {:.0} px wide, direction {}",
            line.glyphs.len(),
            line.width,
            if line.right_to_left { "rtl" } else { "ltr" }
        );
        println!("    text: {text}");
        if let (Some(first), Some(last)) = (line.glyphs.first(), line.glyphs.last()) {
            println!(
                "    first glyph at x={:.1}, last at x={:.1}",
                first.x, last.x
            );
        }
    }

    if let (Some(start), Some(end)) = (
        engine.caret(input, style, 720.0, 0),
        engine.caret(input, style, 720.0, input.len()),
    ) {
        println!(
            "caret:       start x={:.1}, end x={:.1} ({})",
            start.0,
            end.0,
            if start.0 > end.0 {
                "start on the right, as Arabic reads"
            } else {
                "start on the left, as Latin reads"
            }
        );
    }

    let bitmap = engine.render(input, style, 720.0, player_text::WHITE);
    println!(
        "bitmap:      {}x{} px, {}",
        bitmap.width,
        bitmap.height,
        if bitmap.is_empty() { "no ink" } else { "drawn" }
    );
    Ok(())
}

/// Decode the whole file and say whether it is intact.
///
/// A damaged download must give a clear answer instead of a crash or a silent
/// stop halfway: this walks every frame and every audio block and compares what
/// it got with what the header promised.
fn check(source: &str) -> Result<(), String> {
    let engine = FfmpegVideoEngine::discover()
        .ok_or_else(|| "ffmpeg was not found; set PLAYER_FFMPEG or install it".to_owned())?;
    let probe = FfprobeBackend::discover()
        .ok_or_else(|| "ffprobe was not found; set PLAYER_FFPROBE or install it".to_owned())?;
    let media = probe
        .probe(source)
        .map_err(|error| describe(&error, source))?;

    println!("source:      {source}");
    if let Some(duration) = media.duration {
        println!("duration:    {:.2}s", duration.as_secs_f64());
    }

    let mut damaged = Vec::new();

    if let Some(video) = &media.video {
        let mut session = engine
            .open(source, Duration::ZERO)
            .map_err(|error| describe(&error, source))?;
        let mut frames = 0u64;
        let mut last = Duration::ZERO;
        let mut stop_reason = "end of stream";
        loop {
            match session.next_frame() {
                Ok(Some(frame)) => {
                    frames += 1;
                    last = frame.pts;
                }
                Ok(None) => break,
                Err(error) => {
                    stop_reason = "decoder error";
                    damaged.push(describe(&error, source));
                    break;
                }
            }
            if frames > 5_000_000 {
                stop_reason = "stopped after five million frames";
                break;
            }
        }

        let expected = media
            .duration
            .map(|duration| (duration.as_secs_f64() * f64::from(video.fps)).round() as u64);
        println!(
            "video:       {frames} frames, last at {} ({stop_reason})",
            format_seconds(last)
        );
        if let Some(expected) = expected {
            let got = frames as f64;
            let wanted = expected as f64;
            if wanted > 0.0 && got < wanted * 0.95 {
                println!(
                    "video:       expected about {expected} frames; {:.0}% arrived",
                    got / wanted * 100.0
                );
                damaged.push(
                    Problem::CorruptFile {
                        source: source.to_owned(),
                        detail: format!(
                            "the picture stops at {} of {:.1}s",
                            format_seconds(last),
                            media.duration.unwrap_or_default().as_secs_f64()
                        ),
                    }
                    .fallback_message()
                    .to_owned(),
                );
            } else {
                println!("video:       complete");
            }
        }
    } else {
        println!("video:       none");
    }

    if let Some(audio) = &media.audio {
        match SymphoniaEngine.open(source) {
            Ok(mut stream) => {
                let mut chunks = 0u64;
                let mut played = Duration::ZERO;
                let mut stop_reason = "end of stream";
                loop {
                    match stream.next_chunk() {
                        Ok(Some(chunk)) => {
                            chunks += 1;
                            played += chunk.duration();
                        }
                        Ok(None) => break,
                        Err(error) => {
                            stop_reason = "decoder error";
                            damaged.push(describe(&error, source));
                            break;
                        }
                    }
                    if chunks > 10_000_000 {
                        break;
                    }
                }
                println!(
                    "audio:       {} Hz, {} ch, {chunks} blocks, {:.2}s decoded ({stop_reason})",
                    audio.sample_rate,
                    audio.channels,
                    played.as_secs_f64()
                );
                if let Some(duration) = media.duration {
                    if played.as_secs_f64() < duration.as_secs_f64() * 0.95 {
                        damaged.push(
                            Problem::CorruptFile {
                                source: source.to_owned(),
                                detail: format!(
                                    "the sound stops at {:.1}s of {:.1}s",
                                    played.as_secs_f64(),
                                    duration.as_secs_f64()
                                ),
                            }
                            .fallback_message()
                            .to_owned(),
                        );
                    }
                }
            }
            Err(error) => {
                println!("audio:       could not be opened: {error}");
                damaged.push(describe(&error, source));
            }
        }
    } else {
        println!("audio:       none");
    }

    if damaged.is_empty() {
        println!("verdict:     intact");
    } else {
        println!("verdict:     damaged");
        for problem in damaged {
            println!("problem:     {problem}");
        }
    }
    Ok(())
}

/// Where timeline previews are kept: the app's cache folder, unless the
/// environment points somewhere else (tests, portable installs).
fn thumbnail_cache_dir() -> std::path::PathBuf {
    match std::env::var("PLAYER_CACHE_DIR") {
        Ok(dir) => std::path::PathBuf::from(dir),
        Err(_) => player_core::paths::for_app("player").thumbnail_dir(),
    }
}

/// How much disk previews may use before the oldest sets are deleted.
const THUMBNAIL_CACHE_BUDGET: u64 = 128 * 1024 * 1024;

/// Resident memory of this process, when the platform can tell us.
fn memory_line() -> String {
    match std::fs::read_to_string("/proc/self/status") {
        Ok(status) => {
            for line in status.lines() {
                if let Some(value) = line.strip_prefix("VmRSS:") {
                    return format!("{} resident", value.trim());
                }
            }
            "unknown".to_owned()
        }
        Err(_) => "not reported on this platform".to_owned(),
    }
}

fn thumbs(path: &str, interval_ms: Option<u64>) -> Result<(), String> {
    let engine = FfmpegVideoEngine::discover()
        .ok_or_else(|| "ffmpeg was not found; set PLAYER_FFMPEG or install it".to_owned())?;

    let probe = player_ffmpeg::FfprobeBackend::discover()
        .ok_or_else(|| "ffprobe was not found; set PLAYER_FFPROBE or install it".to_owned())?;
    let media = probe.probe(path).map_err(|error| describe(&error, path))?;
    let video = media
        .video
        .clone()
        .ok_or_else(|| format!("[no_video_track] {path} has no video track"))?;

    let mut request = match (interval_ms, media.duration) {
        (Some(millis), _) => ThumbnailRequest {
            interval: Duration::from_millis(millis.max(50)),
            ..ThumbnailRequest::default()
        },
        (None, Some(duration)) => ThumbnailRequest::for_duration(duration, 240),
        (None, None) => ThumbnailRequest::default(),
    };
    request.width = 160;

    let started = Instant::now();
    let cache = ThumbnailCache::new(thumbnail_cache_dir());
    let cached = if cache.is_fresh(path) {
        cache.load(path)
    } else {
        None
    };
    let from_cache = cached.is_some();

    let thumbnails = match cached {
        Some(thumbnails) => thumbnails,
        None => {
            let generated = generate(engine.binary(), path, &video, &request)
                .map_err(|error| describe(&error, path))?;
            let _ = cache.store(path, &request, &generated);
            let _ = cache.prune(THUMBNAIL_CACHE_BUDGET);
            generated
        }
    };
    let elapsed = started.elapsed();

    let mut bytes = 0usize;
    for thumbnail in &thumbnails {
        bytes += encode_png(thumbnail)
            .map_err(|error| describe(&error, path))?
            .len();
    }

    println!("source:     {path}");
    println!(
        "cache:      {} ({})",
        if from_cache { "hit" } else { "miss" },
        cache.dir().display()
    );
    println!("video:      {}x{}", video.width, video.height);
    println!("interval:   {:.2}s", request.interval.as_secs_f64());
    println!("thumbnails: {}", thumbnails.len());
    if let (Some(first), Some(last)) = (thumbnails.first(), thumbnails.last()) {
        println!(
            "size:       {}x{} ({} bytes of RGBA each)",
            first.width,
            first.height,
            first.rgba.len()
        );
        println!(
            "timeline:   {} .. {}",
            crate::format_seconds(first.pts),
            crate::format_seconds(last.pts)
        );
    }
    println!("took:       {:.2}s", elapsed.as_secs_f64());
    if !thumbnails.is_empty() {
        println!(
            "png total:  {:.1} KiB ({:.1} KiB each)",
            bytes as f64 / 1024.0,
            bytes as f64 / 1024.0 / thumbnails.len() as f64
        );
    }
    Ok(())
}

/// Turn a media failure into a problem with a stable code and a plain sentence.
fn describe(error: &MediaError, source: &str) -> String {
    let problem = match error {
        MediaError::Unsupported(detail) => Problem::UnsupportedFormat {
            source: source.to_owned(),
            detail: detail.clone(),
        },
        MediaError::Unreadable(detail) => Problem::CorruptFile {
            source: source.to_owned(),
            detail: detail.clone(),
        },
    };
    format!("[{}] {}", problem.code(), problem.fallback_message())
}

fn format_seconds(value: Duration) -> String {
    let total = value.as_secs();
    format!(
        "{}:{:02}:{:02}",
        total / 3600,
        (total % 3600) / 60,
        total % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_path_is_an_error_not_a_panic() {
        assert!(run(&["probe".to_owned()]).is_err());
        assert!(run(&[]).is_err());
        assert!(run(&["nonsense".to_owned()]).is_err());
    }

    #[test]
    fn version_and_help_succeed() {
        assert!(run(&["--version".to_owned()]).is_ok());
        assert!(run(&["--help".to_owned()]).is_ok());
    }
}
