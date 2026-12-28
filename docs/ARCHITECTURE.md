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

`paths.rs` answers one question for every platform: where does this app keep its
files? Settings go in the roaming config folder, previews in the local cache
folder, and the rules for Windows, macOS and Linux are written once and tested
for all three on one machine. `logging.rs` sends a panic to a log file in the
cache folder instead of the console, so a file that damages the decoder never
prints a stack trace over the player's own output.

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

### `player-audio-cpal`
The real output device, through cpal. It lives outside the workspace because
building it needs the platform's audio headers (ALSA on Linux, nothing extra on
Windows), so its own CI job installs them and builds it on both systems while
the rest of the project keeps building everywhere.

The design is a bounded queue: `play` blocks once half a second of audio is
waiting, so a decoder running ahead cannot grow memory without limit, and
`position` reports what the device actually played rather than what was decoded.
`NullOutput` in `player-media` implements the same trait for tests and for
machines with no sound card.

### Thumbnail cache
`cache.rs` keeps generated previews on disk, keyed by the file's path, size and
modification time, so a re-cut file never shows the old previews and a second
look costs nothing: 0.42 s to generate 30 previews of a 1080p clip, 0.00 s from
the cache (248 KiB on disk). A damaged cache counts as a miss, never as an
error.

It lives in the app's cache folder (`player_core::paths`), not in a temporary
folder, so it survives a restart and can be found and deleted by the user. The
budget is 128 MiB: after a new set is stored the oldest sets are pruned until
the folder fits, so a player left running for months cannot fill a disk.

### `player-playback`
The sync loop, and the one place that decides what to do with a frame:

```rust
pub fn decide(frame_pts: Duration, clock: Duration, tuning: &Tuning) -> FrameDecision
```

Sound is the clock. A listener notices a repeated or missing frame far less than
a gap in the sound, so audio is never interrupted to let the picture catch up:

| Situation | Result |
|---|---|
| frame more than `lead` (10 ms) ahead of the clock | wait for it |
| frame within `late` (40 ms) behind the clock | show it |
| frame later than that | drop it, keep the sound clean |

Audio is kept at most `buffer` (500 ms) ahead of the clock, which is what stops a
fast decoder from filling memory. The loop is a state machine the caller ticks
with the current time, so it needs no thread, no sleep and no device to be
tested: the tests drive fake streams and check the decisions.

Measured with `player sync` on this build machine:

| File | Wall | Frames | Dropped | Worst drift |
|---|---|---|---|---|
| 320x240, 3 s | 2.97 s | 90 of 90 | 0 | 1 ms |
| 1920x1080, 3 s | 3.00 s | 90 of 90 | 0 | 4 ms |
| 3840x2160, 2 s | 2.00 s | 60 of 60 | 0 | 15 ms |

On a machine with a real device the audio position is the clock; the command
line here has no sound card, so it follows the wall clock and says so in its
output. The 4K run is the interesting one: decoding still keeps up after the
frame is scaled to 1920 wide, with 15 ms of drift instead of a stall.

### Damaged files
A cut download must give a clear answer, not a crash and not a silent stop.
`player check` walks every frame and every audio block, compares what arrived
with what the header promised, and reports where the file stops. Two bugs came
out of this work and are fixed:

- Symphonia's Matroska reader panics on a truncated file. Every call into it is
  now guarded, the panic becomes an ordinary read error, the stream is marked
  dead, and playback carries on with the picture.
- A panic used to print a stack trace over the player's output. Panics now go to
  `logs/player.log` in the cache folder; `RUST_BACKTRACE=1` still prints them.

Measured on this machine: a 3 s clip cut to 60% is refused with a `[corrupt_file]`
problem; damage in the middle of the media data still decodes the frames before
it and reports the sound stopping at 2.7 s of 3.0 s; a truncated Matroska file
reports 0 of 120 frames and exits cleanly instead of crashing.

### Measured performance
`player bench` reports the numbers on the machine it runs on. On this build
machine (release build, 4K downscaled to 1920 wide for the interface):

| File | Probe | Open | First frame | Decode | Frame | Memory |
|---|---|---|---|---|---|---|
| 3840x2160 | 25 ms | 34 ms | 86 ms | 138 fps | 7.9 MiB | 18.8 MB |
| 1920x1080 | 17 ms | 27 ms | 47 ms | 306 fps | 7.9 MiB | 18.8 MB |

Decoding 4K at 138 fps leaves about 4.5x headroom over realtime playback at
30 fps, and resident memory stays under 20 MB because frames are handed over
and dropped rather than buffered.

### `player-app`
A command-line shell: `probe`, `play`, `subs`, `audio`, `playback`, `thumbs`,
`bench`, `sync`, `check`, `text`. It exists to exercise the layers without a
window, and it is replaced by the desktop shell, not built on top of it.

## Text and Arabic

egui's text engine cannot lay out Arabic. That is measured, not assumed: with
egui 0.38.1 and its default fonts, a mixed line is drawn mirrored (including the
Latin words and the digits: `total 1250 EGP` becomes `PGE 0521 latot`), every
Arabic character is a missing-glyph box, and the caret for the first character
sits at the left edge. With an Arabic font added, the glyphs appear but the line
comes out partly reversed and duplicated. The crate's own source says the same
thing: `text_layout.rs` notes that script-aware splitting is needed "once
RTL/bidi support is added".

So text that can be Arabic does not go through egui's layout. `player-text` owns
it:

- shaping and bidi by `cosmic-text` (HarfBuzz-style shaping, unicode-bidi),
- two fonts shipped in the binary (Noto Sans, Noto Sans Arabic, SIL OFL), so the
  same line is laid out on Windows, Android and in the tests,
- `layout()` answers where every glyph goes, `render()` draws the block into an
  RGBA bitmap a front end uploads as a texture, `caret()` and `index_at()` map
  between a byte and a pixel for a text field.

Measured: shaping one caption line costs **1.0 ms**; a 720 px wide line is a
720x27 bitmap (78 KB) and a wrapped paragraph of three rows is 720x81.

The rules the tests hold it to: an Arabic line starts on the right, digits and
Latin words inside it keep their own direction, lam-alef becomes one glyph
(shaping happened), a paragraph wraps inside the width it is given, the caret
for the first character is on the right, and a click at the left edge of an
Arabic line lands near the end of the text.

`cargo run -p player-text --example render` writes a PNG of the three cases, and
`player text "..."` prints the layout, the direction and the caret without a
window. Until the interface is built in Arabic, egui's own text stays for
English-only labels.

### The caption layer

`player-overlay` turns a cue into what a viewer sees. A caption is not a string:
it has to be laid out in the width it gets, cleaned of the tags subtitle files
carry (`<i>`, `{\an8}`, `\N`), kept to two lines, put in a box so it stays
readable over a bright scene, and placed inside the safe area at the bottom.

The rules, each one a test:

- a cue longer than two lines keeps the **last** two, which is what a viewer
  expects while the speaker is still talking;
- the box hugs the words rather than spanning the screen, and the padding is
  added around the ink (a text bitmap is only as tall as its lines);
- the font size is a fraction of the picture height (5.2%), clamped to 14-64 px,
  so 720p and 1080p both look right;
- the box never leaves the picture, at any size;
- the same cue asked for twice comes from a small cache, because a paused frame
  asks every frame.

Measured in a release build at 1280x720: **0.83 ms** for a new two-line Arabic
caption, **0.37 ms** for the same one again, and 32 ms for the first draw of the
process (the font system is built once). A two-line box is about 1070x120 px.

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
