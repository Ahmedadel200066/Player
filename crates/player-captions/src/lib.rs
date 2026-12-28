//! Subtitles and live captions.
//!
//! Two paths live here and share one type, [`Cue`]:
//!
//! * a subtitle file on disk is parsed into a [`CueTrack`];
//! * live audio is transcribed by an [`AsrEngine`] and optionally translated by
//!   a [`Translator`], and the result becomes cues on the same timeline.
//!
//! The engines are traits on purpose: the local model and the cloud one are
//! interchangeable, and the player works with neither installed.

use std::fmt;
use std::time::Duration;

/// One subtitle line on the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub index: u32,
    pub start: Duration,
    pub end: Duration,
    pub text: String,
}

impl Cue {
    /// Whether this cue should be on screen at `position`.
    pub fn is_active_at(&self, position: Duration) -> bool {
        self.start <= position && position < self.end
    }
}

/// A subtitle file, in timeline order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CueTrack {
    cues: Vec<Cue>,
}

impl CueTrack {
    /// Build a track from cues, sorting them by start time.
    pub fn new(mut cues: Vec<Cue>) -> Self {
        cues.sort_by_key(|cue| cue.start);
        Self { cues }
    }

    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }

    pub fn len(&self) -> usize {
        self.cues.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cues.is_empty()
    }

    /// The cue on screen at `position`, if any.
    pub fn active_at(&self, position: Duration) -> Option<&Cue> {
        self.cues.iter().find(|cue| cue.is_active_at(position))
    }

    /// Add a cue from the live pipeline, keeping the timeline sorted.
    pub fn push(&mut self, cue: Cue) {
        let position = self
            .cues
            .partition_point(|existing| existing.start <= cue.start);
        self.cues.insert(position, cue);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptionError {
    Malformed { line: usize, reason: String },
    Empty,
    EngineUnavailable(String),
}

impl fmt::Display for CaptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed { line, reason } => {
                write!(f, "malformed subtitle file at line {line}: {reason}")
            }
            Self::Empty => f.write_str("the subtitle file has no cues"),
            Self::EngineUnavailable(reason) => write!(f, "caption engine unavailable: {reason}"),
        }
    }
}

impl std::error::Error for CaptionError {}

/// Parse a SubRip (`.srt`) document.
///
/// Accepts LF and CRLF line endings, an optional byte order mark, and cue
/// numbers that are missing or out of order.
pub fn parse_srt(input: &str) -> Result<CueTrack, CaptionError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    let mut index = 0u32;

    for (block_number, block) in normalized.split("\n\n").enumerate() {
        let block = block.trim();
        if block.is_empty() {
            continue;
        }

        let mut lines = block.lines();
        let first = lines.next().unwrap_or_default();
        let timing = if first.contains("-->") {
            first
        } else {
            lines.next().ok_or_else(|| CaptionError::Malformed {
                line: block_number + 1,
                reason: "a cue needs a timing line".to_owned(),
            })?
        };

        let (start, end) = parse_timing(timing, block_number + 1)?;
        let text = lines.collect::<Vec<_>>().join("\n");
        if text.trim().is_empty() {
            continue;
        }

        index += 1;
        cues.push(Cue {
            index,
            start,
            end,
            text,
        });
    }

    if cues.is_empty() {
        return Err(CaptionError::Empty);
    }
    Ok(CueTrack::new(cues))
}

/// Write a track back out as SubRip.
pub fn to_srt(track: &CueTrack) -> String {
    let mut out = String::new();
    for (position, cue) in track.cues().iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            position + 1,
            format_timestamp(cue.start),
            format_timestamp(cue.end),
            cue.text
        ));
    }
    out
}

fn parse_timing(line: &str, line_number: usize) -> Result<(Duration, Duration), CaptionError> {
    let (start, rest) = line
        .split_once("-->")
        .ok_or_else(|| CaptionError::Malformed {
            line: line_number,
            reason: "the timing line needs -->".to_owned(),
        })?;
    // Anything after the end timestamp is subtitle styling; it is not needed yet.
    let end = rest
        .split_whitespace()
        .next()
        .ok_or_else(|| CaptionError::Malformed {
            line: line_number,
            reason: "the timing line has no end time".to_owned(),
        })?;

    Ok((
        parse_timestamp(start.trim(), line_number)?,
        parse_timestamp(end, line_number)?,
    ))
}

fn parse_timestamp(value: &str, line_number: usize) -> Result<Duration, CaptionError> {
    let normalized = value.replace(',', ".");
    let mut parts = normalized.split(':');
    let hours = parse_whole(parts.next(), line_number, "hours")?;
    let minutes = parse_whole(parts.next(), line_number, "minutes")?;
    let seconds = parse_seconds(parts.next(), line_number)?;

    if minutes > 59 || seconds >= 60.0 {
        return Err(CaptionError::Malformed {
            line: line_number,
            reason: format!("timestamp out of range: {value}"),
        });
    }

    let whole_seconds = seconds.trunc() as u64;
    let nanos = (seconds.fract() * 1_000_000_000.0).round() as u32;
    Ok(
        Duration::from_secs(hours * 3600 + minutes * 60 + whole_seconds)
            + Duration::from_nanos(u64::from(nanos)),
    )
}

fn parse_whole(part: Option<&str>, line_number: usize, what: &str) -> Result<u64, CaptionError> {
    part.and_then(|part| part.trim().parse::<u64>().ok())
        .ok_or_else(|| CaptionError::Malformed {
            line: line_number,
            reason: format!("bad {what} in a timestamp"),
        })
}

fn parse_seconds(part: Option<&str>, line_number: usize) -> Result<f64, CaptionError> {
    part.and_then(|part| part.trim().parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite())
        .ok_or_else(|| CaptionError::Malformed {
            line: line_number,
            reason: "bad seconds in a timestamp".to_owned(),
        })
}

fn format_timestamp(value: Duration) -> String {
    let total_seconds = value.as_secs();
    let millis = value.subsec_millis();
    format!(
        "{:02}:{:02}:{:02},{:03}",
        total_seconds / 3600,
        (total_seconds % 3600) / 60,
        total_seconds % 60,
        millis
    )
}

/// One line of speech recognised from the audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    pub text: String,
    /// False while the engine is still refining the same sentence.
    pub is_final: bool,
}

/// Speech recognition. Implemented by a local model first, a cloud engine later.
pub trait AsrEngine {
    fn name(&self) -> &'static str;
    /// Transcribe a chunk of 16-bit PCM audio.
    fn transcribe(&mut self, pcm: &[i16], sample_rate: u32) -> Result<Transcript, CaptionError>;
}

/// Machine translation of recognised lines.
pub trait Translator {
    fn name(&self) -> &'static str;
    fn translate(&mut self, text: &str, target_language: &str) -> Result<String, CaptionError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}1\r\n00:00:01,000 --> 00:00:04,500\r\nHello there\r\n\r\n2\r\n00:00:05,000 --> 00:00:07,250\r\nSecond line\r\nwith two rows\r\n";

    #[test]
    fn srt_parses_with_bom_crlf_and_multi_line_cues() {
        let track = parse_srt(SAMPLE).expect("parse");
        assert_eq!(track.len(), 2);
        assert_eq!(track.cues()[0].start, Duration::from_millis(1_000));
        assert_eq!(track.cues()[0].end, Duration::from_millis(4_500));
        assert_eq!(track.cues()[0].text, "Hello there");
        assert_eq!(track.cues()[1].text, "Second line\nwith two rows");
    }

    #[test]
    fn a_parsed_track_round_trips_through_srt() {
        let track = parse_srt(SAMPLE).expect("parse");
        let written = to_srt(&track);
        let reparsed = parse_srt(&written).expect("reparse");
        assert_eq!(reparsed.cues(), track.cues());
    }

    #[test]
    fn the_active_cue_follows_the_clock() {
        let track = parse_srt(SAMPLE).expect("parse");
        assert_eq!(
            track
                .active_at(Duration::from_millis(2_000))
                .map(|cue| cue.text.as_str()),
            Some("Hello there")
        );
        assert!(track.active_at(Duration::from_millis(4_500)).is_none());
        assert_eq!(
            track
                .active_at(Duration::from_millis(6_000))
                .map(|cue| cue.index),
            Some(2)
        );
        assert!(track.active_at(Duration::from_secs(30)).is_none());
    }

    #[test]
    fn live_cues_keep_the_timeline_sorted() {
        let mut track = CueTrack::default();
        track.push(Cue {
            index: 1,
            start: Duration::from_secs(10),
            end: Duration::from_secs(12),
            text: "later".to_owned(),
        });
        track.push(Cue {
            index: 2,
            start: Duration::from_secs(2),
            end: Duration::from_secs(4),
            text: "earlier".to_owned(),
        });
        assert_eq!(track.cues()[0].text, "earlier");
    }

    #[test]
    fn bad_files_are_reported_not_guessed() {
        assert_eq!(parse_srt("   \n\n"), Err(CaptionError::Empty));
        assert!(matches!(
            parse_srt("1\nnot a timing line\nHello\n"),
            Err(CaptionError::Malformed { .. })
        ));
        assert!(matches!(
            parse_srt("1\n00:00:99,000 --> 00:01:00,000\nHello\n"),
            Err(CaptionError::Malformed { .. })
        ));
    }
}
