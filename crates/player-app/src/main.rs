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
use player_media::{AudioEngine, Backend, MediaError, StubBackend};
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
  player --version
  player --help
";

fn main() -> ExitCode {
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

fn thumbnail_cache_dir() -> std::path::PathBuf {
    match std::env::var("PLAYER_CACHE_DIR") {
        Ok(dir) => std::path::PathBuf::from(dir),
        Err(_) => std::env::temp_dir().join("player-thumbnails"),
    }
}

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
