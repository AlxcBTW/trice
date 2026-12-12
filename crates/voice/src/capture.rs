use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::{Audio, VoiceError};

/// The default microphone, open only between `start` and `stop`.
///
/// A dedicated thread owns the audio stream, because some platforms tie a
/// stream to the thread that made it. `Microphone` itself works from any
/// thread.
pub struct Microphone {
    commands: mpsc::Sender<Command>,
}

enum Command {
    Start,
    Stop(mpsc::Sender<Result<Audio, VoiceError>>),
}

impl Microphone {
    /// Prepares the microphone without opening it.
    pub fn new() -> Self {
        let (commands, inbox) = mpsc::channel();
        thread::Builder::new()
            .name("trice-microphone".into())
            .spawn(move || serve(inbox))
            .expect("the microphone thread could not start");
        Self { commands }
    }

    /// Opens the default microphone and starts recording.
    ///
    /// Returns at once; if the microphone cannot be opened, `stop` reports why.
    pub fn start(&self) {
        let _ = self.commands.send(Command::Start);
    }

    /// Stops recording, closes the microphone and returns what it heard.
    pub fn stop(&self) -> Result<Audio, VoiceError> {
        let gone = || VoiceError::Microphone("the microphone thread stopped".into());
        let (reply, answer) = mpsc::channel();
        self.commands
            .send(Command::Stop(reply))
            .map_err(|_| gone())?;
        answer.recv().map_err(|_| gone())?
    }
}

/// The name of the microphone that `Microphone::start` would open now.
pub fn default_microphone() -> Option<String> {
    let device = cpal::default_host().default_input_device()?;
    device.description().ok().map(|d| d.to_string())
}

impl Default for Microphone {
    fn default() -> Self {
        Self::new()
    }
}

struct Recording {
    stream: cpal::Stream,
    /// Interleaved, as the device delivers them.
    samples: Arc<Mutex<Vec<f32>>>,
    channels: u16,
    rate: u32,
}

fn serve(inbox: mpsc::Receiver<Command>) {
    let mut current: Option<Result<Recording, VoiceError>> = None;
    for command in inbox {
        match command {
            Command::Start => {
                // Close a recording that was never stopped before opening the device again.
                drop(current.take());
                current = Some(open());
            }
            Command::Stop(reply) => {
                let result = match current.take() {
                    Some(Ok(recording)) => {
                        drop(recording.stream);
                        let samples = std::mem::take(
                            &mut *recording.samples.lock().unwrap_or_else(|p| p.into_inner()),
                        );
                        Ok(Audio::new(&samples, recording.channels, recording.rate))
                    }
                    Some(Err(e)) => Err(e),
                    None => Err(VoiceError::NotRecording),
                };
                let _ = reply.send(result);
            }
        }
    }
}

fn open() -> Result<Recording, VoiceError> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or(VoiceError::NoMicrophone)?;
    let supported = device.default_input_config().map_err(microphone)?;
    let config = supported.config();
    let channels = config.channels;
    let rate = config.sample_rate;
    let samples = Arc::new(Mutex::new(Vec::with_capacity(
        rate as usize * usize::from(channels) * 30,
    )));
    let sink = Arc::clone(&samples);
    // A dropped buffer costs a few milliseconds of audio, which speech
    // recognition shrugs off; WASAPI reports one on most stream starts.
    let on_error = |e: cpal::Error| {
        if e.kind() != cpal::ErrorKind::Xrun {
            eprintln!("trice: microphone: {e}");
        }
    };

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| push(&sink, data, |s| s),
            on_error,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _: &cpal::InputCallbackInfo| {
                push(&sink, data, |s| f32::from(s) / 32_768.0)
            },
            on_error,
            None,
        ),
        other => {
            return Err(VoiceError::Microphone(format!(
                "unsupported sample format {other:?}"
            )));
        }
    }
    .map_err(microphone)?;
    stream.play().map_err(microphone)?;
    Ok(Recording {
        stream,
        samples,
        channels,
        rate,
    })
}

/// Appends samples as they arrive, converted to f32.
fn push<T: Copy>(sink: &Mutex<Vec<f32>>, data: &[T], to_f32: impl Fn(T) -> f32) {
    let mut samples = sink.lock().unwrap_or_else(|p| p.into_inner());
    samples.extend(data.iter().map(|&s| to_f32(s)));
}

fn microphone(e: cpal::Error) -> VoiceError {
    VoiceError::Microphone(e.to_string())
}
