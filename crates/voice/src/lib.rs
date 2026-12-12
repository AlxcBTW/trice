//! Speech for Trice. The microphone is open only while a gesture records,
//! and speech becomes text on the device.

mod audio;
mod capture;
mod model;

use std::fmt;

pub use audio::Audio;
pub use capture::{Microphone, default_microphone};
pub use model::{MODEL_NAME, Transcriber, ensure_model, missing_model_files};

/// Everything that can go wrong between the microphone and the text.
#[derive(Debug)]
pub enum VoiceError {
    /// The system has no microphone set as its default input.
    NoMicrophone,
    /// The microphone could not be opened or stopped working.
    Microphone(String),
    /// `stop` was called while nothing was recording.
    NotRecording,
    /// The speech model could not be downloaded.
    Download(String),
    /// An audio file could not be read.
    File(String),
    /// The speech model could not be loaded or run.
    Model(String),
}

impl fmt::Display for VoiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoMicrophone => write!(f, "no microphone is set as the default input"),
            Self::Microphone(detail) => write!(f, "microphone: {detail}"),
            Self::NotRecording => write!(f, "the microphone was not recording"),
            Self::Download(detail) => write!(f, "model download: {detail}"),
            Self::File(detail) => write!(f, "audio file: {detail}"),
            Self::Model(detail) => write!(f, "speech model: {detail}"),
        }
    }
}

impl std::error::Error for VoiceError {}
