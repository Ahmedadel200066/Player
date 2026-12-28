# Roadmap

Order matters: each phase is usable before the next one starts.

## Phase 0 — skeleton (done)

Workspace, playback state machine, settings with versioning, SRT parser, media seam, CLI, CI on Windows and Linux.

## Phase 1 — a real player on Windows

Desktop window (video surface, controls, menus), FFmpeg decoding (probing
through `ffprobe` is done; audio decoding through Symphonia is done; video frames
through the ffmpeg binary are done; resume positions are done), audio output, A/V sync, smooth seeking, speed control, external subtitles, resume, keyboard shortcuts, clear error messages.

## Phase 2 — looks and customisation

Themes, caption styling, layout options, exportable and importable profiles.

## Phase 3 — live captions and translation

Recognition while playing, translation, provisional and final lines, saving the result as a subtitle file, choice of engine.

## Phase 4 — Android

Same core, MediaCodec and AAudio backends, touch UI, background playback, opening files from other apps, settings shared with the desktop.

## Phase 5 — extras

Local library, screenshots, network sources, multi-monitor, plugins.

## Not in scope

Format conversion, editing, paid streaming services, a Kodi-style media library, accounts or subscriptions.
