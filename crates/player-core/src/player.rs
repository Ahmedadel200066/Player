use std::fmt;
use std::time::Duration;

/// Where the player is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    /// Nothing is open.
    Idle,
    /// A source is being opened.
    Loading,
    /// A source is open and waiting for play.
    Ready,
    /// Playing back.
    Playing,
    /// Paused mid-playback.
    Paused,
    /// Stopped by the user; the source stays open.
    Stopped,
    /// Opening or playback failed.
    Failed,
}

impl PlaybackState {
    /// Whether a source is open in this state.
    pub fn has_source(self) -> bool {
        matches!(
            self,
            Self::Ready | Self::Playing | Self::Paused | Self::Stopped
        )
    }
}

/// Slowest playback rate the player accepts.
pub const MIN_RATE: f32 = 0.25;
/// Fastest playback rate the player accepts.
pub const MAX_RATE: f32 = 4.0;

/// Something the user asked for. Front ends translate input into these and
/// never change state themselves.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Open { source: String },
    Play,
    Pause,
    TogglePlayPause,
    Seek { position: Duration },
    SetVolume { level: f32 },
    SetRate { rate: f32 },
    Stop,
}

/// Something a front end has to show. Drained after every command.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    StateChanged(PlaybackState),
    Opened {
        source: String,
        duration: Option<Duration>,
    },
    PositionChanged(Duration),
    VolumeChanged(f32),
    RateChanged(f32),
    Error(String),
}

/// Why a command was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerError {
    InvalidTransition {
        from: PlaybackState,
        command: &'static str,
    },
    InvalidValue(String),
    NothingOpen,
}

impl fmt::Display for PlayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTransition { from, command } => {
                write!(f, "cannot run {command} while in state {from:?}")
            }
            Self::InvalidValue(reason) => write!(f, "invalid value: {reason}"),
            Self::NothingOpen => f.write_str("no source is open"),
        }
    }
}

impl std::error::Error for PlayerError {}

/// The playback state machine.
///
/// It holds no decoder and no clock: a backend reports what it is doing by
/// driving commands, and the front end reads the state and the events. That
/// keeps the rules testable without a screen or a media file.
#[derive(Debug)]
pub struct Player {
    state: PlaybackState,
    source: Option<String>,
    duration: Option<Duration>,
    position: Duration,
    volume: f32,
    rate: f32,
    events: Vec<Event>,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    /// A player with nothing open.
    pub fn new() -> Self {
        Self {
            state: PlaybackState::Idle,
            source: None,
            duration: None,
            position: Duration::ZERO,
            volume: 1.0,
            rate: 1.0,
            events: Vec::new(),
        }
    }

    pub fn state(&self) -> PlaybackState {
        self.state
    }

    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    pub fn duration(&self) -> Option<Duration> {
        self.duration
    }

    pub fn position(&self) -> Duration {
        self.position
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn rate(&self) -> f32 {
        self.rate
    }

    /// Take the duration the media backend read from the file.
    ///
    /// Probing happens after the source is opened, so the duration arrives
    /// separately; a clamped seek then knows where the end is.
    pub fn set_duration(&mut self, duration: Option<Duration>) {
        self.duration = duration;
        if let (Some(duration), true) = (duration, self.position > Duration::ZERO) {
            if self.position > duration {
                self.position = duration;
            }
        }
    }

    /// Run one command, or explain why it does not apply.
    pub fn dispatch(&mut self, command: Command) -> Result<(), PlayerError> {
        match command {
            Command::Open { source } => {
                if source.trim().is_empty() {
                    return Err(PlayerError::InvalidValue("source is empty".to_owned()));
                }
                self.set_state(PlaybackState::Loading);
                self.source = Some(source.clone());
                self.duration = None;
                self.position = Duration::ZERO;
                self.events.push(Event::Opened {
                    source,
                    duration: None,
                });
                self.set_state(PlaybackState::Ready);
                Ok(())
            }
            Command::Play => self.play(),
            Command::Pause => self.pause(),
            Command::TogglePlayPause => match self.state {
                PlaybackState::Playing => self.pause(),
                PlaybackState::Paused => self.play(),
                from => Err(PlayerError::InvalidTransition {
                    from,
                    command: "toggle play/pause",
                }),
            },
            Command::Seek { position } => {
                if !self.state.has_source() {
                    return Err(PlayerError::NothingOpen);
                }
                let position = match self.duration {
                    Some(duration) if position > duration => duration,
                    _ => position,
                };
                self.position = position;
                self.events.push(Event::PositionChanged(position));
                Ok(())
            }
            Command::SetVolume { level } => {
                if !level.is_finite() {
                    return Err(PlayerError::InvalidValue(
                        "volume is not a number".to_owned(),
                    ));
                }
                self.volume = level.clamp(0.0, 1.0);
                self.events.push(Event::VolumeChanged(self.volume));
                Ok(())
            }
            Command::SetRate { rate } => {
                if !rate.is_finite() || rate <= 0.0 {
                    return Err(PlayerError::InvalidValue(
                        "rate must be positive".to_owned(),
                    ));
                }
                self.rate = rate.clamp(MIN_RATE, MAX_RATE);
                self.events.push(Event::RateChanged(self.rate));
                Ok(())
            }
            Command::Stop => match self.state {
                PlaybackState::Ready | PlaybackState::Playing | PlaybackState::Paused => {
                    self.position = Duration::ZERO;
                    self.set_state(PlaybackState::Stopped);
                    Ok(())
                }
                from => Err(PlayerError::InvalidTransition {
                    from,
                    command: "stop",
                }),
            },
        }
    }

    /// Take the events produced since the last call.
    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    fn play(&mut self) -> Result<(), PlayerError> {
        match self.state {
            PlaybackState::Ready | PlaybackState::Paused | PlaybackState::Stopped => {
                self.set_state(PlaybackState::Playing);
                Ok(())
            }
            from => Err(PlayerError::InvalidTransition {
                from,
                command: "play",
            }),
        }
    }

    fn pause(&mut self) -> Result<(), PlayerError> {
        match self.state {
            PlaybackState::Playing => {
                self.set_state(PlaybackState::Paused);
                Ok(())
            }
            from => Err(PlayerError::InvalidTransition {
                from,
                command: "pause",
            }),
        }
    }

    fn set_state(&mut self, state: PlaybackState) {
        if self.state != state {
            self.state = state;
            self.events.push(Event::StateChanged(state));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened() -> Player {
        let mut player = Player::new();
        player
            .dispatch(Command::Open {
                source: "movie.mkv".to_owned(),
            })
            .expect("open");
        player.drain_events();
        player
    }

    #[test]
    fn open_reports_loading_then_ready() {
        let mut player = Player::new();
        assert_eq!(player.state(), PlaybackState::Idle);

        player
            .dispatch(Command::Open {
                source: "movie.mkv".to_owned(),
            })
            .expect("open");

        assert_eq!(player.state(), PlaybackState::Ready);
        assert_eq!(
            player.drain_events(),
            vec![
                Event::StateChanged(PlaybackState::Loading),
                Event::Opened {
                    source: "movie.mkv".to_owned(),
                    duration: None,
                },
                Event::StateChanged(PlaybackState::Ready),
            ]
        );
    }

    #[test]
    fn open_rejects_an_empty_source() {
        let mut player = Player::new();
        assert!(matches!(
            player.dispatch(Command::Open {
                source: "   ".to_owned()
            }),
            Err(PlayerError::InvalidValue(_))
        ));
        assert_eq!(player.state(), PlaybackState::Idle);
    }

    #[test]
    fn play_and_pause_follow_the_state_machine() {
        let mut player = opened();
        player.dispatch(Command::Play).expect("play");
        assert_eq!(player.state(), PlaybackState::Playing);
        player.dispatch(Command::Pause).expect("pause");
        assert_eq!(player.state(), PlaybackState::Paused);
        player.dispatch(Command::TogglePlayPause).expect("toggle");
        assert_eq!(player.state(), PlaybackState::Playing);
        player.dispatch(Command::TogglePlayPause).expect("toggle");
        assert_eq!(player.state(), PlaybackState::Paused);
    }

    #[test]
    fn commands_that_do_not_apply_are_refused() {
        let mut player = Player::new();
        assert!(matches!(
            player.dispatch(Command::Play),
            Err(PlayerError::InvalidTransition { .. })
        ));
        assert!(matches!(
            player.dispatch(Command::Seek {
                position: Duration::from_secs(5)
            }),
            Err(PlayerError::NothingOpen)
        ));
        let mut player = opened();
        assert!(matches!(
            player.dispatch(Command::Pause),
            Err(PlayerError::InvalidTransition { .. })
        ));
    }

    #[test]
    fn the_probed_duration_is_applied_and_pulls_a_stray_position_back() {
        let mut player = opened();
        player
            .dispatch(Command::Seek {
                position: Duration::from_secs(120),
            })
            .expect("seek");
        player.set_duration(Some(Duration::from_secs(90)));
        assert_eq!(player.duration(), Some(Duration::from_secs(90)));
        assert_eq!(player.position(), Duration::from_secs(90));
    }

    #[test]
    fn seek_is_clamped_to_the_known_duration() {
        let mut player = opened();
        player.duration = Some(Duration::from_secs(90));
        player
            .dispatch(Command::Seek {
                position: Duration::from_secs(600),
            })
            .expect("seek");
        assert_eq!(player.position(), Duration::from_secs(90));
        assert_eq!(
            player.drain_events(),
            vec![Event::PositionChanged(Duration::from_secs(90))]
        );
    }

    #[test]
    fn volume_and_rate_are_clamped_and_reject_nonsense() {
        let mut player = Player::new();
        player
            .dispatch(Command::SetVolume { level: 2.5 })
            .expect("volume");
        assert_eq!(player.volume(), 1.0);
        player
            .dispatch(Command::SetVolume { level: -1.0 })
            .expect("volume");
        assert_eq!(player.volume(), 0.0);
        assert!(player
            .dispatch(Command::SetVolume { level: f32::NAN })
            .is_err());

        player
            .dispatch(Command::SetRate { rate: 99.0 })
            .expect("rate");
        assert_eq!(player.rate(), MAX_RATE);
        player
            .dispatch(Command::SetRate { rate: 0.01 })
            .expect("rate");
        assert_eq!(player.rate(), MIN_RATE);
        assert!(player.dispatch(Command::SetRate { rate: 0.0 }).is_err());
    }

    #[test]
    fn stop_rewinds_and_keeps_the_source_open() {
        let mut player = opened();
        player.dispatch(Command::Play).expect("play");
        player
            .dispatch(Command::Seek {
                position: Duration::from_secs(30),
            })
            .expect("seek");
        player.dispatch(Command::Stop).expect("stop");
        assert_eq!(player.state(), PlaybackState::Stopped);
        assert_eq!(player.position(), Duration::ZERO);
        assert_eq!(player.source(), Some("movie.mkv"));
        player.dispatch(Command::Play).expect("replay");
        assert_eq!(player.state(), PlaybackState::Playing);
    }
}
