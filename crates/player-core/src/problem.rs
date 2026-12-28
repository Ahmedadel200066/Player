use std::fmt;

/// A problem worth telling the user about, kept as data rather than a
/// finished sentence.
///
/// The interface owns the wording and the language, so nothing here is a
/// translated string: each variant carries a stable [`Problem::code`] for logs
/// and a plain English [`Problem::fallback_message`] for the command line and
/// for any front end that has no translation yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    FileMissing { source: String },
    UnsupportedFormat { source: String, detail: String },
    NoVideoTrack { source: String },
    NoAudioTrack { source: String },
    DecoderMissing { codec: String },
    CorruptFile { source: String, detail: String },
    CommandRefused { detail: String },
    NothingSelected,
}

impl Problem {
    /// Stable identifier for logs, tests and future translations.
    pub fn code(&self) -> &'static str {
        match self {
            Self::FileMissing { .. } => "file_missing",
            Self::UnsupportedFormat { .. } => "unsupported_format",
            Self::NoVideoTrack { .. } => "no_video_track",
            Self::NoAudioTrack { .. } => "no_audio_track",
            Self::DecoderMissing { .. } => "decoder_missing",
            Self::CorruptFile { .. } => "corrupt_file",
            Self::CommandRefused { .. } => "command_refused",
            Self::NothingSelected => "nothing_selected",
        }
    }

    /// The sentence to show when no translation exists.
    pub fn fallback_message(&self) -> String {
        match self {
            Self::FileMissing { source } => format!("this file is not there any more: {source}"),
            Self::UnsupportedFormat { source, detail } => {
                format!("this file's format is not supported: {source} ({detail})")
            }
            Self::NoVideoTrack { source } => {
                format!("this file has no video track: {source}")
            }
            Self::NoAudioTrack { source } => {
                format!("this file has no audio track: {source}")
            }
            Self::DecoderMissing { codec } => {
                format!("this file needs the {codec} decoder, which is not available")
            }
            Self::CorruptFile { source, detail } => {
                format!("this file looks damaged: {source} ({detail})")
            }
            Self::CommandRefused { detail } => detail.clone(),
            Self::NothingSelected => "nothing is selected to play".to_owned(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.fallback_message())
    }
}

impl std::error::Error for Problem {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_problem_has_a_stable_code_and_a_sentence() {
        let problems = [
            Problem::FileMissing {
                source: "a.mkv".to_owned(),
            },
            Problem::UnsupportedFormat {
                source: "b.xyz".to_owned(),
                detail: "unknown container".to_owned(),
            },
            Problem::NoVideoTrack {
                source: "c.wav".to_owned(),
            },
            Problem::NoAudioTrack {
                source: "d.mkv".to_owned(),
            },
            Problem::DecoderMissing {
                codec: "av1".to_owned(),
            },
            Problem::CorruptFile {
                source: "e.mkv".to_owned(),
                detail: "truncated".to_owned(),
            },
            Problem::CommandRefused {
                detail: "cannot pause while idle".to_owned(),
            },
            Problem::NothingSelected,
        ];

        for problem in problems {
            assert!(!problem.code().is_empty());
            assert!(!problem.fallback_message().is_empty());
            assert_eq!(problem.to_string(), problem.fallback_message());
        }
    }

    #[test]
    fn codes_are_unique_per_kind() {
        let missing = Problem::FileMissing {
            source: "a".to_owned(),
        };
        let corrupt = Problem::CorruptFile {
            source: "a".to_owned(),
            detail: "b".to_owned(),
        };
        assert_ne!(missing.code(), corrupt.code());
    }
}
