# Architecture

## The one rule

The interface sends commands and reads events. It never changes playback state itself. `player_core::Player` owns the rules, so Windows, Android and the tests all share one behaviour model.

```text
UI ──Command──▶ Player (core) ──Event──▶ UI
                    │
             Backend / engines (platform)
```

## Crates

### `player-core`
`player.rs` holds `PlaybackState`, `Command`, `Event` and `Player`. A command that does not apply in the current state returns `PlayerError::InvalidTransition` instead of being silently ignored; the UI can therefore trust the state it reads.

`watch_later.rs` is the resume store: one JSON file keyed by the path the user
opened, with two rules that matter in practice — a position in the first few
seconds is not remembered, and a position within the last 30 seconds removes the
entry instead of resuming it. A damaged store falls back to empty rather than
failing playback.

`settings.rs` holds `Settings` with a `version` field and `serde` defaults. A missing, empty or newer settings file never fails the app: it falls back to defaults and keeps unknown fields out of the way. This is what lets settings survive updates.

`playlist.rs` holds the queue and the rules for next/previous and the three
repeat modes, so both front ends agree on what happens at the end of a list.

`problem.rs` describes what went wrong as data (a stable code plus a plain
English sentence) instead of a finished string, because the wording and the
language belong to the interface.

### `player-media`
One trait, `Backend`, with `name()` and `probe()`. `MediaInfo` describes duration, video, audio and subtitle tracks. `StubBackend` reports a synthetic layout for a supported extension so the rest of the app can be built and tested before a real decoder exists. The Windows backend will use FFmpeg; the Android backend MediaCodec, both behind this trait.

### `player-captions`
`Cue` and `CueTrack` are the timeline types shared by file subtitles and live captions. `parse_srt` and `to_srt` are strict about malformed input and report the line number. `AsrEngine` and `Translator` are the seams for speech recognition and translation, so a local model and a cloud service are interchangeable.

### `player-ffmpeg`
The first real backend. It reads a container by running `ffprobe` (the tool that
ships with FFmpeg) and parsing its JSON, so the app can report duration, codecs,
resolution, frame rate, audio layout and subtitle tracks without any C build
dependency. Cover art inside an audio file is ignored as a video track. Decoding
will call the FFmpeg libraries from this same crate later; nothing above it
changes when that happens.

`FfprobeBackend::discover()` looks for `ffprobe` on `PATH` or at
`PLAYER_FFPROBE`, and returns `None` when it is missing, so the app falls back to
`StubBackend` on a machine without FFmpeg.

### `player-audio-symphonia`
The audio path, in pure Rust: Symphonia opens wav, flac, mp3, ogg/vorbis, opus,
mp4 and mkv audio tracks, and hands out interleaved `f32` blocks through
`player_media::AudioSource`. No C library and no build script, so it compiles
for Windows and Android alike and can be tested anywhere.

Two decisions are deliberate: a damaged packet is skipped rather than failing
the file, and the decoder reports the codec name (`aac`, `flac`, `pcm`) instead
of a numeric id so the UI can show something readable.

### `player-video-ffmpeg`
Video frames come from the `ffmpeg` binary the app ships with: it decodes any
container ffmpeg was built with and writes raw RGBA to stdout, one frame at a
time. No headers and no linker step, so the same code runs on Windows and
Android. Two consequences are deliberate and documented in the crate: frames
carry a computed timestamp (index ÷ frame rate) rather than a container
timestamp, and a seek restarts the decoder at the requested position. Frames are
capped at 1920 pixels wide by default to bound memory on 4K files.
Hardware-accelerated decoding through the FFmpeg libraries is a later
optimisation behind the same `VideoEngine` trait.

### Timeline thumbnails
`thumbs.rs` in `player-video-ffmpeg` samples a file at a fixed interval in one
`ffmpeg` run and returns small RGBA frames, which `encode_png` turns into PNGs
for the cache. The interval is derived from the length, so a 30-second clip and
a three-hour film both end up with a sane number of previews.

Measured on a 1080p 30-second clip: 30 previews in 0.39 s, 5.7 KiB per PNG
(170 KiB in total). The cost is dominated by decoding every frame, which is
roughly 1-2% of realtime, so a two-hour film takes a minute or two in the
background and is cached afterwards. Per-position thumbnails on hover (the way
`mpv`'s thumbfast does it) will reuse the same sampling code once the window
exists.

### `player-app`
A command-line shell: `probe`, `play`, `subs`. It exists to exercise the layers without a window, and it is replaced by the desktop shell, not built on top of it.

## Threads

No heavy work on the UI thread:

- decode thread: demux and decode, hands frames and PCM forward;
- render thread: presents frames and captions;
- audio thread: owns the output device;
- caption thread: takes audio chunks, runs recognition, optionally translation, and emits cues.

Each thread reports back as events; none of them mutates shared state directly.

## Adding a backend

1. New crate, for example `crates/player-ffmpeg`.
2. Implement `player_media::Backend`.
3. Pick it per target in `player-app`.
4. Nothing in `player-core` or the UI changes.

## Deliberate omissions

- No GUI dependency yet: the desktop shell choice is a decision for the owner, and the core does not need it.
- No `license` field in the manifests: the licence is the owner's choice.
- `StubBackend` returns placeholder values; it is scaffolding, not a decoder.
  `FfprobeBackend` reports real values but still does not decode or render.
