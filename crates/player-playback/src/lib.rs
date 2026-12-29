//! Keeping picture and sound on the same clock.
//!
//! Sound is the clock. A listener notices a repeated or missing video frame far
//! less than a gap or a crackle in the audio, so audio is never interrupted to
//! catch up with the picture: the video follows, and a frame that arrives too
//! late is dropped rather than shown behind the sound.
//!
//! The loop is written as a state machine that the caller ticks with the
//! current time. That keeps it testable without a device, a thread or a sleep,
//! and it lets the Windows front end, the command line and the Android shell
//! all drive the same behaviour.

use std::time::Duration;

use player_media::{AudioSource, MediaError, OutputStream, VideoFrame, VideoSession};

/// How far ahead of the clock audio is kept queued.
pub const DEFAULT_BUFFER: Duration = Duration::from_millis(500);
/// How early a frame may be shown without waiting for it.
pub const DEFAULT_LEAD: Duration = Duration::from_millis(10);
/// How late a frame may be and still be worth showing.
pub const DEFAULT_LATE: Duration = Duration::from_millis(40);

/// The three numbers that decide when a frame is shown, dropped or waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tuning {
    pub buffer: Duration,
    pub lead: Duration,
    pub late: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            buffer: DEFAULT_BUFFER,
            lead: DEFAULT_LEAD,
            late: DEFAULT_LATE,
        }
    }
}

/// What to do with the next frame, given the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameDecision {
    /// Show it now.
    Show,
    /// The frame belongs in the past; showing it would put the picture behind
    /// the sound.
    Drop,
    /// The frame is still ahead; wait this long and ask again.
    Wait(Duration),
}

/// The rule, on its own so it can be read and tested without any media.
pub fn decide(frame_pts: Duration, clock: Duration, tuning: &Tuning) -> FrameDecision {
    if frame_pts > clock.saturating_add(tuning.lead) {
        return FrameDecision::Wait(frame_pts - clock);
    }
    if frame_pts.saturating_add(tuning.late) < clock {
        return FrameDecision::Drop;
    }
    FrameDecision::Show
}

/// What the caller should do after a tick.
#[derive(Debug)]
pub enum Tick {
    /// Draw this frame.
    Frame(VideoFrame),
    /// Nothing to draw yet; tick again after this delay.
    Wait(Duration),
    /// The stream is over.
    Done,
}

/// Which clock the loop followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClockSource {
    /// The audio device's own position: what the listener is hearing.
    Audio,
    /// The caller's time: used for video without sound, and for outputs that
    /// have no device behind them.
    #[default]
    Caller,
}

/// What a finished or running session did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub presented: u64,
    pub dropped: u64,
    /// How much audio the output actually played.
    pub audio_played: Duration,
    /// The furthest the picture ever fell behind the clock.
    pub max_drift: Duration,
    pub clock: ClockSource,
    pub video_finished: bool,
    pub audio_finished: bool,
}

/// The audio side of a session: a decoder and a device.
pub struct AudioPath {
    pub source: Box<dyn AudioSource>,
    pub output: Box<dyn OutputStream>,
}

/// One playback session: one video stream, optional sound, one clock.
pub struct SyncPlayer {
    video: Box<dyn VideoSession>,
    audio: Option<AudioPath>,
    tuning: Tuning,
    pending: Option<VideoFrame>,
    audio_drained: bool,
    video_done: bool,
    /// Caller time minus audio position, captured while audio runs, so playback
    /// can continue on the caller's clock if the sound ends before the picture.
    audio_offset: Duration,
    use_audio_clock: bool,
    report: Report,
}

/// Frames dropped in one tick before handing control back to the caller.
const MAX_DROPS_PER_TICK: u32 = 16;

impl SyncPlayer {
    pub fn new(video: Box<dyn VideoSession>, audio: Option<AudioPath>) -> Self {
        Self::with_tuning(video, audio, Tuning::default())
    }

    pub fn with_tuning(
        video: Box<dyn VideoSession>,
        audio: Option<AudioPath>,
        tuning: Tuning,
    ) -> Self {
        // An output with no device behind it cannot say what is being heard, so
        // the caller's clock is the honest choice there.
        let use_audio_clock = audio
            .as_ref()
            .map(|path| path.output.name() != "null")
            .unwrap_or(false);
        Self {
            video,
            audio,
            tuning,
            pending: None,
            audio_drained: false,
            video_done: false,
            audio_offset: Duration::ZERO,
            use_audio_clock,
            report: Report {
                clock: if use_audio_clock {
                    ClockSource::Audio
                } else {
                    ClockSource::Caller
                },
                ..Report::default()
            },
        }
    }

    pub fn report(&self) -> &Report {
        &self.report
    }

    pub fn tuning(&self) -> &Tuning {
        &self.tuning
    }

    /// Set the loudness of the sound, 0.0 to 1.0.
    ///
    /// A file with no sound track ignores it, so the interface can call this
    /// without asking whether there is audio.
    pub fn set_volume(&mut self, level: f32) {
        if let Some(path) = self.audio.as_mut() {
            path.output.set_volume(level);
        }
    }

    /// Stop the sound device where it is.
    ///
    /// The picture stops too: a paused player stops asking for frames, so the
    /// clock it uses is the one the app hands it.
    pub fn pause(&mut self) -> Result<(), MediaError> {
        match self.audio.as_mut() {
            Some(path) => path.output.pause(),
            None => Ok(()),
        }
    }

    /// Resume the sound device after [`SyncPlayer::pause`].
    pub fn resume(&mut self) -> Result<(), MediaError> {
        match self.audio.as_mut() {
            Some(path) => path.output.resume(),
            None => Ok(()),
        }
    }

    /// Whether both streams are finished.
    pub fn finished(&self) -> bool {
        self.report.video_finished && self.report.audio_finished
    }

    fn audio_finished(&self) -> bool {
        match &self.audio {
            None => true,
            Some(path) => self.audio_drained && path.output.queued().is_zero(),
        }
    }

    /// The position playback is at: the sound when there is sound to follow.
    fn clock(&mut self, caller: Duration) -> Duration {
        let Some(path) = &self.audio else {
            return caller;
        };
        let audio = path.output.position();
        if !self.use_audio_clock {
            return caller;
        }
        if self.audio_finished() {
            // Sound stopped first: carry on from where it stopped, paced by the
            // caller so the rest of the film does not rush past.
            return audio.max(caller.saturating_sub(self.audio_offset));
        }
        self.audio_offset = caller.saturating_sub(audio);
        audio
    }

    /// Keep the device fed without ever queueing more than the buffer.
    fn refill(&mut self, clock: Duration) -> Result<(), MediaError> {
        let buffer = self.tuning.buffer;
        let Some(path) = self.audio.as_mut() else {
            return Ok(());
        };
        if self.audio_drained {
            self.report.audio_played = path.output.position();
            return Ok(());
        }

        loop {
            let ahead = (path.output.position() + path.output.queued()).saturating_sub(clock);
            if ahead >= buffer {
                break;
            }
            match path.source.next_chunk()? {
                Some(chunk) => path.output.play(&chunk)?,
                None => {
                    self.audio_drained = true;
                    break;
                }
            }
        }

        self.report.audio_played = path.output.position();
        Ok(())
    }

    /// Advance one step, using `caller` as the time when no device provides one.
    pub fn tick(&mut self, caller: Duration) -> Result<Tick, MediaError> {
        let clock = self.clock(caller);
        self.refill(clock)?;

        if self.video_done {
            self.report.video_finished = true;
            if self.audio_finished() {
                self.report.audio_finished = true;
                return Ok(Tick::Done);
            }
            return Ok(Tick::Wait(Duration::from_millis(20)));
        }

        let mut drops = 0u32;
        loop {
            if self.pending.is_none() {
                match self.video.next_frame()? {
                    Some(frame) => self.pending = Some(frame),
                    None => {
                        self.video_done = true;
                        self.report.video_finished = true;
                        return Ok(if self.audio_finished() {
                            self.report.audio_finished = true;
                            Tick::Done
                        } else {
                            Tick::Wait(Duration::from_millis(20))
                        });
                    }
                }
            }

            let frame = self.pending.as_ref().expect("a frame was just read");
            match decide(frame.pts, clock, &self.tuning) {
                FrameDecision::Wait(remaining) => return Ok(Tick::Wait(remaining)),
                FrameDecision::Drop => {
                    self.report.dropped += 1;
                    self.pending = None;
                    drops += 1;
                    if drops >= MAX_DROPS_PER_TICK {
                        return Ok(Tick::Wait(Duration::ZERO));
                    }
                }
                FrameDecision::Show => {
                    let frame = self.pending.take().expect("a frame was just read");
                    self.report.presented += 1;
                    let drift = clock.saturating_sub(frame.pts);
                    if drift > self.report.max_drift {
                        self.report.max_drift = drift;
                    }
                    return Ok(Tick::Frame(frame));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_media::{AudioInfo, AudioOutput, NullOutput, OutputStream, PcmChunk, VideoInfo};
    use std::cell::Cell;
    use std::rc::Rc;

    /// A video stream that hands out frames at a fixed rate and then ends.
    struct FakeVideo {
        info: VideoInfo,
        frame_ms: u64,
        total: u64,
        next: u64,
    }

    impl FakeVideo {
        fn new(frame_ms: u64, total: u64) -> Self {
            Self {
                info: VideoInfo {
                    width: 2,
                    height: 2,
                    fps: 1000.0 / frame_ms as f32,
                    codec: "fake".to_owned(),
                },
                frame_ms,
                total,
                next: 0,
            }
        }
    }

    impl VideoSession for FakeVideo {
        fn info(&self) -> &VideoInfo {
            &self.info
        }

        fn next_frame(&mut self) -> Result<Option<VideoFrame>, MediaError> {
            if self.next >= self.total {
                return Ok(None);
            }
            let frame = VideoFrame {
                width: 2,
                height: 2,
                index: self.next,
                pts: Duration::from_millis(self.next * self.frame_ms),
                rgba: vec![0; 16],
            };
            self.next += 1;
            Ok(Some(frame))
        }

        fn seek(&mut self, position: Duration) -> Result<(), MediaError> {
            self.next = position.as_millis() as u64 / self.frame_ms;
            Ok(())
        }

        fn position(&self) -> Duration {
            Duration::from_millis(self.next * self.frame_ms)
        }
    }

    /// An audio stream of equal-sized chunks that then ends.
    struct FakeAudio {
        info: AudioInfo,
        chunk_ms: u64,
        total: u64,
        next: u64,
    }

    impl FakeAudio {
        fn new(chunk_ms: u64, total: u64) -> Self {
            Self {
                info: AudioInfo {
                    sample_rate: 1_000,
                    channels: 1,
                    codec: "fake".to_owned(),
                },
                chunk_ms,
                total,
                next: 0,
            }
        }
    }

    impl AudioSource for FakeAudio {
        fn info(&self) -> &AudioInfo {
            &self.info
        }

        fn next_chunk(&mut self) -> Result<Option<PcmChunk>, MediaError> {
            if self.next >= self.total {
                return Ok(None);
            }
            self.next += 1;
            Ok(Some(PcmChunk {
                // 1 kHz mono: one sample per millisecond.
                samples: vec![0.0; self.chunk_ms as usize],
                sample_rate: 1_000,
                channels: 1,
            }))
        }

        fn seek(&mut self, position: Duration) -> Result<(), MediaError> {
            self.next = position.as_millis() as u64 / self.chunk_ms;
            Ok(())
        }
    }

    /// A sound device that remembers what it was told.
    struct Recording {
        level: Rc<Cell<f32>>,
        paused: Rc<Cell<bool>>,
    }

    impl OutputStream for Recording {
        fn name(&self) -> &'static str {
            "recording"
        }

        fn play(&mut self, _chunk: &PcmChunk) -> Result<(), MediaError> {
            Ok(())
        }

        fn pause(&mut self) -> Result<(), MediaError> {
            self.paused.set(true);
            Ok(())
        }

        fn resume(&mut self) -> Result<(), MediaError> {
            self.paused.set(false);
            Ok(())
        }

        fn set_volume(&mut self, level: f32) {
            self.level.set(level.clamp(0.0, 1.0));
        }

        fn position(&self) -> Duration {
            Duration::ZERO
        }

        fn queued(&self) -> Duration {
            Duration::ZERO
        }
    }

    #[test]
    fn volume_and_pause_reach_the_sound_device() {
        let level = Rc::new(Cell::new(1.0f32));
        let paused = Rc::new(Cell::new(false));
        let output = Box::new(Recording {
            level: Rc::clone(&level),
            paused: Rc::clone(&paused),
        });
        let mut player = SyncPlayer::new(
            Box::new(FakeVideo::new(40, 3)),
            Some(AudioPath {
                source: Box::new(FakeAudio::new(10, 5)),
                output,
            }),
        );

        player.set_volume(0.25);
        assert_eq!(level.get(), 0.25);
        player.pause().expect("pause");
        assert!(paused.get());
        player.resume().expect("resume");
        assert!(!paused.get());
    }

    #[test]
    fn a_file_without_sound_takes_the_same_calls() {
        let mut player = SyncPlayer::new(Box::new(FakeVideo::new(40, 3)), None);
        player.set_volume(0.4);
        player.pause().expect("pause");
        player.resume().expect("resume");
    }

    fn audio_path(chunk_ms: u64, total: u64) -> AudioPath {
        let output = NullOutput
            .open(player_media::OutputFormat {
                sample_rate: 1_000,
                channels: 1,
            })
            .expect("open the null output");
        AudioPath {
            source: Box::new(FakeAudio::new(chunk_ms, total)),
            output,
        }
    }

    #[test]
    fn the_frame_rule_waits_early_shows_on_time_and_drops_late() {
        let tuning = Tuning::default();
        let clock = Duration::from_millis(1_000);

        // A frame 100 ms in the future: wait for it.
        assert_eq!(
            decide(Duration::from_millis(1_100), clock, &tuning),
            FrameDecision::Wait(Duration::from_millis(100))
        );
        // Exactly on the clock.
        assert_eq!(decide(clock, clock, &tuning), FrameDecision::Show);
        // 20 ms behind: still worth showing.
        assert_eq!(
            decide(Duration::from_millis(980), clock, &tuning),
            FrameDecision::Show
        );
        // 200 ms behind: dropping it is what keeps the picture with the sound.
        assert_eq!(
            decide(Duration::from_millis(800), clock, &tuning),
            FrameDecision::Drop
        );
    }

    #[test]
    fn a_steady_pipeline_shows_every_frame_and_keeps_audio_ahead() {
        let video = FakeVideo::new(40, 25); // 1 second at 25 fps
        let mut player = SyncPlayer::new(Box::new(video), Some(audio_path(10, 100)));

        let mut shown = Vec::new();
        let mut caller = Duration::ZERO;
        loop {
            match player.tick(caller).expect("tick") {
                Tick::Frame(frame) => {
                    shown.push(frame.index);
                    // The caller's clock follows the sound, as a device would.
                    caller = frame.pts;
                }
                Tick::Wait(delay) => caller += delay.max(Duration::from_millis(1)),
                Tick::Done => break,
            }
            if shown.len() > 100 {
                panic!("the session never ended");
            }
        }

        assert_eq!(shown.len(), 25, "every frame of a steady stream is shown");
        assert_eq!(player.report().dropped, 0);
        assert!(player.report().max_drift <= Tuning::default().late);
        assert_eq!(player.report().audio_played, Duration::from_secs(1));
        assert!(player.finished());
    }

    #[test]
    fn audio_never_runs_more_than_the_buffer_ahead_of_the_clock() {
        let video = FakeVideo::new(40, 25);
        let mut player = SyncPlayer::new(Box::new(video), Some(audio_path(10, 500)));

        // The clock is the caller's here (null output), and it moves 40 ms per
        // frame, so audio must not race ahead of it by more than the buffer.
        for step in 0..20u64 {
            let caller = Duration::from_millis(step * 40);
            let _ = player.tick(caller).expect("tick");
            let played = player.report().audio_played;
            let ahead = played.saturating_sub(caller);
            assert!(
                ahead <= Tuning::default().buffer + Duration::from_millis(10),
                "audio ran {ahead:?} ahead of the clock after {caller:?}"
            );
        }
    }

    #[test]
    fn a_slow_decoder_drops_frames_instead_of_falling_behind() {
        let video = FakeVideo::new(40, 25);
        let mut player = SyncPlayer::new(Box::new(video), None);

        // Jump the clock half a second: the frames for that half second are
        // already too late to show.
        let mut shown = 0;
        let mut caller = Duration::from_millis(500);
        loop {
            match player.tick(caller).expect("tick") {
                Tick::Frame(_) => {
                    shown += 1;
                    caller += Duration::from_millis(40);
                }
                Tick::Wait(delay) => caller += delay.max(Duration::from_millis(1)),
                Tick::Done => break,
            }
            if shown + player.report().dropped as usize > 200 {
                panic!("the session never ended");
            }
        }

        assert!(player.report().dropped >= 10, "late frames are dropped");
        assert!(shown < 25, "not every frame can be shown after a stall");
        assert_eq!(shown as u64 + player.report().dropped, 25);
    }

    #[test]
    fn video_without_sound_follows_the_caller() {
        let video = FakeVideo::new(40, 10);
        let mut player = SyncPlayer::new(Box::new(video), None);
        assert_eq!(player.report().clock, ClockSource::Caller);

        let mut caller = Duration::ZERO;
        let mut shown = 0;
        loop {
            match player.tick(caller).expect("tick") {
                Tick::Frame(_) => {
                    shown += 1;
                    caller += Duration::from_millis(40);
                }
                Tick::Wait(delay) => caller += delay.max(Duration::from_millis(1)),
                Tick::Done => break,
            }
        }
        assert_eq!(shown, 10);
        assert_eq!(player.report().dropped, 0);
    }

    #[test]
    fn a_session_waits_for_sound_that_outlasts_the_picture() {
        // 0.5 s of video, 2 s of audio.
        let video = FakeVideo::new(40, 13);
        let mut player = SyncPlayer::new(Box::new(video), Some(audio_path(10, 200)));

        let mut caller = Duration::ZERO;
        let mut saw_wait_after_video = false;
        let mut ticks = 0;
        loop {
            ticks += 1;
            match player.tick(caller).expect("tick") {
                Tick::Frame(frame) => caller = frame.pts.max(caller),
                Tick::Wait(delay) => {
                    if player.report().video_finished {
                        saw_wait_after_video = true;
                    }
                    caller += delay.max(Duration::from_millis(10));
                }
                Tick::Done => break,
            }
            assert!(ticks < 10_000, "the session never ended");
        }

        assert!(saw_wait_after_video, "the picture ended before the sound");
        assert!(player.report().audio_played >= Duration::from_millis(1_900));
        assert!(player.finished());
    }

    #[test]
    fn the_boundaries_fall_where_the_tuning_says() {
        let tuning = Tuning::default();
        let clock = Duration::from_millis(400);

        // Exactly `late` behind is still shown; a millisecond more is dropped.
        assert_eq!(
            decide(clock - tuning.late, clock, &tuning),
            FrameDecision::Show
        );
        assert_eq!(
            decide(
                clock - tuning.late - Duration::from_millis(1),
                clock,
                &tuning
            ),
            FrameDecision::Drop
        );

        // Exactly `lead` ahead is shown now; a millisecond more waits.
        assert_eq!(
            decide(clock + tuning.lead, clock, &tuning),
            FrameDecision::Show
        );
        assert_eq!(
            decide(
                clock + tuning.lead + Duration::from_millis(1),
                clock,
                &tuning
            ),
            FrameDecision::Wait(tuning.lead + Duration::from_millis(1))
        );
    }
}
