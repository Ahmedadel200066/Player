![Player](docs/images/banner.png)

# Player

A media player for Windows and Android, written in Rust.

![CI](https://github.com/Ahmedadel200066/Player/actions/workflows/ci.yml/badge.svg)

> **Status: early build, no release.** Probing, audio decoding, the playback state machine, the resume store and video decoding through the bundled `ffmpeg` work today. The window (egui) and the rest of the interface are being built. Nothing ships until the owner has tested it.

## Why another player

The usual players each get one thing right and the rest wrong: `mpv` is fast but lives in config files, VLC opens everything but looks dated, PotPlayer is powerful but Windows-only. Player aims at a player that opens almost anything, stays light, and adds what is still missing in the rest: live captions with translation while the film runs, and real control over how the player looks.

![Interface mockup](docs/images/mockup-ui.png)

*Early mockup, not a screenshot of a running build.*

## What works today

| Layer | State |
|---|---|
| Container probing (duration, codecs, tracks) | working, through `ffprobe` |
| Audio decoding (wav, flac, mp3, ogg, opus, m4a) | working, pure Rust via Symphonia |
| Video decoding (any codec ffmpeg supports) | working, through the bundled `ffmpeg` binary |
| Playback state machine, settings, SRT parsing | working, unit-tested |
| Resume positions ("continue where I left off") | working, with rules for finished files |
| Desktop window (egui) | in progress |
| Live captions and translation | not started |
| Android | not started |

## Layout

```text
crates/
  player-core/             playback state machine, commands, events, settings, resume store
  player-media/            the seams: Backend, AudioEngine, VideoEngine
  player-captions/         subtitle tracks, SRT parsing, live caption engine seams
  player-ffmpeg/           container probing through ffprobe
  player-audio-symphonia/  pure-Rust audio decoding
  player-video-ffmpeg/     video frames from the bundled ffmpeg binary
  player-app/              command-line front end
docs/
  ARCHITECTURE.md          why the project is split this way
  CAPTIONS.md              how live captions and translation are meant to work
  ROADMAP.md               what gets built, in what order
  images/                  artwork used in this README (all generated, all mockups)
```

The core crates have no dependency on an operating system or a window, so they build and test on any machine. Everything platform-specific sits behind a trait: `Backend`, `AudioEngine`, `VideoEngine`, `AsrEngine`, `Translator`.

## Build and run

Needs a Rust toolchain (`rustup`, stable). Probing and video need `ffprobe` and `ffmpeg` on `PATH` (or `PLAYER_FFPROBE` / `PLAYER_FFMPEG`); without them the app still builds and the audio path still works.

```bash
cargo test --workspace
cargo run -p player-app -- probe film.mkv     # what is inside the file
cargo run -p player-app -- audio song.flac    # decode the audio track
cargo run -p player-app -- subs film.srt      # parse a subtitle file
```

## Ground rules

- No release until the owner has tested it.
- Anything handed over is built and tested first.
- Performance is a feature: every addition pays for its cost in memory and latency.
- File and folder names must work on Windows (no `: \ / * ? " < > |`).
- Features come from research, not imagination: what people ask for is written down with sources before it is built.

## Artwork

Both images above are drawn by a script in this repo (`docs/images`), in the project's blue identity. They are **mockups**: an illustration of where the interface is going, not a screenshot of a running build.
