# Player

A media player for Windows and Android, written in Rust.

**Status: skeleton.** There is no release and no installer yet, on purpose: nothing ships until the desktop build has been tested end to end.

## What it is meant to be

A player that opens almost anything, stays out of the way, and adds what the usual players do not: live captions with translation while the film runs, and real control over how the player looks.

## Layout

```text
crates/
  player-core/      playback state machine, commands, events, settings
  player-media/     media probing and decoding seam + a stub backend
  player-captions/  subtitle tracks, SRT parsing, live caption engine seams
  player-ffmpeg/    FFmpeg backend: reads containers through ffprobe
  player-audio-symphonia/  pure-Rust audio decoding (no C dependency)
  player-app/       command-line front end (the desktop and Android shells follow)
docs/
  ARCHITECTURE.md   why the project is split this way
  CAPTIONS.md       how live captions and translation are meant to work
  ROADMAP.md        what gets built, in what order
```

The core crates have no dependency on an operating system or a window, so they build and test on any machine. Platform work sits behind two traits: `player_media::Backend` and `player_captions::AsrEngine` / `Translator`.

## Build and run

Needs a Rust toolchain (`rustup`, stable):

```bash
cargo test --workspace
cargo run -p player-app -- probe film.mkv
cargo run -p player-app -- play film.mkv
cargo run -p player-app -- subs film.srt
cargo run -p player-app -- audio song.flac
```

## Ground rules

- No release until the owner has tested it.
- Anything handed over is built and tested first.
- Performance is a feature: every addition pays for its cost in memory and latency.
- File and folder names must work on Windows (no `: \ / * ? " < > |`).
