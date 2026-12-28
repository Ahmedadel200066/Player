# Live captions and translation

The reason this player exists. The design goals, in order: appear fast, stay readable, never block playback.

## Pipeline

```text
audio (PCM) ──▶ chunker (2–4 s, overlap) ──▶ AsrEngine ──▶ Transcript
                                                             │
                                              Translator ◀───┤ (optional)
                                                             ▼
                                            cue builder ──▶ CueTrack ──▶ overlay
```

## Rules

- **Nothing waits for the film to end.** Every chunk produces a provisional line; the engine's final text replaces it.
- **The overlay is a normal subtitle track.** Live cues go into the same `CueTrack` the file parser fills, so rendering, styling and seeking use one code path.
- **Recognition runs off the UI thread.** A slow chunk drops or merges; it never stutters the video.
- **Merging beats flooding.** Lines shorter than ~1 s are merged with the neighbour so the screen does not flicker.
- **Translation is optional and per track.** Turning it on must not change timing of the original line.

## Engines

`AsrEngine` and `Translator` are traits with two intended implementations each:

| | Local | Cloud |
|---|---|---|
| recognition | whisper.cpp (bundled model) | speech-to-text service |
| translation | local model | translation API |

The local path is the default because it works offline and has no per-minute cost; the cloud path is for accuracy and languages the local model handles badly.

## What is not decided yet

- Which model size ships with the desktop build (accuracy vs installer size).
- Whether translation runs on the same chunk as recognition or one chunk behind.
- How live cues are saved: a separate SRT next to the media file, or inside the library only.

## Current state

`Cue`, `CueTrack`, `parse_srt`, `to_srt`, `active_at` and both engine traits exist and are tested. No engine is implemented yet; `StubBackend` and the CLI are enough to wire the overlay once the desktop shell exists.
