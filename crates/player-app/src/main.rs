//! The first front end.
//!
//! It is a command-line shell on purpose: it exercises the core, the media
//! seam and the caption parser without a window, so the project can be built,
//! tested and shipped to a tester before the desktop shell exists. The desktop
//! and Android shells replace it, they do not change what is under it.

use std::env;
use std::process::ExitCode;
use std::time::Duration;

use player_audio_symphonia::SymphoniaEngine;
use player_captions::{parse_srt, to_srt};
use player_core::{Command, Player};
use player_ffmpeg::FfprobeBackend;
use player_media::{AudioEngine, Backend, StubBackend};

const USAGE: &str = "\
Player 0.1.0

Usage:
  player probe <file>     read a media file and print what it contains
  player play <file>      run a scripted playback session and print the events
  player subs <file.srt>  parse a subtitle file and print its cues
  player audio <file>     decode the audio track and report what came out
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
